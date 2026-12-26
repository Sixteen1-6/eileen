//! The servers every Claude session Eileen starts reaches (BUILD.md sections 2.1, 3.3.8 and
//! 3.3.9), made by [`servers`] before any component starts: the session registry, the loopback
//! endpoint its hooks post to, and the dispatcher's two pipes its shim and the owner's own
//! sessions connect to.
//!
//! - **Order.** The loopback listener is bound first, since the registry writes its port into
//!   each session's hook endpoint, then the dispatcher's pipes, whose names the registry and the
//!   owner's sessions know. Every one is made before [`servers`] returns, so a run whose port
//!   or pipe cannot be made fails at its start and starts no component, and none is made twice.
//! - **One registry.** The loopback server and the dispatcher check callers against the same
//!   [`Sessions`], which [`Servers`] hands back for the composition root's `SessionEndpoints`.
//! - **What the composition root brings.** The platform's [`PathProbe`] and the [`Origins`] of
//!   what each session is doing: the runtime cannot depend on the crates that know them. Where
//!   there is no probe, [`NoProbe`] reads no path, so every path is unknown; [`NoOrigins`]
//!   knows of nothing sent, so every call from a session Eileen started is refused, and only
//!   the runtime's own tests use it. It brings the tools too, since who answers them differs:
//!   `eileen run` serves the core's (`dispatch::catalogue::core_tools`), a Mesh node those it
//!   answers itself (section 6.13).
//! - **No pipes.** Where `eileen_supervisor::ipc` answers `Unsupported`, the run logs
//!   `dispatcher.unserved` once and serves no dispatcher (section 3.3.8): a session's shim
//!   cannot connect, and its start ends at the readiness check. Any other pipe failure ends the
//!   run at its start, and [`CliError::AlreadyRuns`] says when another Eileen has the owner's.
//! - **The shim.** The one executable the dispatcher admits is `eileen-shim` beside the
//!   process's own image, as the OS names it, so the two compare by the same spelling.
//! - **The owner's pipe.** A call on it carries the owner's authority and asks no origins, and
//!   its caller must be outside every job of the run. The sessions the user starts find it by the
//!   file at [`ServerParts::session_file`] (`session_file`), and reach nothing in a run that
//!   writes none. What the run starts is in its `Jobs`, so it is refused. What another run
//!   started is in none of them, so a path is refused where that process would pass for the
//!   user's own: on Linux, and on Windows without the one name of [`OWNER_PIPE`].
//!
//! Prior art read: Vector's topology (`src/topology/running.rs`, `start_init_validated`, commit
//! d34b1fc3b6), which builds every source, transform and sink, its listeners bound, and runs
//! the health checks before it spawns any task, so a bad piece starts nothing. Eileen does the
//! same with its servers, and goes further on one point: the registry the two servers share is
//! made once here and passed to both, so no server can hold a registry the other does not see.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{SessionId, WorkerSessionId};
use eileen_contracts::jobs::CallOrigin;
use eileen_contracts::tools::ToolSpec;
use eileen_platform::{Deadline, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind};
use eileen_supervisor::ipc::{IpcError, Moment, Peer, PipeServer};
use eileen_trace::names;

use self::session_file::{Announced, OtherRuns};
use super::Root;
use crate::Component;
use crate::cli::CliError;
use crate::dispatch::server::{self as dispatch, Dispatcher, Origins, Pipes};
use crate::loopback::server::{self as loopback, Loopback, OsCallers};
use crate::pipes::{Image, Listener, OsPipe};
use crate::sessions::{self, OsRandom, Sessions, TokenSource};

mod session_file;

/// The pipe the owner's own Claude sessions reach the dispatcher by: one per machine.
pub const OWNER_PIPE: &str = "eileen-dispatch-owner";

/// What an error calls the owner's pipe.
const OWNERS: &str = "the owner's dispatcher pipe";

/// The shim's executable, beside Eileen's own.
const SHIM: &str = "eileen-shim";

/// What the composition root brings to the servers.
pub struct ServerParts {
    /// Reads the paths in a worker's tool calls.
    pub probe: Arc<dyn PathProbe>,
    /// What each session Eileen started is doing, which a call's authority comes from.
    pub origins: Arc<dyn Origins>,
    /// The tools the dispatcher serves, each to the roles whose toolsets hold it: only those
    /// something in this process answers.
    pub tools: Vec<ToolSpec>,
    /// The name of the owner's pipe: [`OWNER_PIPE`], or another one for a process that can run
    /// beside the one that has it, such as a test, or a Mesh node on macOS. On Windows only the
    /// one name keeps two runs apart, so a run that starts agents takes it there, and a run with
    /// another name gets no [`Self::session_file`].
    pub owner_pipe: String,
    /// The path of this run's session file, by which the sessions the user starts find it
    /// (`eileen-shim --role session --file <path>`). It is written once both pipes exist and
    /// removed when the owner's is served no more. Its folder must exist, and only the user may
    /// write there. `None` for a run they are not to find. A path is refused on Linux, and on
    /// Windows unless [`Self::owner_pipe`] is [`OWNER_PIPE`], since what another run started
    /// would pass for the user's own. A run that cannot write its file, be it for a folder at the
    /// path, does not start: one that those it serves tools to cannot find should not look as if
    /// it runs.
    pub session_file: Option<PathBuf>,
}

