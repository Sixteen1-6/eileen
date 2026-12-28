//! [`Atspi::walk`]: an object's tree, breadth first, within the platform's `TreeLimits` and a
//! time budget, as `Automation::tree` reads a window's on Windows.

use std::collections::{HashMap, HashSet, VecDeque};

use eileen_dbus_linux::DbusError;
use eileen_platform::TreeLimits;
use tokio::time::Instant;

use super::element::{Element, hide_names};
use super::search::{Child, Crowded, Missed, Search, answer};
use super::{Accessible, Atspi, ObjectRef, State, StateSet};
use crate::controls;
use crate::toplevel::{AT_ONCE, side_by_side};

/// An object's tree as a walk read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Walk {
    /// The objects read, breadth first: the root first, parents before their children.
    pub nodes: Vec<WalkNode>,
    /// True when a limit, the time budget or a failed read left part of the tree out, and when a name
    /// was cut.
    pub truncated: bool,
    /// True when something is out of sight that was not read for that.
    pub out_of_sight: bool,
}

/// One object of a [`Walk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkNode {
    /// What it is.
    pub element: Element,
    /// The index of its parent in the walk's nodes; `None` for the root.
    pub parent: Option<u32>,
    /// Its level: the root's is 0.
    pub depth: u16,
}

impl Atspi {
    /// The tree under `root`, read breadth first, at most `limits.max_nodes` objects of it.
    ///
    /// - The root is read whatever the budget, and its failure is the walk's error, as
    ///   [`Atspi::accessible`] gives it: [`DbusError::NotFound`] when its app has gone. It is
    ///   entered whatever its states, since an app's root reports none.
    /// - The rest is read eight objects at a time, as [`Atspi::focused`] reads them: the children of a
    ///   long list, or of one that manages its descendants, come last and by index, eight of each list
    ///   in turn.
    /// - An object that is `DEFUNCT` is left out. So is one that is neither `SHOWING` nor `VISIBLE`,
    ///   which its app does not show, or has scrolled away in Qt. One that is `VISIBLE` alone is
    ///   told and not entered: it is a page behind another, a closed menu, or scrolled away. Within a
    ///   document it is entered, since that holds only what is on the page, scrolled away or not.
    /// - No object at `limits.max_depth` is entered, nor one of another connection, whose process the
    ///   root's is not. An object the walk already holds is not read again, so a tree that loops still
    ///   ends.
    /// - A descendant of which any part does not come (gone, unknown, past its call timeout) is left
    ///   out with its subtree, and the walk goes on.
    /// - Once `until` has passed, no read starts and none is waited for.
    ///
    /// Every name is what may be told, as the doc of `src/atspi/element.rs` says.
    pub async fn walk(
        &self,
        root: &ObjectRef,
        limits: TreeLimits,
        until: Instant,
    ) -> Result<Walk, DbusError> {
        if limits.max_nodes == 0 {
            return Ok(Walk { nodes: Vec::new(), truncated: true, out_of_sight: false });
        }
        // Asked first, so that a read that ends by its time knows it.
        let (root, is_gtk_4) = tokio::try_join!(self.accessible(root), async {
            Ok(self.is_gtk_4(root, until).await)
        })?;
        Ok(self.walk_from(self.element(root, is_gtk_4).await?, limits, is_gtk_4, until).await)
    }

    /// [`Self::walk`] from `root`, which was read already and is the first node. `is_gtk_4` is what
    /// [`Self::is_gtk_4`] says of its app.
    pub(super) async fn walk_from(
        &self,
        root: Element,
        limits: TreeLimits,
        is_gtk_4: bool,
        until: Instant,
    ) -> Walk {
        let top = root.accessible.clone();
        let search = Search {
            atspi: self,
            limits,
            until: Some(until),
            seen: HashSet::from([top.object.clone()]),
            missed: Missed::default(),
        };
        let mut reading = Reading {
            search,
            is_gtk_4,
            walk: Walk { nodes: Vec::new(), truncated: false, out_of_sight: false },
            held: HashMap::new(),
        };
        reading.hold(root, None, 0, false);
        reading.read_below(top).await;
        let Reading { search: Search { missed, .. }, mut walk, .. } = reading;
        walk.truncated |= missed.unanswered || missed.left_out;
        hide_names(&mut walk, is_gtk_4, |object| missed.holders.contains(object));
        walk
    }
}

