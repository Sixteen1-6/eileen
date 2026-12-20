//! What `eileen-cli` brings to the runtime's servers: the platform's path probe, what each
//! session is doing, and the shim's executable.
//!
//! - **Origins.** Nothing yet: until the harness reports what it sent each session, every call
//!   from a session's shim is refused, as the dispatcher refuses a call whose session is doing
//!   nothing. The brain's and the workers' tools wait for that report.
//! - **Path probe.** `eileen-shell-win`'s on Windows. Elsewhere none, so every path a worker's
//!   tool names reads as unknown and is never allowed; WP10 wires `eileen-shell-linux`'s here.

use std::path::PathBuf;
use std::sync::Arc;

use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::jobs::CallOrigin;
use eileen_platform::PathProbe;
use eileen_runtime::cli::{CliError, OWNER_PIPE, Root, ServerParts};
use eileen_runtime::dispatch::server::Origins;
use eileen_runtime::pipes::Image;

/// The shim's executable, beside `eileen`'s own.
const SHIM: &str = "eileen-shim";

/// What the servers of the run `root` describes need from the composition root.
pub(crate) fn parts(root: &Root<'_>) -> Result<ServerParts, CliError> {
    Ok(ServerParts {
        probe: probe(root),
        origins: Arc::new(NothingSent),
        shim: shim_image()?,
        owner_pipe: OWNER_PIPE.to_owned(),
    })
}

/// The shim beside this executable.
fn shim_image() -> Result<Image, CliError> {
    let exe =
        std::env::current_exe().map_err(|e| CliError::Start("the install folder", e.kind()))?;
    Ok(Image::new(beside(&exe).to_string_lossy().into_owned()))
}

/// The shim's path in the folder `exe` is in.
fn beside(exe: &std::path::Path) -> PathBuf {
    exe.with_file_name(format!("{SHIM}{}", std::env::consts::EXE_SUFFIX))
}

/// No session is doing anything Eileen sent it, until the harness reports what it sent.
struct NothingSent;

impl Origins for NothingSent {
    fn origin(&self, _session: WorkerSessionId) -> Option<CallOrigin> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn the_shim_is_the_executable_beside_eileen() {
        let exe = Path::new("install").join(format!("eileen{}", std::env::consts::EXE_SUFFIX));
        let shim =
            Path::new("install").join(format!("eileen-shim{}", std::env::consts::EXE_SUFFIX));
        assert_eq!(super::beside(&exe), shim);
    }
}

#[cfg(windows)]
fn probe(root: &Root<'_>) -> Arc<dyn PathProbe> {
    Arc::new(eileen_shell_win::WinPathProbe::new(Arc::clone(root.clock)))
}

#[cfg(not(windows))]
fn probe(_root: &Root<'_>) -> Arc<dyn PathProbe> {
    Arc::new(no_probe::NoProbe)
}

#[cfg(not(windows))]
mod no_probe {
    use eileen_platform::{Deadline, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind};

    /// Reads no path: every answer is that the probe is not available here.
    pub(super) struct NoProbe;

    const NONE: PlatformError = PlatformError::Unavailable { what: "a path probe" };

    impl PathProbe for NoProbe {
        fn full_path(&self, _path: &str) -> Result<String, PlatformError> {
            Err(NONE)
        }

        fn final_path(&self, _path: &str, _deadline: Deadline) -> Result<FinalPath, PlatformError> {
            Err(NONE)
        }

        fn link_names(
            &self,
            _path: &str,
            _deadline: Deadline,
        ) -> Result<Vec<String>, PlatformError> {
            Err(NONE)
        }

        fn short_path(
            &self,
            _path: &str,
            _deadline: Deadline,
        ) -> Result<Option<String>, PlatformError> {
            Err(NONE)
        }

        fn share(
            &self,
            _host: &str,
            _share: &str,
            _deadline: Deadline,
        ) -> Result<ShareKind, PlatformError> {
            Err(NONE)
        }

        fn shortcut_target(
            &self,
            _path: &str,
            _deadline: Deadline,
        ) -> Result<Option<String>, PlatformError> {
            Err(NONE)
        }

        fn handler(
            &self,
            _extension: &str,
            _deadline: Deadline,
        ) -> Result<Option<FileHandler>, PlatformError> {
            Err(NONE)
        }
    }
}
