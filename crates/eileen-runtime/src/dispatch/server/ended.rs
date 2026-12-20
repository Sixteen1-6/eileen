//! Why a connection ended, and how often the log is told.

use std::mem::{Discriminant, discriminant};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use eileen_mcp::dispatch::LineError;
use tokio::time::Instant;

use crate::dispatch::Refusal;

/// Why a connection ended, before or after it was admitted, for the log.
#[derive(Debug, thiserror::Error)]
pub(super) enum Ended {
    #[error("no hello in time")]
    NoHello,
    #[error("the shim left")]
    Left,
    #[error(transparent)]
    Line(#[from] LineError),
    #[error("a line the shim may not send here")]
    OutOfTurn,
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("the caller could not be checked: {0}")]
    Unchecked(String),
    #[error("the session holds too many connections")]
    TooMany,
    #[error("the pipe holds too many connections")]
    Full,
    #[error("the session closed")]
    Closed,
    #[error("the shim stopped reading")]
    Stuck,
}

/// Which refusals the log has told lately: one a minute of each kind, so a program that keeps
/// being refused cannot push everything else out of the log.
#[derive(Default)]
pub(super) struct Refusals(Mutex<Vec<Told>>);

/// A kind of refusal, when it was last told, and how many have come since.
struct Told {
    kind: (Discriminant<Ended>, Option<Refusal>),
    at: Instant,
    untold: u64,
}

/// How long one telling of a refusal covers others of its kind.
pub(super) const TELL_AGAIN: Duration = Duration::from_secs(60);

impl Refusals {
    /// Whether to tell this one, with how many of its kind went untold before it.
    pub(super) fn tell(&self, why: &Ended) -> Option<u64> {
        let refusal = if let Ended::Refused(refusal) = why { Some(*refusal) } else { None };
        let kind = (discriminant(why), refusal);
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
