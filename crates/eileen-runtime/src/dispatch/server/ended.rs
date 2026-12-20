//! Why a connection ended.

use std::mem::{Discriminant, discriminant};

use eileen_mcp::dispatch::LineError;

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

/// What the log counts as the same refusal: the reason without its text.
pub(super) type Kind = (Discriminant<Ended>, Option<Refusal>);

impl Ended {
    pub(super) const fn kind(&self) -> Kind {
        let refusal = if let Self::Refused(refusal) = self { Some(*refusal) } else { None };
        (discriminant(self), refusal)
    }
}
