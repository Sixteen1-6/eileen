//! The loopback server (BUILD.md sections 2.5, 2.12 and 3.3.8): the component that takes every
//! Claude session's hooks on 127.0.0.1 and claims the core's `Hook` effects.
//!
//! - **One request per connection**, its head read within [`Limits::head_within`] and the whole
//!   of it within [`Limits::read_within`] of the accept, answered with `Connection: close`. At
//!   most [`Limits::connections`] at once: a connection past that is answered 503 at once, so a
//!   local process holding every slot blocks gating hooks quickly rather than after the CLI's
//!   own timeout. One session can take every slot; nothing divides them between sessions yet.
//! - **Checks, in order, before the body is read.** A hook route
//!   (`/v1/hooks/claude/<ws_id>/<event>`) and `POST`; an `X-Eileen-Session` header naming the
//!   path's session; the bearer token that session was registered with (which gives its role);
//!   and the calling process, which must be inside that session's own job (checked on the
//!   blocking pool, since it walks the OS's TCP table). Any other path is 404. Every refusal is a
//!   4xx or 5xx, which blocks a gating hook (`onFailure: "block"`).
//! - **Routed by role.** A worker's or the librarian's hooks reach the core as `Input::Hook`; a
//!   `PreToolUse` is answered within [`Limits::decide_within`] of the accept with the core's
//!   `HookReply`, which must name the same session, and is denied when none comes, when the
//!   core's queue is full or when too many are waiting. A brain
//!   instance's hooks never reach the core: its `PreToolUse` gets no decision for an
//!   `mcp__eileen__` tool and `deny` for any other, logged as a contract drift. A
//!   `PermissionRequest` from any session gets the tripwire's `deny`, logged the same way.
//! - **Never `allow`.** The guard's replies can only be no decision, `ask` or `deny`
//!   ([`super::hooks::pre_tool_use_reply`]).
//! - **Path facts.** A worker's `PreToolUse` reaches the core with a `PathFact` for every name
//!   each path argument reaches ([`crate::paths::place::tool_facts`] over the session's
//!   [`Grounds`], read with its token, so a session closed and
//!   opened again meanwhile cannot change them), placed on the blocking pool through the
//!   server's `PathProbe`. A `Bash` call has them for every path its line names, and a `GitFact`
//!   for every repository its git commands use (`paths::shell`). At most [`Limits::placing`] run
//!   at once and the next call waits. One that gets no turn by the answer's deadline is denied as
//!   busy, and placement that has not ended by then is denied and fails its next probe call or
//!   read. The caller check on the blocking pool ends within [`Limits::read_within`]. Any facts in
//!   the request body are replaced. No URL facts yet, so the core treats a call that needs them as
//!   it does one without them.
//! - **End.** The server stops accepting at shutdown or when its effect queue closes and
//!   aborts every connection still open, so a hook still waiting gets no answer and the CLI
//!   blocks its call.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::future::Future;
use std::io;
use std::net::{SocketAddr, SocketAddrV4, TcpListener as StdListener};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eileen_contracts::core_io::{Effect, EffectFamily, Input};
use eileen_contracts::harness::{HookDecision, HookReply, HookRequest};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime, WorkerSessionId};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, InputSink};
use eileen_platform::{Deadline, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind};
use eileen_supervisor::ipc::{
    IpcError, Jobs, Moment, NotRead, Peer, PeerFacts, accept_uninherited, tcp_client_pid,
};
use serde_json::Value;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout, timeout_at};

use super::hooks::{self, HookRoute};
use super::http::{self, Head, HttpError, Method, Status};
use crate::paths::place::{Grounds, takes_paths, tool_facts};
use crate::paths::repository::{GitFiles, OsFiles};
use crate::paths::shell::{Facts, line_facts};
use crate::sessions::{Role, Sessions, hook_caller};

/// The name the server runs under, and claims `Hook` with.
pub const NAME: &str = "loopback";

/// The tool that runs a shell line.
const SHELL: &str = "Bash";

/// The prefix of every tool the brain may call: Eileen's own, through the dispatcher.
pub const BRAIN_TOOL_PREFIX: &str = "mcp__eileen__";

