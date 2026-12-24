//! The shim's end of the dispatcher's pipe: opened again whenever it closes, and told nothing
//! before its server is known to be Eileen's core (BUILD.md section 2.12).
//!
//! Every process of the user can add an instance to the core's pipe, a worker's included, so
//! the process that answered is asked of the OS first. Only the core's process, running
//! `eileen` from this shim's own folder, gets the hello with the session's token. For a session
//! the user started, a file says which process that is ([`session_file`]).

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::tools::{DispatcherLine, ResultLine, ShimHello, ShimLine, Welcome};
use eileen_mcp::dispatch::{LineError, Lines, encode, parse};
use eileen_supervisor::ipc::{IpcError, PipeConn, ServerFacts};
use eileen_trace::Redactor;
use eileen_trace::redact::LiteralGuard;
use tokio::io::{
    AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, ReadHalf, WriteHalf,
};
use tokio::sync::Semaphore;
use tokio::time::{Instant, sleep, sleep_until, timeout};

use crate::session_file::{self, NoFile};

/// How long each step of opening the pipe may take, and how long to wait between tries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    /// How long the OS may take to say who serves the pipe, or to give the session file.
    pub(crate) check_within: Duration,
    /// How long the welcome may take after the hello: the dispatcher checks this process
    /// first, for up to 5 s.
    pub(crate) welcome_within: Duration,
    /// The wait after the first failure, doubled after each that follows.
    pub(crate) again_after: Duration,
    /// The longest wait between two tries.
    pub(crate) again_at_most: Duration,
    /// How long the dispatcher may take no byte of what waits for it before it counts as gone:
    /// as long as it gives a shim.
    pub(crate) write_within: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            check_within: Duration::from_secs(5),
            welcome_within: Duration::from_secs(10),
            again_after: Duration::from_millis(250),
            again_at_most: Duration::from_secs(5),
            write_within: Duration::from_secs(30),
        }
    }
}

/// A pipe's bytes, whatever carries them.
pub(crate) trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// A connection, and how to ask the OS who serves it, which can block.
pub(crate) struct Found {
    /// The connection.
    pub(crate) stream: Box<dyn Stream>,
    /// Asks who serves it, on the blocking pool.
    pub(crate) server: Box<dyn FnOnce() -> Result<ServerFacts, IpcError> + Send>,
}

/// Where connections come from: the OS's pipes, or a test's stand-in.
pub(crate) trait Connect: Send + Sync + 'static {
    /// Connects to the pipe of this name without waiting.
    fn connect(&self, pipe: &str) -> Result<Found, IpcError>;
}

/// The OS's named pipes.
pub(crate) struct OsPipes;

impl Connect for OsPipes {
    fn connect(&self, pipe: &str) -> Result<Found, IpcError> {
        let conn = PipeConn::connect(pipe)?;
        let server = ServerFacts::ask(&conn)?;
        Ok(Found { stream: Box::new(conn), server: Box::new(server) })
    }
}

/// Whether `server` is the core: process `core`, running `eileen` from this shim's own folder.
fn is_core(server: &ServerFacts, core: u32) -> bool {
    server.pid == core && server.runs_beside_us("eileen")
}

