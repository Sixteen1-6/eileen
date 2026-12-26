//! The loopback server over real loopback connections, with the session registry, a fake
//! caller check, and the core's ends played by the test: each refusal, each role's routes, the
//! core's decision and its absence, and the end.

use std::collections::BTreeMap;
use std::future::Future;
use std::net::SocketAddrV4;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::core_io::{Effect, Input, PathAccess, PathClass, ShimRole};
use eileen_contracts::harness::{HookDecision, HookReply, HookRequest};
use eileen_contracts::ids::{Envelope, MonoTime, SessionId, TraceCtx, WallTime, WorkerSessionId};
use eileen_contracts::ports::{
    Backpressure, Component, ComponentCtx, ComponentError, EffectSource, InputSink,
};
use eileen_platform::{
    Deadline, FakePathProbe, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind,
};
use eileen_rt::channel::{self, Receiver, Sender};
use eileen_supervisor::ipc::{IpcError, JobKey, Moment, PeerFacts};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::{CallerUnknown, Callers, Limits, Loopback, bind};
use crate::driver::Shutdown;
use crate::paths::place::Grounds;
use crate::paths::{PathForm, PathScope};
use crate::sessions::{RandomFailed, Sessions, TOKEN_BYTES, TokenSource};

/// Every test session works in `C:\job`.
fn grounds() -> Grounds {
    let scope = PathScope {
        job_folders: vec![r"C:\job".to_owned()],
        data_dirs: vec![r"C:\data".to_owned()],
        ..PathScope::default()
    };
    let cwd = r"C:\job".to_owned();
    Grounds { form: PathForm::Windows, cwd, env: BTreeMap::new(), scope }
}

/// A probe whose every call notes it was asked, then waits until the test lets it go, or 30
/// seconds.
#[derive(Default)]
struct Stuck {
    released: Mutex<bool>,
    wake: std::sync::Condvar,
    asked: AtomicBool,
}

/// Lets a [`Stuck`] probe go when dropped.
struct Release(Arc<Stuck>);

impl Drop for Release {
    fn drop(&mut self) {
        *self.0.released.lock().unwrap() = true;
        self.0.wake.notify_all();
    }
}

impl Stuck {
    fn new() -> (Release, Arc<Self>) {
        let stuck = Arc::new(Self::default());
        (Release(Arc::clone(&stuck)), stuck)
    }

    fn wait(&self) -> Result<(), PlatformError> {
        self.asked.store(true, Ordering::Relaxed);
        drop(self.wake.wait_timeout_while(self.released.lock().unwrap(), PATIENCE, |go| !*go));
        Err(PlatformError::DeadlineExceeded { call: "stuck" })
    }
}

impl PathProbe for Stuck {
    fn full_path(&self, _path: &str) -> Result<String, PlatformError> {
        self.wait().map(|()| String::new())
    }

    fn final_path(&self, _path: &str, _deadline: Deadline) -> Result<FinalPath, PlatformError> {
        self.wait().map(|()| FinalPath { existing: String::new(), missing: Vec::new() })
    }

    fn link_names(&self, _path: &str, _deadline: Deadline) -> Result<Vec<String>, PlatformError> {
        self.wait().map(|()| Vec::new())
    }

    fn short_path(
        &self,
        _path: &str,
        _deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        self.wait().map(|()| None)
    }

    fn share(
        &self,
        _host: &str,
        _share: &str,
        _deadline: Deadline,
    ) -> Result<ShareKind, PlatformError> {
        self.wait().map(|()| ShareKind::NotThisMachine)
    }

    fn shortcut_target(
        &self,
        _path: &str,
        _deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        self.wait().map(|()| None)
    }

    fn handler(
        &self,
        _extension: &str,
        _deadline: Deadline,
    ) -> Result<Option<FileHandler>, PlatformError> {
        self.wait().map(|()| None)
    }
}