/// Binds the loopback listener on 127.0.0.1 at a port the OS picks, so the composition root
/// knows the port before it makes the session registry.
///
/// # Errors
///
/// The OS's error when no port could be bound.
pub fn bind() -> io::Result<StdListener> {
    let listener = StdListener::bind(SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// The server's bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How long after the accept a connection has to send its head. The CLI sends it in one
    /// write, so a connection that trickles it is let go soon.
    pub head_within: Duration,
    /// How long after the accept a connection has to send its whole request.
    pub read_within: Duration,
    /// How long after the accept a worker's `PreToolUse` is answered, with the core's decision
    /// or a `deny`. Below the hook's own 10 s timeout, so the CLI reads Eileen's answer, not
    /// its own timeout.
    pub decide_within: Duration,
    /// The most connections served at once.
    pub connections: usize,
    /// The most `PreToolUse` requests waiting for the core at once.
    pub pending: usize,
    /// The most calls whose paths are being placed at once, each on a thread of the blocking
    /// pool; a call past it keeps its connection and waits for its turn, and is denied as busy
    /// when none comes in time.
    pub placing: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            head_within: Duration::from_secs(2),
            read_within: Duration::from_secs(5),
            decide_within: Duration::from_secs(9),
            connections: 64,
            pending: 256,
            placing: 8,
        }
    }
}

/// What the server knows of the process at the other end of a connection.
pub trait Callers: Send + Sync + 'static {
    /// The facts of the process that owns the connection from `peer` to `local`, accepted at
    /// `accepted`.
    ///
    /// # Errors
    ///
    /// [`CallerUnknown`] when the process cannot be named or checked.
    fn facts(
        &self,
        local: SocketAddrV4,
        peer: SocketAddrV4,
        accepted: Moment,
    ) -> Result<PeerFacts, CallerUnknown>;
}

/// Why the calling process could not be checked; the request is refused either way.
#[derive(Debug, thiserror::Error)]
pub enum CallerUnknown {
    /// No process owns the connection any more.
    #[error("no process owns the connection")]
    NoOwner,
    /// The OS check failed, or this OS has none yet.
    #[error(transparent)]
    Ipc(#[from] IpcError),
}

/// The OS's answer, through `eileen_supervisor::ipc`: the connection's owner opened once and
/// checked against the registry's jobs. Where a check is `Unsupported` no hook is taken.
#[derive(Debug, Clone)]
pub struct OsCallers(pub Jobs);

impl Callers for OsCallers {
    fn facts(
        &self,
        local: SocketAddrV4,
        peer: SocketAddrV4,
        accepted: Moment,
    ) -> Result<PeerFacts, CallerUnknown> {
        let pid = tcp_client_pid(local, peer)?.ok_or(CallerUnknown::NoOwner)?;
        Ok(Peer::open(pid, accepted)?.facts(&self.0)?)
    }
}

/// The loopback server as a component: it claims [`EffectFamily::Hook`].
pub struct Loopback {
    listener: StdListener,
    sessions: Sessions,
    callers: Arc<dyn Callers>,
    probe: Arc<dyn PathProbe>,
    files: Arc<dyn GitFiles>,
    limits: Limits,
}

impl std::fmt::Debug for Loopback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loopback")
            .field("listener", &self.listener.local_addr().ok())
            .field("sessions", &self.sessions)
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl Loopback {
    /// A server on `listener` (from [`bind`]) checking hooks against `sessions` and callers
    /// through `callers`, and placing a worker's paths through `probe`. What stands in a
    /// repository's own files it reads from the disk.
    #[must_use]
    pub fn new(
        listener: StdListener,
        sessions: Sessions,
        callers: Arc<dyn Callers>,
        probe: Arc<dyn PathProbe>,
        limits: Limits,
    ) -> Self {
        Self { listener, sessions, callers, probe, files: Arc::new(OsFiles), limits }
    }
}

const ACCEPTS: &[EffectFamily] = &[EffectFamily::Hook];

impl Component for Loopback {
    fn name(&self) -> &'static str {
        NAME
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        ACCEPTS
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(self.run(ctx))
    }
}

/// What every connection's task shares.
struct Shared {
    sessions: Sessions,
    callers: Arc<dyn Callers>,
    probe: Arc<dyn PathProbe>,
    files: Arc<dyn GitFiles>,
    placing: Arc<Semaphore>,
    inputs: Box<dyn InputSink>,
    limits: Limits,
    waiting: Mutex<Waiting>,
}

