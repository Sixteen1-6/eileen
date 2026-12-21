//! The scripted claude CLI of `eileen run --stub-harness <script>`: `eileen-stub-harness`, which
//! stands beside `eileen` in a build folder and in no installed copy, started by the harness as
//! it starts `claude`, with the same command line, environment policy, endpoints and jobs.
//!
//! - **The harness knows nothing of it.** It is given another executable and no way to add an
//!   argument. The script reaches the stub by the two ways the stub itself looks for one: the
//!   `EILEEN_STUB_SCRIPT` variable, which a worker's environment keeps, and `stub.ndjson` in the
//!   session's own scratch folder, for the brain and the model probe, whose environment is an
//!   allowlist without it. It is written under Eileen's data folder only, never in a repository.
//! - **Read once.** Every line is checked to be one of a script's at start, and every process of
//!   the run plays what was read then, each from its first line: the variable names the probe's
//!   copy, not the file the user gave.
//! - **Leaves nothing behind for a real run.** The stub has no version, so the harness keeps no
//!   model id it answers with past this run.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fmt, fs};

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::{HookEndpoint, ShimEndpoint};
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::record::StubScriptLine;
use eileen_harness::models::PROBE_FOLDER;
use eileen_harness::{EndpointError, SessionEndpoints, SessionGrounds};
use eileen_runtime::cli::CliError;
use eileen_trace::names;

use super::{HARNESS, refused, text};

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
    /// folder `data_dir`, with the model probe's copy of the script in place.
    ///
    /// # Errors
    ///
    /// [`CliError::Wiring`] naming the flag, when the script cannot be read or is none, its copy
    /// cannot be written, or the stub is not there.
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
        let uncopied = |e: io::Error| refused(HARNESS, format_args!("its copy ({})", e.kind()));
        let runs = std::path::absolute(data_dir).map_err(uncopied)?.join("run");
        let copy = place(&runs, PROBE_FOLDER, &lines)
            .map_err(uncopied)?
            .into_os_string()
            .into_string()
            .map_err(|_| refused(HARNESS, "the data folder's path is not Unicode"))?;
        Ok(Self { exe, copy, lines: lines.into(), runs })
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

/// Puts the script `lines` in the scratch folder of the session `folder` names, in Eileen's
/// `run` folder `runs`, and returns its path.
fn place(runs: &Path, folder: &str, lines: &str) -> io::Result<PathBuf> {
    let cwd = runs.join(folder).join("cwd");
    fs::create_dir_all(&cwd)?;
    let copy = cwd.join(SCRATCH_SCRIPT);
    fs::write(&copy, lines)?;
    Ok(copy)
}

/// Refuses a script with a line that is none of a script's, by its number, or with none at all.
fn check(lines: &str) -> Result<(), CliError> {
    let mut played = lines.lines().enumerate().filter(|(_, line)| !line.trim().is_empty());
    if played.clone().next().is_none() {
        return Err(refused(HARNESS, "its file holds no line to play"));
    }
    match played.find(|(_, line)| serde_json::from_str::<StubScriptLine>(line).is_err()) {
        None => Ok(()),
        Some((index, _)) => {
            let line = index.saturating_add(1);
            Err(refused(HARNESS, format_args!("line {line} is no line of a stub's script")))
        }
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
        let Stub { runs, lines, .. } = &self.stub;
        if let Err(error) = place(runs, &session.to_string(), lines) {
            tracing::warn!(name: names::TEST_ROUTE, flag = HARNESS, error = %error.kind());
        }
        Ok(opened)
    }

    fn close(&self, session: WorkerSessionId) {
        self.endpoints.close(session);
    }
}

#[cfg(test)]
mod tests;
