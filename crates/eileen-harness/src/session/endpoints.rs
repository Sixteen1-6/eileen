//! Where every Claude session the harness starts gets its hook and shim endpoints (BUILD.md
//! section 3.3.8, the paragraphs "Session endpoints" to "Hooks by role"): the
//! [`SessionEndpoints`] trait, which `eileen-cli` implements over the runtime's session
//! registry, and the lifecycle around each process of one session, [`run_worker`] for a worker
//! or the librarian and [`run_brain`] for a brain instance.
//!
//! - The core reads no randomness, so a worker's `SessionSpec` reaches the harness with its
//!   endpoints empty, and a brain instance's spec is the harness's own. Both are only borrowed
//!   here: the endpoints `open` returns go into a copy made for that one spawn, so no token
//!   reaches the core, a recording or the next process of the session.
//! - `open` runs before each spawn with the role [`shim_role`] gives the spec, the role the
//!   shim's hello names, and only once the spec is checked to be for that kind of process: a
//!   brain spec never opens as a worker, nor a worker's spec as a brain instance. It also gets
//!   the session's [`SessionGrounds`], which the caller builds with
//!   `session::session_grounds` from the same rules as the session's files,
//!   so the registry places a path against the folder and environment the process starts with.
//! - A worker's `open` runs on the blocking pool, since it can wait on a disk for a job whose
//!   folder is outside Eileen's data folder. A start dropped meanwhile closes what it registers as
//!   soon as it ends. A brain works in the data folder, so its `open` has nothing to wait for.
//! - A refused `open` spawns nothing and closes nothing, since the `ws_` id may belong to a live
//!   process whose endpoints the registry holds ([`EndpointError::AlreadyOpen`]).
//! - After a successful `open`, `close` runs once that process has ended, on every path: a
//!   failed start or readiness check, an exit, a recycle, or the future dropped by a kill or a
//!   cancel. The driver (or the brain's process) is dropped first, which kills its Job Object if
//!   it still runs, so the endpoints stay open while the harness drives the process and close
//!   once it has ended or its kill has begun.
//! - A worker's recycle ends the old process with `WorkerCmd::Cancel`, drops its driver and
//!   closes its endpoints, then opens fresh ones under the same `ws_` id and role before the
//!   new spawn. A process that starts while the user's bypass mode is over starts outside it, and
//!   so does every later one of that session, whatever its spec says.
//! - A start refused before its driver is logged here as `worker.fault`, under the session's
//!   `ws_` id. A driver's start error goes back to the caller unlogged, since the driver logs
//!   every start of its own that fails, and the caller turns it into the core's events (section
//!   3.3.8's readiness rule).

use std::ops::Deref;
use std::sync::Arc;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::{
    BrainExit, HookEndpoint, SessionSpec, ShimEndpoint, WorkerCmd, WorkerEvent, WorkerRefusal,
};
use eileen_contracts::ids::WorkerSessionId;
use eileen_rt::task::spawn_blocking;
use eileen_trace::names;

use super::shim_role;
use crate::stream::control::SET_MODE;
use crate::{DriverError, WorkerDriver, WorkerSession};

/// What one session's path arguments are placed against (section 2.12's path classes), as only
/// the harness knows it, since it builds the process's working folder, environment and
/// worktree. The run-wide folders (Eileen's data folder, the toolchains, credential stores and
/// browser profiles) are not here: `eileen-cli` reads them once at start and adds them when it
/// registers the session.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SessionGrounds {
    /// The folder the process starts in: a full path, a relative spec `cwd` placed under the
    /// data folder as the session's files place it.
    pub cwd: String,
    /// The environment the process gets, without its two tokens, which the registry keeps
    /// already. Names as the host spells them.
    pub env: Vec<(String, String)>,
    /// The job's repository or worktree and its scratch folder (`run\<session>\cwd`), or a general
    /// job's own folder in the jobs folder.
    pub job_folders: Vec<String>,
    /// The job's temporary folders.
    pub job_temp: Vec<String>,
    /// The job repository's git and common directories, which a worktree keeps elsewhere, and the
    /// folder of hooks that its `core.hooksPath` names, so that nobody writes there unasked.
    pub git_dirs: Vec<String>,
    /// The session's learned-skill snapshot (`run\<session>\plugin`).
    pub snapshot: Option<String>,
}

