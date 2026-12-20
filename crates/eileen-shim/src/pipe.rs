//! The shim's end of the dispatcher's pipe: opened again whenever it closes, and told nothing
//! before its server is known to be Eileen's core (BUILD.md section 2.12).
//!
//! Every process of the user can add an instance to the core's pipe, a worker's included, so
//! the process that answered is asked of the OS first. Only the core's process, running
//! `eileen` from this shim's own folder, gets the hello with the session's token.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::tools::{DispatcherLine, ResultLine, ShimHello, ShimLine, Welcome};
use eileen_mcp::dispatch::{LineError, Lines, encode, parse};
use eileen_supervisor::ipc::{IpcError, Moment, Peer, PipeConn};
use tokio::io::{
    AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, ReadHalf, WriteHalf,
};
use tokio::sync::Semaphore;
use tokio::time::{Instant, sleep, sleep_until, timeout};

/// How long each step of opening the pipe may take, and how long to wait between tries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    /// How long the OS may take to say who serves the pipe.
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

/// What the OS says of the process that serves a connection.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Server {
    /// Its process id.
    pub(crate) pid: u32,
    /// The full path of its executable, when the OS names one.
    pub(crate) image: Option<String>,
    /// The same of this process, named the same way.
    pub(crate) ours: Option<String>,
}

/// A connection, and how to ask the OS who serves it, which can block.
pub(crate) struct Found {
    /// The connection.
    pub(crate) stream: Box<dyn Stream>,
    /// Asks who serves it, on the blocking pool.
    pub(crate) server: Box<dyn FnOnce() -> Result<Server, IpcError> + Send>,
}

/// Where connections come from: the OS's pipe, or a test's stand-in.
pub(crate) trait Connect: Send + Sync + 'static {
    /// Connects without waiting.
    fn connect(&self) -> Result<Found, IpcError>;
}

/// The dispatcher's pipe, by its name.
pub(crate) struct OsPipe(pub(crate) String);

impl Connect for OsPipe {
    fn connect(&self) -> Result<Found, IpcError> {
        let conn = PipeConn::connect(&self.0)?;
        let (pid, since) = (conn.server_pid()?, conn.since());
        let server = move || {
            let ours = Peer::open(std::process::id(), Moment::now())?.image()?;
            Ok(Server { pid, image: Peer::open(pid, since)?.image()?, ours })
        };
        Ok(Found { stream: Box::new(conn), server: Box::new(server) })
    }
}

/// Whether `server` is the core: process `core`, running `eileen` from this shim's own folder.
/// Windows paths are compared without regard to ASCII case, since a process may be started by
/// any spelling of one; any other difference refuses.
fn is_core(server: &Server, core: u32) -> bool {
    let Server { pid, image: Some(image), ours: Some(ours) } = server else { return false };
    let name = if cfg!(windows) { "eileen.exe" } else { "eileen" };
    let expected = Path::new(ours).with_file_name(name);
    let Some(expected) = expected.to_str() else { return false };
    let same = if cfg!(windows) { expected.eq_ignore_ascii_case(image) } else { expected == image };
    *pid == core && same
}

/// Why there is no pipe, for the log.
#[derive(Debug, thiserror::Error)]
enum NoPipe {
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

/// Who this shim is and whom it talks to.
pub(crate) struct Ends {
    /// The first line, with the session's token.
    pub(crate) hello: ShimHello,
    /// The core's process id.
    pub(crate) core: u32,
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
}

/// The pipe, open or on its way to be.
pub(crate) struct Pipe {
    ends: Arc<Ends>,
    state: State,
    /// How long to wait before the next try.
    wait: Duration,
    /// The last failure that was logged, so one that lasts is told once.
    told: Option<String>,
    /// One look at a server at a time, kept by the look itself: one the OS never ends holds one
    /// blocking thread, however often the pipe is tried.
    looking: Arc<Semaphore>,
}

type Opening = Pin<Box<dyn Future<Output = Result<(Link, Welcome), NoPipe>> + Send>>;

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
        Self { ends, state: State::Opening(Box::pin(opening)), wait, told: None, looking }
    }

    /// Waits for the next thing to happen on the pipe, and moves its bytes meanwhile. Dropping
    /// the future loses nothing: the next call goes on from there.
    pub(crate) async fn next(&mut self) -> Event {
        let why = match &mut self.state {
            State::Opening(opening) => match opening.as_mut().await {
                Ok((link, welcome)) => {
                    self.state = State::Open(link);
                    self.wait = self.ends.limits.again_after;
                    self.told = None;
                    tracing::info!(tools = welcome.tools.len(), "the dispatcher welcomed the shim");
                    return Event::Welcomed(welcome);
                }
                Err(why) => why,
            },
            State::Open(link) => match link.next().await {
                Ok(DispatcherLine::Result(result)) => return Event::Answered(result),
                Ok(DispatcherLine::Welcome(_)) => NoPipe::OutOfTurn,
                Err(why) => why,
            },
        };
        self.tell(&why);
        let opening = open(Arc::clone(&self.ends), Arc::clone(&self.looking), self.wait);
        self.state = State::Opening(Box::pin(opening));
        self.wait = self.wait.saturating_mul(2).min(self.ends.limits.again_at_most);
        Event::Lost
    }

    /// Logs a failure when it is not the one before it again.
    fn tell(&mut self, why: &NoPipe) {
        let text = why.to_string();
        if self.told.as_ref() == Some(&text) {
            return;
        }
        let usual = matches!(
            why,
            NoPipe::Connect(IpcError::NoServer { .. } | IpcError::Busy { .. }) | NoPipe::Closed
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

/// Waits, connects, checks the server, and only then says hello and waits for the welcome.
async fn open(
    ends: Arc<Ends>,
    looking: Arc<Semaphore>,
    after: Duration,
) -> Result<(Link, Welcome), NoPipe> {
    let limits = ends.limits;
    sleep(after).await;
    let Found { stream, server } = ends.connect.connect().map_err(NoPipe::Connect)?;
    let unchecked = |why: &str| NoPipe::Unchecked(why.to_owned());
    let look = looking.try_acquire_owned().map_err(|_| unchecked("an earlier check still runs"))?;
    let server = eileen_rt::task::spawn_blocking("shim.server", move || {
        let server = server();
        drop(look);
        server
    });
    let server = match timeout(limits.check_within, server).await {
        Ok(Ok(server)) => server.map_err(|error| unchecked(&error.to_string()))?,
        Ok(Err(_)) | Err(_) => return Err(unchecked("not in time")),
    };
    if !is_core(&server, ends.core) {
        return Err(NoPipe::NotTheCore);
    }
    let mut link = Link::new(stream, limits.write_within);
    link.out = encode(&ShimLine::Hello(ends.hello.clone()))?;
    match timeout(limits.welcome_within, link.next()).await {
        Ok(Ok(DispatcherLine::Welcome(welcome))) => Ok((link, welcome)),
        Ok(Ok(DispatcherLine::Result(_))) => Err(NoPipe::OutOfTurn),
        Ok(Err(why)) => Err(why),
        Err(_) => Err(NoPipe::NoWelcome),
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
