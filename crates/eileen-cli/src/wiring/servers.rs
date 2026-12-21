//! What `eileen-cli` brings to the runtime's servers: the platform's path probe, what each
//! session is doing, and the owner's pipe.
//!
//! - **Origins.** None yet: until the harness reports what it sent each session, every call
//!   from a session Eileen started is refused, as the dispatcher refuses a call whose session
//!   is doing nothing. The brain's and the workers' tools wait for that report.
//! - **Path probe.** `eileen-shell-win`'s on Windows. Elsewhere none, so every path a worker's
//!   tool names reads as unknown and is never allowed; WP10 wires `eileen-shell-linux`'s here.

use std::sync::Arc;

use eileen_runtime::cli::{NoOrigins, OWNER_PIPE, Root, ServerParts};

/// What the servers of the run `root` describes need from the composition root.
#[must_use]
pub fn parts(root: &Root<'_>) -> ServerParts {
    ServerParts {
        probe: probe(root),
        origins: Arc::new(NoOrigins),
        owner_pipe: OWNER_PIPE.to_owned(),
    }
}

#[cfg(windows)]
fn probe(root: &Root<'_>) -> Arc<eileen_shell_win::WinPathProbe> {
    Arc::new(eileen_shell_win::WinPathProbe::new(Arc::clone(root.clock)))
}

#[cfg(not(windows))]
fn probe(_root: &Root<'_>) -> Arc<eileen_runtime::cli::NoProbe> {
    Arc::new(eileen_runtime::cli::NoProbe)
}
