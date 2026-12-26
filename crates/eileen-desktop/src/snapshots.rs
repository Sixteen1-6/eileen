//! The window reads `desktop_tree` answered from, kept so that a later call and an index mean the
//! same read (BUILD.md section 3.3.9, "Result budgets").
//!
//! A read belongs to the caller it was made for: a worker's session on its job, or a replay. To
//! anybody else it is as unknown as one that never was. It goes when its caller has read
//! [`MAX_PER_CALLER`] windows since, when its job ends, or when the server stops. What the first
//! call counted as having seen (section 2.12) is kept with it, because a later answer counts the
//! same: by then the window can show another page, or be gone.

use std::collections::VecDeque;
use std::sync::Arc;

use eileen_contracts::ids::{JobId, MonoTime};
use eileen_contracts::jobs::{CallOrigin, ObservedSource};
use eileen_contracts::tools::desktop::SnapshotId;
use eileen_platform::{ElementHandle, ElementTree};

/// The most reads kept for one caller.
pub const MAX_PER_CALLER: usize = 4;

/// The most reads kept.
pub const MAX_KEPT: usize = 32;

/// The most fields that are remembered of one read for having been written into.
const MAX_TYPED: usize = 64;

/// Why a snapshot cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SnapshotError {
    /// The caller has no such snapshot, or no longer.
    #[error("snapshot {0} is not kept any more: read the window again with desktop_tree")]
    Unknown(SnapshotId),
    /// It is of another window than the call names.
    #[error("snapshot {id} is of window {hwnd}")]
    OtherWindow {
        /// The snapshot.
        id: SnapshotId,
        /// The window it is of.
        hwnd: i64,
    },
}

/// One read of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// What was read.
    pub tree: Arc<ElementTree>,
    /// What an answer from it counts as having seen.
    pub source: ObservedSource,
    /// Whether it is of a browser's window and has nothing of the page there.
    pub lacks_page: bool,
    /// When it began.
    pub at: MonoTime,
    /// What had changed when a call was refused, if this read was made for that
    /// ([`crate::recheck::Refused::moving`]).
    pub moving: Moving,
    /// The fields that the caller has written into since.
    pub typed: Vec<ElementHandle>,
}

/// The elements that the refusals of a call have shown to change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Moving {
    /// Those that had changed at one of them.
    pub changed: Vec<ElementHandle>,
    /// Those that had changed at two.
    pub restless: Vec<ElementHandle>,
}

impl Moving {
    /// Nothing has changed at a refusal.
    pub const NONE: Self = Self { changed: Vec::new(), restless: Vec::new() };
}

impl Read {
    /// A read as it was made.
    #[must_use]
    pub const fn new(tree: Arc<ElementTree>, source: ObservedSource, at: MonoTime) -> Self {
        Self { tree, source, lacks_page: false, at, moving: Moving::NONE, typed: Vec::new() }
    }
}

/// The reads kept, the oldest first.
#[derive(Debug)]
pub struct Snapshots {
    next: u32,
    kept: VecDeque<Kept>,
}

#[derive(Debug)]
struct Kept {
    id: SnapshotId,
    caller: CallOrigin,
    hwnd: i64,
    read: Read,
}

impl Snapshots {
    /// No reads yet. The ids count up from `first`, which the host draws at random, so that an id
    /// from before the server's restart does not come to mean another read.
    #[must_use]
    pub const fn new(first: u32) -> Self {
        Self { next: first, kept: VecDeque::new() }
    }

    /// Keeps a read of the window `hwnd` that was made for `caller`.
    pub fn keep(&mut self, caller: &CallOrigin, hwnd: i64, read: Read) -> SnapshotId {
        let id = SnapshotId(self.next);
        self.next = self.next.wrapping_add(1);
        let is_own = |kept: &Kept| kept.caller == *caller;
        if self.kept.iter().filter(|kept| is_own(kept)).count() >= MAX_PER_CALLER {
            let oldest = self.kept.iter().position(is_own);
            oldest.and_then(|oldest| self.kept.remove(oldest));
        } else if self.kept.len() >= MAX_KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back(Kept { id, caller: caller.clone(), hwnd, read });
        id
    }

    /// The read `id` that was made for `caller`, of the window `hwnd` its call names.
    ///
    /// # Errors
    ///
    /// [`SnapshotError`].
    pub fn get(
        &self,
        caller: &CallOrigin,
        hwnd: i64,
        id: SnapshotId,
    ) -> Result<&Read, SnapshotError> {
        let mut own = self.kept.iter().filter(|kept| kept.caller == *caller);
        let kept = own.find(|kept| kept.id == id).ok_or(SnapshotError::Unknown(id))?;
        if kept.hwnd != hwnd {
            return Err(SnapshotError::OtherWindow { id, hwnd: kept.hwnd });
        }
        Ok(&kept.read)
    }

    /// Notes that `caller` has written into a field of its read `id`, so that what stands there from
    /// now on is no reason to refuse it something. The field has another handle than in that read
    /// when its app has built it anew, and then both are given.
    pub fn typed(
        &mut self,
        caller: &CallOrigin,
        id: SnapshotId,
        field: impl IntoIterator<Item = ElementHandle>,
    ) {
        let mut kept = self.kept.iter_mut();
        let Some(kept) = kept.find(|kept| kept.id == id && kept.caller == *caller) else { return };
        let typed = &mut kept.read.typed;
        for handle in field {
            if !typed.contains(&handle) {
                if typed.len() >= MAX_TYPED {
                    typed.remove(0);
                }
                typed.push(handle);
            }
        }
    }

    /// Forgets the reads of a job that ended.
    pub fn forget_job(&mut self, job: JobId) {
        self.kept.retain(|kept| match &kept.caller {
            CallOrigin::Worker { job: of, .. } | CallOrigin::Replay { job: of, .. } => *of != job,
            CallOrigin::Brain { .. }
            | CallOrigin::FastPath { .. }
            | CallOrigin::Session
            | CallOrigin::Core => true,
        });
    }
}

#[cfg(test)]
mod tests;