/// The `PreToolUse` requests waiting for the core, by request number, with the session each
/// came from.
#[derive(Default)]
struct Waiting {
    next: u64,
    open: BTreeMap<u64, (WorkerSessionId, oneshot::Sender<HookDecision>)>,
    /// Set at the end: nothing waits from then on.
    closed: bool,
}

impl Loopback {
    async fn run(self, ctx: ComponentCtx) -> Result<(), ComponentError> {
        let ComponentCtx { inputs, mut effects, shutdown, .. } = ctx;
        let listener = TcpListener::from_std(self.listener).map_err(|error| ComponentError {
            component: NAME,
            message: format!("the loopback listener could not join the runtime: {error}"),
        })?;
        let shared = Arc::new(Shared {
            sessions: self.sessions,
            callers: self.callers,
            probe: self.probe,
            files: self.files,
            placing: Arc::new(Semaphore::new(self.limits.placing)),
            inputs,
            limits: self.limits,
            waiting: Mutex::default(),
        });
        let (stop, stopped) = watch::channel(false);
        let accept = eileen_rt::task::spawn(
            "loopback.accept",
            accept(listener, Arc::clone(&shared), stopped),
        );
        let waiting = shutdown.wait();
        tokio::pin!(waiting);
        loop {
            tokio::select! {
                () = &mut waiting => break,
                effect = effects.recv() => match effect {
                    Some(effect) => answer(&shared, effect.body),
                    None => break,
                },
            }
        }
        let _sent = stop.send(true);
        let _ended = accept.await;
        let mut waiting = shared.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.closed = true;
        waiting.open.clear();
        drop(waiting);
        Ok(())
    }
}

/// Hands the core's decision to the request waiting for it, when both name the same session.
fn answer(shared: &Shared, effect: Effect) {
    let Effect::Hook(session, HookReply::PreToolUse { request, decision }) = effect else {
        return;
    };
    let mut waiting = shared.waiting.lock().unwrap_or_else(PoisonError::into_inner);
    let waiter = match waiting.open.entry(request) {
        Entry::Occupied(entry) if entry.get().0 == session => Some(entry.remove().1),
        Entry::Occupied(_) => {
            // The request's own deadline denies it.
            tracing::warn!(ws_id = %session, request, "a hook decision named another session's request and was not delivered");
            None
        }
        Entry::Vacant(_) => None,
    };
    drop(waiting);
    if let Some(waiter) = waiter {
        // The connection may have given up already; its deadline answered it.
        let _sent = waiter.send(decision);
    }
}

/// Accepts connections until told to stop, then aborts every one still open.
async fn accept(listener: TcpListener, shared: Arc<Shared>, mut stopped: watch::Receiver<bool>) {
    let room = Arc::new(Semaphore::new(shared.limits.connections));
    let mut open: Vec<JoinHandle<()>> = Vec::new();
    loop {
        let conn = tokio::select! {
            _ = stopped.wait_for(|stop| *stop) => break,
            conn = accept_uninherited(|cx| listener.poll_accept(cx)) => conn,
        };
        let (mut conn, started) = match conn {
            Ok((conn, _)) => (conn, Started { moment: Moment::now(), at: Instant::now() }),
            Err(error) => {
                // Out of handles or buffers: wait rather than spin on the same error.
                tracing::warn!(%error, "the loopback endpoint could not accept a connection");
                tokio::select! {
                    _ = stopped.wait_for(|stop| *stop) => break,
                    () = tokio::time::sleep(ACCEPT_AGAIN) => continue,
                }
            }
        };
        open.retain(|task| !task.is_finished());
        let Ok(permit) = Arc::clone(&room).try_acquire_owned() else {
            tracing::debug!("the loopback endpoint is full; a connection was refused");
            let (status, body) = refuse(Status::Unavailable, "too many connections");
            let _sent =
                timeout(REFUSE_WITHIN, conn.write_all(&http::response(status, &body))).await;
            continue;
        };
        let shared = Arc::clone(&shared);
        open.push(eileen_rt::task::spawn("loopback.conn", async move {
            serve(conn, started, &shared).await;
            drop(permit);
        }));
    }
    for task in open {
        task.abort();
    }
}

