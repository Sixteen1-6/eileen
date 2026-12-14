//! The loopback server (BUILD.md sections 2.5, 2.12 and 3.3.8): the component that takes every
//! Claude session's hooks on 127.0.0.1 and claims the core's `Hook` effects.
//!
//! - **One request per connection**, read within [`Limits::read_within`] and answered with
//!   `Connection: close`; at most [`Limits::connections`] at once.
//! - **Checks, in order, before the body is read.** A hook route
//!   (`/v1/hooks/claude/<ws_id>/<event>`) and `POST`; an `X-Eileen-Session` header naming the
//!   path's session; the bearer token that session was registered with (which gives its role);
//!   and the calling process, which must be inside that session's own job. Any other path is
//!   404. Every refusal is a 4xx, which blocks a gating hook (`onFailure: "block"`).
//! - **Routed by role.** A worker's or the librarian's hooks reach the core as `Input::Hook`; a
//!   `PreToolUse` waits up to [`Limits::decide_within`] for the core's `HookReply` and is denied
//!   when none comes, when the core's queue is full or when too many are waiting. A brain
//!   instance's hooks never reach the core: its `PreToolUse` gets no decision for an
//!   `mcp__eileen__` tool and `deny` for any other, logged as a contract drift. A
//!   `PermissionRequest` from any session gets the tripwire's `deny`, logged the same way.
//! - **Never `allow`.** The guard's replies can only be no decision, `ask` or `deny`
//!   ([`super::hooks::pre_tool_use_reply`]).
//! - **End.** The server stops accepting at shutdown or when its effect queue closes and
//!   aborts every connection still open, so a hook still waiting gets no answer and the CLI
//!   blocks its call.

use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::net::{SocketAddr, SocketAddrV4, TcpListener as StdListener};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eileen_contracts::core_io::{Effect, EffectFamily, Input};
use eileen_contracts::harness::{HookDecision, HookReply, HookRequest};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, InputSink};
use eileen_supervisor::ipc::{IpcError, Jobs, Moment, Peer, PeerFacts, tcp_client_pid};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, oneshot, watch};
use tokio::task::JoinHandle;

use super::hooks::{self, HookRoute};
use super::http::{self, Head, HttpError, Method, Status};
use crate::sessions::{Role, Sessions, hook_caller};

/// The name the server runs under, and claims `Hook` with.
pub const NAME: &str = "loopback";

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
    /// How long a connection has to send its whole request.
    pub read_within: Duration,
    /// How long a worker's `PreToolUse` waits for the core's decision. Below the hook's own
    /// 10 s timeout, so the CLI reads Eileen's `deny`, not its own timeout.
    pub decide_within: Duration,
    /// The most connections served at once.
    pub connections: usize,
    /// The most `PreToolUse` requests waiting for the core at once.
    pub pending: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            read_within: Duration::from_secs(5),
            decide_within: Duration::from_secs(9),
            connections: 64,
            pending: 256,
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
/// checked against the registry's jobs. Off Windows every check is `Unsupported`, so no hook is
/// taken there until WP10.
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
    /// through `callers`.
    #[must_use]
    pub fn new(
        listener: StdListener,
        sessions: Sessions,
        callers: Arc<dyn Callers>,
        limits: Limits,
    ) -> Self {
        Self { listener, sessions, callers, limits }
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
    inputs: Box<dyn InputSink>,
    limits: Limits,
    waiting: Mutex<Waiting>,
}

/// The `PreToolUse` requests waiting for the core, by request number.
#[derive(Default)]
struct Waiting {
    next: u64,
    open: BTreeMap<u64, oneshot::Sender<HookDecision>>,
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

/// Hands the core's decision to the request waiting for it.
fn answer(shared: &Shared, effect: Effect) {
    let Effect::Hook(_, HookReply::PreToolUse { request, decision }) = effect else {
        return;
    };
    let waiter =
        shared.waiting.lock().unwrap_or_else(PoisonError::into_inner).open.remove(&request);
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
        let permit = tokio::select! {
            _ = stopped.wait_for(|stop| *stop) => break,
            permit = Arc::clone(&room).acquire_owned() => match permit {
                Ok(permit) => permit,
                Err(_) => break,
            },
        };
        let (conn, accepted) = tokio::select! {
            _ = stopped.wait_for(|stop| *stop) => break,
            conn = listener.accept() => match conn {
                Ok((conn, _)) => (conn, Moment::now()),
                Err(error) => {
                    tracing::warn!(%error, "the loopback endpoint could not accept a connection");
                    continue;
                }
            },
        };
        open.retain(|task| !task.is_finished());
        let shared = Arc::clone(&shared);
        open.push(eileen_rt::task::spawn("loopback.conn", async move {
            serve(conn, accepted, &shared).await;
            drop(permit);
        }));
    }
    for task in open {
        task.abort();
    }
}

