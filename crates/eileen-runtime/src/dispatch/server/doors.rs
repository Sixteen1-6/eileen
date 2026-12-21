//! The two dispatcher pipes.

use crate::pipes::Listener;

/// The two pipes.
pub struct Pipes {
    /// `eileen-dispatch-<session>`, for every session Eileen starts.
    pub sessions: Box<dyn Listener>,
    /// `eileen-dispatch-owner`, for the owner's own Claude sessions.
    pub owner: Box<dyn Listener>,
}

impl std::fmt::Debug for Pipes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipes").finish_non_exhaustive()
    }
}
