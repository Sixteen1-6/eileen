//! What `eileen-cli` brings to the runtime's servers: the platform's path probe, what each
//! session is doing, and the owner's pipe.
//!
//! - **Origins.** None yet: until the harness reports what it sent each session, every call
//!   from a session Eileen started is refused, as the dispatcher refuses a call whose session
//!   is doing nothing. The brain's and the workers' tools wait for that report.
//! - **Path probe.** `eileen-shell-win`'s on Windows, and on Linux the platform's
//!   `LinuxPathProbe`, the same one the platform gives every caller. On Linux it changes no
//!   answer yet: the runtime's classifier reads Windows' grammar alone, so a Unix path a
//!   worker's tool names still reads as unknown and is never allowed until it reads Unix paths
//!   too. On any other OS none, with the same effect.

use std::sync::Arc;

use eileen_runtime::cli::{NoOrigins, OWNER_PIPE, Root, ServerParts};

use super::Platform;

/// What the servers of the run `root` describes need from the composition root, the path probe
/// from `platform` on Linux.
#[must_use]
#[expect(unused_variables, reason = "Windows' probe takes the root, Linux's the platform")]
pub fn parts(root: &Root<'_>, platform: &Platform) -> ServerParts {
    #[cfg(windows)]
    let probe = Arc::new(eileen_shell_win::WinPathProbe::new(Arc::clone(root.clock)));
    #[cfg(target_os = "linux")]
    let probe = platform.path_probe();
    #[cfg(not(any(windows, target_os = "linux")))]
    let probe = Arc::new(eileen_runtime::cli::NoProbe);
    ServerParts { probe, origins: Arc::new(NoOrigins), owner_pipe: OWNER_PIPE.to_owned() }
}
