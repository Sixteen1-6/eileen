//! What the servers of Eileen's own pipes share, the dispatcher's two and the speech pipe: where
//! their connections come from, the loop that accepts them, the one executable each admits, and
//! how often a refusal is logged.
//! Who may hold a connection stays each server's own decision.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eileen_supervisor::ipc::{IpcError, Jobs, Peer, PeerFacts, PipeServer};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::trouble::Trouble;

#[cfg(test)]
pub(crate) mod fakes;
pub(crate) mod refusals;

/// A connection's bytes, whatever carries them.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// One accepted connection, with the check of the process at its other end.
pub struct Incoming {
    /// Its bytes.
    pub stream: Box<dyn Stream>,
    /// Reads the facts of the process that connected. It may block, so it runs on the blocking
    /// pool, once the caller's token has passed.
    pub facts: Box<dyn FnOnce() -> Result<PeerFacts, IpcError> + Send>,
}

impl fmt::Debug for Incoming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Incoming").finish_non_exhaustive()
    }
}

/// Where connections come from: a pipe in a running Eileen, the test's own ends in a test.
pub trait Listener: Send + 'static {
    /// The next connection. Dropping the future loses none.
    fn accept(&mut self) -> Pin<Box<dyn Future<Output = Result<Incoming, IpcError>> + Send + '_>>;
}

/// A pipe the supervisor made, whose callers are checked against the jobs of its registry.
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

/// The full path of an executable of Eileen's own, in the folder the running `eileen` was
/// installed in: the one a pipe admits.
#[derive(Clone, PartialEq, Eq)]
pub struct Image(String);

impl Image {
    /// `path`, as the OS names the executable of a process that runs it.
    #[must_use]
    pub const fn new(path: String) -> Self {
        Self(path)
    }

    /// Whether the process `facts` describes runs this one; one whose executable has no name to
    /// compare does not. Windows paths are compared without regard to ASCII case, since a
    /// process may be started by any spelling of one; any other difference refuses.
    pub(crate) fn runs_in(&self, facts: &PeerFacts) -> bool {
        facts.image.as_deref().is_some_and(|image| {
            if cfg!(windows) { self.0.eq_ignore_ascii_case(image) } else { self.0 == image }
        })
    }
}

/// Shows no path, which can hold the user's name.
impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Image").finish_non_exhaustive()
    }
}

/// How long [`serve`] waits after the OS refuses an accept.
const ACCEPT_AGAIN: Duration = Duration::from_millis(100);

/// What [`serve`] needs to know of a pipe beside its listener.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Entrance {
    /// What it does and on which pipe, for the log.
    pub(crate) what: &'static str,
    /// The name of each connection's task.
    pub(crate) task: &'static str,
    /// The connections that may wait to be heard at once; one more ends the longest waiting.
    pub(crate) silent: usize,
}

/// Whether a connection has shown the token the pipe asks for. One that has is never ended to
/// make room.
#[derive(Debug, Clone, Default)]
pub(crate) struct Spoke(Arc<AtomicBool>);

impl Spoke {
    /// It has.
    pub(crate) fn set(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn yet(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// A connection's task, and whether its token has passed.
struct Serving {
    spoke: Spoke,
    task: JoinHandle<()>,
}

/// Runs `one` for every connection of `pipe`, each in a task of its own, until told to stop or
/// nobody can tell it any more, then aborts every one still open. An accept that fails is said
/// once and tried again for as long as the server runs.
pub(crate) async fn serve<F, S>(
    mut pipe: Box<dyn Listener>,
    entrance: Entrance,
    mut stopped: watch::Receiver<bool>,
    one: F,
) where
    F: Fn(Incoming, Spoke) -> S + Send,
    S: Future<Output = ()> + Send + 'static,
{
    let Entrance { what, task, silent } = entrance;
    let mut listening = Trouble::new(what, "in 100 ms");
    // In the order they came.
    let mut open: Vec<Serving> = Vec::new();
    loop {
        let incoming = tokio::select! {
            _ = stopped.wait_for(|stop| *stop) => break,
            incoming = pipe.accept() => incoming,
        };
        let Some(incoming) = listening.check(incoming) else {
            tokio::select! {
                _ = stopped.wait_for(|stop| *stop) => break,
                () = tokio::time::sleep(ACCEPT_AGAIN) => continue,
            }
        };
        open.retain(|serving| !serving.task.is_finished());
        let quiet = |serving: &Serving| !serving.spoke.yet();
        if open.iter().filter(|serving| quiet(serving)).count() >= silent
            && let Some(oldest) = open.iter().position(quiet)
        {
            tracing::debug!(what, "the longest silent connection made room for another");
            open.remove(oldest).task.abort();
        }
        let spoke = Spoke::default();
        let serving = one(incoming, spoke.clone());
        open.push(Serving { spoke, task: eileen_rt::task::spawn(task, serving) });
    }
    for serving in open {
        serving.task.abort();
    }
}
