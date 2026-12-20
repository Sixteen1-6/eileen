//! The dispatcher's server (BUILD.md sections 2.12 and 3.3.9): the component that takes every
//! `eileen-shim`'s connection on the two dispatcher pipes and claims the core's `ToolReply`
//! effects.
//!
//! - **Admission.** The first line is a hello, within [`Limits::hello_within`] of the accept.
//!   Its token names the connection ([`claim`] or [`owner_claim`], by pipe), then the process
//!   that sent it is checked ([`shim_caller`], over facts read on the blocking pool). A refusal
//!   closes the pipe, says nothing to the caller and is logged.
//! - **Tools.** The welcome holds the tools of the role's toolsets ([`toolsets`]) that the
//!   catalogue has. A call for any other tool gets an error result and never reaches the core,
//!   and neither does one an ambient brain turn may not make.
//! - **Calls.** Each call goes to the core as `Input::ToolCall` under a fresh `CallId`, with the
//!   origin [`Origins`] gives for its session, since a shim says nothing of its turn or job. The
//!   core's `ToolReply` goes back under the shim's own number, only to the connection and role it
//!   names. A call the core has no room for is answered at once with an error result, so no shim
//!   waits on a queue.
//! - **End of a connection.** It closes when the shim leaves, breaks the protocol or stops
//!   reading, and as soon as its session is closed in the registry, its calls' replies dropped.
//!   At shutdown every connection is aborted.
//!
//! No path, git or URL facts are attached yet, so the core treats a call that needs them as it
//! does one without them. A call has no deadline here: the CLI's own ends its wait.

use std::collections::BTreeMap;
use std::future::Future;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::core_io::{
    Caller, Content, Effect, EffectFamily, Input, ShimRole, ToolCallRequest, ToolResult,
};
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{
    CallId, Envelope, MonoTime, TraceCtx, Untrusted, WallTime, WorkerSessionId,
};
use eileen_contracts::jobs::{CallOrigin, Toolset, TurnAuthority};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, InputSink};
use eileen_contracts::tools::{
    AMBIENT_BRAIN_TOOLS, CallLine, DispatcherLine, ResultLine, ShimLine, ToolSpec, Welcome,
    toolset_members,
};
use eileen_mcp::dispatch::{LineError, Lines, encode, parse};
use eileen_rt::channel::{self, Receiver, Sender, TrySendError};
use eileen_stdx::clock::Clock;
use eileen_supervisor::ipc::{IpcError, Jobs, Peer, PeerFacts, PipeServer};
use tokio::io::{
    AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, ReadHalf, WriteHalf,
};
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::{Claim, Refusal, ShimImage, claim, owner_claim, shim_caller};
use crate::sessions::{Sessions, TOKEN_BYTES, TokenSource};
use crate::trouble::Trouble;

/// The name the server runs under, and claims `ToolReply` with.
pub const NAME: &str = "dispatcher";

/// The server's bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How long after the accept a connection has to send its hello.
    pub hello_within: Duration,
    /// How long the check of the calling process may take.
    pub check_within: Duration,
    /// How long one line may take to write before the shim counts as gone.
    pub write_within: Duration,
    /// The most connections open at once on each pipe, so neither can fill the other's.
    pub connections: usize,
    /// The most connections one session may hold: its shim's, and room for one that restarts.
    pub per_session: usize,
    /// The most calls one connection may have waiting for the core.
    pub calls: NonZeroUsize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hello_within: Duration::from_secs(5),
            check_within: Duration::from_secs(5),
            write_within: Duration::from_secs(30),
            connections: 64,
            per_session: 4,
            calls: NonZeroUsize::MIN.saturating_add(32 - 1),
        }
    }
}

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

/// What a session Eileen started is doing, which its shim cannot be asked: the composition root
/// answers from what it last sent each session. The core checks the answer against its own
/// record, so a call that crosses the start of the next turn is refused there.
pub trait Origins: Send + Sync + 'static {
    /// The turn a brain's call belongs to, or the job a worker's or the librarian's does; `None`
    /// when the session is doing nothing, and its call is refused.
    fn origin(&self, session: WorkerSessionId) -> Option<CallOrigin>;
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