/// A walk under way.
struct Reading<'a> {
    search: Search<'a>,
    is_gtk_4: bool,
    walk: Walk,
    /// Where each object is among the nodes, and whether what it holds is a document's.
    held: HashMap<ObjectRef, (u32, bool)>,
}

impl Reading<'_> {
    async fn read_below(&mut self, top: Accessible) {
        let mut crowded: VecDeque<Crowded> = VecDeque::new();
        let (mut level, mut depth) = (vec![top], 0);
        loop {
            let mut next = Vec::new();
            if level.is_empty() {
                let Some(mut list) = crowded.pop_front() else { return };
                depth = list.depth;
                let children = self.search.next_children(&mut list).await;
                if !list.is_read() {
                    // The other lists have their turn first.
                    crowded.push_back(list);
                }
                self.add(&children, depth, &mut next).await;
            } else if depth >= self.search.limits.max_depth {
                for holder in level.iter().filter(|object| object.child_count > 0) {
                    self.search.miss(&holder.object, false);
                }
            } else {
                for some in level.chunks(AT_ONCE) {
                    let children = self.search.children(some, depth, &mut crowded).await;
                    self.add(&children, depth, &mut next).await;
                }
            }
            depth = depth.saturating_add(1);
            level = next;
        }
    }

    /// Reads `children`, whose parents are at level `depth`, [`AT_ONCE`] at a time, and adds those to
    /// `next` that are to be entered.
    async fn add(&mut self, children: &[Child], depth: u16, next: &mut Vec<Accessible>) {
        let (atspi, until, is_gtk_4) = (self.search.atspi, self.search.until, self.is_gtk_4);
        for some in children.chunks(AT_ONCE) {
            let asked = some.iter().map(|child| {
                answer(until, async {
                    atspi.element(atspi.accessible(&child.object).await?, is_gtk_4).await
                })
            });
            for (child, read) in some.iter().zip(side_by_side(asked).await) {
                let Some(element) = read else {
                    self.search.miss(&child.parent, true);
                    continue;
                };
                let states = element.accessible.states;
                let is_defunct = states.contains(State::DEFUNCT);
                if is_defunct || !is_shown(states) {
                    self.walk.out_of_sight |= !is_defunct;
                    // It can have given its parent's name something, and is not looked at for that.
                    self.search.missed.holders.insert(child.parent.clone());
                    continue;
                }
                let (parent, in_page) = self.held.get(&child.parent).copied().unwrap_or_default();
                if states.contains(State::SHOWING) || in_page {
                    next.push(element.accessible.clone());
                } else if element.accessible.child_count > 0 {
                    self.walk.out_of_sight = true;
                    self.search.missed.holders.insert(child.object.clone());
                }
                self.hold(element, Some(parent), depth.saturating_add(1), in_page);
            }
        }
    }

    /// Adds `element` to the nodes. `in_page` is whether it is in a document.
    fn hold(&mut self, element: Element, parent: Option<u32>, depth: u16, in_page: bool) {
        let Ok(at) = u32::try_from(self.walk.nodes.len()) else { return };
        let in_page = in_page || controls::is_document(&element.accessible);
        self.held.insert(element.accessible.object.clone(), (at, in_page));
        self.walk.truncated |= element.is_cut();
        self.walk.nodes.push(WalkNode { element, parent, depth });
    }
}

/// Whether an app shows an object in `states`, though it may be scrolled away.
pub(crate) const fn is_shown(states: StateSet) -> bool {
    states.contains(State::SHOWING) || states.contains(State::VISIBLE)
}
