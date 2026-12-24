//! Starts and messages whose answer did not reach the caller. The same call made again soon takes
//! up where the first was, with the same request and so the same id, and a node does nothing twice
//! for one id. A call that was answered is not kept, so the same words said again are meant again:
//! three equal starts make three agents.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

use crate::backend::MeshError;

/// How long a call is kept.
const KEPT: Duration = Duration::from_mins(5);
/// How many calls are kept. Each holds a task or a message.
const MOST: usize = 16;

/// The calls of one tool that got no answer, by what was asked for (`A`), each with the request it
/// made (`R`).
#[derive(Debug)]
pub(super) struct Unanswered<A, R>(Mutex<Vec<(A, R, Instant)>>);

impl<A, R> Default for Unanswered<A, R> {
    fn default() -> Self {
        Self(Mutex::new(Vec::new()))
    }
}

impl<A: PartialEq, R> Unanswered<A, R> {
    /// Hands over the request of the same call, once: of two that repeat it at the same time, the
    /// second is a call of its own.
    pub(super) fn take(&self, asked: &A) -> Option<R> {
        let mut kept = self.kept();
        let at = kept.iter().position(|(before, ..)| before == asked)?;
        Some(kept.remove(at).1)
    }

    /// Keeps a call, from now until it is [answered](Open::answered). One that is dropped before
    /// that, because its caller gave up, stays kept.
    pub(super) const fn open(&self, asked: A, request: R) -> Open<'_, A, R> {
        Open { all: self, call: Some((asked, request)) }
    }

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

/// A call that is under way.
#[derive(Debug)]
pub(super) struct Open<'a, A: PartialEq, R> {
    all: &'a Unanswered<A, R>,
    call: Option<(A, R)>,
}

impl<A: PartialEq, R> Open<'_, A, R> {
    /// Forgets the call, unless `answer` leaves open whether it was carried out.
    pub(super) fn answered<T>(mut self, answer: Result<T, MeshError>) -> Result<T, MeshError> {
        if !matches!(answer, Err(MeshError::NoAnswer)) {
            self.call = None;
        }
        answer
    }
}

impl<A: PartialEq, R> Drop for Open<'_, A, R> {
    fn drop(&mut self) {
        if let Some((asked, request)) = self.call.take() {
            self.all.keep(asked, request);
        }
    }
}