/// Why there is no pipe, for the log.
#[derive(Debug, thiserror::Error)]
enum NoPipe {
    #[error("{0}")]
    File(NoFile),
    #[error("the session file could not be read: {0}")]
    Unread(Late),
    #[error("{0}")]
    Connect(IpcError),
    #[error("the process that serves the pipe could not be checked: {0}")]
    Unchecked(String),
    #[error("the process that serves the pipe is not Eileen's core")]
    NotTheCore,
    #[error("no welcome came in time")]
    NoWelcome,
    #[error("{0}")]
    Line(#[from] LineError),
    #[error("a line out of turn")]
    OutOfTurn,
    #[error("the dispatcher stopped reading")]
    Stuck,
    #[error("the dispatcher closed the pipe")]
    Closed,
}

impl NoPipe {
    /// Whether it says, to a shim that finds its core through a file, that no Eileen is running:
    /// one that is has written a file this shim can read, and serves the pipe in it. An OS that
    /// gives no answer in time says nothing of the kind. On macOS a pipe with too many callers
    /// waiting looks like one nobody serves, until a later try.
    const fn is_absence(&self) -> bool {
        match self {
            Self::File(_) | Self::Connect(IpcError::NoServer { .. }) => true,
            Self::Unread(_)
            | Self::Connect(_)
            | Self::Unchecked(_)
            | Self::NotTheCore
            | Self::NoWelcome
            | Self::Line(_)
            | Self::OutOfTurn
            | Self::Stuck
            | Self::Closed => false,
        }
    }
}

/// Why the OS gave no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum Late {
    #[error("an earlier check still runs")]
    Earlier,
    #[error("not in time")]
    NotInTime,
}

/// An Eileen to talk to, and what to say to it first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Core {
    /// The bare name of its dispatcher's pipe.
    pub(crate) pipe: String,
    /// The first line to send on it, with the token it takes.
    pub(crate) hello: ShimHello,
    /// Its process id.
    pub(crate) pid: u32,
}

/// How the shim knows its core.
pub(crate) enum Known {
    /// It was told at its start, by the session Eileen started it for.
    Given(Core),
    /// The session file at `path` says so, and is read again at each try. Each token it gives is
    /// kept out of the log by `redactor` until the end of its use has been told.
    File { path: PathBuf, redactor: Arc<Redactor> },
}

/// Whom this shim talks to, and how.
pub(crate) struct Ends {
    /// How it knows the core.
    pub(crate) core: Known,
    /// Where connections come from.
    pub(crate) connect: Box<dyn Connect>,
    /// The bounds on opening one.
    pub(crate) limits: Limits,
}

/// What happened on the pipe.
#[derive(Debug, PartialEq)]
pub(crate) enum Event {
    /// A new connection was welcomed.
    Welcomed(Welcome),
    /// The dispatcher answered a call.
    Answered(ResultLine),
    /// The connection is gone, or none could be opened.
    Lost,
    /// None could be opened, since no Eileen is running. Only a session file can say so.
    Absent,
}

/// The pipe, open or on its way to be.
pub(crate) struct Pipe {
    ends: Arc<Ends>,
    state: State,
    /// How long to wait before the next try.
    wait: Duration,
    /// The last failure that was logged, so one that lasts is told once.
    told: Option<String>,
    /// Keeps the token in use out of the log, where a failure can quote the session file.
    hidden: Option<LiteralGuard>,
    /// One look at the file or a server at a time, kept by the look itself: one the OS never ends
    /// holds one blocking thread, however often the pipe is tried.
    looking: Arc<Semaphore>,
}

/// How a try to open the pipe went, and what keeps the token it used out of the log.
type Tried = (Result<(Link, Welcome), NoPipe>, Option<LiteralGuard>);
type Opening = Pin<Box<dyn Future<Output = Tried> + Send>>;

enum State {
    Opening(Opening),
    Open(Link),
}

impl Pipe {
    /// Starts opening the pipe at the first [`Pipe::next`].
    #[must_use]
    pub(crate) fn new(ends: Ends) -> Self {
        let (ends, looking) = (Arc::new(ends), Arc::new(Semaphore::new(1)));
        let opening = open(Arc::clone(&ends), Arc::clone(&looking), Duration::ZERO);
        let wait = ends.limits.again_after;
        let state = State::Opening(Box::pin(opening));
        Self { ends, state, wait, told: None, hidden: None, looking }
    }

