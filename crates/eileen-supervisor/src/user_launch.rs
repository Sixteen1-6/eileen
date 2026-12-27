//! What Eileen opens for the user. An app that she opens is theirs and no child of hers (BUILD.md
//! section 2.1 rule 1): the system starts it, so it is in none of her jobs, outlives her, and
//! knows none of her variables.
//!
//! On macOS `/usr/bin/open` asks Launch Services. That gives an app the variables of whoever asks
//! on top of the ones that `launchd` gives every app of the user's, and nobody can take one of
//! them away again. So `open` starts with none, and the app has what it would have from the Dock.
//!
//! Windows' way, through the shell, comes with the first app that is opened there. On Linux the
//! user's service manager starts apps, which `eileen-apps-linux` asks itself.

#[cfg(target_os = "macos")]
use std::ffi::OsStr;
use std::io::Read as _;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Child, ChildStderr, Stdio};
use std::time::Duration;

use eileen_stdx::clock::{self, Clock as _};
use eileen_stdx::num;
use eileen_trace::names;

use crate::SupervisorError;
use crate::child::{ChildSpec, base_command};

/// How long it rests between two looks for an answer.
const LOOK: Duration = Duration::from_millis(10);

/// The most bytes it keeps of why something was not opened.
const MAX_SAID: u64 = 1024;

/// Why something was not opened for the user.
#[derive(Debug, thiserror::Error)]
pub enum UserLaunchError {
    /// The program that asks the system did not start, so nothing was asked.
    #[error(transparent)]
    NotAsked(#[from] SupervisorError),
    /// The system did not open it.
    #[error("the system did not open it: {said}")]
    NotOpened {
        /// Why, in the system's words, which can name the user's files.
        said: String,
    },
    /// The system has not answered in time, so nobody knows whether it will open. It asks the user
    /// first about an app that they have downloaded.
    #[error("the system has not said yet whether it will open")]
    NoAnswer,
}

/// Opens the app whose bundle is at `bundle`, an absolute path. One that runs already comes to the
/// front, and shows a window again if it has none.
///
/// It holds its thread until the system has answered, for `within` at most, and answers before the
/// app has a window. Nothing but an app is opened: `open` would also run a script.
///
/// # Errors
///
/// [`UserLaunchError`], which says whether the app may open all the same.
#[cfg(target_os = "macos")]
pub fn open_app(bundle: &Path, within: Duration) -> Result<(), UserLaunchError> {
    if !is_app(bundle) {
        return Err(UserLaunchError::NotOpened {
            said: "that is not the path of an app".to_owned(),
        });
    }
    let open = ChildSpec { env_clear: true, ..ChildSpec::new("open", "/usr/bin/open") };
    let open = open.args([OsStr::new("-a"), bundle.as_os_str()]).class(crate::ChildClass::Tool);
    asked(&open, within)
}

/// Whether a bundle of an app is at this path. `open` takes a relative one for the name of an app, and
/// looks for any that is called that.
pub(crate) fn is_app(bundle: &Path) -> bool {
    let is_called_one = bundle.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("app"));
    bundle.is_absolute() && is_called_one && bundle.is_dir()
}

/// Starts `spec`, which asks the system to open something and ends once it has the answer, and
/// waits for that for `within` at most.
pub(crate) fn asked(spec: &ChildSpec, within: Duration) -> Result<(), UserLaunchError> {
    let failed =
        |source| SupervisorError::Spawn { program: spec.program.display().to_string(), source };
    let now = || clock::system().mono().0;
    let by = now().saturating_add(num::saturating_u64_from_u128(within.as_nanos()));
    let mut command = base_command(spec);
    // In a group of its own, so that a Ctrl-C for Eileen does not take back what the user asked for.
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).process_group(0);
    #[cfg(not(target_os = "macos"))]
    let started = command.spawn();
    // Alone, as in `crate::spawn`.
    #[cfg(target_os = "macos")]
    let started = crate::ipc::macos::alone(|| command.spawn());
    let mut child = started.map_err(failed)?;
    tracing::info!(name: names::CHILD_SPAWNED, child = spec.name, pid = child.id(), class = spec.class.as_str());
    let status = loop {
        if let Some(status) = child.try_wait().map_err(failed)? {
            break status;
        }
        if now() >= by {
            end(child);
            return Err(UserLaunchError::NoAnswer);
        }
        eileen_stdx::thread::sleep(LOOK);
    };
    tracing::info!(name: names::CHILD_EXITED, child = spec.name, code = status.code());
    if status.success() {
        return Ok(());
    }
    let said = child.stderr.take().map(words).filter(|said| !said.is_empty());
    Err(UserLaunchError::NotOpened { said: said.unwrap_or_else(|| status.to_string()) })
}

/// Ends a child that has not answered. A thread of its own waits for its end, so that this one
/// does not, and so it leaves no zombie.
fn end(mut child: Child) {
    let _ignored = child.kill();
    let _ignored = eileen_stdx::thread::spawn_named("supervisor.reap", move || child.wait());
}

/// What a child that has ended wrote to `stderr`, without a wait for others that still hold it.
fn words(stderr: ChildStderr) -> String {
    let mut said = Vec::new();
    if rustix::io::ioctl_fionbio(&stderr, true).is_ok() {
        // An error only says that there is no more of it yet.
        let _ignored = stderr.take(MAX_SAID).read_to_end(&mut said);
    }
    String::from_utf8_lossy(&said).trim().to_owned()
}
