//! The speech process's way to the core (BUILD.md section 3.3.7): what the core started it with,
//! and a connection that is told nothing before its server is known to be the core.
//!
//! Every process of the user can add an instance to the core's pipe, so the one that answered
//! is asked of the OS first. A wrong one is closed and the pipe tried again, since the core's
//! own instance listens for as long as the core lives.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use eileen_contracts::harness::SessionToken;
use eileen_supervisor::ipc::{IpcError, PipeConn, ServerFacts};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::{Instant, sleep, timeout_at};

/// The speech process's token for the pipe.
const TOKEN: &str = "EILEEN_SPEECH_TOKEN";
/// The process id of the core that started it.
const CORE_PID: &str = "EILEEN_CORE_PID";

/// How long connecting may take, the checks included. The core listens before it starts this
/// process, so a longer wait would find nobody.
const CONNECT_WITHIN: Duration = Duration::from_secs(10);
/// The wait between two tries.
const AGAIN_AFTER: Duration = Duration::from_millis(100);

/// The core this process belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Core {
    /// Its process id.
    pid: u32,
    /// What this process proves itself with.
    pub(crate) token: SessionToken,
}

/// The core did not start this process, or not as it should: a variable is missing, empty or
/// not what it should be. The text never holds the value, which may be a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the environment variable {0} is not set as Eileen sets it: Eileen starts this process")]
pub(crate) struct NotStarted(&'static str);

impl Core {
    /// Reads the variables through `var`.
    ///
    /// # Errors
    ///
    /// [`NotStarted`], naming the variable.
    pub(crate) fn read(var: impl Fn(&str) -> Option<String>) -> Result<Self, NotStarted> {
        let set = |name| var(name).filter(|value| !value.is_empty()).ok_or(NotStarted(name));
        let token = SessionToken::new(set(TOKEN)?);
        let pid = set(CORE_PID)?.parse().map_err(|_| NotStarted(CORE_PID))?;
        Ok(Self { pid, token })
    }
}

/// Why there is no connection.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NoCore {
    /// The pipe could not be opened.
    #[error("{0}")]
    Pipe(#[from] IpcError),
    /// The process that serves it is not the core.
    #[error("the process that serves the speech pipe is not Eileen's core")]
    Another,
    /// The OS did not say who serves it in time.
    #[error("the process that serves the speech pipe could not be checked in time")]
    Unchecked,
}

impl NoCore {
    /// Whether a later try can end another way, as far as the error itself says: a missing
    /// folder for Linux's sockets is only an OS error here, and is tried to the end.
    const fn passes(&self) -> bool {
        !matches!(self, Self::Pipe(IpcError::Unsupported | IpcError::NoRuntime | IpcError::BadName))
    }

    /// Whether nobody served the pipe just then, as while a core ends. Anything else means a
    /// program that is not the core may have answered, which the log should keep.
    const fn usual(&self) -> bool {
        matches!(self, Self::Pipe(IpcError::NoServer { .. } | IpcError::Busy { .. }))
    }
}

/// A connection's bytes, whatever carries them.
pub(crate) trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// What the OS says of a connection's server, once asked.
type Asked = Pin<Box<dyn Future<Output = Result<ServerFacts, NoCore>> + Send>>;

/// Where connections come from: the OS's pipe, or a test's stand-in.
pub(crate) trait Connect: Send + Sync {
    /// Connects without waiting, and asks who serves the connection.
    ///
    /// # Errors
    ///
    /// [`IpcError`] when there is no connection, or none whose server has a process id.
    fn connect(&self) -> Result<(Box<dyn Stream>, Asked), IpcError>;
}

/// The speech pipe, by its name.
#[derive(Debug)]
pub(crate) struct OsPipe(pub(crate) String);

impl Connect for OsPipe {
    fn connect(&self) -> Result<(Box<dyn Stream>, Asked), IpcError> {
        let conn = PipeConn::connect(&self.0)?;
        let ask = ServerFacts::ask(&conn)?;
        let asked = eileen_rt::task::spawn_blocking("speech.server", ask);
        // The question cannot be dropped halfway, so its thread's end says only that it broke.
        let asked = async { Ok(asked.await.map_err(|_| NoCore::Unchecked)??) };
        Ok((Box::new(conn), Box::pin(asked)))
    }
}

/// Connects to `core`, trying again for [`CONNECT_WITHIN`].
///
/// The question about the server can outlast that on its blocking thread, when the file system
/// it asks does not answer. A caller that gives up must end its runtime without waiting for
/// such a thread (`Runtime::shutdown_background`), or the process stays.
///
/// # Errors
///
/// [`NoCore`], the last try's.
pub(crate) async fn connect(door: &dyn Connect, core: &Core) -> Result<Box<dyn Stream>, NoCore> {
    let by = Instant::now() + CONNECT_WITHIN;
    let mut told = None;
    loop {
        let why = match timeout_at(by, once(door, core)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(why)) => why,
            Err(_) => return Err(NoCore::Unchecked),
        };
        if !why.passes() || Instant::now() + AGAIN_AFTER >= by {
            return Err(why);
        }
        // The same reason comes back a hundred times, so it is logged when it changes.
        let text = why.to_string();
        if told.as_ref() != Some(&text) {
            if why.usual() {
                tracing::info!(%why, "no connection to the core yet");
            } else {
                tracing::warn!(%why, "refused what serves the speech pipe, trying again");
            }
            told = Some(text);
        }
        sleep(AGAIN_AFTER).await;
    }
}

async fn once(door: &dyn Connect, core: &Core) -> Result<Box<dyn Stream>, NoCore> {
    let (stream, asked) = door.connect()?;
    let server = asked.await?;
    // `eileen` from this process's own folder, as well as the process that started it.
    if server.pid == core.pid && server.runs_beside_us("eileen") {
        Ok(stream)
    } else {
        Err(NoCore::Another)
    }
}

#[cfg(test)]
mod tests;
