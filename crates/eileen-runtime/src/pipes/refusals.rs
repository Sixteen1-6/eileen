//! How often the log is told of a refusal.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

/// Which kinds of refusal the log has told lately: one a minute of each, so a program that keeps
/// being refused cannot push everything else out of the log.
pub(crate) struct Refusals<K>(Mutex<Vec<Told<K>>>);

/// A kind of refusal, when it was last told, and how many have come since.
struct Told<K> {
    kind: K,
    at: Instant,
    untold: u64,
}

/// How long one telling of a refusal covers others of its kind.
pub(crate) const TELL_AGAIN: Duration = Duration::from_secs(60);

impl<K> Default for Refusals<K> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: PartialEq> Refusals<K> {
    /// Whether to tell one of this kind, with how many went untold before it.
    pub(crate) fn tell(&self, kind: K) -> Option<u64> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let untold = match all.iter_mut().find(|told| told.kind == kind) {
            Some(told) if told.at.elapsed() < TELL_AGAIN => {
                told.untold = told.untold.saturating_add(1);
                None
            }
            Some(told) => {
                told.at = Instant::now();
                Some(std::mem::take(&mut told.untold))
            }
            None => {
                all.push(Told { kind, at: Instant::now(), untold: 0 });
                Some(0)
            }
        };
        drop(all);
        untold
    }
}
