//! A general job's own folder in the user's jobs folder (BUILD.md section 2.15). The core names it
//! by a relative path, `jobs/<session>/2026-12-23-hello-txt` (its `work_folder`), and the
//! component puts the folder's full path in its place here, before the session's grounds and files
//! are built from the spec, so both hold the one folder there is.
//!
//! - **Making it is the check that it is new.** The folder is created, never looked for first, and
//!   a name that is taken gets a number: `-2`, then `-3`. So two jobs that start together, or a
//!   folder of the person's own, never share one, whichever Eileen or program made it. The jobs
//!   folder itself is made with the first of them. Off Windows, whose home folders are private
//!   already, both are made for this user alone.
//! - **A job goes on in its folder.** The path says whose the folder is by the first session that
//!   worked in it, and that session's folder is remembered for the run. So a job that takes the
//!   place of another (a reroute) works on in it, even when the first was stopped while the folder
//!   was being made. A recycled session keeps its spec, and so its folder.
//! - **The name is checked again.** It is one plain name whatever wrote it: digits, lower-case
//!   ASCII letters and hyphens, a digit first, which no name that Windows reserves has. Anything
//!   else is refused, so nothing in a spec can lead out of the jobs folder.
//! - **A disk can fail or hang.** The work is on the blocking pool, one folder at a time, so a disk
//!   that hangs holds one thread, and a session waits [`MAKE_DEADLINE`] in all. The session then
//!   ends as one that could not start, with the kind of error in the log and never the path, which
//!   names the user.
//! - **Without a jobs folder** (`HarnessConfig::jobs_dir`), the job works in `run/<session>/cwd`
//!   of Eileen's data folder, as every other session does.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use std::{fs, io};

use eileen_contracts::harness::SessionSpec;
use eileen_contracts::ids::WorkerSessionId;
use eileen_rt::task::spawn_blocking;
use eileen_supervisor::watch::with_deadline;
use tokio::sync::Mutex;

use crate::{DriverError, HarnessConfig};

/// What the `cwd` of a job with a folder in the jobs folder starts with.
const JOBS: &str = "jobs/";

/// The longest name a folder is asked for by, in bytes: a day, a slug and its numbers fit well
/// within it.
const NAME_MAX: usize = 96;

/// The most folders of one name.
const SAME_NAME: u16 = 999;

/// The most folders remembered. Past them the oldest is forgotten, and a job that takes the place
/// of that one gets a new folder, never another job's.
const REMEMBERED: usize = 1024;

/// How long a session waits for its folder, the ones made before it included.
pub(super) const MAKE_DEADLINE: Duration = Duration::from_secs(10);

/// The folder made for each job, by the first session that worked in it.
type Made = BTreeMap<WorkerSessionId, String>;

/// The run's jobs folder, and what was made in it.
pub(super) struct JobFolders {
    root: Option<PathBuf>,
    /// Held while a folder is made, by the thread that makes it, so a session that was stopped
    /// meanwhile still leaves its folder to the one that takes its place.
    made: Arc<Mutex<Made>>,
}

impl JobFolders {
    /// Nothing made yet, for sessions started with `cfg`.
    pub(super) fn new(cfg: &HarnessConfig) -> Self {
        Self { root: cfg.jobs_dir.clone(), made: Arc::default() }
    }

    /// `spec` with its working folder where it is on this computer, made when it is new. A spec
    /// that names no folder of a job stays as it is.
    ///
    /// # Errors
    ///
    /// [`DriverError::Files`] when the name is no plain one, or the folder could not be made in
    /// time.
    pub(super) async fn settle(&self, spec: SessionSpec) -> Result<SessionSpec, DriverError> {
        let Some(named) = spec.cwd.strip_prefix(JOBS) else {
            return Ok(spec);
        };
        let failed = |kind| DriverError::Files { what: "folder in the jobs folder", kind };
        let (session, name) = parts(named).ok_or_else(|| failed(io::ErrorKind::InvalidInput))?;
        let Some(root) = self.root.clone() else {
            return Ok(SessionSpec { cwd: format!("run/{session}/cwd"), ..spec });
        };
        let (name, all) = (name.to_owned(), Arc::clone(&self.made));
        let making = async move {
            let mut all = all.lock_owned().await;
            let one = move || folder_of(&mut all, session, &root, &name);
            spawn_blocking("harness.job_folder", one).await
        };
        match with_deadline("harness.job_folder", MAKE_DEADLINE, making).await {
            Ok(Ok(Ok(cwd))) => Ok(SessionSpec { cwd, ..spec }),
            Ok(Ok(Err(error))) => Err(failed(error.kind())),
            // It panicked, which its task logged, or the runtime is ending.
            Ok(Err(_ended)) => Err(failed(io::ErrorKind::Other)),
            Err(_late) => Err(failed(io::ErrorKind::TimedOut)),
        }
    }
}

/// The session and the folder's name in `named`, `<session>/<name>`, when the name is a plain one.
fn parts(named: &str) -> Option<(WorkerSessionId, &str)> {
    let (session, name) = named.split_once('/')?;
    let plain = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'z' | b'-');
    let fits = name.len() <= NAME_MAX && name.bytes().all(plain);
    let session = session.parse().ok()?;
    (fits && name.starts_with(|first: char| first.is_ascii_digit())).then_some((session, name))
}

/// The folder of `session`'s job, made in `root` under `name` when it has none yet.
fn folder_of(
    made: &mut Made,
    session: WorkerSessionId,
    root: &Path,
    name: &str,
) -> io::Result<String> {
    if let Some(folder) = made.get(&session) {
        return Ok(folder.clone());
    }
    let folder = make(root, name)?.into_os_string().into_string();
    let folder = folder.map_err(|_not_text| io::ErrorKind::InvalidInput)?;
    if made.len() >= REMEMBERED {
        made.pop_first();
    }
    made.insert(session, folder.clone());
    Ok(folder)
}

/// Makes a folder in `root` that was not there before, named `name`, or `name` with the first
/// number that is free.
fn make(root: &Path, name: &str) -> io::Result<PathBuf> {
    if !root.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut maker = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
    maker.recursive(true).create(root)?;
    // From here on a folder that is there already is an error.
    maker.recursive(false);
    for n in 1..=SAME_NAME {
        let folder = root.join(if n == 1 { name.to_owned() } else { format!("{name}-{n}") });
        match maker.create(&folder) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            made => return made.map(|()| folder),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests;