/// When a connection was accepted: the moment its caller is checked against, and the instant
/// its deadlines count from.
#[derive(Clone, Copy)]
struct Started {
    moment: Moment,
    at: Instant,
}

impl Started {
    /// The instant `within` after the accept; one past the clock's range is taken as now, which
    /// refuses rather than waits forever.
    fn by(self, within: Duration) -> Instant {
        self.at.checked_add(within).unwrap_or(self.at)
    }
}

/// How long the accept loop waits after the OS refuses an accept.
const ACCEPT_AGAIN: Duration = Duration::from_millis(100);
/// How long the accept loop spends telling a connection past the limit so.
const REFUSE_WITHIN: Duration = Duration::from_millis(100);

/// Reads one request, answers it and closes the connection.
async fn serve(mut conn: TcpStream, started: Started, shared: &Shared) {
    let (status, body) = respond(&mut conn, started, shared).await;
    // A peer that never reads gives its slot back at this deadline.
    let _sent = timeout(shared.limits.read_within, async {
        conn.write_all(&http::response(status, &body)).await?;
        conn.shutdown().await
    })
    .await;
}

/// The answer to the request on `conn`.
async fn respond(conn: &mut TcpStream, started: Started, shared: &Shared) -> (Status, Vec<u8>) {
    let limits = shared.limits;
    let mut buf = Vec::with_capacity(1024);
    let head_by = started.by(limits.head_within.min(limits.read_within));
    let head = match timeout_at(head_by, read_head(conn, &mut buf)).await {
        Ok(Ok(head)) => head,
        Ok(Err(error)) => {
            if error == HttpError::TransferEncoding {
                // Every gating hook is blocked while a CLI frames its bodies this way.
                tracing::warn!("contract drift: a request with a transfer encoding was refused");
            }
            return refuse(error.status(), &error.to_string());
        }
        Err(_) => return refuse(Status::BadRequest, "the request did not arrive in time"),
    };
    let ((head, end), route) = match checked(conn, started.moment, head, shared).await {
        Ok(checked) => checked,
        Err(refusal) => return refusal,
    };
    let total = end.saturating_add(head.content_length);
    match timeout_at(started.by(limits.read_within), read_until(conn, &mut buf, total)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return refuse(error.status(), &error.to_string()),
        Err(_) => return refuse(Status::BadRequest, "the body did not arrive in time"),
    }
    let body = buf.get(end..total).unwrap_or_default();
    route_hook(route, body, started.by(limits.decide_within), shared).await
}

/// Reads until a whole head has arrived.
async fn read_head(conn: &mut TcpStream, buf: &mut Vec<u8>) -> Result<(Head, usize), HttpError> {
    loop {
        if let Some(head) = http::parse_head(buf)? {
            return Ok(head);
        }
        if read_more(conn, buf).await? == 0 {
            return Err(HttpError::Malformed("the connection closed mid-head"));
        }
    }
}

/// Reads until `buf` holds exactly `total` bytes; more is refused, since one connection carries
/// one request.
async fn read_until(
    conn: &mut TcpStream,
    buf: &mut Vec<u8>,
    total: usize,
) -> Result<(), HttpError> {
    while buf.len() < total {
        if read_more(conn, buf).await? == 0 {
            return Err(HttpError::Malformed("the connection closed mid-body"));
        }
    }
    if buf.len() > total {
        return Err(HttpError::Malformed("bytes after the request"));
    }
    Ok(())
}

async fn read_more(conn: &mut TcpStream, buf: &mut Vec<u8>) -> Result<usize, HttpError> {
    buf.reserve(16 * 1024);
    conn.read_buf(buf).await.map_err(|_| HttpError::Malformed("the read failed"))
}

type Checked = ((Head, usize), Hooked);

/// A checked hook's route, its session's role and what its paths are placed against.
type Hooked = (HookRoute, Role, Arc<Grounds>);