/// Reads one request, answers it and closes the connection.
async fn serve(mut conn: TcpStream, accepted: Moment, shared: &Shared) {
    let (status, body) = respond(&mut conn, accepted, shared).await;
    let _sent = conn.write_all(&http::response(status, &body)).await;
    let _closed = conn.shutdown().await;
}

/// The answer to the request on `conn`.
async fn respond(conn: &mut TcpStream, accepted: Moment, shared: &Shared) -> (Status, Vec<u8>) {
    let read_within = shared.limits.read_within;
    let mut buf = Vec::with_capacity(1024);
    let head = match tokio::time::timeout(read_within, read_head(conn, &mut buf)).await {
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
    let ((head, end), route) = match checked(conn, accepted, head, shared) {
        Ok(checked) => checked,
        Err(refusal) => return refusal,
    };
    let total = end.saturating_add(head.content_length);
    match tokio::time::timeout(read_within, read_until(conn, &mut buf, total)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return refuse(error.status(), &error.to_string()),
        Err(_) => return refuse(Status::BadRequest, "the body did not arrive in time"),
    }
    let body = buf.get(end..total).unwrap_or_default();
    route_hook(route, body, shared).await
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

type Checked = ((Head, usize), (HookRoute, Role));

/// The route, the session header, the token and the caller, before any body is read.
fn checked(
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
    let Some(role) = shared.sessions.hook_role(route.session, token) else {
        tracing::warn!(ws_id = %route.session, "a hook with a token its session does not hold");
        return Err(refuse(Status::Unauthorized, "not this session's token"));
    };
    let facts = match (local, conn.peer_addr()) {
        (Some(SocketAddr::V4(local)), Ok(SocketAddr::V4(peer))) => {
            shared.callers.facts(local, peer, accepted).map_err(|error| error.to_string())
        }
        _ => Err("not an IPv4 loopback connection".to_owned()),
    };
    match facts
        .map(|facts| hook_caller(&facts, route.session).map_err(|refusal| refusal.to_string()))
    {
        Ok(Ok(())) => Ok(((head, end), (route, role))),
        Ok(Err(why)) | Err(why) => {
            tracing::warn!(ws_id = %route.session, %why, "a hook from a process outside its session's job");
            Err(refuse(Status::Forbidden, "the caller is not this session's"))
        }
    }
}

/// Answers a checked hook by its session's role.
async fn route_hook(
    (route, role): (HookRoute, Role),
    body: &[u8],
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
                (Status::Ok, hooks::pre_tool_use_reply(&HookDecision::None))
            } else {
                tracing::warn!(ws_id = %route.session, tool = %tool_name, "contract drift: the brain called a tool it does not have");
                let deny = HookDecision::Deny { reason: DENY_BRAIN.to_owned() };
                (Status::Ok, hooks::pre_tool_use_reply(&deny))
            }
        }
        (Role::Brain, _) => {
            tracing::debug!(ws_id = %route.session, event = route.event.name(), "a brain hook, acknowledged");
            (Status::Ok, hooks::acknowledged())
        }
        (Role::Worker | Role::Librarian, Some(request @ HookRequest::PreToolUse { .. })) => {
            let decision = decide(route, request, shared).await;
            (Status::Ok, hooks::pre_tool_use_reply(&decision))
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

/// Sends a worker's `PreToolUse` to the core and waits for its decision, or denies it.
async fn decide(route: HookRoute, request: HookRequest, shared: &Shared) -> HookDecision {
    let HookRequest::PreToolUse { tool_name, tool_input, tool_use_id, paths, git, urls, .. } =
        request
    else {
        return HookDecision::Deny { reason: DENY_LATE.to_owned() };
    };
    let Some((number, waiter)) = wait_for_core(shared) else {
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
        match tokio::time::timeout(shared.limits.decide_within, waiter).await {
            Ok(Ok(decision)) => decision,
            Ok(Err(_)) | Err(_) => HookDecision::Deny { reason: DENY_LATE.to_owned() },
        }
    };
    shared.waiting.lock().unwrap_or_else(PoisonError::into_inner).open.remove(&number);
    decision
}

/// A number for one more `PreToolUse` and the end its decision arrives at, unless the server
/// is ending or too many already wait.
fn wait_for_core(shared: &Shared) -> Option<(u64, oneshot::Receiver<HookDecision>)> {
    let mut waiting = shared.waiting.lock().unwrap_or_else(PoisonError::into_inner);
    if waiting.closed || waiting.open.len() >= shared.limits.pending {
        return None;
    }
    waiting.next = waiting.next.wrapping_add(1);
    let number = waiting.next;
    let (tell, waiter) = oneshot::channel();
    waiting.open.insert(number, tell);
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