impl std::fmt::Debug for ServerParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let tools: Vec<&str> = self.tools.iter().map(|tool| tool.name.as_str()).collect();
        f.debug_struct("ServerParts")
            .field("tools", &tools)
            .field("owner_pipe", &self.owner_pipe)
            .finish_non_exhaustive()
    }
}

/// The servers, made and not yet started.
pub struct Servers {
    /// The registry both servers check callers against, for the composition root's
    /// `SessionEndpoints`.
    pub sessions: Sessions,
    /// The loopback server, then the dispatcher where the OS has pipes, for the driver to start.
    pub components: Vec<Box<dyn Component>>,
}

impl std::fmt::Debug for Servers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.components.iter().map(|c| c.name()).collect();
        f.debug_struct("Servers")
            .field("sessions", &self.sessions)
            .field("components", &names)
            .finish()
    }
}

/// The dispatcher pipe of the sessions this run starts.
#[must_use]
pub fn sessions_pipe(session: SessionId) -> String {
    format!("eileen-dispatch-{session}")
}

/// Makes the servers of the run `root` describes. Needs the process's tokio runtime entered,
/// as the pipes do.
///
/// # Errors
///
/// [`CliError::AlreadyRuns`] when another Eileen has the owner's pipe.
///
/// [`CliError::Wiring`] for a [`ServerParts::session_file`] that cannot be written, or that this
/// run may not have on this OS.
///
/// [`CliError::Start`] when the loopback port cannot be bound; [`CliError::Wiring`] when a pipe
/// cannot be made for a reason other than an OS with no pipes, or Eileen's own executable
/// cannot be named; [`CliError::Random`] when the OS's random generator fails. Each names the
/// part.
pub fn servers(root: &Root<'_>, parts: ServerParts) -> Result<Servers, CliError> {
    let Made { sessions, loopback, dispatcher } = make(root, parts)?;
    let mut components: Vec<Box<dyn Component>> = vec![Box::new(loopback)];
    if let Some(dispatcher) = dispatcher {
        components.push(Box::new(dispatcher));
    }
    Ok(Servers { sessions, components })
}

/// The servers of [`servers`], by their own types.
#[derive(Debug)]
struct Made {
    sessions: Sessions,
    loopback: Loopback,
    /// `None` where the OS has no pipes for Eileen.
    dispatcher: Option<Dispatcher>,
}

fn make(root: &Root<'_>, parts: ServerParts) -> Result<Made, CliError> {
    if parts.session_file.is_some() {
        session_file::allowed(&parts.owner_pipe, OtherRuns::here())?;
    }
    make_allowed(root, parts)
}

/// [`make`], once the run may have the session file its parts name. The tests that write a file
/// call it, since on Windows [`make`] gives one only to [`OWNER_PIPE`], a name no test may take
/// from an Eileen that runs.
fn make_allowed(root: &Root<'_>, parts: ServerParts) -> Result<Made, CliError> {
    let ServerParts { probe, origins, tools, owner_pipe, session_file } = parts;
    let listener =
        loopback::bind().map_err(|e| CliError::Start("the loopback endpoint", e.kind()))?;
    let port = listener
        .local_addr()
        .map_err(|e| CliError::Start("the loopback endpoint", e.kind()))?
        .port();
    let pipe = sessions_pipe(root.session);
    let random: Arc<dyn TokenSource> = Arc::new(OsRandom);
    let sessions = Sessions::new(port, pipe.clone(), Arc::clone(&random));
    let callers = Arc::new(OsCallers(root.jobs.clone()));
    let loopback =
        Loopback::new(listener, sessions.clone(), callers, probe, loopback::Limits::default());
    let Some(sessions_door) = pipe_named(&pipe, root, "the sessions' dispatcher pipe")? else {
        tracing::warn!(
            name: names::DISPATCHER_UNSERVED,
            reason = "this OS has no pipes for Eileen yet"
        );
        return Ok(Made { sessions, loopback, dispatcher: None });
    };
    let owner_door = match bound(&owner_pipe, root) {
        Ok(Some(door)) => door,
        Ok(None) => return Err(not_made(OWNERS, &IpcError::Unsupported)),
        // An Eileen has it. Should it be something else, the log names what to look for.
        Err(error @ IpcError::NameTaken { .. }) => {
            tracing::warn!(name: names::DISPATCHER_UNSERVED, reason = %error);
            return Err(CliError::AlreadyRuns);
        }
        Err(error) => return Err(not_made(OWNERS, &error)),
    };
    let setup = dispatch::Setup {
        sessions: sessions.clone(),
        owner: owner_token(&*random)?,
        shim: shim_image()?,
        origins,
        door: loopback.door(),
        tools,
        clock: Arc::clone(root.clock),
        random,
        limits: dispatch::Limits::default(),
    };
    let owner_door: Box<dyn Listener> = match session_file {
        Some(path) => {
            let token = setup.owner.clone();
            Box::new(Announced::new(owner_door, owner_pipe, token, path, root.redactor)?)
        }
        None => Box::new(owner_door),
    };
    let pipes = Pipes { sessions: Box::new(sessions_door), owner: owner_door };
    Ok(Made { sessions, loopback, dispatcher: Some(Dispatcher::new(pipes, setup)) })
}