/// The route, the session header, the token and the caller, before any body is read.
async fn checked(
    conn: &TcpStream,
    accepted: Moment,
    (head, end): (Head, usize),
    shared: &Shared,
) -> Result<Checked, (Status, Vec<u8>)> {
    let local = conn.local_addr().ok();
    // A page in a browser can reach 127.0.0.1 under a name it controls; only this address is
    // the endpoint's own name.
    if local.map(|local| local.to_string()) != head.host {
        return Err(refuse(Status::BadRequest, "the host is not this endpoint"));
    }
    let Some(route) = hooks::route(&head.path) else {
        return Err(refuse(Status::NotFound, "no such endpoint"));
    };
    if head.method != Method::Post {
        return Err(refuse(Status::MethodNotAllowed, "hooks are posted"));
    }
    if head.session.as_deref() != Some(route.session.to_string().as_str()) {
        return Err(refuse(Status::Unauthorized, "the session header does not name the path's"));
    }
    let token = head.bearer.as_deref().unwrap_or_default();
    let Some((role, grounds)) = shared.sessions.hook_session(route.session, token) else {
        tracing::warn!(ws_id = %route.session, "a hook with a token its session does not hold");
        return Err(refuse(Status::Unauthorized, "not this session's token"));
    };
    let facts = match (local, conn.peer_addr()) {
        (Some(SocketAddr::V4(local)), Ok(SocketAddr::V4(peer))) => {
            let callers = Arc::clone(&shared.callers);
            let check = eileen_rt::task::spawn_blocking("loopback.caller", move || {
                callers.facts(local, peer, accepted)
            });
            match timeout(shared.limits.read_within, check).await {
                Ok(Ok(facts)) => facts.map_err(|error| error.to_string()),
                Ok(Err(_)) | Err(_) => Err("the caller check did not end in time".to_owned()),
            }
        }
        _ => Err("not an IPv4 loopback connection".to_owned()),
    };
    match facts
        .map(|facts| hook_caller(&facts, route.session).map_err(|refusal| refusal.to_string()))
    {
        Ok(Ok(())) => Ok(((head, end), (route, role, grounds))),
        Ok(Err(why)) | Err(why) => {
            tracing::warn!(ws_id = %route.session, %why, "a hook from a process outside its session's job");
            Err(refuse(Status::Forbidden, "the caller is not this session's"))
        }
    }
}

/// Answers a checked hook by its session's role.
async fn route_hook(
    (route, role, grounds): Hooked,
    body: &[u8],
    answer_by: Instant,
    shared: &Shared,
) -> (Status, Vec<u8>) {
    let parsed = match hooks::parse_body(route.event, 0, body) {
        Ok(parsed) => parsed,
        Err(error) => return refuse(Status::BadRequest, &error.to_string()),
    };
    match (role, parsed) {
        (_, Some(HookRequest::PermissionRequest { .. })) => {
            tracing::warn!(ws_id = %route.session, "contract drift: the CLI sent a PermissionRequest, which Eileen never asks for");
            (Status::Ok, hooks::tripwire_reply(DENY_PERMISSION))
        }
        (Role::Brain, Some(HookRequest::PreToolUse { tool_name, .. })) => {
            if tool_name.starts_with(BRAIN_TOOL_PREFIX) {
                (Status::Ok, hooks::pre_tool_use_reply(route.session, &HookDecision::None))
            } else {
                tracing::warn!(ws_id = %route.session, tool = ?tool_name, "contract drift: the brain called a tool it does not have");
                let deny = HookDecision::Deny { reason: DENY_BRAIN.to_owned() };
                (Status::Ok, hooks::pre_tool_use_reply(route.session, &deny))
            }
        }
        (Role::Brain, _) => {
            tracing::debug!(ws_id = %route.session, event = route.event.name(), "a brain hook, acknowledged");
            (Status::Ok, hooks::acknowledged())
        }
        (Role::Worker | Role::Librarian, Some(request @ HookRequest::PreToolUse { .. })) => {
            let decision = decide((route, grounds), (request, body), answer_by, shared).await;
            (Status::Ok, hooks::pre_tool_use_reply(route.session, &decision))
        }
        (Role::Worker | Role::Librarian, Some(request)) => {
            if let Err(full) = shared.inputs.send(envelope(Input::Hook(route.session, request))) {
                tracing::debug!(ws_id = %route.session, event = route.event.name(), %full, "a hook was dropped");
            }
            (Status::Ok, hooks::acknowledged())
        }
        (Role::Worker | Role::Librarian, None) => (Status::Ok, hooks::acknowledged()),
    }
}

