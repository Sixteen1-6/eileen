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
//! - **What the composition root brings.** The platform's [`PathProbe`], the [`Origins`] of
//!   what each session is doing, and the shim's executable: the runtime cannot depend on the
//!   crates that know them.
//!
//! Prior art read: Vector's topology (`src/topology/running.rs`, `start_init_validated`, commit
//! d34b1fc3b6), which builds every source, transform and sink, its listeners bound, and runs
//! the health checks before it spawns any task, so a bad piece starts nothing. Eileen does the
//! same with its servers, and goes further on one point: the registry the two servers share is
//! made once here and passed to both, so no server can hold a registry the other does not see.

use std::sync::Arc;

use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::SessionId;
use eileen_platform::PathProbe;
use eileen_supervisor::ipc::{IpcError, PipeServer};

use super::Root;
use crate::Component;
use crate::cli::CliError;
use crate::dispatch::catalogue::core_tools;
use crate::dispatch::server::{self as dispatch, Dispatcher, Origins, Pipes};
use crate::loopback::server::{self as loopback, Loopback, OsCallers};
use crate::pipes::{Image, OsPipe};
use crate::sessions::{self, OsRandom, Sessions, TokenSource};

/// The pipe the owner's own Claude sessions reach the dispatcher by: one per machine.
pub const OWNER_PIPE: &str = "eileen-dispatch-owner";

/// What the composition root brings to the servers.
pub struct ServerParts {
    /// Reads the paths in a worker's tool calls.
    pub probe: Arc<dyn PathProbe>,
    /// What each session Eileen started is doing, which a call's authority comes from.
    pub origins: Arc<dyn Origins>,
    /// The one executable that may connect to the dispatcher: `eileen-shim`.
    pub shim: Image,
    /// The name of the owner's pipe: [`OWNER_PIPE`], or a test's own.
    pub owner_pipe: String,
}

impl std::fmt::Debug for ServerParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerParts").field("owner_pipe", &self.owner_pipe).finish_non_exhaustive()
    }
}

/// The servers, made and not yet started.
pub struct Servers {
    /// The registry both servers check callers against, for the composition root's
    /// `SessionEndpoints`.
    pub sessions: Sessions,
    /// The loopback server and the dispatcher, for the driver to start.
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
/// [`CliError::Start`] when the loopback port cannot be bound, [`CliError::Wiring`] when a pipe
/// cannot be made (another Eileen holds the owner's pipe, or the OS has no pipes yet) or the
/// OS's random generator fails, naming the part.
pub fn servers(root: &Root<'_>, parts: ServerParts) -> Result<Servers, CliError> {
    let ServerParts { probe, origins, shim, owner_pipe } = parts;
    let listener =
        loopback::bind().map_err(|e| CliError::Start("the loopback endpoint", e.kind()))?;
    let port = listener
        .local_addr()
        .map_err(|e| CliError::Start("the loopback endpoint", e.kind()))?
        .port();
    let pipe = sessions_pipe(root.session);
    let sessions_door = pipe_named(&pipe, root, "the sessions' dispatcher pipe")?;
    let owner_door = pipe_named(&owner_pipe, root, "the owner's dispatcher pipe")?;
    let random: Arc<dyn TokenSource> = Arc::new(OsRandom);
    let sessions = Sessions::new(port, pipe, Arc::clone(&random));
    let owner = owner_token(&*random)?;
    let tools = core_tools().map_err(|error| CliError::Wiring(error.to_string()))?;
    let callers = Arc::new(OsCallers(root.jobs.clone()));
    let loopback =
        Loopback::new(listener, sessions.clone(), callers, probe, loopback::Limits::default());
    let setup = dispatch::Setup {
        sessions: sessions.clone(),
        owner,
        shim,
        origins,
        tools,
        clock: Arc::clone(root.clock),
        random,
        limits: dispatch::Limits::default(),
    };
    let pipes = Pipes { sessions: Box::new(sessions_door), owner: Box::new(owner_door) };
    let dispatcher = Dispatcher::new(pipes, setup);
    Ok(Servers { sessions, components: vec![Box::new(loopback), Box::new(dispatcher)] })
}

/// The pipe `name`, whose callers are checked against the run's jobs.
fn pipe_named(name: &str, root: &Root<'_>, part: &'static str) -> Result<OsPipe, CliError> {
    match PipeServer::bind(name) {
        Ok(server) => Ok(OsPipe { server, jobs: root.jobs.clone() }),
        Err(IpcError::Unsupported) => {
            Err(CliError::Wiring(format!("{part}: this OS has no pipes for Eileen yet")))
        }
        Err(error) => Err(CliError::Wiring(format!("{part}: {error}"))),
    }
}

/// This run's token for the owner's own sessions.
fn owner_token(random: &dyn TokenSource) -> Result<SessionToken, CliError> {
    sessions::mint(random).map_err(|_| CliError::Random)
}

#[cfg(test)]
mod tests;