/// Long enough for anything the server owes a test over loopback.
const PATIENCE: Duration = Duration::from_secs(30);

/// The bodies the CLI posted in WP3's approval contract test.
const RECORDED: &str =
    include_str!("../../../../../docs/research/fixtures/wp3-approval/hooks.json");

fn recorded_body(name: &str) -> String {
    let all: Value = serde_json::from_str(RECORDED).unwrap();
    all[name]["body"].to_string()
}

fn ws(n: u128) -> WorkerSessionId {
    WorkerSessionId::from_parts(1_790_000_000_000, n)
}

/// Each token's bytes are the next counter value.
#[derive(Default)]
struct Counter(AtomicU8);

impl TokenSource for Counter {
    fn fill(&self, bytes: &mut [u8; TOKEN_BYTES]) -> Result<(), RandomFailed> {
        bytes.fill(self.0.fetch_add(1, Ordering::Relaxed));
        Ok(())
    }
}

/// The caller check, answering what the test sets.
#[derive(Default)]
struct FakeCallers(Mutex<Option<PeerFacts>>);

impl Callers for FakeCallers {
    fn facts(
        &self,
        local: SocketAddrV4,
        peer: SocketAddrV4,
        _accepted: Moment,
    ) -> Result<PeerFacts, CallerUnknown> {
        assert!(local.ip().is_loopback() && peer.ip().is_loopback(), "only loopback");
        self.0.lock().unwrap().clone().ok_or(CallerUnknown::Ipc(IpcError::Unsupported))
    }
}

/// The core's input queue: bounded, or always full.
struct Inputs(Option<Sender<Envelope<Input>>>);

impl InputSink for Inputs {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        match &self.0 {
            Some(sender) => sender.try_send(input).map_err(|_| Backpressure { capacity: 8 }),
            None => Err(Backpressure { capacity: 0 }),
        }
    }
}

struct Queue(Receiver<Envelope<Effect>>);

impl EffectSource for Queue {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(self.0.recv())
    }
}

/// A running server with the core's ends.
struct Rig {
    port: u16,
    sessions: Sessions,
    callers: Arc<FakeCallers>,
    inputs: Receiver<Envelope<Input>>,
    effects: Sender<Envelope<Effect>>,
    shutdown: Shutdown,
    task: JoinHandle<Result<(), ComponentError>>,
}

fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

fn rig_with(limits: Limits, full: bool) -> Rig {
    rig_probing(limits, full, Arc::new(FakePathProbe::default()))
}

fn rig_probing(limits: Limits, full: bool, probe: Arc<dyn PathProbe>) -> Rig {
    let listener = bind().unwrap();
    let port = listener.local_addr().unwrap().port();
    let sessions = Sessions::new(port, "pipe".to_owned(), Arc::new(Counter::default()));
    let callers = Arc::new(FakeCallers::default());
    let (input_tx, inputs) = channel::bounded("test.loopback.inputs", nz(8));
    let (effects, effect_rx) = channel::bounded("test.loopback.effects", nz(8));
    let shutdown = Shutdown::new();
    let checker: Arc<dyn Callers> = Arc::<FakeCallers>::clone(&callers);
    let server = Loopback::new(listener, sessions.clone(), checker, probe, limits);
    let ctx = ComponentCtx {
        inputs: Box::new(Inputs((!full).then_some(input_tx))),
        effects: Box::new(Queue(effect_rx)),
        data_dir: PathBuf::from("data"),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(shutdown.clone()),
    };
    let task = eileen_rt::task::spawn("test.loopback", Box::new(server).start(ctx));
    Rig { port, sessions, callers, inputs, effects, shutdown, task }
}

fn rig() -> Rig {
    rig_with(Limits::default(), false)
}

impl Rig {
    /// Opens `session` under `role`, with the caller inside its own job; returns its token.
    fn open(&self, session: WorkerSessionId, role: ShimRole) -> String {
        self.open_on(session, role, grounds())
    }