/// What the server checks callers against and serves them.
pub struct Setup {
    /// The registry of every session's tokens.
    pub sessions: Sessions,
    /// This boot's session token.
    pub owner: SessionToken,
    /// The one executable that may connect.
    pub shim: ShimImage,
    /// What each session is doing.
    pub origins: Arc<dyn Origins>,
    /// Every tool this build serves.
    pub tools: Vec<ToolSpec>,
    /// The time a `CallId` carries.
    pub clock: Arc<dyn Clock>,
    /// The random bits a `CallId` carries.
    pub random: Arc<dyn TokenSource>,
    /// The server's bounds.
    pub limits: Limits,
}

/// Shows how much it serves, and neither the token nor the shim's path.
impl std::fmt::Debug for Setup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Setup")
            .field("sessions", &self.sessions)
            .field("tools", &self.tools.len())
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

/// The dispatcher as a component: it claims [`EffectFamily::ToolReply`].
#[derive(Debug)]
pub struct Dispatcher {
    pipes: Pipes,
    setup: Setup,
}

impl Dispatcher {
    /// A server on `pipes`.
    #[must_use]
    pub const fn new(pipes: Pipes, setup: Setup) -> Self {
        Self { pipes, setup }
    }
}

impl Component for Dispatcher {
    fn name(&self) -> &'static str {
        NAME
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[EffectFamily::ToolReply]
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(self.run(ctx))
    }
}

/// The toolsets a role is served. A worker gets only its own toolset until a session's job kind
/// decides `desktop` and `apps` too, and `dev` has no session yet.
#[must_use]
pub const fn toolsets(role: ShimRole) -> &'static [Toolset] {
    match role {
        ShimRole::Brain => &[Toolset::Brain, Toolset::Act],
        ShimRole::Worker(_) => &[Toolset::Worker],
        ShimRole::Librarian => &[Toolset::Learn],
        ShimRole::Session => &[Toolset::Session],
        ShimRole::Dev => &[Toolset::Dev],
    }
}

/// Which pipe a connection came in on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Door {
    Sessions,
    Owner,
}

/// What every connection's task shares.
struct Shared {
    setup: Setup,
    inputs: Box<dyn InputSink>,
    open: Mutex<Open>,
}

/// The admitted connections, by the number the core knows each under.
#[derive(Default)]
struct Open {
    next: u64,
    connections: BTreeMap<u64, Connection>,
}

struct Connection {
    claim: Claim,
    out: Sender<DispatcherLine>,
    /// The calls waiting for the core, each with the shim's own number for it.
    waiting: BTreeMap<CallId, u64>,
}

/// Why a connection ended before or after it was admitted, for the log.
#[derive(Debug, thiserror::Error)]
enum Ended {
    #[error("no hello in time")]
    NoHello,
    #[error("the shim left")]
    Left,
    #[error(transparent)]
    Line(#[from] LineError),
    #[error("a line the shim may not send here")]
    OutOfTurn,
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("the caller could not be checked: {0}")]
    Unchecked(String),
    #[error("the session holds too many connections")]
    TooMany,
    #[error("the session closed")]
    Closed,
    #[error("the shim stopped reading")]
    Stuck,
}

impl Dispatcher {
    async fn run(self, ctx: ComponentCtx) -> Result<(), ComponentError> {
        let ComponentCtx { inputs, mut effects, shutdown, .. } = ctx;
        let shared = Arc::new(Shared { setup: self.setup, inputs, open: Mutex::default() });
        let (stop, stopped) = watch::channel(false);
        let doors = [(self.pipes.sessions, Door::Sessions), (self.pipes.owner, Door::Owner)].map(
            |(pipe, door)| {
                let serving = accept(pipe, door, Arc::clone(&shared), stopped.clone());
                eileen_rt::task::spawn("dispatcher.accept", serving)
            },
        );
        let waiting = shutdown.wait();
        tokio::pin!(waiting);
        loop {
            tokio::select! {
                () = &mut waiting => break,
                effect = effects.recv() => match effect {
                    Some(effect) => shared.answer(effect.body),
                    None => break,
                },
            }
        }
        let _sent = stop.send(true);
        for door in doors {
            let _ended = door.await;
        }
        Ok(())
    }
}

/// How long the accept loop waits after the OS refuses an accept.
const ACCEPT_AGAIN: Duration = Duration::from_millis(100);

