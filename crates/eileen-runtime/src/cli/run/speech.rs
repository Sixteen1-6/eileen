//! The speech process of a run (BUILD.md sections 3.3.7 and 6.4), made by [`speech`] beside the
//! run's servers and, like them, before any component starts: the speech pipe, the component
//! that starts and ends `eileen-speech` as the core says, and the connections the composition
//! root hands the audio component.
//!
//! - **The executable.** `eileen-speech` beside this process's own image, as the OS names it:
//!   the program that is started and the one image the pipe admits, by one spelling. Whether
//!   the file is there is not asked here. A start that fails is the core's to try again, at most
//!   60 s apart, so a run without the file goes on without speech and hears once it is there.
//! - **No pipes.** Where `eileen_supervisor::ipc` answers `Unsupported`, the run logs
//!   `speech.unserved` once and has no speech. Any other pipe failure, such as another process
//!   holding the pipe's name, ends the run at its start, as the dispatcher's pipes do.

use std::path::PathBuf;
use std::sync::Arc;

use eileen_trace::names;

use super::Root;
use super::servers::{beside_eileen, pipe_named};
use crate::cli::CliError;
use crate::pipes::Image;
use crate::sessions::OsRandom;
use crate::speech::{BINARY, Connections, Limits, OsLaunch, Setup, Sidecars, new, pipe_name};

/// Makes the speech pipe of the run `root` describes, with the component that runs the speech
/// process and the connections that come of it; `None` where the OS has no pipes for Eileen.
/// Needs the process's tokio runtime entered, as the pipe does.
///
/// # Errors
///
/// [`CliError::Wiring`] when the pipe cannot be made for a reason other than an OS with no
/// pipes, or Eileen's own executable cannot be named.
pub fn speech(root: &Root<'_>) -> Result<Option<(Sidecars, Connections)>, CliError> {
    let pipe = pipe_name(root.session);
    let Some(door) = pipe_named(&pipe, root, "the speech pipe")? else {
        tracing::warn!(
            name: names::SPEECH_UNSERVED,
            reason = "this OS has no pipes for Eileen yet"
        );
        return Ok(None);
    };
    let program = beside_eileen(BINARY)
        .map_err(|reason| CliError::Wiring(format!("the speech process's folder: {reason}")))?;
    let launch = OsLaunch {
        program: PathBuf::from(&program),
        args: Vec::new(),
        pipe,
        jobs: root.jobs.clone(),
    };
    let setup = Setup {
        image: Image::new(program),
        launch: Arc::new(launch),
        random: Arc::new(OsRandom),
        redactor: Arc::clone(root.redactor),
        limits: Limits::default(),
    };
    Ok(Some(new(Box::new(door), setup)))
}

#[cfg(test)]
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod tests {
    use eileen_contracts::ids::SessionId;
    use eileen_trace::{names, test_support::capture};

    use crate::cli::run::tests::with_root;

    #[test]
    fn an_os_with_no_pipes_runs_without_speech_and_says_so_once() {
        let session = SessionId::from_parts(1_790_000_000_000, 7);
        let (made, log) = capture(|| with_root(session, super::speech));
        assert!(made.unwrap().is_none(), "no pipe, so no process to start");
        assert_eq!(log.events_named(names::SPEECH_UNSERVED).len(), 1);
    }
}