    /// Waits for the next thing to happen on the pipe, and moves its bytes meanwhile. Dropping
    /// the future loses nothing: the next call goes on from there.
    pub(crate) async fn next(&mut self) -> Event {
        let why = match &mut self.state {
            State::Opening(opening) => {
                let (opened, hidden) = opening.as_mut().await;
                self.hidden = hidden;
                match opened {
                    Ok((link, welcome)) => {
                        self.state = State::Open(link);
                        self.wait = self.ends.limits.again_after;
                        self.told = None;
                        let tools = welcome.tools.len();
                        tracing::info!(tools, "the dispatcher welcomed the shim");
                        return Event::Welcomed(welcome);
                    }
                    Err(why) => why,
                }
            }
            State::Open(link) => match link.next().await {
                Ok(DispatcherLine::Result(result)) => return Event::Answered(result),
                Ok(DispatcherLine::Welcome(_)) => NoPipe::OutOfTurn,
                Err(why) => why,
            },
        };
        self.tell(&why);
        self.hidden = None;
        let opening = open(Arc::clone(&self.ends), Arc::clone(&self.looking), self.wait);
        self.state = State::Opening(Box::pin(opening));
        self.wait = self.wait.saturating_mul(2).min(self.ends.limits.again_at_most);
        match self.ends.core {
            Known::File { .. } if why.is_absence() => Event::Absent,
            Known::File { .. } | Known::Given(_) => Event::Lost,
        }
    }

    /// Logs a failure when it is not the one before it again.
    fn tell(&mut self, why: &NoPipe) {
        let text = why.to_string();
        if self.told.as_ref() == Some(&text) {
            return;
        }
        let usual = matches!(
            why,
            NoPipe::File(NoFile::Missing)
                | NoPipe::Connect(IpcError::NoServer { .. } | IpcError::Busy { .. })
                | NoPipe::Closed
        );
        if usual {
            tracing::info!(%why, "no dispatcher pipe");
        } else {
            tracing::warn!(%why, "the dispatcher pipe was refused");
        }
        self.told = Some(text);
    }

    /// Whether the pipe takes more lines without piling them up here: it does until
    /// [`QUEUED`] bytes wait, so a dispatcher that stops reading stops this shim's reading too.
    #[must_use]
    pub(crate) const fn has_room(&self) -> bool {
        if let State::Open(link) = &self.state { link.out.len() < QUEUED } else { true }
    }

    /// Queues a line on an open pipe; nothing on one that is not open, whose calls
    /// [`Event::Lost`] already ended.
    ///
    /// # Errors
    ///
    /// [`LineError::TooLong`] when the line is longer than the protocol has, and then it is not
    /// sent.
    pub(crate) fn send(&mut self, line: &ShimLine) -> Result<(), LineError> {
        if let State::Open(link) = &mut self.state {
            let line = encode(line)?;
            if link.out.is_empty() {
                link.moved = Instant::now();
            }
            link.out.extend(line);
        }
        Ok(())
    }
}

/// How many bytes may wait for the dispatcher before the shim stops taking more calls.
const QUEUED: usize = 1024 * 1024;

/// Waits, finds the core and opens its pipe.
async fn open(ends: Arc<Ends>, looking: Arc<Semaphore>, after: Duration) -> Tried {
    sleep(after).await;
    let (path, redactor) = match &ends.core {
        Known::Given(core) => return (open_to(core.clone(), &ends, looking).await, None),
        Known::File { path, redactor } => (path.clone(), redactor),
    };
    let file = move || session_file::read(&path);
    let within = ends.limits.check_within;
    match look("shim.session_file", Arc::clone(&looking), within, file).await {
        Ok(Ok(core)) => {
            let hidden = redactor.add_literal(core.hello.token.expose()).ok();
            (open_to(core, &ends, looking).await, hidden)
        }
        Ok(Err(why)) => (Err(NoPipe::File(why)), None),
        Err(late) => (Err(NoPipe::Unread(late)), None),
    }
}

