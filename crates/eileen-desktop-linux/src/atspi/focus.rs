//! [`Atspi::focused`]: which object of a window has the keyboard focus. AT-SPI2 has no call for it,
//! and a program that listened for its events would have the whole desktop's toolkits build their
//! trees, so the window's own tree is read until the object is found.

use std::collections::{HashSet, VecDeque};

use eileen_dbus_linux::DbusError;
use eileen_platform::TreeLimits;

use super::search::{Child, Crowded, Missed, Search};
use super::{Accessible, Atspi, ObjectRef, State};
use crate::toplevel::{AT_ONCE, side_by_side};

/// What errors of the search name.
pub(crate) const FOCUS: &str = "focused element";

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
        let missed = Missed::default();
        let mut search = Search { atspi: self, limits, until: None, seen, missed };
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

impl Search<'_> {
    /// The first `FOCUSED` object found in `top`, which is at level `depth`, and its own level.
    async fn first_within(&mut self, top: Accessible, depth: u16) -> Option<(Accessible, u16)> {
        self.missed = Missed::default();
        let mut crowded: VecDeque<Crowded> = VecDeque::new();
        let (mut level, mut depth) = (vec![top], depth);
        loop {
            let mut next = Vec::new();
            if level.is_empty() {
                let mut list = crowded.pop_front()?;
                depth = list.depth;
                let children = self.next_children(&mut list).await;
                if !list.is_read() {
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

    /// Reads `children`, [`AT_ONCE`] at a time, and adds them to `read` up to the first that has the
    /// focus, which is then the last.
    async fn read(&mut self, children: &[Child], read: &mut Vec<Accessible>) {
        for some in children.chunks(AT_ONCE) {
            let asked = some.iter().map(|child| self.atspi.accessible(&child.object));
            for child in side_by_side(asked).await {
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
}

/// Whether `object` says that it has the focus.
const fn has_focus(object: &Accessible) -> bool {
    object.states.contains(State::FOCUSED)
}
