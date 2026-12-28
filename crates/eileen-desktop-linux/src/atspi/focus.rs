//! [`Atspi::focused`]: which object of a window has the keyboard focus. AT-SPI2 has no call for it,
//! and a program that listened for its events would have the whole desktop's toolkits build their
//! trees, so the window's own tree is read until the object is found.

use std::collections::HashSet;

use eileen_dbus_linux::DbusError;
use eileen_platform::TreeLimits;

use super::{Accessible, Atspi, ObjectRef, State};
use crate::toplevel::{AT_ONCE, side_by_side};

/// What errors of the search name.
pub(crate) const FOCUS: &str = "focused element";

/// What a search leaves unread of a window.
#[derive(Default)]
struct Missed {
    /// The app did not say what it was asked, so asking again can bring it.
    unanswered: bool,
    /// Something is past a limit, or is an object of another app's connection.
    left_out: bool,
}

impl Atspi {
    /// The object of `window` that has the focus: the first `FOCUSED` one of its tree, breadth
    /// first, then the first `FOCUSED` one of its children while it has one, as a list and its row
    /// both say that they have it. It is the window itself when that says so and nothing in it does.
    /// The objects are asked eight at a time, which takes a third of the time of one by one.
    ///
    /// - An object that is not `SHOWING`, or is `DEFUNCT`, is not entered, as by [`Atspi::walk`], and
    ///   neither is one of another connection: whose process that is, the window does not say.
    /// - `None` is the answer only when all of the window was read, and an object only when all of its
    ///   children were: a web view that has the focus may hold a password field that has it. When an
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
        let is_focused = |object: &Accessible| object.states.contains(State::FOCUSED);
        let mut found = None;
        let mut seen = HashSet::from([window.clone()]);
        let mut missed = Missed::default();
        let mut level = vec![top.clone()];
        for _ in 0..limits.max_depth {
            let mut next = Vec::new();
            let mut focused = None;
            for some in level.chunks(AT_ONCE) {
                let children = self.new_children(some, limits, &mut seen, &mut missed).await;
                for some in children.chunks(AT_ONCE) {
                    let read = side_by_side(some.iter().map(|child| self.accessible(child))).await;
                    missed.unanswered |= read.iter().any(Result::is_err);
                    next.extend(read.into_iter().flatten());
                    focused = next.iter().find(|child| is_focused(child)).cloned();
                    if focused.is_some() {
                        break;
                    }
                }
                if focused.is_some() {
                    break;
                }
            }
            match focused {
                Some(object) => {
                    level = vec![object.clone()];
                    found = Some(object);
                    // From here on its children alone are of interest.
                    missed = Missed::default();
                }
                None if found.is_some() => {
                    level.clear();
                    break;
                }
                None => level = next,
            }
            level.retain(|object| {
                object.states.contains(State::SHOWING) && !object.states.contains(State::DEFUNCT)
            });
        }
        missed.left_out |= level.iter().any(|object| object.child_count > 0);
        if missed.unanswered {
            return Err(DbusError::DeadlineExceeded { call: FOCUS });
        }
        if missed.left_out {
            return Err(DbusError::Unavailable { what: FOCUS });
        }
        Ok(found.or_else(|| Some(top).filter(is_focused)))
    }

    /// The children of `parents`, at most [`AT_ONCE`] of them, that are not among `seen` yet.
    async fn new_children(
        &self,
        parents: &[Accessible],
        limits: TreeLimits,
        seen: &mut HashSet<ObjectRef>,
        missed: &mut Missed,
    ) -> Vec<ObjectRef> {
        let read = u32::try_from(seen.len()).unwrap_or(u32::MAX);
        let room = limits.max_nodes.saturating_sub(read);
        let parents = parents.iter().filter(|parent| parent.child_count > 0);
        let asked = parents
            .map(|parent| async move { (&parent.object.bus, self.list(parent, room, None).await) });
        let mut children = Vec::new();
        for (app, listing) in side_by_side(asked).await {
            let Ok(listing) = listing else {
                missed.unanswered = true;
                continue;
            };
            missed.unanswered |= listing.failed.is_some();
            missed.left_out |= listing.cut && listing.failed.is_none();
            for child in listing.refs {
                if child.bus != *app {
                    missed.left_out = true;
                } else if seen.len() >= usize::try_from(limits.max_nodes).unwrap_or(usize::MAX) {
                    missed.left_out |= !seen.contains(&child);
                } else if seen.insert(child.clone()) {
                    children.push(child);
                }
            }
        }
        children
    }
}