/// Accepts connections until told to stop, then aborts every one still open. An accept that
/// fails is said once and tried again for as long as the server runs.
async fn accept(
    mut pipe: Box<dyn Listener>,
    door: Door,
    shared: Arc<Shared>,
    mut stopped: watch::Receiver<bool>,
) {
    let room = Arc::new(Semaphore::new(shared.setup.limits.connections));
    let mut listening = Trouble::new("accepting on a dispatcher pipe", "in 100 ms");
    let mut fitting = Trouble::new("room on a dispatcher pipe", "at the next connection");
    let mut open: Vec<JoinHandle<()>> = Vec::new();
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
        let Some(permit) = fitting.check(Arc::clone(&room).try_acquire_owned()) else { continue };
        open.retain(|task| !task.is_finished());
        let shared = Arc::clone(&shared);
        open.push(eileen_rt::task::spawn("dispatcher.conn", async move {
            shared.serve(incoming, door).await;
            drop(permit);
        }));
    }
    for task in open {
        task.abort();
    }
}

/// A connection's reading half, with the lines cut from it so far.
struct Reading {
    read: ReadHalf<Box<dyn Stream>>,
    lines: Lines,
    chunk: Vec<u8>,
}

impl Reading {
    /// The next line, waiting for as many reads as it takes.
    async fn line(&mut self) -> Result<ShimLine, Ended> {
        loop {
            if let Some(line) = self.lines.next_line()? {
                return Ok(parse(&line)?);
            }
            match self.read.read(&mut self.chunk).await {
                Ok(0) | Err(_) => return Err(Ended::Left),
                Ok(read) => self.lines.push(self.chunk.get(..read).unwrap_or_default()),
            }
        }
    }
}

/// An admitted connection's place among the open ones, given up when dropped.
struct Place<'a> {
    shared: &'a Shared,
    number: u64,
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.shared.open().connections.remove(&self.number);
    }
}

impl Shared {
    fn open(&self) -> MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Serves one connection to its end.
    async fn serve(&self, incoming: Incoming, door: Door) {
        let Incoming { stream, facts } = incoming;
        let (read, write) = tokio::io::split(stream);
        let mut reading = Reading { read, lines: Lines::default(), chunk: vec![0; 16 * 1024] };
        let (claim, token) = match self.admit(&mut reading, facts, door).await {
            Ok(admitted) => admitted,
            Err(why @ (Ended::NoHello | Ended::Left)) => {
                tracing::debug!(?door, %why, "a dispatcher connection ended before its hello");
                return;
            }
            Err(why) => {
                tracing::warn!(?door, %why, "a dispatcher connection was refused");
                return;
            }
        };
        let (place, lines) = match self.place(claim) {
            Ok(placed) => placed,
            Err(why) => {
                tracing::warn!(?claim, %why, "a dispatcher connection was refused");
                return;
            }
        };
        reading.lines.admit();
        // The session first, so nothing is read from one that has closed.
        let ended = tokio::select! {
            biased;
            () = self.session_closed(claim, &token) => Ended::Closed,
            ended = write_lines(write, lines, self.setup.limits.write_within) => ended,
            ended = self.read_calls(reading, claim, place.number) => ended,
        };
        drop(place);
        match ended {
            Ended::Left | Ended::Closed => tracing::debug!(?claim, why = %ended, "a shim is done"),
            Ended::NoHello
            | Ended::Line(_)
            | Ended::OutOfTurn
            | Ended::Refused(_)
            | Ended::Unchecked(_)
            | Ended::TooMany
            | Ended::Stuck => {
                tracing::warn!(?claim, why = %ended, "a shim's connection was closed");
            }
        }
    }

    /// Whose connection it is, once its hello's token and the process that sent it are checked.
    async fn admit(
        &self,
        reading: &mut Reading,
        facts: Box<dyn FnOnce() -> Result<PeerFacts, IpcError> + Send>,
        door: Door,
    ) -> Result<(Claim, SessionToken), Ended> {
        let Setup { sessions, owner, shim, limits, .. } = &self.setup;
        let first = timeout(limits.hello_within, reading.line()).await;
        let ShimLine::Hello(hello) = first.map_err(|_| Ended::NoHello)?? else {
            return Err(Ended::OutOfTurn);
        };
        let claim = match door {
            Door::Sessions => claim(&hello, sessions)?,
            Door::Owner => owner_claim(&hello, owner)?,
        };
        let check = eileen_rt::task::spawn_blocking("dispatcher.caller", facts);
        let facts = match timeout(limits.check_within, check).await {
            Ok(Ok(facts)) => facts.map_err(|error| Ended::Unchecked(error.to_string()))?,
            Ok(Err(_)) | Err(_) => return Err(Ended::Unchecked("not in time".to_owned())),
        };
        shim_caller(&facts, claim, shim)?;
        Ok((claim, hello.token))
    }

