//! [`Atspi::focused`]: which object of a window has the keyboard focus. AT-SPI2 has no call for it,
//! and a program that listened for its events would have the whole desktop's toolkits build their
//! trees, so the window's own tree is read until the object is found.

use std::collections::{HashSet, VecDeque};

use eileen_dbus_linux::DbusError;
use eileen_platform::TreeLimits;

use super::proxies::{self, AccessibleProxy};
use super::{Accessible, Atspi, ObjectRef, State, is_crowded, listed_at_once};
use crate::toplevel::{AT_ONCE, side_by_side};

/// What errors of the search name.
pub(crate) const FOCUS: &str = "focused element";

/// What a search leaves unread of what it looks through.
#[derive(Default)]
struct Missed {
    /// The app did not say what it was asked, so asking again can bring it.
    unanswered: bool,
    /// Something is past a limit, or is an object of another app's connection.
    left_out: bool,
}

/// An object whose children are read by index, a few at a time.
struct Crowded {
    parent: Accessible,
    /// Its level in the window.
    depth: u16,
    /// The index of the child to read next.
    next: u32,
}

impl Atspi {
    /// The object of `window` that has the focus. A list and its row can both be `FOCUSED`, and Qt
    /// Quick says it of every focus scope around the item that has it, with plain items between, so
    /// from each `FOCUSED` object found the search goes on through all that is in it, and the last
    /// one found is the answer. It is the window itself when that says so and nothing in it does.
    ///
    /// - The tree is read breadth first, eight objects at a time, which takes a third of the time of
    ///   one by one. An object with more children than there is room for, or that manages its
    ///   descendants, waits until the rest was read. Then its children are read by index, eight
    ///   with all that is in them before the next eight, so that neither a long list nor what comes
    ///   after it costs the search its time.
    /// - An object that is not `SHOWING`, or is `DEFUNCT`, is not entered unless it is `FOCUSED`, as
    ///   by [`Atspi::walk`], and neither is one of another connection: whose process that is, the
    ///   window does not say.
    /// - `None` is the answer only when all of the window was read, and an object only when all that is
    ///   in it was: a web view that has the focus may hold a password field that has it. When an
    ///   object did not answer it is [`DbusError::DeadlineExceeded`], and when `limits` or another
    ///   app's object left some of it out it is [`DbusError::Unavailable`], as asking again brings no
    ///   more.
    /// - Nothing bounds how long it takes but `limits` and the call timeout of each read: the caller
    ///   ends it.
    pub async fn focused(
        &self,
        window: &ObjectRef,
        limits: TreeLimits,
    ) -> Result<Option<Accessible>, DbusError> {
        let top = self.accessible(window).await?;
        let mut found = has_focus(&top).then(|| top.clone());
        let seen = HashSet::from([window.clone()]);
        let mut search = Search { atspi: self, limits, seen, missed: Missed::default() };
        let mut within = Some((top, 0));
        while let Some((object, depth)) = within {
            within = search.first_within(object, depth).await;
            if let Some((object, _)) = &within {
                found = Some(object.clone());
            }
        }
        if search.missed.unanswered {
            return Err(DbusError::DeadlineExceeded { call: FOCUS });
        }
        if search.missed.left_out {
            return Err(DbusError::Unavailable { what: FOCUS });
        }
        Ok(found)
    }
}

/// One search of a window.
struct Search<'a> {
    atspi: &'a Atspi,
    limits: TreeLimits,
    /// Every object found so far.
    seen: HashSet<ObjectRef>,
    /// What was not read of the last object that was searched.
    missed: Missed,
}

