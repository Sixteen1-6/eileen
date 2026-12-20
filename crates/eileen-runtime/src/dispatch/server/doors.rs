//! Where the server's connections come from: the two dispatcher pipes in a running Eileen, or
//! whatever a test puts in their place.

use std::future::Future;
use std::pin::Pin;

use eileen_supervisor::ipc::{IpcError, Jobs, Peer, PeerFacts, PipeServer};
use tokio::io::{AsyncRead, AsyncWrite};

/// A connection's bytes, whatever carries them.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// One accepted connection, with the check of the process at its other end.
pub struct Incoming {
    /// Its bytes.
    pub stream: Box<dyn Stream>,
    /// Reads the facts of the process that connected. It may block, so it runs on the blocking
    /// pool, once the hello's token has passed.
    pub facts: Box<dyn FnOnce() -> Result<PeerFacts, IpcError> + Send>,
}

impl std::fmt::Debug for Incoming {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Incoming").finish_non_exhaustive()
    }
}

/// Where connections come from: a pipe in a running Eileen, the test's own ends in a test.
pub trait Listener: Send + 'static {
    /// The next connection. Dropping the future loses none.
    fn accept(&mut self) -> Pin<Box<dyn Future<Output = Result<Incoming, IpcError>> + Send + '_>>;
}

/// A dispatcher pipe, whose callers are checked against the jobs of the supervisor's registry.
#[derive(Debug)]
pub struct OsPipe {
    /// The pipe, made before the server starts.
    pub server: PipeServer,
    /// Every job Eileen started.
    pub jobs: Jobs,
}

impl Listener for OsPipe {
    fn accept(&mut self) -> Pin<Box<dyn Future<Output = Result<Incoming, IpcError>> + Send + '_>> {
        Box::pin(async {
            let conn = self.server.accept().await?;
            let (pid, since, jobs) = (conn.client_pid(), conn.since(), self.jobs.clone());
            let facts = move || Peer::open(pid?, since)?.facts(&jobs);
            Ok(Incoming { stream: Box::new(conn), facts: Box::new(facts) })
        })
    }
}

/// The two pipes.
pub struct Pipes {
    /// `eileen-dispatch-<session>`, for every session Eileen starts.
    pub sessions: Box<dyn Listener>,
    /// `eileen-dispatch-owner`, for the owner's own Claude sessions.
    pub owner: Box<dyn Listener>,
}

impl std::fmt::Debug for Pipes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipes").finish_non_exhaustive()
    }
}