    /// A number for an admitted connection and the lines to write to it, the welcome first.
    fn place(&self, claim: Claim) -> Result<(Place<'_>, Receiver<DispatcherLine>), Ended> {
        let limits = self.setup.limits;
        // Room for every waiting call's reply and as many refusals.
        let room = limits.calls.saturating_mul(NonZeroUsize::MIN.saturating_add(1));
        let (out, lines) = channel::bounded("dispatcher.lines", room);
        let tools = self.setup.tools.iter().filter(|tool| serves(claim.role(), tool)).cloned();
        let welcome = DispatcherLine::Welcome(Welcome { tools: tools.collect() });
        let _sent = out.try_send(welcome);
        let mut open = self.open();
        let same = |other: &&Connection| other.claim == claim;
        let held = open.connections.values().filter(same).count();
        if claim != Claim::Owner && held >= limits.per_session {
            return Err(Ended::TooMany);
        }
        open.next = open.next.wrapping_add(1);
        let number = open.next;
        open.connections.insert(number, Connection { claim, out, waiting: BTreeMap::new() });
        drop(open);
        Ok((Place { shared: self, number }, lines))
    }

    /// Waits until the session that `token` opened is closed; the owner's never is.
    async fn session_closed(&self, claim: Claim, token: &SessionToken) {
        match claim {
            Claim::Session { .. } => self.setup.sessions.shim_closed(token.expose()).await,
            Claim::Owner => std::future::pending().await,
        }
    }

    /// Takes every call of an admitted connection until it ends.
    async fn read_calls(&self, mut reading: Reading, claim: Claim, number: u64) -> Ended {
        loop {
            let call = match reading.line().await {
                Ok(ShimLine::Call(call)) => call,
                Ok(ShimLine::Hello(_)) => return Ended::OutOfTurn,
                Err(ended) => return ended,
            };
            let id = call.id;
            let Err(why) = self.forward(call, claim, number) else { continue };
            let out = self.open().connections.get(&number).map(|open| open.out.clone());
            let Some(out) = out else { return Ended::Stuck };
            if out.send(DispatcherLine::Result(failed(id, why))).await.is_err() {
                return Ended::Stuck;
            }
        }
    }

    /// Sends one call to the core, or says why not in words for the model.
    fn forward(&self, line: CallLine, claim: Claim, number: u64) -> Result<(), &'static str> {
        let CallLine { id, tool, args, meta } = line;
        let role = claim.role();
        if !self.setup.tools.iter().any(|spec| spec.name == tool && serves(role, spec)) {
            return Err(NOT_SERVED);
        }
        let origin = match claim {
            Claim::Session { session, .. } => self.setup.origins.origin(session).ok_or(IDLE)?,
            Claim::Owner => CallOrigin::Session,
        };
        let ambient = matches!(origin, CallOrigin::Brain { authority: TurnAuthority::Ambient, .. });
        if ambient && !AMBIENT_BRAIN_TOOLS.contains(&tool.as_str()) {
            return Err(AMBIENT);
        }
        let call = self.call_id().ok_or(BUSY)?;
        let ctx = trace_ctx(&origin, call);
        let mut open = self.open();
        // Gone only when its replies had no room, and then `read_calls` ends.
        let connection = open.connections.get_mut(&number).ok_or(BUSY)?;
        if connection.waiting.len() >= self.setup.limits.calls.get() {
            return Err(BUSY);
        }
        connection.waiting.insert(call, id);
        drop(open);
        let request = ToolCallRequest {
            caller: Caller::Shim { connection: number, role },
            origin,
            tool,
            args,
            paths: Vec::new(),
            urls: Vec::new(),
            traceparent: meta.traceparent.filter(|value| is_traceparent(value)),
        };
        let input = Envelope {
            seq: 0,
            at: WallTime(0),
            mono: MonoTime(0),
            ctx,
            body: Input::ToolCall(request),
        };
        if self.inputs.send(input).is_err() {
            if let Some(connection) = self.open().connections.get_mut(&number) {
                connection.waiting.remove(&call);
            }
            return Err(BUSY);
        }
        Ok(())
    }

    fn call_id(&self) -> Option<CallId> {
        let mut bytes = [0_u8; TOKEN_BYTES];
        self.setup.random.fill(&mut bytes).ok()?;
        let random = bytes.iter().take(16).fold(0, |all, byte| (all << 8) | u128::from(*byte));
        let ms = u64::try_from(self.setup.clock.wall().0 / 1_000).unwrap_or(0);
        Some(CallId::from_parts(ms, random))
    }

    /// Queues the core's reply for the connection waiting for it. A connection with no room has
    /// stopped reading, so it is let go rather than held for.
    fn answer(&self, effect: Effect) {
        let Effect::ToolReply { caller, call, result } = effect else { return };
        let Caller::Shim { connection: number, role } = caller else { return };
        let mut open = self.open();
        let Some(connection) = open.connections.get_mut(&number) else { return };
        if connection.claim.role() != role {
            tracing::warn!(%call, "a tool reply named another role's connection and was dropped");
            return;
        }
        let Some(id) = connection.waiting.remove(&call) else { return };
        let ToolResult { content, is_error, .. } = result;
        let line = DispatcherLine::Result(ResultLine { id, content, is_error });
        if let Err(TrySendError::Full(_)) = connection.out.try_send(line) {
            open.connections.remove(&number);
        }
    }
}

