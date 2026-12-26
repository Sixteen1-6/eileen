//! The scripted claude CLI of `eileen run --stub-harness <script>`: `eileen-stub-harness`, which
//! stands beside `eileen` in a build folder and in no installed copy, started by the harness as
//! it starts `claude`, with the same command line, environment policy, endpoints and jobs.
//!
//! - **The harness knows nothing of it.** It is given another executable and no way to add an
//!   argument. The script reaches the stub by the two ways the stub itself looks for one: the
//!   `EILEEN_STUB_SCRIPT` variable, which a worker's environment keeps, and `stub.ndjson` in the
//!   session's own scratch folder, for the brain and the model probe, whose environment is an
//!   allowlist without it. It is written under Eileen's data folder only, never in a repository.
//! - **Read once.** Every line is checked at start to be one the stub plays, and every process of
//!   the run plays what was read then, each from its first line: the variable names the probe's
//!   copy, not the file the user gave. That copy's path is the same for every run over the data
//!   folder, so `Routes::make` writes it only once the run holds the owner's pipe.
//! - **Leaves nothing behind for a real run.** The stub has no version, so the harness keeps no
//!   model id it answers with past this run.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::{HookEndpoint, ShimEndpoint};
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::record::StubScriptLine;
use eileen_harness::models::PROBE_FOLDER;
use eileen_harness::{EndpointError, SessionEndpoints, SessionGrounds};
use eileen_runtime::cli::CliError;
use eileen_trace::names;

use super::{HARNESS, put, refused, runs, text, uncopied};

/// The stub's executable, without the OS's suffix.
const PROGRAM: &str = "eileen-stub-harness";
/// The variable the stub finds its script by.
const SCRIPT_VAR: &str = "EILEEN_STUB_SCRIPT";
/// The file the stub looks for in its session's scratch folder.
const SCRATCH_SCRIPT: &str = "stub.ndjson";

/// The stub, with the script it plays.
#[derive(Clone)]
pub struct Stub {
    exe: PathBuf,
    /// The probe's copy of the script, a full path, for [`SCRIPT_VAR`].
    copy: String,
    /// What the script held at start.
    lines: Arc<str>,
    /// Eileen's `run` folder, which holds each session's own.
    runs: PathBuf,
}

/// Shows no path, which can name the user.
impl fmt::Debug for Stub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stub").field("script_bytes", &self.lines.len()).finish_non_exhaustive()
    }
}

impl Stub {
    /// The stub beside the executable `eileen` names, playing `script` for a run over the data
    /// folder `data_dir`. [`Stub::place`] puts each copy in place.
    ///
    /// # Errors
    ///
    /// [`CliError::Wiring`] naming the flag, when the script cannot be read or is none, or the
    /// stub is not there.
    pub(super) fn prepare(
        script: &Path,
        data_dir: &Path,
        eileen: impl FnOnce() -> io::Result<PathBuf>,
    ) -> Result<Self, CliError> {
        let lines = text(HARNESS, script)?;
        check(&lines)?;
        let exe = eileen()
            .map_err(|error| refused(HARNESS, error.kind()))?
            .with_file_name(format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX));
        if !exe.is_file() {
            return Err(refused(HARNESS, format_args!("{PROGRAM} is not beside eileen")));
        }
        let runs = runs(data_dir).map_err(uncopied(HARNESS))?;
        let copy = scratch(&runs, PROBE_FOLDER)
            .into_os_string()
            .into_string()
            .map_err(|_| refused(HARNESS, "the data folder's path is not Unicode"))?;
        Ok(Self { exe, copy, lines: lines.into(), runs })
    }

    /// Puts a copy of the script in the scratch folder of the session `folder` names.
    pub(super) fn place(&self, folder: &str) -> io::Result<()> {
        put(&scratch(&self.runs, folder), &self.lines)
    }

    /// The executable started in place of `claude`.
    #[must_use]
    pub fn exe(&self) -> &Path {
        &self.exe
    }

    /// The variable that names the script, and its value.
    #[must_use]
    pub fn var(&self) -> (String, String) {
        (SCRIPT_VAR.to_owned(), self.copy.clone())
    }
}

/// Where the stub looks for its script in the scratch folder of the session `folder` names, in
/// Eileen's `run` folder `runs`.
fn scratch(runs: &Path, folder: &str) -> PathBuf {
    runs.join(folder).join("cwd").join(SCRATCH_SCRIPT)
}

/// Refuses a script with a line the stub does not play, by its number, or with none at all.
fn check(lines: &str) -> Result<(), CliError> {
    let mut played = lines.lines().enumerate().filter(|(_, line)| !line.trim().is_empty());
    if played.clone().next().is_none() {
        return Err(refused(HARNESS, "its file holds no line to play"));
    }
    match played.find(|(_, line)| !plays(line)) {
        None => Ok(()),
        Some((index, _)) => {
            let line = index.saturating_add(1);
            Err(refused(HARNESS, format_args!("line {line} is no line of a stub's script")))
        }
    }
}

/// Whether the stub plays `line`, by the rules `eileen-stub-harness` loads a script with: an exit
/// code every OS carries, and no line break inside a line it writes, which JSON allows between
/// two of its tokens as a carriage return.
fn plays(line: &str) -> bool {
    match serde_json::from_str(line) {
        Ok(StubScriptLine::Crash { code }) => u8::try_from(code).is_ok(),
        Ok(StubScriptLine::Malformed { bytes }) => !bytes.contains(['\n', '\r']),
        Ok(StubScriptLine::Event { .. }) => !line.trim().contains('\r'),
        Ok(
            StubScriptLine::Delay { .. }
            | StubScriptLine::PermissionRequest { .. }
            | StubScriptLine::Narration { .. }
            | StubScriptLine::AwaitUser,
        ) => true,
        Err(_) => false,
    }
}

/// A run's endpoints, which also hand each session's process the script it plays.
#[derive(Debug)]
pub(crate) struct Scripted<E> {
    pub(crate) endpoints: E,
    pub(crate) stub: Stub,
}

impl<E: SessionEndpoints> SessionEndpoints for Scripted<E> {
    fn open(
        &self,
        session: WorkerSessionId,
        role: ShimRole,
        grounds: &SessionGrounds,
    ) -> Result<(HookEndpoint, ShimEndpoint), EndpointError> {
        let opened = self.endpoints.open(session, role, grounds)?;
        // Without its script the stub says so and exits, which the core sees as any other exit.
        if let Err(error) = self.stub.place(&session.to_string()) {
            tracing::warn!(name: names::TEST_ROUTE, flag = HARNESS, error = %error.kind());
        }
        Ok(opened)
    }

    fn close(&self, session: WorkerSessionId) {
        self.endpoints.close(session);
    }

    fn let_through(&self, session: WorkerSessionId, call: &str) -> bool {
        self.endpoints.let_through(session, call)
    }
}

#[cfg(test)]
mod tests;
