//! Starts, messages and interrupts of which nobody knows whether they were carried out. The same
//! call made again soon takes up where the first was, with the same request and so the same id, and
//! a node does nothing twice for one id. A call that was answered is not kept, so the same words
//! said again are meant again: three equal starts make three agents.
//!
//! An interrupt names its agent and nothing else. So one that is meant anew, soon after a lost one,
//! is taken for that one: it may find nothing to end, which its caller sees, and the next is new.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

use crate::backend::MeshError;

/// How long a call is kept, in memory only.
const KEPT: Duration = Duration::from_mins(5);
/// How many calls of one tool are kept. Each holds a task or a message, and whoever starts many
/// agents side by side may lose all of those calls at once.
const MOST: usize = 64;

/// The calls of one tool that may have been carried out without their caller knowing, by what was
/// asked for (`A`), each with the request it made (`R`).
#[derive(Debug)]
pub(super) struct Unanswered<A, R>(Mutex<Vec<(A, R, Instant)>>);

impl<A, R> Default for Unanswered<A, R> {
    fn default() -> Self {
        Self(Mutex::new(Vec::new()))
    }
}

impl<A: PartialEq + Clone, R: Clone> Unanswered<A, R> {
    /// Takes up the same call, if it is kept. Of two that repeat it at the same time, one does, and
    /// the other is a call of its own.
    pub(super) fn again(&self, asked: &A) -> Option<Open<'_, A, R>> {
        let (asked, request, _) = {
            let mut kept = self.kept();
            let at = kept.iter().position(|(before, ..)| before == asked)?;
            kept.remove(at)
        };
        Some(Open { all: self, asked, request, again: true, settled: false })
    }

    /// Begins a call.
    pub(super) const fn open(&self, asked: A, request: R) -> Open<'_, A, R> {
        Open { all: self, asked, request, again: false, settled: false }
    }
}

impl<A, R> Unanswered<A, R> {
    fn keep(&self, asked: A, request: R) {
        let mut kept = self.kept();
        if kept.len() >= MOST {
            kept.remove(0);
        }
        kept.push((asked, request, Instant::now()));
    }

    /// Those that are still kept, the oldest first.
    fn kept(&self) -> MutexGuard<'_, Vec<(A, R, Instant)>> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|(.., at)| at.elapsed() < KEPT);
        kept
    }
}

/// A call that is under way. One that is dropped before it is [answered](Self::answered), because
/// its caller gave up, is kept.
#[derive(Debug)]
pub(super) struct Open<'a, A: Clone, R: Clone> {
    all: &'a Unanswered<A, R>,
    asked: A,
    /// What it asks of its computer.
    pub(super) request: R,
    /// Whether it takes up one that was kept, which may have been carried out.
    pub(super) again: bool,
    settled: bool,
}

impl<A: Clone, R: Clone> Open<'_, A, R> {
    /// Keeps the call if it may have been carried out without its caller knowing, and otherwise
    /// forgets it.
    pub(super) fn answered<T>(mut self, answer: Result<T, MeshError>) -> Result<T, MeshError> {
        self.settled = match &answer {
            Ok(_) => true,
            Err(MeshError::NoAnswer | MeshError::Unreadable) => false,
            // Not this time, but perhaps when it was first asked. After any other error it never
            // was, or what came of it has ended with its Eileen.
            Err(error) => !(self.again && error.may_pass()),
        };
        answer
    }
}

impl<A: Clone, R: Clone> Drop for Open<'_, A, R> {
    fn drop(&mut self) {
        if !self.settled {
            self.all.keep(self.asked.clone(), self.request.clone());
        }
    }
}
