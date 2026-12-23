//! What `eileen-cli` brings to the runtime's servers: the platform's path probe, what each
//! session is doing, and the owner's pipe.
//!
//! - **Origins.** The harness's record of the turn or job each session is on ([`Doing`]), so a
//!   call gets its turn's authority or its job, and one from a session doing nothing is
//!   refused. Under `--replay-models` no session runs, and the record stays empty.
//! - **Path probe.** `eileen-shell-win`'s on Windows, and on Linux the platform's
//!   `LinuxPathProbe`, the same one the platform gives every caller. On Linux it changes no
//!   answer yet: the runtime's placement reads Windows' grammar alone, so a Unix path a
//!   worker's tool names still reads as unknown and is never allowed until it reads Unix paths
//!   too, as the classifier after it does. On any other OS none, with the same effect.

use std::sync::Arc;

use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::jobs::CallOrigin;
use eileen_harness::Doing;
use eileen_runtime::cli::{OWNER_PIPE, Root, ServerParts};
use eileen_runtime::dispatch::server::Origins;

use super::Platform;

/// The dispatcher's [`Origins`] over the harness's record.
struct Recorded(Doing);

impl Origins for Recorded {
    fn origin(&self, session: WorkerSessionId, call: Option<&str>) -> Option<CallOrigin> {
        self.0.origin(session, call)
    }
}

/// What the servers of the run `root` describes need from the composition root, the path probe
/// from `platform` on Linux, and the record their origins read, which the run's harness must
/// write. Made here together, so no run can give its harness another one.
#[must_use]
#[expect(unused_variables, reason = "Windows' probe takes the root, Linux's the platform")]
pub fn parts(root: &Root<'_>, platform: &Platform) -> (ServerParts, Doing) {
    #[cfg(windows)]
    let probe = Arc::new(eileen_shell_win::WinPathProbe::new(Arc::clone(root.clock)));
    #[cfg(target_os = "linux")]
    let probe = platform.path_probe();
    #[cfg(not(any(windows, target_os = "linux")))]
    let probe = Arc::new(eileen_runtime::cli::NoProbe);
    let doing = Doing::default();
    let parts = ServerParts {
        probe,
        origins: Arc::new(Recorded(doing.clone())),
        owner_pipe: OWNER_PIPE.to_owned(),
    };
    (parts, doing)
}