/// The pipe `name`, whose callers are checked against the run's jobs; `None` where the OS has
/// no pipes for Eileen.
pub(super) fn pipe_named(
    name: &str,
    root: &Root<'_>,
    part: &'static str,
) -> Result<Option<OsPipe>, CliError> {
    bound(name, root).map_err(|error| not_made(part, &error))
}

fn bound(name: &str, root: &Root<'_>) -> Result<Option<OsPipe>, IpcError> {
    match PipeServer::bind(name) {
        Ok(server) => Ok(Some(OsPipe { server, jobs: root.jobs.clone() })),
        Err(IpcError::Unsupported) => Ok(None),
        Err(error) => Err(error),
    }
}

fn not_made(part: &str, why: &IpcError) -> CliError {
    CliError::Wiring(format!("{part}: {why}"))
}

/// This run's token for the owner's own sessions.
fn owner_token(random: &dyn TokenSource) -> Result<SessionToken, CliError> {
    sessions::mint(random).map_err(|_| CliError::Random)
}

/// `eileen-shim` beside this process's image, as the OS names the image: the path the harness
/// starts each session's shim from, and the one image the dispatcher admits.
///
/// # Errors
///
/// [`ShimUnnamed`] when the OS cannot name this process's image.
pub fn shim_path() -> Result<PathBuf, ShimUnnamed> {
    shim().map(PathBuf::from)
}

/// The OS could not name this process's image, so the shim beside it has no path.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the shim's folder: {reason}")]
pub struct ShimUnnamed {
    reason: String,
}

/// The image the dispatcher admits: [`shim_path`].
fn shim_image() -> Result<Image, CliError> {
    shim().map(Image::new).map_err(|error| CliError::Wiring(error.to_string()))
}

/// `eileen-shim` beside this process's image, as the OS names the image.
fn shim() -> Result<String, ShimUnnamed> {
    beside_eileen(SHIM).map_err(|reason| ShimUnnamed { reason })
}

/// Eileen's executable `name` beside this process's image, as the OS names the image, or why
/// the OS cannot name it.
pub(crate) fn beside_eileen(name: &str) -> Result<String, String> {
    let own = Peer::open(std::process::id(), Moment::now()).and_then(|peer| peer.image());
    match own {
        Ok(Some(image)) => Ok(beside(&image, name)),
        Ok(None) => Err("Eileen's image has no name".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

/// The path of the executable `name` in the folder of the one at `image`.
fn beside(image: &str, name: &str) -> String {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    Path::new(image).with_file_name(file).to_string_lossy().into_owned()
}

/// Knows of nothing Eileen sent any session, so the dispatcher refuses every call from a
/// session Eileen started: for tests that run the servers without a harness.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoOrigins;

impl Origins for NoOrigins {
    fn origin(&self, _session: WorkerSessionId, _call: Option<&str>) -> Option<CallOrigin> {
        None
    }
}

/// Reads no path: every answer is that no probe is available here, so the classifier reads
/// every path as unknown. For an OS whose probe is not wired yet.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoProbe;

/// What [`NoProbe`] answers.
const NO_PROBE: PlatformError = PlatformError::Unavailable { what: "a path probe" };

impl PathProbe for NoProbe {
    fn full_path(&self, _path: &str) -> Result<String, PlatformError> {
        Err(NO_PROBE)
    }

    fn final_path(&self, _path: &str, _deadline: Deadline) -> Result<FinalPath, PlatformError> {
        Err(NO_PROBE)
    }

    fn link_names(&self, _path: &str, _deadline: Deadline) -> Result<Vec<String>, PlatformError> {
        Err(NO_PROBE)
    }

    fn short_path(
        &self,
        _path: &str,
        _deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        Err(NO_PROBE)
    }

    fn share(
        &self,
        _host: &str,
        _share: &str,
        _deadline: Deadline,
    ) -> Result<ShareKind, PlatformError> {
        Err(NO_PROBE)
    }

    fn shortcut_target(
        &self,
        _path: &str,
        _deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        Err(NO_PROBE)
    }

    fn handler(
        &self,
        _extension: &str,
        _deadline: Deadline,
    ) -> Result<Option<FileHandler>, PlatformError> {
        Err(NO_PROBE)
    }
}

#[cfg(test)]
mod tests;