/// Sends a worker's `PreToolUse`, read from `body`, to the core and waits for its decision, or
/// denies it.
async fn decide(
    (route, grounds): (HookRoute, Arc<Grounds>),
    (request, body): (HookRequest, &[u8]),
    answer_by: Instant,
    shared: &Shared,
) -> HookDecision {
    let HookRequest::PreToolUse { tool_name, tool_input, tool_use_id, urls, .. } = request else {
        return HookDecision::Deny { reason: DENY_LATE.to_owned() };
    };
    let cwd = (tool_name == SHELL).then(|| hooks::working_folder(body)).flatten();
    let call = Unplaced { tool: tool_name.clone(), input: tool_input.get().clone(), cwd };
    let Facts { paths, git } = match facts((route, grounds), call, answer_by, shared).await {
        Placing::Done(facts) => facts,
        Placing::Busy => return HookDecision::Deny { reason: DENY_BUSY.to_owned() },
        Placing::Late => return HookDecision::Deny { reason: DENY_LATE.to_owned() },
    };
    let Some((number, waiter)) = wait_for_core(route.session, shared) else {
        return HookDecision::Deny { reason: DENY_BUSY.to_owned() };
    };
    let request = HookRequest::PreToolUse {
        request: number,
        tool_name,
        tool_input,
        tool_use_id,
        paths,
        git,
        urls,
    };
    let decision = if shared.inputs.send(envelope(Input::Hook(route.session, request))).is_err() {
        HookDecision::Deny { reason: DENY_BUSY.to_owned() }
    } else {
        match timeout_at(answer_by, waiter).await {
            Ok(Ok(decision)) => decision,
            Ok(Err(_)) | Err(_) => HookDecision::Deny { reason: DENY_LATE.to_owned() },
        }
    };
    shared.waiting.lock().unwrap_or_else(PoisonError::into_inner).open.remove(&number);
    decision
}

/// A call whose paths are to be placed.
struct Unplaced {
    tool: String,
    input: Value,
    /// The folder that the CLI says a shell line starts in.
    cwd: Option<String>,
}

impl Unplaced {
    /// Its facts.
    fn facts(&self, grounds: &Grounds, until: &Until) -> Facts {
        let at = grounds.place();
        if self.tool != SHELL {
            let paths = tool_facts(&self.tool, &self.input, at, until, PROBE_CALL);
            return Facts { paths, git: Vec::new() };
        }
        let line = self.input.get("command").and_then(Value::as_str);
        let Some((line, cwd)) = line.zip(self.cwd.as_deref()) else { return Facts::default() };
        line_facts(line, cwd, at, (until, until), PROBE_CALL)
    }
}

/// How placing a call's paths ended.
enum Placing {
    Done(Facts),
    /// Other calls had every place, [`Limits::placing`] of them, until the answer's deadline.
    Busy,
    /// Placing had not ended by the answer's deadline.
    Late,
}

/// The facts of a worker's call, placed on the blocking pool, since every probe call can touch the
/// disk. At most [`Limits::placing`] run at once, the next waiting for the first that ends, and one
/// the answer stopped waiting for fails its next probe call or read, so none outlives its request
/// by more than one.
async fn facts(
    (route, grounds): (HookRoute, Arc<Grounds>),
    call: Unplaced,
    answer_by: Instant,
    shared: &Shared,
) -> Placing {
    if call.tool != SHELL && !takes_paths(&call.tool) {
        return Placing::Done(Facts::default());
    }
    let place = Arc::clone(&shared.placing).acquire_owned();
    let Ok(Ok(permit)) = timeout_at(answer_by, place).await else { return Placing::Busy };
    let until = Until {
        probe: Arc::clone(&shared.probe),
        files: Arc::clone(&shared.files),
        stop: Arc::new(AtomicBool::new(false)),
    };
    let _stop = Stop(Arc::clone(&until.stop));
    let placing = eileen_rt::task::spawn_blocking("loopback.paths", move || {
        let facts = call.facts(&grounds, &until);
        drop(permit);
        facts
    });
    if let Ok(Ok(facts)) = timeout_at(answer_by, placing).await {
        Placing::Done(facts)
    } else {
        tracing::warn!(ws_id = %route.session, "a tool call's paths were not placed in time");
        Placing::Late
    }
}

