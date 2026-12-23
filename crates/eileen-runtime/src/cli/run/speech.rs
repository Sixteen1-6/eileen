//! The speech process of a run (BUILD.md sections 3.3.7 and 6.4), made by [`speech`] beside the
//! run's servers and, like them, before any component starts: the speech pipe, the component
//! that starts and ends `eileen-speech` as the core says, and the connections the composition
//! root hands the audio component.
//!
//! - **The executable.** `eileen-speech` beside this process's own image, as the OS names it:
//!   the program that is started and the one image the pipe admits, by one spelling. Whether
//!   the file is there is not asked here. A start that fails is the core's to try again, at most
//!   60 s apart, so a run without the file goes on without speech and hears once it is there.
//! - **The data folder.** The process is told the run's own, with `--data-dir` as without it, so
//!   that the models can be found where `eileen-speech setup` put them, once the speech process
//!   loads them (today only setup reads the variable). Run by hand with no variable set, setup
//!   finds the folder a run without `--data-dir` uses.
//! - **The transcript stub.** With `--stub-speech`, and never without it, the process is started
//!   with `--stub <file>`, so it hears that file's lines instead of loading its models. It is the
//!   same executable behind the same pipe, image and token checks.
//! - **No pipes.** Where `eileen_supervisor::ipc` answers `Unsupported`, the run logs
//!   `speech.unserved` once and has no speech; one that asked for the stub does not start, since
//!   it would wait for words nothing can hear. Any other pipe failure, such as another process
//!   holding the pipe's name, ends the run at its start, as the dispatcher's pipes do.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eileen_trace::names;

use super::Root;
use super::servers::{beside_eileen, pipe_named};
use crate::cli::CliError;
use crate::pipes::Image;
use crate::sessions::OsRandom;
use crate::speech::{BINARY, Connections, Limits, OsLaunch, Setup, Sidecars, new, pipe_name};

/// The argument that has `eileen-speech` hear a file's lines instead of loading its models.
const STUB_ARG: &str = "--stub";

/// Makes the speech pipe of the run `root` describes, with the component that runs the speech
/// process, hearing the lines of `stub` when there is one, and the connections that come of it;
/// `None` where the OS has no pipes for Eileen. Needs the process's tokio runtime entered, as
/// the pipe does.
///
/// # Errors
///
/// [`CliError::Wiring`] when the pipe cannot be made for a reason other than an OS with no
/// pipes, there are no pipes and a `stub` was asked for, or Eileen's own executable cannot be
/// named.
pub fn speech(
    root: &Root<'_>,
    stub: Option<&Path>,
) -> Result<Option<(Sidecars, Connections)>, CliError> {
    let pipe = pipe_name(root.session);
    let Some(door) = pipe_named(&pipe, root, "the speech pipe")? else {
        if stub.is_some() {
            let reason = "--stub-speech: this OS has no pipes for Eileen yet";
            return Err(CliError::Wiring(reason.to_owned()));
        }
        tracing::warn!(
            name: names::SPEECH_UNSERVED,
            reason = "this OS has no pipes for Eileen yet"
        );
        return Ok(None);
    };
    let program = beside_eileen(BINARY)
        .map_err(|reason| CliError::Wiring(format!("the speech process's folder: {reason}")))?;
    let setup = Setup {
        launch: Arc::new(launch(root, &program, stub, pipe)?),
        image: Image::new(program),
        random: Arc::new(OsRandom),
        redactor: Arc::clone(root.redactor),
        limits: Limits::default(),
    };
    Ok(Some(new(Box::new(door), setup)))
}

/// How the speech process `program` of the run `root` describes is started.
fn launch(
    root: &Root<'_>,
    program: &str,
    stub: Option<&Path>,
    pipe: String,
) -> Result<OsLaunch, CliError> {
    let data_dir = std::path::absolute(root.data_dir)
        .map_err(|error| CliError::Start("the data folder", error.kind()))?;
    let (program, args) = (PathBuf::from(program), arguments(stub));
    Ok(OsLaunch { program, args, pipe, data_dir, jobs: root.jobs.clone() })
}

/// The speech process's arguments before the pipe's: none, or the transcript stub's.
fn arguments(stub: Option<&Path>) -> Vec<OsString> {
    stub.map_or_else(Vec::new, |file| vec![STUB_ARG.into(), file.into()])
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use eileen_contracts::ids::SessionId;

    use crate::cli::run::tests::with_root;

    const SESSION: SessionId = SessionId::from_parts(1_790_000_000_000, 7);

    #[test]
    fn the_speech_process_is_told_the_run_s_data_folder_by_its_full_path() {
        let started = |root: &super::Root<'_>| super::launch(root, "speech", None, "p".to_owned());
        let launch = with_root(SESSION, started).unwrap();
        // The run's folder is written `data`, and the process may start in another folder.
        assert_eq!(launch.data_dir, std::path::absolute("data").unwrap());
        assert!(launch.data_dir.is_absolute());
    }

    #[test]
    fn the_speech_process_is_given_a_stub_only_when_the_run_names_one() {
        assert!(super::arguments(None).is_empty(), "a normal run loads the models");
        assert_eq!(super::arguments(Some(Path::new("said.txt"))), ["--stub", "said.txt"]);
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    #[test]
    fn an_os_with_no_pipes_runs_without_speech_and_says_so_once() {
        use eileen_trace::{names, test_support::capture};

        let (made, log) = capture(|| with_root(SESSION, |root| super::speech(root, None)));
        assert!(made.unwrap().is_none(), "no pipe, so no process to start");
        assert_eq!(log.events_named(names::SPEECH_UNSERVED).len(), 1);
        let stub = with_root(SESSION, |root| super::speech(root, Some(Path::new("said.txt"))));
        let refused = stub.unwrap_err().to_string();
        assert!(refused.contains("--stub-speech: this OS has no pipes"), "{refused}");
    }
}
