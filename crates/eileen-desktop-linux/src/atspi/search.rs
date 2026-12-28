//! [`Search`]: how [`Atspi::focused`] and [`Atspi::walk`] go down an object's tree, breadth first
//! and eight objects at a time, within the platform's `TreeLimits`, and what they could not see.

use std::collections::{HashSet, VecDeque};

use eileen_platform::TreeLimits;
use tokio::time::{Instant, timeout_at};

use super::proxies::{self, AccessibleProxy};
use super::{Accessible, Atspi, ObjectRef, is_crowded, listed_at_once};
use crate::toplevel::{AT_ONCE, side_by_side};

/// What a search leaves unread of what it looks through.
#[derive(Default)]
pub(super) struct Missed {
    /// The app did not say what it was asked, so asking again can bring it.
    pub(super) unanswered: bool,
    /// Something is past a limit, or is an object of another app's connection.
    pub(super) left_out: bool,
    /// The objects that hold what was missed, or fewer than they said.
    pub(super) holders: HashSet<ObjectRef>,
}

/// An object whose children are read by index, a few at a time.
pub(super) struct Crowded {
    parent: Accessible,
    /// Its level in the tree.
    pub(super) depth: u16,
    /// The index of the child to read next.
    next: u32,
}

impl Crowded {
    /// Whether there is nothing more of it to ask for.
    pub(super) const fn is_read(&self) -> bool {
        self.next >= self.parent.child_count
    }
}

/// An object that was found, and the one it is in.
pub(super) struct Child {
    pub(super) parent: ObjectRef,
    pub(super) object: ObjectRef,
}

/// One search of a tree.
pub(super) struct Search<'a> {
    pub(super) atspi: &'a Atspi,
    pub(super) limits: TreeLimits,
    /// When the last question is asked and the last answer taken; `None` where the caller ends it.
    pub(super) until: Option<Instant>,
    /// Every object found so far.
    pub(super) seen: HashSet<ObjectRef>,
    /// What was not read.
    pub(super) missed: Missed,
}

impl Search<'_> {
    /// The children of `parents`, at most [`AT_ONCE`] of them at level `depth`, that were not found
    /// before. Those of an object that has too many for one answer are left to `crowded`.
    pub(super) async fn children(
        &mut self,
        parents: &[Accessible],
        depth: u16,
        crowded: &mut VecDeque<Crowded>,
    ) -> Vec<Child> {
        let (atspi, room, until) = (self.atspi, self.room(), self.until);
        let mut by_index = |parent: &Accessible| {
            crowded.push_back(Crowded { parent: parent.clone(), depth, next: 0 });
        };
        let mut asked = Vec::new();
        for parent in parents.iter().filter(|parent| parent.child_count > 0) {
            if is_crowded(parent, room) {
                by_index(parent);
            } else {
                asked.push(async move {
                    let listed = async {
                        let proxy: AccessibleProxy<'_> =
                            proxies::of(&atspi.conn, &parent.object).await?;
                        listed_at_once(&proxy).await
                    };
                    (parent, answer(until, listed).await)
                });
            }
        }
        let mut children = Vec::new();
        for (parent, listing) in side_by_side(asked.into_iter()).await {
            match listing {
                Some(Some(listed)) => {
                    self.keep_new(parent, listed, parent.child_count, &mut children);
                }
                Some(None) => by_index(parent),
                None => self.miss(&parent.object, true),
            }
        }
        children
    }

    /// The next [`AT_ONCE`] children of `list` that were not found before. Where no more of it can be
    /// read, `list` is at its end.
    pub(super) async fn next_children(&mut self, list: &mut Crowded) -> Vec<Child> {
        let (parent, first) = (&list.parent, list.next);
        let most = self.room().min(u32::try_from(AT_ONCE).unwrap_or(u32::MAX));
        // An app can answer each index with the same child, which takes no room.
        let end = first.saturating_add(most).min(parent.child_count).min(self.limits.max_nodes);
        if end == first {
            self.miss(&parent.object, false);
            list.next = parent.child_count;
            return Vec::new();
        }
        list.next = end;
        let (conn, until) = (&self.atspi.conn, self.until);
        let read = match proxies::of::<AccessibleProxy<'_>>(conn, &parent.object).await {
            Ok(proxy) => {
                let proxy = &proxy;
                let indexes = (first..end).filter_map(|index| i32::try_from(index).ok());
                let read = |index| answer(until, proxy.get_child_at_index(index));
                side_by_side(indexes.map(read)).await
            }
            Err(_) => vec![None],
        };
        if read.iter().any(Option::is_none) {
            // The rest of the list is not asked for, as one that has fewer than it says answers so.
            self.miss(&parent.object, true);
            list.next = parent.child_count;
        }
        let found = read.iter().flatten().filter_map(|(bus, path)| ObjectRef::new(bus, path));
        let mut children = Vec::new();
        self.keep_new(parent, found, end - first, &mut children);
        children
    }

    /// Adds to `children` those of `parent`'s `listed` that were not found before, that are its own
    /// app's, and that there is room for. `asked` is how many there should be.
    fn keep_new(
        &mut self,
        parent: &Accessible,
        listed: impl IntoIterator<Item = ObjectRef>,
        asked: u32,
        children: &mut Vec<Child>,
    ) {
        let parent = &parent.object;
        let mut found = 0;
        for object in listed {
            found += 1;
            if object.bus != parent.bus || self.room() == 0 && !self.seen.contains(&object) {
                self.miss(parent, false);
            } else if self.seen.insert(object.clone()) {
                children.push(Child { parent: parent.clone(), object });
            }
        }
        if found < asked {
            self.missed.holders.insert(parent.clone());
        }
    }

    /// Notes that not all of what `holder` holds was read: the app did not answer, or the search does
    /// not go there.
    pub(super) fn miss(&mut self, holder: &ObjectRef, is_unanswered: bool) {
        self.missed.unanswered |= is_unanswered;
        self.missed.left_out |= !is_unanswered;
        self.missed.holders.insert(holder.clone());
    }

    /// How many more objects the limits leave room for.
    fn room(&self) -> u32 {
        let found = u32::try_from(self.seen.len()).unwrap_or(u32::MAX);
        self.limits.max_nodes.saturating_sub(found)
    }
}

/// What `question` brings, or `None` when it fails or has no answer by `until`. It is not asked after
/// that.
pub(super) async fn answer<T, E>(
    until: Option<Instant>,
    question: impl Future<Output = Result<T, E>>,
) -> Option<T> {
    let Some(until) = until else { return question.await.ok() };
    if Instant::now() >= until {
        return None;
    }
    timeout_at(until, question).await.ok()?.ok()
}