/// Sets its flag when dropped, so a placement stops once its request stops waiting for it.
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The server's probe and its reader of git's files, failing every call once `stop` is set.
struct Until {
    probe: Arc<dyn PathProbe>,
    files: Arc<dyn GitFiles>,
    stop: Arc<AtomicBool>,
}

impl Until {
    fn go(&self, call: &'static str) -> Result<(), PlatformError> {
        if self.stop.load(Ordering::Relaxed) {
            Err(PlatformError::DeadlineExceeded { call })
        } else {
            Ok(())
        }
    }

    fn git_files(&self) -> Result<&dyn GitFiles, NotRead> {
        self.go("git_files").map_err(|_| NotRead::Os(io::ErrorKind::TimedOut))?;
        Ok(&*self.files)
    }
}

impl GitFiles for Until {
    fn read(&self, path: &str, longest: usize) -> Result<Vec<u8>, NotRead> {
        self.git_files()?.read(path, longest)
    }

    fn names(&self, path: &str, most: usize) -> Result<Vec<String>, NotRead> {
        self.git_files()?.names(path, most)
    }

    fn is_ours(&self, path: &str) -> Result<bool, NotRead> {
        self.git_files()?.is_ours(path)
    }

    fn disk(&self, path: &str) -> Result<u64, NotRead> {
        self.git_files()?.disk(path)
    }
}

impl PathProbe for Until {
    fn full_path(&self, path: &str) -> Result<String, PlatformError> {
        self.go("full_path")?;
        self.probe.full_path(path)
    }

    fn final_path(&self, path: &str, deadline: Deadline) -> Result<FinalPath, PlatformError> {
        self.go("final_path")?;
        self.probe.final_path(path, deadline)
    }

    fn link_names(&self, path: &str, deadline: Deadline) -> Result<Vec<String>, PlatformError> {
        self.go("link_names")?;
        self.probe.link_names(path, deadline)
    }

    fn short_path(&self, path: &str, deadline: Deadline) -> Result<Option<String>, PlatformError> {
        self.go("short_path")?;
        self.probe.short_path(path, deadline)
    }

    fn share(
        &self,
        host: &str,
        share: &str,
        deadline: Deadline,
    ) -> Result<ShareKind, PlatformError> {
        self.go("share")?;
        self.probe.share(host, share, deadline)
    }

    fn shortcut_target(
        &self,
        path: &str,
        deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        self.go("shortcut_target")?;
        self.probe.shortcut_target(path, deadline)
    }

    fn handler(
        &self,
        extension: &str,
        deadline: Deadline,
    ) -> Result<Option<FileHandler>, PlatformError> {
        self.go("handler")?;
        self.probe.handler(extension, deadline)
    }
}

const PROBE_CALL: Deadline = Deadline::after(Duration::from_secs(1));

/// A number for one more `PreToolUse` and the end its decision arrives at, unless the server
/// is ending or too many already wait.
fn wait_for_core(
    session: WorkerSessionId,
    shared: &Shared,
) -> Option<(u64, oneshot::Receiver<HookDecision>)> {
    let mut waiting = shared.waiting.lock().unwrap_or_else(PoisonError::into_inner);
    if waiting.closed || waiting.open.len() >= shared.limits.pending {
        return None;
    }
    waiting.next = waiting.next.wrapping_add(1);
    let number = waiting.next;
    let (tell, waiter) = oneshot::channel();
    waiting.open.insert(number, (session, tell));
    drop(waiting);
    Some((number, waiter))
}

/// The tripwire's reason.
const DENY_PERMISSION: &str =
    "Eileen: permission requests are not used. Do not retry this call or work around it.";
/// The reason the brain's built-in tools are refused.
const DENY_BRAIN: &str =
    "Eileen: the brain has no built-in tools. Do not retry this call or work around it.";
/// The reason when the core is too busy to decide.
const DENY_BUSY: &str = "Eileen: too busy to check this call. Do not retry it or work around it.";
/// The reason when no decision came in time.
const DENY_LATE: &str =
    "Eileen: no decision in time for this call. Do not retry it or work around it.";

/// A refusal's status and body.
fn refuse(status: Status, why: &str) -> (Status, Vec<u8>) {
    (status, serde_json::json!({ "error": why }).to_string().into_bytes())
}

/// An input for the driver to stamp.
fn envelope(body: Input) -> Envelope<Input> {
    Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body }
}

#[cfg(test)]
mod tests;
