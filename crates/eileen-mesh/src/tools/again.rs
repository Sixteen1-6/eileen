//! Starts, messages and interrupts of which nobody knows whether they were carried out. The same
//! call made again soon takes up where the first was, with the same request and so the same id, and
//! a node does nothing twice for one id. A call that was answered is not kept, so the same words
//! said again are meant again: three equal starts, one after the other, make three agents.
//!
//! Whoever gives a call up tells nobody here, so it still waits for its answer when it is made
//! again. A call is therefore the same one while the first waits, too, and equal calls that are made
//! side by side are one: whoever wants several agents at once names them apart. The other way
//! round, a second agent would work unseen. The last of them says what came of it, since whoever
//! makes a call again no longer hears the one before.
//!
//! An interrupt names its agent and nothing else. So one that is meant anew, soon after a lost one,
//! is taken for that one: it may find nothing to end, which its caller sees, and the next is new.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::backend::MeshError;
use crate::elapsed::Elapsed;

/// How long a call is kept once it was lost, in memory only. The time this computer sleeps counts:
/// what is asked for the next morning is meant anew.
const KEPT: Duration = Duration::from_mins(5);
/// How many calls of one tool are kept. Each holds a task or a message, and whoever starts many
/// agents side by side may lose all of those calls at once.
const MOST: usize = 64;

/// The calls of one tool that may have been carried out without their caller knowing, by what was
/// asked for (`A`), each with the request it made (`R`).
#[derive(Debug)]
pub(super) struct Unanswered<A, R>(Mutex<Kept<A, R>>);

#[derive(Debug)]
struct Kept<A, R> {
    clock: Elapsed,
    /// The oldest first. No two ask for the same.
    calls: Vec<Call<A, R>>,
    /// How often one was made so far.
    made: u64,
}

#[derive(Debug)]
struct Call<A, R> {
    asked: A,
    request: R,
    /// Which time it was made last.
    last: u64,
    /// When that one was lost. `None` while it waits for its answer.
    lost: Option<Duration>,
}

impl<A, R> Default for Unanswered<A, R> {
    fn default() -> Self {
        Self(Mutex::new(Kept { clock: Elapsed::start(), calls: Vec::new(), made: 0 }))
    }
}

impl<A: PartialEq, R: Clone> Unanswered<A, R> {
    /// Takes up the same call, if it is kept or still waits for its answer.
    pub(super) fn again(&self, asked: &A) -> Option<Open<'_, A, R>> {
        let (number, request) = self.kept().again(asked)?;
        Some(Open { all: self, number, request, again: true, settled: false })
    }

    /// Begins a call. When the same one was made meanwhile, it takes that one up.
    pub(super) fn open(&self, asked: A, request: R) -> Open<'_, A, R> {
        let (number, request, again) = self.kept().open(asked, request);
        Open { all: self, number, request, again, settled: false }
    }
}

impl<A, R> Unanswered<A, R> {
    /// The calls that wait, and those that are still kept.
    fn kept(&self) -> MutexGuard<'_, Kept<A, R>> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let now = kept.clock.now();
        kept.calls.retain(|call| call.lost.is_none_or(|lost| now.saturating_sub(lost) < KEPT));
        kept
    }

    /// This computer sleeps for `time`.
    #[cfg(test)]
    pub(super) fn sleep(&self, time: Duration) {
        self.kept().clock.sleep(time);
    }
}

impl<A: PartialEq, R: Clone> Kept<A, R> {
    fn again(&mut self, asked: &A) -> Option<(u64, R)> {
        let call = self.calls.iter_mut().find(|call| call.asked == *asked)?;
        self.made += 1;
        (call.last, call.lost) = (self.made, None);
        Some((call.last, call.request.clone()))
    }

    fn open(&mut self, asked: A, request: R) -> (u64, R, bool) {
        if let Some((number, request)) = self.again(&asked) {
            return (number, request, true);
        }
        let lost = self.calls.iter().position(|call| call.lost.is_some());
        if let Some(oldest) = lost.filter(|_| self.calls.len() >= MOST) {
            self.calls.remove(oldest);
        }
        self.made += 1;
        self.calls.push(Call { asked, request: request.clone(), last: self.made, lost: None });
        (self.made, request, false)
    }
}

impl<A, R> Kept<A, R> {
    /// The call that was made as `number` is over. One that was made again since is the later one's
    /// to settle.
    fn over(&mut self, number: u64, settled: bool) {
        let now = self.clock.now();
        if settled {
            self.calls.retain(|call| call.last != number);
        } else if let Some(call) = self.calls.iter_mut().find(|call| call.last == number) {
            call.lost = Some(now);
        }
    }
}

/// A call that is under way. One that is dropped before it is [answered](Self::answered), because
/// its caller gave up, is kept.
#[derive(Debug)]
pub(super) struct Open<'a, A, R> {
    all: &'a Unanswered<A, R>,
    number: u64,
    /// What it asks of its computer.
    pub(super) request: R,
    /// Whether it takes up one that was made before, which may have been carried out.
    pub(super) again: bool,
    settled: bool,
}

impl<A, R> Open<'_, A, R> {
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

impl<A, R> Drop for Open<'_, A, R> {
    fn drop(&mut self) {
        self.all.kept().over(self.number, self.settled);
    }
}
