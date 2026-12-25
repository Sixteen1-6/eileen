//! The dispatcher's server (BUILD.md sections 2.12 and 3.3.9): the component that takes every
//! `eileen-shim`'s connection on the two dispatcher pipes and claims the core's `ToolReply`
//! effects.
//!
//! - **Admission.** The first line is a hello, within [`Limits::hello_within`] of the accept.
//!   Its token names the connection ([`claim`] or [`owner_claim`], by pipe), then the process
//!   that sent it is checked ([`shim_caller`], over facts read on the blocking pool). A refusal
//!   closes the pipe, says nothing to the caller and is logged. Any process of the user can open
//!   the pipe, so connections that have said nothing have few places of their own, and the one
//!   silent the longest makes room for the next.
//! - **Tools.** The welcome holds the tools of the role's toolsets ([`toolsets`]) that the
//!   catalogue has. A call for any other tool gets an error result and never reaches the core,
//!   and neither does one an ambient brain turn may not make.
//! - **Calls.** Each call goes to the core as `Input::ToolCall` under a fresh `CallId`, with the
//!   origin [`Origins`] gives for its session, since a shim says nothing of its turn or job. The
//!   core's `ToolReply` goes back under the shim's own number, only to the connection and role it
//!   names. A call the core has no room for is answered at once with an error result, so no shim
//!   waits on a queue. A call counts against [`Limits::calls`] until its reply is written, so a
//!   reply always has room and the core's effects never wait for a shim.
//! - **The guard.** The dispatcher answers one tool itself: `guard`, with which the hook of a Codex
//!   asks before each of its calls. The [door](crate::door) decides, and where it wants a person's
//!   yes, the core is asked for one (`guard.rs`).
//! - **Budgets.** A reply with more text than its tool declares never reaches the shim: the
//!   model gets an error that names the tool, and the log a warning.
//! - **End of a connection.** It closes when the shim leaves, breaks the protocol or stops
//!   reading, and as soon as its session is closed in the registry, its calls' replies dropped.
//!   At shutdown every connection is aborted.
//!
//! No path, git or URL facts are attached yet, so the core treats a call that needs them as it
//! does one without them. A call has no deadline here: the CLI's own ends its wait. Only one of
//! `guard` has, [`Limits::decide_within`] and then [`Limits::approve_within`].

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
    CallId, Envelope, MonoTime, ToolName, TraceCtx, Untrusted, WallTime, WorkerSessionId,
};
use eileen_contracts::jobs::{CallOrigin, Toolset, TurnAuthority};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, InputSink};
use eileen_contracts::tools::{
    AMBIENT_BRAIN_TOOLS, CallLine, DispatcherLine, GUARD, ResultLine, ShimLine, ToolSpec, Welcome,
    toolset_members,
};
use eileen_mcp::catalogue::within_budget;
use eileen_mcp::dispatch::{Lines, encode, parse};
use eileen_rt::channel::{self, Receiver, Sender};
use eileen_stdx::clock::Clock;
use eileen_supervisor::ipc::{IpcError, PeerFacts};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, ReadHalf, WriteHalf};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot, watch};
use tokio::time::timeout;

use super::catalogue::APPROVE_WITHIN;
use super::{Claim, claim, owner_claim, shim_caller};
use crate::door;
use crate::pipes::refusals::Refusals;
use crate::pipes::{self, Entrance, Image, Incoming, Listener, Spoke, Stream};
use crate::sessions::{Sessions, TOKEN_BYTES, TokenSource};

mod doors;
mod ended;
mod guard;

pub use doors::Pipes;
use ended::{Ended, Kind};
use guard::Asked;

/// The name the server runs under, and claims `ToolReply` with.
pub const NAME: &str = "dispatcher";