    /// As [`Self::open`], with the session's own `grounds`.
    fn open_on(&self, session: WorkerSessionId, role: ShimRole, grounds: Grounds) -> String {
        let (hook, _) = self.sessions.open(session, role, grounds).unwrap();
        *self.callers.0.lock().unwrap() =
            Some(PeerFacts { image: None, jobs: vec![JobKey::Session(session)], in_any_job: true });
        hook.token.expose().to_owned()
    }

    /// Sends `request` as written, leaving the answer to read.
    async fn post(&self, request: &[u8]) -> TcpStream {
        let mut conn = TcpStream::connect(("127.0.0.1", self.port)).await.unwrap();
        conn.write_all(request).await.unwrap();
        conn
    }

    /// Sends `request` as written and reads the whole answer.
    async fn send(&self, request: &[u8]) -> (u16, Value) {
        answer(self.post(request).await).await
    }

    /// Posts `body` as `session`'s `event` hook with `token`, as the CLI does.
    async fn hook(
        &self,
        session: WorkerSessionId,
        event: &str,
        token: &str,
        body: &str,
    ) -> (u16, Value) {
        let request = hook_request(self.port, session, event, token, &session.to_string(), body);
        self.send(&request).await
    }

    async fn next_input(&mut self) -> Input {
        timeout(PATIENCE, self.inputs.recv()).await.unwrap().unwrap().body
    }

    fn no_input(&mut self) {
        assert!(self.inputs.try_recv().is_err(), "nothing reached the core");
    }
}