/// Shows how much it holds, and no path or value, which can name the user.
impl std::fmt::Debug for SessionGrounds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionGrounds")
            .field("env", &self.env.len())
            .field("job_folders", &self.job_folders.len())
            .field("job_temp", &self.job_temp.len())
            .field("git_dirs", &self.git_dirs.len())
            .field("snapshot", &self.snapshot.is_some())
            .finish_non_exhaustive()
    }
}

/// Where every Claude session the harness starts gets its endpoints: a worker's, whose core
/// `SessionSpec` leaves them empty, and each brain instance's, which has no core spec.
/// `eileen-cli` implements it over the runtime's session registry, since only the composition
/// root sees both crates (sections 3.1 and 3.3.15).
pub trait SessionEndpoints: Send + Sync {
    /// Before each spawn, with the role [`shim_role`] gives the session's spec and the grounds
    /// the harness built for it: mints its hook and shim tokens and registers them, with its
    /// `ws_` id, role and grounds, with the loopback endpoint and the dispatcher, all or
    /// nothing. Returns the hook endpoint (the loopback port, the path
    /// `v1/hooks/claude/<ws_id>`, the hook token) and the shim endpoint (the runtime's one
    /// dispatcher pipe, the shim token). Opens no pipe.
    fn open(
        &self,
        session: WorkerSessionId,
        role: ShimRole,
        grounds: &SessionGrounds,
    ) -> Result<(HookEndpoint, ShimEndpoint), EndpointError>;

    /// After every end of a process whose `open` succeeded: a failed spawn or readiness check,
    /// a refusal, a kill or an exit. Its tokens open nothing from then on; closing a session
    /// that holds nothing does nothing.
    fn close(&self, session: WorkerSessionId);

    /// Whether the guard let `session`'s call with the vendor's id `call` run, for a program whose
    /// own hook asks it (Codex). It says yes to an id once, so a second call with that id needs a
    /// yes of its own. A driver asks when it hears that a call has started, and ends the session
    /// on a no: the program has then passed the guard over.
    fn let_through(&self, session: WorkerSessionId, call: &str) -> bool;
}

/// Why `open` registered nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EndpointError {
    /// A role no `SessionSpec` gives: `Session`, `Dev` (until W2's dev toolset registers it),
    /// or `Worker` naming another `ws_` id.
    #[error("no session spec gives that role")]
    Role,
    /// The `ws_` id already holds open endpoints.
    #[error("the session already holds open endpoints")]
    AlreadyOpen,
    /// The OS's random generator failed, so no token was minted.
    #[error("the OS's random generator failed, so no token was minted")]
    Random,
}