/// The server's bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How long after the accept a connection has to send its hello.
    pub hello_within: Duration,
    /// How long the check of the calling process may take.
    pub check_within: Duration,
    /// How long one line may take to write before the shim counts as gone. A Windows pipe
    /// takes a line whole, so there a shim that stops reading shows at the next one.
    pub write_within: Duration,
    /// The most connections on each pipe that have said nothing valid yet.
    pub silent: usize,
    /// The most connections on each pipe whose token passed, so neither pipe can fill the
    /// other's.
    pub connections: usize,
    /// The most connections one session may hold: its shim's, and room for one that restarts.
    /// As many of one session's callers are checked at once.
    pub per_session: usize,
    /// The most calls one connection may have waiting for the core, for a person's yes or for the
    /// shim to read their replies.
    pub calls: NonZeroUsize,
    /// How long the core has to decide a call that `guard` asks about, after which it is denied:
    /// as long as for one of Claude's.
    pub decide_within: Duration,
    /// How long such a call then waits for a person's yes. Whoever asks the person has a deadline
    /// of its own, which is no longer, so this ends a wait that it forgot.
    pub approve_within: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hello_within: Duration::from_secs(5),
            check_within: Duration::from_secs(5),
            write_within: Duration::from_secs(30),
            silent: 16,
            connections: 64,
            per_session: 4,
            calls: NonZeroUsize::MIN.saturating_add(32 - 1),
            decide_within: Duration::from_secs(9),
            approve_within: APPROVE_WITHIN,
        }
    }
}

/// What a session Eileen started is doing, which its shim cannot be asked: the composition root
/// answers from what it sent each session and what the session has reported back.
///
/// The answer gives a call its authority, and the core can only check that the turn it names is
/// the live one. So a turn's answer must not be given while a call of an earlier turn can still
/// arrive: a brain that is interrupted may have a call on its way when the next turn is sent,
/// and even when its end has been read.
pub trait Origins: Send + Sync + 'static {
    /// The turn a brain's call belongs to, or the job a worker's or the librarian's does.
    ///
    /// `None`, and the call is refused, when the session is doing nothing, and from the moment
    /// a turn is interrupted until the session has reported that turn's end, even when the next
    /// one has been sent. After that the call's own id tells whose it is: `call` is what the CLI
    /// calls it (`CallMeta::tool_use_id`), and a call known to be an earlier turn's has no
    /// origin either.
    fn origin(&self, session: WorkerSessionId, call: Option<&str>) -> Option<CallOrigin>;
}

/// What the server checks callers against and serves them.
pub struct Setup {
    /// The registry of every session's tokens.
    pub sessions: Sessions,
    /// This boot's session token.
    pub owner: SessionToken,
    /// The one executable that may connect.
    pub shim: Image,
    /// What each session is doing.
    pub origins: Arc<dyn Origins>,
    /// Where `guard` asks: the door of the server that claims the core's `Hook` effects.
    pub door: Arc<door::Door>,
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
        ShimRole::Session => &[Toolset::Session, Toolset::Mesh],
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
    /// The claim of every caller being checked now, a check that ran out of time included until
    /// the OS lets it end.
    checks: Arc<Mutex<Vec<Claim>>>,
    refusals: Refusals<Kind>,
}

/// The admitted connections, by the number the core knows each under.
#[derive(Default)]
struct Open {
    next: u64,
    connections: BTreeMap<u64, Connection>,
}

struct Connection {
    claim: Claim,
    /// Room for [`Limits::calls`] replies, one for every place in `room`.
    replies: Sender<Reply>,
    room: Arc<Semaphore>,
    /// The calls waiting for the core.
    waiting: BTreeMap<CallId, Waiting>,
}

/// Whom the core's reply to a call goes to.
enum Waiting {
    /// The shim, whose call it is.
    Shim(Taken),
    /// The guard, which asked for a person's yes.
    Guard(oneshot::Sender<ToolResult>),
}

/// A call taken from the shim.
struct Taken {
    /// The shim's own number for it.
    id: u64,
    tool: ToolName,
    room: OwnedSemaphorePermit,
}

/// A reply on its way to the shim, with the place its call holds until it is written.
struct Reply {
    line: ResultLine,
    room: OwnedSemaphorePermit,
}

/// One connection's way in: its pipe, that pipe's places, and whether its token has passed.
struct Gate {
    door: Door,
    room: Arc<Semaphore>,
    spoke: Spoke,
}

/// A caller whose hello and process have both passed.
struct Admitted {
    claim: Claim,
    token: SessionToken,
    room: OwnedSemaphorePermit,
}