impl Search<'_> {
    /// The first `FOCUSED` object found in `top`, which is at level `depth`, and its own level.
    async fn first_within(&mut self, top: Accessible, depth: u16) -> Option<(Accessible, u16)> {
        self.missed = Missed::default();
        let mut crowded = VecDeque::new();
        let (mut level, mut depth) = (vec![top], depth);
        loop {
            let mut next = Vec::new();
            if level.is_empty() {
                let mut list: Crowded = crowded.pop_front()?;
                depth = list.depth;
                let children = self.next_children(&mut list).await;
                if list.next < list.parent.child_count {
                    // The other lists have their turn first.
                    crowded.push_back(list);
                }
                self.read(&children, &mut next).await;
            } else if depth >= self.limits.max_depth {
                self.missed.left_out |= level.iter().any(|object| object.child_count > 0);
            } else {
                for some in level.chunks(AT_ONCE) {
                    let children = self.children(some, depth, &mut crowded).await;
                    self.read(&children, &mut next).await;
                    if next.last().is_some_and(has_focus) {
                        break;
                    }
                }
            }
            depth = depth.saturating_add(1);
            if let Some(focused) = next.pop_if(|last| has_focus(last)) {
                return Some((focused, depth));
            }
            next.retain(|object| {
                object.states.contains(State::SHOWING) && !object.states.contains(State::DEFUNCT)
            });
            level = next;
        }
    }

    /// The children of `parents`, at most [`AT_ONCE`] of them at level `depth`, that were not found
    /// before. Those of an object that has too many for one answer are left to `crowded`.
    async fn children(
        &mut self,
        parents: &[Accessible],
        depth: u16,
        crowded: &mut VecDeque<Crowded>,
    ) -> Vec<ObjectRef> {
        let (atspi, room) = (self.atspi, self.room());
        let mut by_index = |parent: &Accessible| {
            crowded.push_back(Crowded { parent: parent.clone(), depth, next: 0 });
        };
        let mut asked = Vec::new();
        for parent in parents.iter().filter(|parent| parent.child_count > 0) {
            if is_crowded(parent, room) {
                by_index(parent);
            } else {
                asked.push(async move {
                    let proxy: AccessibleProxy<'_> =
                        proxies::of(&atspi.conn, &parent.object).await?;
                    Ok::<_, zbus::Error>((parent, listed_at_once(&proxy).await?))
                });
            }
        }
        let mut children = Vec::new();
        for listing in side_by_side(asked.into_iter()).await {
            match listing {
                Ok((parent, Some(listed))) => self.keep_new(parent, listed, &mut children),
                Ok((parent, None)) => by_index(parent),
                Err(_) => self.missed.unanswered = true,
            }
        }
        children
    }

    /// The next [`AT_ONCE`] children of `list` that were not found before. Where no more of it can be
    /// read, `list` is at its end.
    async fn next_children(&mut self, list: &mut Crowded) -> Vec<ObjectRef> {
        let (parent, first) = (&list.parent, list.next);
        let most = self.room().min(u32::try_from(AT_ONCE).unwrap_or(u32::MAX));
        // An app can answer each index with the same child, which takes no room.
        let end = first.saturating_add(most).min(parent.child_count).min(self.limits.max_nodes);
        if end == first {
            self.missed.left_out = true;
            list.next = parent.child_count;
            return Vec::new();
        }
        list.next = end;
        let mut children = Vec::new();
        let conn = &self.atspi.conn;
        let read = match proxies::of::<AccessibleProxy<'_>>(conn, &parent.object).await {
            Ok(proxy) => {
                let proxy = &proxy;
                let indexes = (first..end).filter_map(|index| i32::try_from(index).ok());
                side_by_side(indexes.map(|index| proxy.get_child_at_index(index))).await
            }
            Err(error) => vec![Err(error)],
        };
        if read.iter().any(Result::is_err) {
            // The rest of the list is not asked for, as one that has fewer than it says answers so.
            self.missed.unanswered = true;
            list.next = parent.child_count;
        }
        let found = read.iter().flatten().filter_map(|(bus, path)| ObjectRef::new(bus, path));
        self.keep_new(parent, found, &mut children);
        children
    }

    /// Adds to `children` those of `parent`'s `listed` that were not found before, that are its own
    /// app's, and that there is room for.
    fn keep_new(
        &mut self,
        parent: &Accessible,
        listed: impl IntoIterator<Item = ObjectRef>,
        children: &mut Vec<ObjectRef>,
    ) {
        for child in listed {
            if child.bus != parent.object.bus {
                self.missed.left_out = true;
            } else if self.room() == 0 {
                self.missed.left_out |= !self.seen.contains(&child);
            } else if self.seen.insert(child.clone()) {
                children.push(child);
            }
        }
    }

    /// Reads `children`, [`AT_ONCE`] at a time, and adds them to `read` up to the first that has the
    /// focus, which is then the last.
    async fn read(&mut self, children: &[ObjectRef], read: &mut Vec<Accessible>) {
        for some in children.chunks(AT_ONCE) {
            for child in side_by_side(some.iter().map(|child| self.atspi.accessible(child))).await {
                match child {
                    Ok(child) => read.push(child),
                    Err(_) => self.missed.unanswered = true,
                }
                if read.last().is_some_and(has_focus) {
                    return;
                }
            }
        }
    }

    /// How many more objects the limits leave room for.
    fn room(&self) -> u32 {
        let found = u32::try_from(self.seen.len()).unwrap_or(u32::MAX);
        self.limits.max_nodes.saturating_sub(found)
    }
}

/// Whether `object` says that it has the focus.
const fn has_focus(object: &Accessible) -> bool {
    object.states.contains(State::FOCUSED)
}