/// Why a session's last start ended without a process to drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    /// The spec is for another kind of process: the brain's run as a worker, or a worker's or
    /// the librarian's run as a brain instance. Nothing was opened.
    #[error("the session spec is for another kind of process")]
    SpecKind,
    /// `open` registered nothing, so nothing was spawned.
    #[error(transparent)]
    Endpoints(#[from] EndpointError),
    /// `open` gave no answer: it panicked, or the process was ending. Nothing was spawned.
    #[error("the session's endpoints were not opened to the end")]
    Unfinished,
    /// The driver's start failed: the spawn or the readiness check. The endpoints were closed.
    #[error(transparent)]
    Driver(#[from] DriverError),
}

impl StartError {
    /// The exit code the core sees for it: only an exit before readiness carries one.
    #[must_use]
    pub const fn exit_code(self) -> Option<i32> {
        if let Self::Driver(DriverError::EndedBeforeReady { code }) = self { code } else { None }
    }

    /// How a brain instance it kept from starting ended (section 3.3.8).
    #[must_use]
    pub const fn brain_end(self) -> BrainEnd {
        let reason = match self {
            Self::SpecKind | Self::Endpoints(_) | Self::Unfinished => BrainExit::Other,
            Self::Driver(error) => error.brain_exit(),
        };
        BrainEnd { code: self.exit_code(), reason }
    }

    /// The core's inputs for it (section 3.3.8): a failed connection, a CLI that did not enter its
    /// own bypass and what `refused_start` names give `Refused` then `Exited`, anything else only
    /// `Exited` with the code [`Self::exit_code`] gives.
    #[must_use]
    pub fn events(self) -> Vec<WorkerEvent> {
        let refused = match self {
            Self::Driver(DriverError::EileenNotConnected) => {
                Some(WorkerRefusal::EileenNotConnected)
            }
            Self::Driver(
                DriverError::PermissionMode | DriverError::ControlRefused { request: SET_MODE },
            ) => Some(WorkerRefusal::PermissionMode),
            Self::SpecKind | Self::Endpoints(_) | Self::Unfinished | Self::Driver(_) => {
                refused_start(self.brain_end().reason)
            }
        };
        let exited = WorkerEvent::Exited { code: self.exit_code() };
        refused.map(|reason| WorkerEvent::Refused { reason }).into_iter().chain([exited]).collect()
    }
}

/// What a worker is refused for when `reason` keeps its session, or the lookup of its model, from
/// starting: the reasons the user can do something about, judged as for a brain.
pub(crate) const fn refused_start(reason: BrainExit) -> Option<WorkerRefusal> {
    match reason {
        BrainExit::CliNotFound => Some(WorkerRefusal::CliNotFound),
        BrainExit::CliTooOld => Some(WorkerRefusal::CliTooOld),
        BrainExit::Account(problem) => Some(WorkerRefusal::Account(problem)),
        BrainExit::TimedOut => Some(WorkerRefusal::TimedOut),
        BrainExit::Ordered | BrainExit::SignedOut | BrainExit::BadSetting | BrainExit::Other => {
            None
        }
    }
}

/// How one process of a worker session ended, as the code driving it saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerEnd {
    /// The core asked for a fresh process in this one's place (`WorkerCmd::Recycle`): the old
    /// one is cancelled, and a new one starts under the same `ws_` id with fresh endpoints.
    Recycle {
        /// Whether the user's bypass mode may still cover the session: false when the last
        /// `WorkerCmd::SetBypass` said that it does not.
        covered: bool,
    },
    /// The process ended (it exited, or a cancel killed it), with its exit code when it had
    /// one.
    Exited {
        /// Its exit code.
        code: Option<i32>,
    },
}

/// How one brain process ended, as the code driving it saw it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BrainEnd {
    /// Its exit code, when it had one.
    pub code: Option<i32>,
    /// Why it ended.
    pub reason: BrainExit,
}

/// Runs the worker session in `spec`, a worker's or the librarian's, from its first start to
/// its last end. For each process it opens the session's endpoints with `grounds`, starts a
/// driver from `new_driver` with them filled into a copy of `spec`, and hands the started
/// session to `run`, which drives it until it ends or the core recycles it. The driver is dropped and the
/// endpoints closed after every end, and when this future is dropped.
///
/// Gives the last process's exit code, or why the last start had no process to drive.
pub async fn run_worker<E, D>(
    endpoints: &Arc<E>,
    spec: &SessionSpec,
    grounds: &SessionGrounds,
    mut new_driver: impl FnMut() -> D,
    mut run: impl AsyncFnMut(&mut D, WorkerSession) -> WorkerEnd,
) -> Result<Option<i32>, StartError>
where
    E: SessionEndpoints + ?Sized + 'static,
    D: WorkerDriver,
{
    let session = spec.session;
    let role = shim_role(spec);
    if role == ShimRole::Brain {
        return Err(not_opened(session, StartError::SpecKind));
    }
    let mut bypass = spec.bypass;
    loop {
        // Declared before the driver, so the driver is dropped first on every path.
        let (launch, _opened) = open_apart(endpoints, spec, role, grounds).await?;
        let launch = SessionSpec { bypass, ..launch };
        let mut driver = new_driver();
        let started = driver.start(launch).await?;
        match run(&mut driver, started).await {
            WorkerEnd::Exited { code } => return Ok(code),
            WorkerEnd::Recycle { covered } => {
                bypass &= covered;
                // A failed cancel leaves the process to the driver's drop, which kills it.
                if let Err(fault) = driver.send(WorkerCmd::Cancel).await {
                    tracing::warn!(name: names::WORKER_FAULT, ws_id = %session, fault = %fault);
                }
            }
        }
    }
}