/// Connects to `core`'s pipe, checks the server, and only then says hello and waits for the
/// welcome.
async fn open_to(
    core: Core,
    ends: &Ends,
    looking: Arc<Semaphore>,
) -> Result<(Link, Welcome), NoPipe> {
    let Core { pipe, hello, pid } = core;
    let limits = ends.limits;
    let Found { stream, server } = ends.connect.connect(&pipe).map_err(NoPipe::Connect)?;
    let server = look("shim.server", looking, limits.check_within, server)
        .await
        .map_err(|late| NoPipe::Unchecked(late.to_string()))?
        .map_err(|error| NoPipe::Unchecked(error.to_string()))?;
    if !is_core(&server, pid) {
        return Err(NoPipe::NotTheCore);
    }
    let mut link = Link::new(stream, limits.write_within);
    link.out = encode(&ShimLine::Hello(hello))?;
    match timeout(limits.welcome_within, link.next()).await {
        Ok(Ok(DispatcherLine::Welcome(welcome))) => Ok((link, welcome)),
        Ok(Ok(DispatcherLine::Result(_))) => Err(NoPipe::OutOfTurn),
        Ok(Err(why)) => Err(why),
        Err(_) => Err(NoPipe::NoWelcome),
    }
}

/// Asks the OS something that can block, on the blocking pool. One look runs at a time, so one
/// the OS never ends holds one thread, however often the pipe is tried.
async fn look<T: Send + 'static>(
    name: &'static str,
    looking: Arc<Semaphore>,
    within: Duration,
    ask: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Late> {
    let look = looking.try_acquire_owned().map_err(|_| Late::Earlier)?;
    let answer = eileen_rt::task::spawn_blocking(name, move || {
        let answer = ask();
        drop(look);
        answer
    });
    match timeout(within, answer).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(_)) | Err(_) => Err(Late::NotInTime),
    }
}

/// An open connection whose server was checked.
struct Link {
    read: ReadHalf<Box<dyn Stream>>,
    write: WriteHalf<Box<dyn Stream>>,
    lines: Lines,
    chunk: Vec<u8>,
    /// What waits to be written, from `written` on.
    out: Vec<u8>,
    written: usize,
    /// When it last took some of `out`, or `out` began to wait. Kept here, since the waits of
    /// [`Link::next`] are dropped and started again all the time.
    moved: Instant,
    write_within: Duration,
}

impl Link {
    fn new(stream: Box<dyn Stream>, write_within: Duration) -> Self {
        let (read, write) = tokio::io::split(stream);
        let mut lines = Lines::default();
        lines.admit();
        Self {
            read,
            write,
            lines,
            chunk: vec![0; 16 * 1024],
            out: Vec::new(),
            written: 0,
            moved: Instant::now(),
            write_within,
        }
    }

    /// The dispatcher's next line, writing what is queued while it waits. Everything it waits
    /// on keeps its place when dropped, so this does too.
    async fn next(&mut self) -> Result<DispatcherLine, NoPipe> {
        loop {
            if let Some(line) = self.lines.next_line()? {
                return Ok(parse(&line)?);
            }
            let rest = self.out.get(self.written..).unwrap_or_default();
            let stuck = self.moved + self.write_within;
            tokio::select! {
                read = self.read.read(&mut self.chunk) => match read {
                    Ok(0) | Err(_) => return Err(NoPipe::Closed),
                    Ok(read) => self.lines.push(self.chunk.get(..read).unwrap_or_default()),
                },
                written = self.write.write(rest), if !rest.is_empty() => match written {
                    Ok(0) | Err(_) => return Err(NoPipe::Closed),
                    Ok(written) => {
                        self.moved = Instant::now();
                        self.written = self.written.saturating_add(written);
                        if self.written >= self.out.len() {
                            self.out.clear();
                            self.written = 0;
                        }
                    }
                },
                () = sleep_until(stuck), if !rest.is_empty() => return Err(NoPipe::Stuck),
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
