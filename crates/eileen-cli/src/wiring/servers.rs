//! What `eileen-cli` brings to the runtime's servers: the platform's path probe, what each
//! session is doing, and the owner's pipe.
//!
//! - **Origins.** The harness's record of the turn or job each session is on ([`Doing`]), so a
//!   call gets its turn's authority or its job, and one from a session doing nothing is
//!   refused. Under `--replay-models` no session runs, and the record stays empty.
//! - **Path probe.** `eileen-shell-win`'s on Windows. Elsewhere none, so every path a worker's
//!   tool names reads as unknown and is never allowed; WP10 wires `eileen-shell-linux`'s here.

use std::sync::Arc;

use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::jobs::CallOrigin;
use eileen_harness::Doing;
use eileen_runtime::cli::{OWNER_PIPE, Root, ServerParts};
use eileen_runtime::dispatch::server::Origins;

/// The dispatcher's [`Origins`] over the harness's record.
struct Recorded(Doing);

impl Origins for Recorded {
    fn origin(&self, session: WorkerSessionId, call: Option<&str>) -> Option<CallOrigin> {
        self.0.origin(session, call)
    }
}

/// What the servers of the run `root` describes need from the composition root, and the record
/// their origins read, which the run's harness must write. Made here together, so no run can
/// give its harness another one.
#[must_use]
pub fn parts(root: &Root<'_>) -> (ServerParts, Doing) {
    let doing = Doing::default();
    let parts = ServerParts {
        probe: probe(root),
        origins: Arc::new(Recorded(doing.clone())),
        owner_pipe: OWNER_PIPE.to_owned(),
    };
    (parts, doing)
}

#[cfg(windows)]
fn probe(root: &Root<'_>) -> Arc<eileen_shell_win::WinPathProbe> {
    Arc::new(eileen_shell_win::WinPathProbe::new(Arc::clone(root.clock)))
}

#[cfg(not(windows))]
fn probe(_root: &Root<'_>) -> Arc<eileen_runtime::cli::NoProbe> {
    Arc::new(eileen_runtime::cli::NoProbe)
}