impl Dispatcher {
    async fn run(self, ctx: ComponentCtx) -> Result<(), ComponentError> {
        let ComponentCtx { inputs, mut effects, shutdown, .. } = ctx;
        let shared = Arc::new(Shared {
            setup: self.setup,
            inputs,
            open: Mutex::default(),
            checks: Arc::default(),
            refusals: Refusals::default(),
        });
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

/// Accepts a pipe's connections until told to stop, then aborts every one still open.
async fn accept(
    pipe: Box<dyn Listener>,
    door: Door,
    shared: Arc<Shared>,
    stopped: watch::Receiver<bool>,
) {
    let Limits { silent, connections, .. } = shared.setup.limits;
    let room = Arc::new(Semaphore::new(connections));
    let what = match door {
        Door::Sessions => "accepting on the sessions' dispatcher pipe",
        Door::Owner => "accepting on the owner's dispatcher pipe",
    };
    let entrance = Entrance { what, task: "dispatcher.conn", silent };
    let one = move |incoming, spoke| {
        let shared = Arc::clone(&shared);
        let gate = Gate { door, room: Arc::clone(&room), spoke };
        async move { shared.serve(incoming, gate).await }
    };
    pipes::serve(pipe, entrance, stopped, one).await;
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

/// A caller's place among those being checked, given up when dropped: by the check itself, so a
/// process whose facts the OS never gives holds its own session's places and no thread more.
struct Checking {
    all: Arc<Mutex<Vec<Claim>>>,
    claim: Claim,
}

impl Drop for Checking {
    fn drop(&mut self) {
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = all.iter().position(|claim| *claim == self.claim) {
            all.swap_remove(at);
        }
    }
}

impl Shared {
    fn open(&self) -> MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Serves one connection to its end.
    async fn serve(&self, incoming: Incoming, gate: Gate) {
        let Incoming { stream, facts } = incoming;
        let (read, write) = tokio::io::split(stream);
        let mut reading = Reading { read, lines: Lines::default(), chunk: vec![0; 16 * 1024] };
        let door = gate.door;
        let Admitted { claim, token, room } = match self.admit(&mut reading, facts, &gate).await {
            Ok(admitted) => admitted,
            Err(why) => return self.refused(door, None, &why),
        };
        let (place, replies) = match self.place(claim) {
            Ok(placed) => placed,
            Err(why) => return self.refused(door, Some(claim), &why),
        };
        reading.lines.admit();
        let (refusals, refused) = channel::bounded("dispatcher.refusals", NonZeroUsize::MIN);
        let (guards, asked) = channel::bounded("dispatcher.guards", self.setup.limits.calls);
        let number = place.number;
        // The session first, so nothing is read from one that has closed.
        let ended = tokio::select! {
            biased;
            () = self.session_closed(claim, &token) => Ended::Closed,
            ended = self.write_lines(write, claim, replies, refused) => ended,
            ended = self.guard((claim, number), &token, asked) => ended,
            ended = self.read_calls(reading, (claim, number), refusals, guards) => ended,
        };
        drop((place, room));
        self.refused(door, Some(claim), &ended);
    }

    /// Logs why a connection ended: a shim that left or whose session closed quietly, anything
    /// else as a warning, when it is due one.
    fn refused(&self, door: Door, claim: Option<Claim>, why: &Ended) {
        if matches!(why, Ended::NoHello | Ended::Left | Ended::Closed) {
            tracing::debug!(?door, ?claim, %why, "a dispatcher connection ended");
        } else if let Some(untold) = self.refusals.tell(why.kind()) {
            tracing::warn!(?door, ?claim, %why, untold, "a dispatcher connection was refused");
        }
    }

    /// Whose connection it is, once its hello's token and the process that sent it are checked.
    async fn admit(
        &self,
        reading: &mut Reading,
        facts: Box<dyn FnOnce() -> Result<PeerFacts, IpcError> + Send>,
        gate: &Gate,
    ) -> Result<Admitted, Ended> {
        let Setup { sessions, owner, shim, limits, .. } = &self.setup;
        let first = timeout(limits.hello_within, reading.line()).await;
        let ShimLine::Hello(hello) = first.map_err(|_| Ended::NoHello)?? else {
            return Err(Ended::OutOfTurn);
        };
        let claim = match gate.door {
            Door::Sessions => claim(&hello, sessions)?,
            Door::Owner => owner_claim(&hello, owner)?,
        };
        gate.spoke.set();
        let room = Arc::clone(&gate.room).try_acquire_owned().map_err(|_| Ended::Full)?;
        let checking = self.checking(claim)?;
        let check = eileen_rt::task::spawn_blocking("dispatcher.caller", move || {
            let facts = facts();
            drop(checking);
            facts
        });
        let facts = match timeout(limits.check_within, check).await {
            Ok(Ok(facts)) => facts.map_err(|error| Ended::Unchecked(error.to_string()))?,
            Ok(Err(_)) | Err(_) => return Err(Ended::Unchecked("not in time".to_owned())),
        };
        shim_caller(&facts, claim, shim)?;
        Ok(Admitted { claim, token: hello.token, room })
    }

    /// A place for one more check of `claim`'s callers.
    fn checking(&self, claim: Claim) -> Result<Checking, Ended> {
        let mut all = self.checks.lock().unwrap_or_else(PoisonError::into_inner);
        if all.iter().filter(|other| **other == claim).count() >= self.setup.limits.per_session {
            return Err(Ended::TooMany);
        }
        all.push(claim);
        drop(all);
        Ok(Checking { all: Arc::clone(&self.checks), claim })
    }

    /// A number for an admitted connection and the core's replies for it.
    fn place(&self, claim: Claim) -> Result<(Place<'_>, Receiver<Reply>), Ended> {
        let limits = self.setup.limits;
        let mut open = self.open();
        let held = open.connections.values().filter(|other| other.claim == claim).count();
        if claim != Claim::Owner && held >= limits.per_session {
            return Err(Ended::TooMany);
        }
        open.next = open.next.wrapping_add(1);
        let number = open.next;
        let (replies, lines) = channel::bounded("dispatcher.replies", limits.calls);
        let room = Arc::new(Semaphore::new(limits.calls.get()));
        let connection = Connection { claim, replies, room, waiting: BTreeMap::new() };
        open.connections.insert(number, connection);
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

    /// Takes every call of an admitted connection until it ends. A refused call is answered
    /// before the next is read, so a shim that sends without reading waits for itself.
    async fn read_calls(
        &self,
        mut reading: Reading,
        of: (Claim, u64),
        refusals: Sender<ResultLine>,
        guards: Sender<Asked>,
    ) -> Ended {
        loop {
            let call = match reading.line().await {
                Ok(ShimLine::Call(call)) => call,
                Ok(ShimLine::Hello(_)) => return Ended::OutOfTurn,
                Err(ended) => return ended,
            };
            let id = call.id;
            if let Err(why) = self.forward(call, of, &guards)
                && refusals.send(failed(id, why)).await.is_err()
            {
                return Ended::Stuck;
            }
        }
    }

    /// Writes the welcome, then every reply and refusal, until the shim stops taking them.
    async fn write_lines(
        &self,
        mut write: WriteHalf<Box<dyn Stream>>,
        claim: Claim,
        mut replies: Receiver<Reply>,
        mut refusals: Receiver<ResultLine>,
    ) -> Ended {
        let within = self.setup.limits.write_within;
        let tools = self.setup.tools.iter().filter(|tool| serves(claim.role(), tool)).cloned();
        let welcome = DispatcherLine::Welcome(Welcome { tools: tools.collect() });
        let mut written = write_line(&mut write, &welcome, within).await;
        while written.is_ok() {
            let (line, room) = tokio::select! {
                Some(Reply { line, room }) = replies.recv() => (line, Some(room)),
                Some(line) = refusals.recv() => (line, None),
                else => return Ended::Closed,
            };
            written = write_line(&mut write, &DispatcherLine::Result(line), within).await;
            drop(room);
        }
        written.err().unwrap_or(Ended::Closed)
    }

    /// Sends one call to the core, or to the guard if it is the hook's, or says why not in words
    /// for the model.
    fn forward(
        &self,
        line: CallLine,
        (claim, number): (Claim, u64),
        guards: &Sender<Asked>,
    ) -> Result<(), &'static str> {
        let CallLine { id, tool, args, meta } = line;
        let role = claim.role();
        if !self.setup.tools.iter().any(|spec| spec.name == tool && serves(role, spec)) {
            return Err(NOT_SERVED);
        }
        if tool.as_str() == GUARD {
            if meta.tool_use_id.is_some() {
                return Err(NOT_SERVED);
            }
            let call = Taken { id, tool, room: self.room(number).ok_or(BUSY)? };
            // There is room for every call that has a place.
            return guards.try_send(Asked { call, args: args.into_inner() }).map_err(|_| BUSY);
        }
        let origin = match claim {
            Claim::Session { session, .. } => {
                let call = meta.tool_use_id.as_deref();
                self.setup.origins.origin(session, call).ok_or(IDLE)?
            }
            Claim::Owner => CallOrigin::Session,
        };
        let ambient = matches!(origin, CallOrigin::Brain { authority: TurnAuthority::Ambient, .. });
        if ambient && !AMBIENT_BRAIN_TOOLS.contains(&tool.as_str()) {
            return Err(AMBIENT);
        }
        let taken = Taken { id, tool: tool.clone(), room: self.room(number).ok_or(BUSY)? };
        let request = ToolCallRequest {
            caller: Caller::Shim { connection: number, role },
            origin,
            tool,
            args,
            paths: Vec::new(),
            urls: Vec::new(),
            traceparent: meta.traceparent.filter(|value| is_traceparent(value)),
            tool_use_id: meta.tool_use_id,
        };
        self.send(number, request, Waiting::Shim(taken)).map(|_call| ())
    }

    /// A place for one more call of a connection, if it has one left.
    fn room(&self, number: u64) -> Option<OwnedSemaphorePermit> {
        let room = Arc::clone(&self.open().connections.get(&number)?.room);
        room.try_acquire_owned().ok()
    }

    /// Sends `request` to the core as a call of a connection, whose reply goes to `waiting`.
    fn send(
        &self,
        number: u64,
        request: ToolCallRequest,
        waiting: Waiting,
    ) -> Result<CallId, &'static str> {
        let call = self.call_id().ok_or(BUSY)?;
        let ctx = trace_ctx(&request.origin, call);
        self.open().connections.get_mut(&number).ok_or(BUSY)?.waiting.insert(call, waiting);
        let input = Envelope {
            seq: 0,
            at: WallTime(0),
            mono: MonoTime(0),
            ctx,
            body: Input::ToolCall(request),
        };
        if self.inputs.send(input).is_err() {
            self.forget(number, call);
            return Err(BUSY);
        }
        Ok(call)
    }

    /// Drops the core's reply to `call`, should one still come.
    fn forget(&self, number: u64, call: CallId) {
        if let Some(connection) = self.open().connections.get_mut(&number) {
            connection.waiting.remove(&call);
        }
    }

    fn call_id(&self) -> Option<CallId> {
        let mut bytes = [0_u8; TOKEN_BYTES];
        self.setup.random.fill(&mut bytes).ok()?;
        let random = bytes.iter().take(16).fold(0, |all, byte| (all << 8) | u128::from(*byte));
        let ms = u64::try_from(self.setup.clock.wall().0 / 1_000).unwrap_or(0);
        Some(CallId::from_parts(ms, random))
    }

    /// Hands the core's reply to whom it is for: the connection its call came on, or the guard.
    fn answer(&self, effect: Effect) {
        let Effect::ToolReply { caller, call, result } = effect else { return };
        let Caller::Shim { connection: number, role } = caller else { return };
        let mut open = self.open();
        let Some(connection) = open.connections.get_mut(&number) else { return };
        if connection.claim.role() != role {
            tracing::warn!(%call, "a tool reply named another role's connection and was dropped");
            return;
        }
        match connection.waiting.remove(&call) {
            Some(Waiting::Shim(taken)) => {
                self.reply(connection, taken, result.content, result.is_error);
            }
            Some(Waiting::Guard(tell)) => {
                // Refused only when the guard has given up on it.
                let _sent = tell.send(result);
            }
            None => {}
        }
    }

    /// Queues the reply to `call` for the connection it came on, which always has room: the reply
    /// takes the place its call held. One with more text than its tool may send is replaced by an
    /// error that says so.
    fn reply(&self, connection: &Connection, call: Taken, content: Vec<Content>, is_error: bool) {
        let Taken { id, tool, room } = call;
        let spec = self.setup.tools.iter().find(|spec| spec.name == tool);
        let line = match spec.map_or(Ok(()), |spec| within_budget(spec, &content)) {
            Ok(()) => ResultLine { id, content, is_error },
            Err(over) => {
                let claim = connection.claim;
                tracing::warn!(?claim, id, %tool, over.tokens, "a tool answered over its budget");
                failed(id, &over.to_string())
            }
        };
        // Refused only when the connection is ending.
        let _sent = connection.replies.try_send(Reply { line, room });
    }
}

/// Writes one line, within `within`. A result too large to send is replaced by one that says so.
async fn write_line(
    write: &mut WriteHalf<Box<dyn Stream>>,
    line: &DispatcherLine,
    within: Duration,
) -> Result<(), Ended> {
    let bytes = match (encode(line), line) {
        (Err(_), DispatcherLine::Result(result)) => {
            encode(&DispatcherLine::Result(failed(result.id, TOO_LARGE)))?
        }
        (encoded, _) => encoded?,
    };
    let written = timeout(within, async {
        write.write_all(&bytes).await?;
        write.flush().await
    });
    match written.await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) => Err(Ended::Left),
        Err(_) => Err(Ended::Stuck),
    }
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