fn hook_request(
    port: u16,
    session: WorkerSessionId,
    event: &str,
    token: &str,
    header: &str,
    body: &str,
) -> Vec<u8> {
    format!(
        "POST /v1/hooks/claude/{session}/{event} HTTP/1.1\r\nAccept: application/json\r\n\
         Content-Type: application/json\r\nAuthorization: Bearer {token}\r\n\
         X-Eileen-Session: {header}\r\nUser-Agent: axios/1.15.2\r\nContent-Length: {}\r\n\
         Host: 127.0.0.1:{port}\r\nConnection: keep-alive\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// The status and body of the whole answer on `conn`.
async fn answer(mut conn: TcpStream) -> (u16, Value) {
    let mut answer = Vec::new();
    timeout(PATIENCE, conn.read_to_end(&mut answer)).await.unwrap().unwrap();
    let text = String::from_utf8(answer).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let code = head.get(9..12).unwrap().parse().unwrap();
    (code, serde_json::from_str(body).unwrap())
}

fn decision(reply: &Value) -> Option<&str> {
    reply.pointer("/hookSpecificOutput/permissionDecision").and_then(Value::as_str)
}

fn effect(body: Effect) -> Envelope<Effect> {
    Envelope { seq: 1, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body }
}

#[tokio::test]
async fn a_worker_s_pre_tool_use_waits_for_the_core_s_decision() {
    let mut rig = rig();
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let body = recorded_body("pre_tool_use_ask");
    let conn = rig
        .post(&hook_request(rig.port, ws(1), "pre-tool-use", &token, &ws(1).to_string(), &body))
        .await;
    let Input::Hook(session, HookRequest::PreToolUse { request, tool_name, .. }) =
        rig.next_input().await
    else {
        panic!("a PreToolUse for the core");
    };
    assert_eq!((session, tool_name.as_str()), (ws(1), "Bash"));
    let reason = "Eileen: tier 2, asking the user".to_owned();
    let ask = HookDecision::Ask { reason, words: Some("Eileen: for you".to_owned()) };
    let reply = HookReply::PreToolUse { request, decision: ask };
    rig.effects.send(effect(Effect::Hook(ws(1), reply))).await.unwrap();
    let (code, reply) = answer(conn).await;
    assert_eq!(code, 200);
    assert_eq!(decision(&reply), Some("ask"), "the core's decision, as the CLI reads it");
    let words = reply.pointer("/hookSpecificOutput/additionalContext").and_then(Value::as_str);
    assert_eq!(words, Some("Eileen: for you"), "with its words for the model");
}

#[tokio::test]
async fn a_worker_s_pre_tool_use_with_no_decision_in_time_is_denied() {
    let limits = Limits { decide_within: Duration::ZERO, ..Limits::default() };
    let mut rig = rig_with(limits, false);
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let (code, reply) =
        rig.hook(ws(1), "pre-tool-use", &token, &recorded_body("pre_tool_use_ask")).await;
    assert_eq!((code, decision(&reply)), (200, Some("deny")));
    assert!(matches!(rig.next_input().await, Input::Hook(_, HookRequest::PreToolUse { .. })));
}

#[tokio::test]
async fn a_full_core_queue_denies_a_pre_tool_use() {
    let rig = rig_with(Limits::default(), true);
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let (code, reply) =
        rig.hook(ws(1), "pre-tool-use", &token, &recorded_body("pre_tool_use_ask")).await;
    assert_eq!((code, decision(&reply)), (200, Some("deny")));
}

#[tokio::test]
async fn a_worker_s_other_hooks_reach_the_core_and_are_acknowledged() {
    let mut rig = rig();
    let token = rig.open(ws(1), ShimRole::Librarian);
    let (code, reply) = rig.hook(ws(1), "stop", &token, &recorded_body("stop")).await;
    assert_eq!((code, reply), (200, json!({})));
    assert!(
        matches!(rig.next_input().await, Input::Hook(session, HookRequest::Stop { .. }) if session == ws(1))
    );
    let (code, _) = rig.hook(ws(1), "post-tool-use", &token, &recorded_body("post_tool_use")).await;
    assert_eq!(code, 200);
    rig.no_input();
}

#[tokio::test]
async fn the_brain_s_hooks_are_answered_by_the_endpoint_alone() {
    let mut rig = rig();
    let token = rig.open(ws(1), ShimRole::Brain);
    let mut body: Value = serde_json::from_str(&recorded_body("pre_tool_use_ask")).unwrap();
    body["tool_name"] = json!("mcp__eileen__speak");
    let (code, reply) = rig.hook(ws(1), "pre-tool-use", &token, &body.to_string()).await;
    assert_eq!((code, reply), (200, json!({})), "no decision for Eileen's own tools");
    let (code, reply) =
        rig.hook(ws(1), "pre-tool-use", &token, &recorded_body("pre_tool_use_ask")).await;
    assert_eq!((code, decision(&reply)), (200, Some("deny")), "the brain has no Bash");
    let (code, reply) = rig.hook(ws(1), "stop", &token, &recorded_body("stop")).await;
    assert_eq!((code, reply), (200, json!({})));
    rig.no_input();
}

#[tokio::test]
async fn a_permission_request_from_any_session_trips_the_wire() {
    let mut rig = rig();
    for (n, role) in [(1, ShimRole::Worker(ws(1))), (2, ShimRole::Brain)] {
        let token = rig.open(ws(n), role);
        let (code, reply) = rig
            .hook(ws(n), "permission-request", &token, &recorded_body("permission_request"))
            .await;
        assert_eq!(code, 200);
        assert_eq!(reply.pointer("/hookSpecificOutput/decision/behavior"), Some(&json!("deny")));
    }
    rig.no_input();
}

#[tokio::test]
async fn every_check_before_the_body_refuses_and_nothing_reaches_the_core() {
    let mut rig = rig();
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let other = {
        let (hook, _) =
            rig.sessions.open(ws(2), ShimRole::Worker(ws(2)), Grounds::default()).unwrap();
        hook.token.expose().to_owned()
    };
    let body = recorded_body("pre_tool_use_ask");
    let port = rig.port;
    let cases: Vec<(Vec<u8>, u16, &str)> = vec![
        (
            hook_request(port, ws(1), "pre-tool-use", &other, &ws(1).to_string(), &body),
            401,
            "another session's token",
        ),
        (
            hook_request(port, ws(1), "pre-tool-use", "00", &ws(1).to_string(), &body),
            401,
            "a wrong token",
        ),
        (
            hook_request(port, ws(1), "pre-tool-use", &token, &ws(2).to_string(), &body),
            401,
            "a header naming another session",
        ),
        (
            hook_request(port, ws(3), "pre-tool-use", &token, &ws(3).to_string(), &body),
            401,
            "a session never opened",
        ),
        (
            hook_request(
                port.wrapping_add(1),
                ws(1),
                "pre-tool-use",
                &token,
                &ws(1).to_string(),
                &body,
            ),
            400,
            "another host",
        ),
        (
            format!(
                "POST /v1/state HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\n\r\n"
            )
            .into_bytes(),
            404,
            "no such endpoint",
        ),
        (
            format!(
                "GET /v1/hooks/claude/{}/stop HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n",
                ws(1)
            )
            .into_bytes(),
            405,
            "a GET",
        ),
        (b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(), 501, "chunked"),
    ];
    for (request, expected, why) in cases {
        assert_eq!(rig.send(&request).await.0, expected, "{why}");
    }
    rig.no_input();
}

#[tokio::test]
async fn a_caller_outside_the_session_s_job_is_refused() {
    let mut rig = rig();
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let body = recorded_body("pre_tool_use_ask");

    *rig.callers.0.lock().unwrap() =
        Some(PeerFacts { image: None, jobs: vec![JobKey::Session(ws(2))], in_any_job: true });
    assert_eq!(
        rig.hook(ws(1), "pre-tool-use", &token, &body).await.0,
        403,
        "a worker in another job"
    );
    *rig.callers.0.lock().unwrap() = None;
    assert_eq!(
        rig.hook(ws(1), "pre-tool-use", &token, &body).await.0,
        403,
        "a caller that cannot be checked"
    );

    rig.no_input();
}

#[tokio::test]
async fn a_closed_or_reopened_session_s_old_token_is_refused() {
    let mut rig = rig();
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let body = recorded_body("pre_tool_use_ask");
    rig.sessions.close(ws(1));
    assert_eq!(rig.hook(ws(1), "pre-tool-use", &token, &body).await.0, 401, "a closed session");
    let fresh = rig.open(ws(1), ShimRole::Worker(ws(1)));
    assert_ne!(fresh, token);
    assert_eq!(
        rig.hook(ws(1), "pre-tool-use", &token, &body).await.0,
        401,
        "the old token after a reopen"
    );
    rig.no_input();
}

#[tokio::test]
async fn a_bad_body_after_good_checks_is_refused() {
    let mut rig = rig();
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    assert_eq!(rig.hook(ws(1), "pre-tool-use", &token, "{}").await.0, 400, "no event name");
    assert_eq!(
        rig.hook(ws(1), "stop", &token, &recorded_body("pre_tool_use_ask")).await.0,
        400,
        "another event's body"
    );
    let mut extra =
        hook_request(rig.port, ws(1), "stop", &token, &ws(1).to_string(), &recorded_body("stop"));
    extra.extend_from_slice(b"GET / HTTP/1.1\r\n\r\n");
    assert_eq!(rig.send(&extra).await.0, 400, "a second request on the connection");
    rig.no_input();
}

#[tokio::test]
async fn the_server_ends_at_shutdown_and_closes_a_waiting_hook() {
    let mut rig = rig();
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let mut conn = TcpStream::connect(("127.0.0.1", rig.port)).await.unwrap();
    let request = hook_request(
        rig.port,
        ws(1),
        "pre-tool-use",
        &token,
        &ws(1).to_string(),
        &recorded_body("pre_tool_use_ask"),
    );
    conn.write_all(&request).await.unwrap();
    assert!(matches!(rig.next_input().await, Input::Hook(_, HookRequest::PreToolUse { .. })));
    rig.shutdown.trigger();
    assert!(timeout(PATIENCE, rig.task).await.unwrap().unwrap().is_ok(), "the server ended");
    let mut answer = Vec::new();
    let _read = timeout(PATIENCE, conn.read_to_end(&mut answer)).await.unwrap();
    assert!(answer.is_empty(), "no answer, so the CLI blocks the call");
}

#[tokio::test]
async fn the_checks_refuse_before_any_body_arrives() {
    let mut rig = rig();
    let _token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let head = format!(
        "POST /v1/hooks/claude/{}/pre-tool-use HTTP/1.1\r\nAuthorization: Bearer 00\r\n\
         X-Eileen-Session: {}\r\nContent-Length: 8388608\r\nHost: 127.0.0.1:{}\r\n\r\n",
        ws(1),
        ws(1),
        rig.port
    );
    // No body follows: a server that read it first would answer only at its read deadline.
    let (code, reply) = rig.send(head.as_bytes()).await;
    assert_eq!((code, reply), (401, json!({ "error": "not this session's token" })));
    rig.no_input();
}

#[tokio::test]
async fn a_head_that_has_not_arrived_by_its_deadline_is_refused() {
    let limits = Limits { head_within: Duration::ZERO, ..Limits::default() };
    let mut rig = rig_with(limits, false);
    let (code, reply) = rig.send(b"POST /v1/hooks/claude/").await;
    assert_eq!((code, reply), (400, json!({ "error": "the request did not arrive in time" })));
    rig.no_input();
}

#[tokio::test]
async fn a_connection_past_the_limit_is_answered_at_once() {
    let limits = Limits { connections: 1, ..Limits::default() };
    let rig = rig_with(limits, false);
    let held = rig.post(b"POST /v1/hooks/claude/").await;
    let (code, reply) = rig.send(b"").await;
    assert_eq!((code, reply), (503, json!({ "error": "too many connections" })));
    drop(held);
}

#[tokio::test]
async fn too_many_waiting_hooks_deny_the_next() {
    let limits = Limits { pending: 0, ..Limits::default() };
    let mut rig = rig_with(limits, false);
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let (code, reply) =
        rig.hook(ws(1), "pre-tool-use", &token, &recorded_body("pre_tool_use_ask")).await;
    assert_eq!((code, decision(&reply)), (200, Some("deny")));
    rig.no_input();
}

/// The request number and session of the next `PreToolUse` the core gets.
async fn next_pre_tool_use(rig: &mut Rig) -> (WorkerSessionId, u64) {
    let Input::Hook(session, HookRequest::PreToolUse { request, .. }) = rig.next_input().await
    else {
        panic!("a PreToolUse for the core");
    };
    (session, request)
}

#[tokio::test]
async fn two_waiting_hooks_each_get_their_own_decision() {
    let mut rig = rig();
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let body = recorded_body("pre_tool_use_ask");
    let request = hook_request(rig.port, ws(1), "pre-tool-use", &token, &ws(1).to_string(), &body);
    let first = rig.post(&request).await;
    let (_, first_number) = next_pre_tool_use(&mut rig).await;
    let second = rig.post(&request).await;
    let (_, second_number) = next_pre_tool_use(&mut rig).await;
    assert_ne!(first_number, second_number);
    for (number, decision) in [
        (second_number, HookDecision::Deny { reason: "Eileen: second".to_owned() }),
        (first_number, HookDecision::Ask { reason: "Eileen: first".to_owned(), words: None }),
    ] {
        let reply = HookReply::PreToolUse { request: number, decision };
        rig.effects.send(effect(Effect::Hook(ws(1), reply))).await.unwrap();
    }
    let (_, first) = answer(first).await;
    let (_, second) = answer(second).await;
    assert_eq!(decision(&first), Some("ask"));
    assert_eq!(decision(&second), Some("deny"));
}

#[tokio::test]
async fn a_decision_naming_another_session_does_not_answer_the_hook() {
    let mut rig = rig();
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let body = recorded_body("pre_tool_use_ask");
    let conn = rig
        .post(&hook_request(rig.port, ws(1), "pre-tool-use", &token, &ws(1).to_string(), &body))
        .await;
    let (_, number) = next_pre_tool_use(&mut rig).await;
    let ask = |reason: &str| HookReply::PreToolUse {
        request: number,
        decision: HookDecision::Ask { reason: reason.to_owned(), words: None },
    };
    rig.effects.send(effect(Effect::Hook(ws(2), ask("Eileen: wrong session")))).await.unwrap();
    rig.effects.send(effect(Effect::Hook(ws(1), ask("Eileen: right session")))).await.unwrap();
    let (_, reply) = answer(conn).await;
    assert_eq!(
        reply.pointer("/hookSpecificOutput/permissionDecisionReason"),
        Some(&json!("Eileen: right session"))
    );
}

/// The recorded `PreToolUse` body, as a `Read` of `file_path`.
fn read_body(file_path: &str) -> String {
    let mut body: Value = serde_json::from_str(&recorded_body("pre_tool_use_ask")).unwrap();
    body["tool_name"] = json!("Read");
    body["tool_input"] = json!({ "file_path": file_path });
    body.to_string()
}

/// A probe in which every path exists as written and no folder is a git directory.
fn plain_probe(folders: &[&str]) -> Arc<dyn PathProbe> {
    let probe = FakePathProbe::default();
    for folder in folders {
        let head = format!(r"{folder}\HEAD");
        // A drive's own final path keeps its root separator.
        let existing =
            if folder.ends_with(':') { format!(r"{folder}\") } else { (*folder).to_owned() };
        let found = FinalPath { existing, missing: vec!["HEAD".to_owned()] };
        probe.set_final_path(&head, Ok(found));
    }
    Arc::new(probe)
}

#[tokio::test]
async fn a_worker_s_read_reaches_the_core_with_its_path_placed() {
    let probe = plain_probe(&[r"C:", r"C:\job", r"C:\job\src", r"C:\job\src\main.rs"]);
    let mut rig = rig_probing(Limits::default(), false, probe);
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let request = hook_request(
        rig.port,
        ws(1),
        "pre-tool-use",
        &token,
        &ws(1).to_string(),
        &read_body(r"src\main.rs"),
    );
    let _conn = rig.post(&request).await;
    let Input::Hook(_, HookRequest::PreToolUse { tool_name, paths, .. }) = rig.next_input().await
    else {
        panic!("a PreToolUse for the core");
    };
    assert_eq!(tool_name, "Read");
    let placed: Vec<_> = paths
        .into_iter()
        .map(|fact| (fact.arg, fact.class, fact.access, fact.canonical.into_inner()))
        .collect();
    let path = r"C:\job\src\main.rs".to_owned();
    assert_eq!(
        placed,
        vec![("file_path".to_owned(), PathClass::JobFolder, PathAccess::Read, path)],
        "placed against the session's own folders"
    );
}

#[tokio::test]
async fn a_linux_worker_s_write_reaches_the_core_as_its_job_s_and_a_read_elsewhere_does_not() {
    let probe = FakePathProbe::new(PathForm::Linux);
    for folder in ["", "/home", "/home/u", "/home/u/job", "/etc", "/etc/passwd"] {
        let existing = if folder.is_empty() { "/" } else { folder }.to_owned();
        let found = FinalPath { existing, missing: vec!["HEAD".to_owned()] };
        probe.set_final_path(&format!("{folder}/HEAD"), Ok(found));
    }
    let new = FinalPath { existing: "/home/u/job".into(), missing: vec!["hello.txt".into()] };
    probe.set_final_path("/home/u/job/hello.txt", Ok(new));
    let mut rig = rig_probing(Limits::default(), false, Arc::new(probe));
    let scope = PathScope {
        job_folders: vec!["/home/u/job".to_owned()],
        data_dirs: vec!["/home/u/.local/share/eileen".to_owned()],
        ..PathScope::default()
    };
    let cwd = "/home/u/job".to_owned();
    let linux = Grounds { form: PathForm::Linux, cwd, env: BTreeMap::new(), scope };
    let token = rig.open_on(ws(1), ShimRole::Worker(ws(1)), linux);
    let rows = [
        ("Write", "/home/u/job/hello.txt", PathClass::JobFolder, PathAccess::Write),
        ("Read", "/etc/passwd", PathClass::Elsewhere, PathAccess::Read),
    ];
    for (tool, path, class, access) in rows {
        let mut body: Value = serde_json::from_str(&read_body(path)).unwrap();
        body["tool_name"] = json!(tool);
        let (header, body) = (ws(1).to_string(), body.to_string());
        let request = hook_request(rig.port, ws(1), "pre-tool-use", &token, &header, &body);
        let _conn = rig.post(&request).await;
        let Input::Hook(_, HookRequest::PreToolUse { paths, .. }) = rig.next_input().await else {
            panic!("a PreToolUse for the core");
        };
        let placed: Vec<_> = paths
            .into_iter()
            .map(|fact| (fact.class, fact.access, fact.canonical.into_inner()))
            .collect();
        assert_eq!(placed, vec![(class, access, path.to_owned())], "{tool}");
    }
}

#[tokio::test]
async fn a_call_whose_paths_are_not_placed_in_time_is_denied_before_the_core() {
    let (release, stuck) = Stuck::new();
    let limits = Limits { decide_within: Duration::ZERO, ..Limits::default() };
    // Placing either never starts, its first call failing once the answer stops waiting, or
    // waits in the probe until released after the answer: a `deny` either way.
    let mut rig = rig_probing(limits, false, stuck);
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let (code, reply) = rig.hook(ws(1), "pre-tool-use", &token, &read_body("a.txt")).await;
    drop(release);
    assert_eq!((code, decision(&reply)), (200, Some("deny")));
    rig.no_input();
}

#[tokio::test]
async fn a_call_past_the_placing_limit_is_denied_unprobed() {
    let (_release, stuck) = Stuck::new();
    let limits = Limits { placing: 0, ..Limits::default() };
    let mut rig = rig_probing(limits, false, Arc::<Stuck>::clone(&stuck));
    let token = rig.open(ws(1), ShimRole::Worker(ws(1)));
    let (code, reply) = rig.hook(ws(1), "pre-tool-use", &token, &read_body("a.txt")).await;
    assert_eq!((code, decision(&reply)), (200, Some("deny")));
    assert!(!stuck.asked.load(Ordering::Relaxed), "nothing was probed");
    rig.no_input();
}

#[tokio::test]
async fn a_tool_with_no_path_argument_reaches_the_core_unprobed() {
    let (_release, stuck) = Stuck::new();
    let mut rig = rig_probing(Limits::default(), false, Arc::<Stuck>::clone(&stuck));
    let token = rig.open(ws(1), ShimRole::Librarian);
    let conn = rig
        .post(&hook_request(
            rig.port,
            ws(1),
            "pre-tool-use",
            &token,
            &ws(1).to_string(),
            &recorded_body("pre_tool_use_ask"),
        ))
        .await;
    let Input::Hook(_, HookRequest::PreToolUse { tool_name, paths, .. }) = rig.next_input().await
    else {
        panic!("a PreToolUse for the core");
    };
    assert_eq!((tool_name.as_str(), paths.len()), ("Bash", 0));
    assert!(!stuck.asked.load(Ordering::Relaxed), "nothing was probed");
    drop(conn);
}