/// Runs one brain instance, whose session the harness built in `spec` with a `ws_` id of its
/// own. It opens the session's endpoints with `grounds`, then `spawn` starts the process with
/// them filled into a copy of `spec` and drives it until it ends, giving how it ended. The
/// endpoints are closed after the process ends, and when this future is dropped, after the
/// process is.
///
/// Gives what `spawn` gave, or why it had no process to drive.
pub async fn run_brain<E>(
    endpoints: &E,
    spec: &SessionSpec,
    grounds: &SessionGrounds,
    spawn: impl AsyncFnOnce(SessionSpec) -> Result<BrainEnd, DriverError>,
) -> Result<BrainEnd, StartError>
where
    E: SessionEndpoints + ?Sized,
{
    let session = spec.session;
    let role = shim_role(spec);
    if role != ShimRole::Brain {
        return Err(not_opened(session, StartError::SpecKind));
    }
    let launch = open(endpoints, spec, role, grounds)?;
    let _opened = Opened { endpoints, session };
    Ok(spawn(launch).await?)
}

/// Opens the session's endpoints and fills them into a copy of `spec` for one spawn. A refusal
/// is logged.
fn open<E>(
    endpoints: &E,
    spec: &SessionSpec,
    role: ShimRole,
    grounds: &SessionGrounds,
) -> Result<SessionSpec, StartError>
where
    E: SessionEndpoints + ?Sized,
{
    match endpoints.open(spec.session, role, grounds) {
        Ok((hook_endpoint, shim)) => Ok(SessionSpec { hook_endpoint, shim, ..spec.clone() }),
        Err(error) => Err(not_opened(spec.session, error.into())),
    }
}

/// [`open`] on the blocking pool, with what closes the endpoints once it is dropped. That is made
/// there too, so it closes them even when nobody waits for this any more.
async fn open_apart<E>(
    endpoints: &Arc<E>,
    spec: &SessionSpec,
    role: ShimRole,
    grounds: &SessionGrounds,
) -> Result<(SessionSpec, Opened<Arc<E>>), StartError>
where
    E: SessionEndpoints + ?Sized + 'static,
{
    let session = spec.session;
    let (endpoints, spec, grounds) = (Arc::clone(endpoints), spec.clone(), grounds.clone());
    let opening = spawn_blocking("harness.open", move || {
        let launch = open(&*endpoints, &spec, role, &grounds)?;
        Ok((launch, Opened { endpoints, session }))
    });
    let unfinished = |_ended| Err(not_opened(session, StartError::Unfinished));
    opening.await.unwrap_or_else(unfinished)
}

/// Logs a start that ended before any spawn, and gives its error back.
fn not_opened(session: WorkerSessionId, error: StartError) -> StartError {
    tracing::warn!(name: names::WORKER_FAULT, ws_id = %session, fault = %error);
    error
}

/// A session whose `open` succeeded: dropping it closes the session's endpoints.
struct Opened<R: Deref<Target: SessionEndpoints>> {
    endpoints: R,
    session: WorkerSessionId,
}

impl<R: Deref<Target: SessionEndpoints>> Drop for Opened<R> {
    fn drop(&mut self) {
        self.endpoints.close(self.session);
    }
}

#[cfg(test)]
mod tests;