/// Writes every line to the shim until it stops taking them or no more can come.
async fn write_lines(
    mut write: WriteHalf<Box<dyn Stream>>,
    mut lines: Receiver<DispatcherLine>,
    within: Duration,
) -> Ended {
    while let Some(line) = lines.recv().await {
        let bytes = match (encode(&line), &line) {
            (Ok(bytes), _) => bytes,
            (Err(_), DispatcherLine::Result(result)) => {
                match encode(&DispatcherLine::Result(failed(result.id, TOO_LARGE))) {
                    Ok(bytes) => bytes,
                    Err(error) => return error.into(),
                }
            }
            (Err(error), DispatcherLine::Welcome(_)) => return error.into(),
        };
        let written = timeout(within, async {
            write.write_all(&bytes).await?;
            write.flush().await
        });
        match written.await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return Ended::Left,
            Err(_) => return Ended::Stuck,
        }
    }
    Ended::Stuck
}

/// Whether `role` is served `tool`.
fn serves(role: ShimRole, tool: &ToolSpec) -> bool {
    toolsets(role).iter().any(|set| toolset_members(*set).contains(&tool.name.as_str()))
}

/// The turn or job a call belongs to, with its own id.
const fn trace_ctx(origin: &CallOrigin, call: CallId) -> TraceCtx {
    let (turn, job) = match origin {
        CallOrigin::Brain { turn, .. } | CallOrigin::FastPath { turn } => (Some(*turn), None),
        CallOrigin::Worker { job, .. } | CallOrigin::Replay { job, .. } => (None, Some(*job)),
        CallOrigin::Session | CallOrigin::Core => (None, None),
    };
    TraceCtx { turn, job, call: Some(call) }
}

/// Whether `value` has the shape of a W3C `traceparent` of version 00, so nothing else a caller
/// puts there is passed on or recorded.
fn is_traceparent(value: &str) -> bool {
    let hex = |part: &str, len: usize| {
        part.len() == len && part.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    let parts: Vec<&str> = value.splitn(5, '-').collect();
    matches!(parts.as_slice(), ["00", trace, span, flags]
        if hex(trace, 32) && hex(span, 16) && hex(flags, 2))
}

/// The result of a call that never reached the core, in words for the model.
fn failed(id: u64, why: &str) -> ResultLine {
    ResultLine { id, content: vec![Content::Text(Untrusted::new(why.to_owned()))], is_error: true }
}

const NOT_SERVED: &str = "That is not one of this session's tools.";
const IDLE: &str = "This session has no turn or job running, so it cannot call tools.";
const AMBIENT: &str = "Nobody asked for this, so only tools that read are allowed in this turn.";
const BUSY: &str = "Eileen is too busy to take that call. Try it again in a moment.";
const TOO_LARGE: &str = "The result was too large to send. Ask for less of it.";

#[cfg(test)]
mod tests;
