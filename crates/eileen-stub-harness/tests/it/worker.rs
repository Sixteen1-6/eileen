//! `ClaudeWorker` running jobs against this stub in place of the claude CLI (BUILD.md section
//! 6.5, acceptance 2 without the pool and the approval path, acceptance 4's denylist and
//! pass-through part, and acceptance 8's memory checks as the amendment of 2026-11-01 moved
//! them). The tests live here, not in `eileen-harness`, because Cargo names the stub's binary
//! (`CARGO_BIN_EXE_eileen-stub-harness`) only to this package's tests.
//!
//! Each test gives the worker the stub as its executable, a script through `EILEEN_STUB_SCRIPT`
//! in the user's environment (the driver passes it on, as it is not denylisted) and a data
//! folder of its own, removed when the test ends. The scripts follow the real CLI's order: no
//! `system/init` before the first user line, so `start` returning shows the session was found
//! ready through `initialize` and `mcp_status` alone. Nothing here sleeps: the stub holds at
//! `await_user` until the driver writes, and `HANG` only guards against a hang. The one real
//! wait is the driver's own init deadline under test (`SHORT_DEADLINE`).

use std::collections::BTreeMap;
use std::fs;
use std::future::Future;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use eileen_contracts::harness::{
    EnvPolicy, HookEndpoint, JobBinding, SessionSpec, SessionToken, ShimEndpoint, WorkerCmd,
    WorkerEvent, WorkerRefusal,
};
use eileen_contracts::ids::{JobId, TraceCtx, WorkerSessionId};
use eileen_contracts::jobs::{JobKind, PoolClass, Route, Toolset};
use eileen_harness::session::{HostEnv, MCP_FILE, SETTINGS_FILE, is_denylisted};
use eileen_harness::{ClaudeWorker, DriverError, HarnessConfig, WorkerDriver as _};
use eileen_stub_harness::{ENV_FILE_ENV, SCRIPT_ENV};
use eileen_supervisor::ipc::{JobKey, Jobs};
use eileen_trace::test_support::{Captured, capture};
use eileen_trace::{Redactor, names};
use serde_json::{Value, json};
use tokio::time::timeout;

/// How long a call may take before the test calls the driver hung: a guard, far above anything
/// a working stub needs, never a measurement.
pub(super) const HANG: Duration = Duration::from_secs(20);

/// The init deadline of the test whose stub never reports `eileen` connected: short, and in
/// whole seconds, which the error names. It is a real wait. Paused tokio time cannot stand in
/// for it, since on Windows tokio reads a child's pipes on blocking threads, which hold a
/// paused clock still.
const SHORT_DEADLINE: Duration = Duration::from_secs(1);

/// The vendor session id every script's `system/init` carries.
pub(super) const VENDOR_SESSION: &str = "a3b57c79-73b3-485d-8511-c5ae9b1cdac5";

/// The shim token the test session carries, which `driver-token.ndjson` quotes.
const SHIM_TOKEN: &str = "shim-token-for-the-stub";

/// The hook token the test session carries, which `driver-token.ndjson` quotes too.
const HOOK_TOKEN: &str = "hook-token-for-the-stub";

/// The `PATH` the user's environment holds, which a worker gets as it is.
pub(super) const USER_PATH: &str =
    if cfg!(windows) { r"C:\eileen-test\bin" } else { "/eileen-test/bin" };

/// Variables the user's environment holds that the worker denylist removes (section 2.12).
pub(super) const DENIED: [(&str, &str); 6] = [
    ("ANTHROPIC_API_KEY", "not-a-real-key"),
    ("CLAUDE_CONFIG_DIR", "/nowhere/claude-config"),
    ("GH_TOKEN", "not-a-real-token"),
    ("AWS_PROFILE", "not-a-real-profile"),
    ("STRIPE_API_KEY", "not-a-real-key"),
    ("SERVICE_SECRET", "not-a-real-secret"),
];

/// The variables Eileen sets in every session after the policy has run, whatever the user's
/// environment held (`eileen_harness::session`).
const SESSION_VARS: [&str; 13] = [
    "ENABLE_CLAUDEAI_MCP_SERVERS",
    "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
    "CLAUDE_CODE_DISABLE_FILE_CHECKPOINTING",
    "CLAUDE_CODE_DISABLE_WORKFLOWS",
    "CLAUDE_CODE_DISABLE_BACKGROUND_TASKS",
    "MAX_MCP_OUTPUT_TOKENS",
    "EILEEN_SESSION_ID",
    "EILEEN_HOOK_TOKEN",
    "EILEEN_SHIM_TOKEN",
    "EILEEN_CORE_PID",
    "MCP_TOOL_TIMEOUT",
    "CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT",
    "TRACEPARENT",
];

pub(super) fn script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/harness-scripts").join(name)
}

/// A fresh folder of this test's own under the system's temporary folder, removed on drop, so
/// no run leaves its settings file or the stub's environment record behind.
pub(super) struct Scratch(PathBuf);

impl Scratch {
    pub(super) fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("eileen-worker-{}-{n}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).unwrap();
        }
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a failed removal leaves only a folder in the temporary folder.
        let _removed: std::io::Result<()> = fs::remove_dir_all(&self.0);
    }
}

/// A worker whose `claude` is the stub playing `name`, with the denylisted variables, a
/// pass-through proxy, a `PATH` and the user's own attempt to turn vendor memory on in its
/// environment. The stub appends its environment to `<dir>/env.ndjson`.
fn worker(dir: &Path, name: &str) -> ClaudeWorker {
    worker_within(dir, name, HANG)
}

/// [`worker`], with `init_deadline` as its readiness deadline.
fn worker_within(dir: &Path, name: &str, init_deadline: Duration) -> ClaudeWorker {
    ClaudeWorker::new(config(dir, name, init_deadline), Arc::new(Redactor::new()))
}

/// The harness config of [`worker_within`]: the stub as `claude`, playing `name`.
pub(super) fn config(dir: &Path, name: &str, init_deadline: Duration) -> HarnessConfig {
    let mut vars: Vec<(String, String)> =
        DENIED.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
    vars.extend([
        ("HTTPS_PROXY".to_owned(), "http://127.0.0.1:3128".to_owned()),
        ("PATH".to_owned(), USER_PATH.to_owned()),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY".to_owned(), "0".to_owned()),
        ("claude_code_disable_workflows".to_owned(), "0".to_owned()),
        ("MAX_MCP_OUTPUT_TOKENS".to_owned(), "5000".to_owned()),
        (SCRIPT_ENV.to_owned(), script(name).display().to_string()),
        (ENV_FILE_ENV.to_owned(), dir.join("env.ndjson").display().to_string()),
    ]);
    // Windows loads system libraries from SystemRoot; the stub needs nothing else.
    if let Some(root) = std::env::var_os("SystemRoot") {
        vars.push(("SystemRoot".to_owned(), root.to_string_lossy().into_owned()));
    }
    HarnessConfig {
        data_dir: dir.join("data"),
        shim_exe: dir.join("eileen-shim"),
        claude_exe: PathBuf::from(env!("CARGO_BIN_EXE_eileen-stub-harness")),
        host: HostEnv { vars, names_ignore_case: cfg!(windows), ..HostEnv::default() },
        init_deadline,
        ..HarnessConfig::default()
    }
}

fn session_id() -> WorkerSessionId {
    WorkerSessionId::from_parts(1_700_000_000_000, 7)
}

/// A coding job's session, as the core builds one, with its endpoints filled in.
pub(super) fn spec() -> SessionSpec {
    let session = session_id();
    SessionSpec {
        session,
        pool: None,
        kind: JobKind::Coding,
        route: Route::CLAUDE,
        model: "claude-haiku-5-5".to_owned(),
        effort: None,
        cwd: format!("run/{session}/cwd"),
        worktree: None,
        snapshot_ref: None,
        append_system_prompt: "Start progress lines with \"> \".".to_owned(),
        toolsets: vec![Toolset::Worker],
        allowed_tools: vec!["Bash".to_owned(), "mcp__eileen__*".to_owned()],
        extra_mcp_servers: Vec::new(),
        builtin_tools: vec!["Bash".to_owned()],
        disallowed_tools: Vec::new(),
        plugin_dirs: Vec::new(),
        snapshot: None,
        resume_session: None,
        chrome: false,
        env: EnvPolicy::WorkerDenylist,
        build_slot: None,
        memory_limit_mb: None,
        trace: TraceCtx::default(),
        hook_endpoint: HookEndpoint {
            port: 47_001,
            path: "hooks".to_owned(),
            token: SessionToken::new(HOOK_TOKEN.to_owned()),
        },
        shim: ShimEndpoint {
            pipe: "eileen-test-pipe".to_owned(),
            token: SessionToken::new(SHIM_TOKEN.to_owned()),
        },
    }
}

pub(super) fn binding() -> JobBinding {
    JobBinding {
        job: JobId::from_parts(1_700_000_000_000, 9),
        kind: JobKind::Coding,
        task: "Create hello.txt containing hi in the scratch repository".to_owned(),
        skill: None,
        inline_skill: None,
        facts: Vec::new(),
        trace: TraceCtx::default(),
    }
}

/// What the CLI marks a message with that it wrote because its sign-in is missing.
pub(super) const SIGN_IN: &str = "authentication_failed";

/// A turn as a signed-out CLI answers it: `text` in a failed `result`, as recorded
/// (`docs/research/2026-10-subscription-harnesses.md`, lesson 2), after a message of its own that
/// it marks with `cause`, as projects that drive the CLI read it (`docs/wp/WP3-harness.md`,
/// `wp3/worker-signed-out`), and the process stays up. Without `init_first` it writes no init
/// for that turn. `turns` is a recorded script, for its first user line and init.
pub(super) fn signed_out(turns: &str, init_first: bool, cause: &str, text: &str) -> String {
    let event = |json: Value| json!({ "kind": "event", "json": json }).to_string();
    let message = event(json!({
        "type": "assistant", "error": cause,
        "message": { "role": "assistant", "content": [{ "type": "text", "text": text }] },
    }));
    let result = event(json!({
        "type": "result", "subtype": "success", "is_error": true, "num_turns": 1,
        "duration_ms": 120, "duration_api_ms": 0, "api_error_status": null, "result": text,
    }));
    let stays_up = json!({ "kind": "delay", "ms": 600_000 }).to_string();
    let mut turns = turns.lines().map(str::to_owned);
    let (question, init) = (turns.next().unwrap(), turns.next().unwrap());
    let script = if init_first {
        vec![question, init, message, result, stays_up]
    } else {
        // Behind the delay the init is never played, but the stub gets ready by its servers.
        vec![question, message, result, stays_up, init]
    };
    script.join("\n")
}

/// Starts a session of `worker` through `Start` and binds the job on its `Ready`; the CLI's
/// process id. The stub writes nothing before the first user line, so readiness comes from
/// `initialize` and `mcp_status` alone.
async fn start_and_bind(worker: &mut ClaudeWorker) -> u32 {
    let start = WorkerCmd::Start(Box::new(spec()));
    timeout(HANG, worker.send(start)).await.unwrap().unwrap();
    let Some(WorkerEvent::Ready { pid }) = next(worker).await else {
        panic!("expected readiness before the first user line");
    };
    assert_ne!(pid, 0, "the CLI's process id");
    timeout(HANG, worker.send(WorkerCmd::Bind(binding()))).await.unwrap().unwrap();
    pid
}

/// A worker on `name` with its job bound.
async fn started(dir: &Path, name: &str) -> ClaudeWorker {
    let mut worker = worker(dir, name);
    start_and_bind(&mut worker).await;
    worker
}

async fn next(worker: &mut ClaudeWorker) -> Option<WorkerEvent> {
    timeout(HANG, worker.next_event()).await.expect("the worker hung")
}

/// Events up to and including the first that `last` matches.
async fn events_until(
    worker: &mut ClaudeWorker,
    last: impl Fn(&WorkerEvent) -> bool,
) -> Vec<WorkerEvent> {
    let mut events = Vec::new();
    while let Some(event) = next(worker).await {
        let done = last(&event);
        events.push(event);
        if done {
            return events;
        }
    }
    panic!("the session ended before the expected event: {events:?}");
}

/// Every event left, to the end of the session.
async fn rest(worker: &mut ClaudeWorker) -> Vec<WorkerEvent> {
    let mut events = Vec::new();
    while let Some(event) = next(worker).await {
        events.push(event);
    }
    events
}

/// Each event written short: its kind and the fields a script sets.
pub(super) fn summary(event: &WorkerEvent) -> String {
    match event {
        WorkerEvent::Init { session_id, mcp_servers, .. } => {
            format!("init {session_id} {}", mcp_servers.join(","))
        }
        WorkerEvent::Narration { line } => format!("narration {}", line.get()),
        WorkerEvent::Text { delta } => format!("text {}", delta.get()),
        WorkerEvent::ToolUse { name, .. } => format!("tool_use {name}"),
        WorkerEvent::ToolResult { ok, .. } => format!("tool_result ok={ok}"),
        WorkerEvent::SkillInvoked { name, args } => format!("skill {name} {}", args.get()),
        WorkerEvent::TurnDone { is_error, summary, .. } => {
            format!("turn_done error={is_error} {}", summary.get())
        }
        WorkerEvent::Exited { code } => format!("exited {code:?}"),
        other @ (WorkerEvent::Ready { .. }
        | WorkerEvent::Refused { .. }
        | WorkerEvent::MemoryLimit { .. }
        | WorkerEvent::RateLimit(_)
        | WorkerEvent::AuthFailed { .. }
        | WorkerEvent::Malformed { .. }) => format!("{other:?}"),
    }
}

fn summaries(events: &[WorkerEvent]) -> Vec<String> {
    events.iter().map(summary).collect()
}

/// Cancels the session and checks it ends: any events already read come first, then one
/// `Exited`, then nothing. Gives the exit code.
async fn cancel(worker: &mut ClaudeWorker) -> Option<i32> {
    timeout(HANG, worker.send(WorkerCmd::Cancel)).await.unwrap().unwrap();
    let rest = rest(worker).await;
    let exits = rest.iter().filter(|e| matches!(e, WorkerEvent::Exited { .. })).count();
    assert_eq!(exits, 1, "one exit: {rest:?}");
    let Some(WorkerEvent::Exited { code }) = rest.last() else {
        panic!("the exit is last: {rest:?}");
    };
    *code
}

/// The environments the stub recorded, one per process it ran as.
pub(super) fn recorded_envs(dir: &Path) -> Vec<BTreeMap<String, String>> {
    let text = fs::read_to_string(dir.join("env.ndjson")).unwrap_or_default();
    text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

/// Runs `test` on a runtime of its own with tracing captured, for the tests that check a log.
pub(super) fn with_logs<F: Future>(test: F) -> (F::Output, Captured) {
    capture(|| {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(test)
    })
}

/// The `reason` of each `worker.refused` event captured, each checked to carry the session's
/// id and a reason alone, so no text the CLI wrote and no path reaches the log.
pub(super) fn refusals(captured: &Captured) -> Vec<String> {
    captured
        .events_named(names::WORKER_REFUSED)
        .iter()
        .map(|event| {
            assert_eq!(event.level, "WARN");
            assert_eq!(event.fields["ws_id"], session_id().to_string());
            let fields: Vec<&str> = event.fields.keys().map(String::as_str).collect();
            assert_eq!(fields, ["reason", "ws_id"], "a refusal logs its session and reason alone");
            event.fields.get("reason").and_then(Value::as_str).unwrap().to_owned()
        })
        .collect()
}

/// The `fault` of each `worker.fault` event captured.
pub(super) fn faults(captured: &Captured) -> Vec<String> {
    captured
        .events_named(names::WORKER_FAULT)
        .iter()
        .map(|event| event.fields.get("fault").and_then(Value::as_str).unwrap().to_owned())
        .collect()
}

/// Whether anything captured holds the memory folder the `driver-memory-` scripts report.
fn quotes_the_memory_folder(captured: &Captured) -> bool {
    format!("{captured:?}").contains("<data>")
}

#[tokio::test]
async fn a_job_runs_to_completion_with_its_events_in_order() {
    let dir = Scratch::new();
    let mut worker = started(&dir, "worker-hello.ndjson").await;
    let events = events_until(&mut worker, |e| matches!(e, WorkerEvent::TurnDone { .. })).await;
    assert_eq!(
        summaries(&events),
        [
            format!("init {VENDOR_SESSION} eileen:connected"),
            "narration Creating hello.txt in the scratch repository".to_owned(),
            "tool_use Bash".to_owned(),
            "tool_result ok=true".to_owned(),
            "text Created hello.txt containing hi.".to_owned(),
            "turn_done error=false Created hello.txt containing hi.".to_owned(),
        ],
        "the job's events, the first turn's init first"
    );
    cancel(&mut worker).await;
}

#[tokio::test]
async fn narration_lines_become_narration_and_other_text_stays_text() {
    let dir = Scratch::new();
    let mut worker = started(&dir, "worker-hello.ndjson").await;
    let events = events_until(&mut worker, |e| matches!(e, WorkerEvent::TurnDone { .. })).await;
    let narration: Vec<&str> = events
        .iter()
        .filter_map(|e| {
            if let WorkerEvent::Narration { line } = e { Some(line.get().as_str()) } else { None }
        })
        .collect();
    assert_eq!(narration, ["Creating hello.txt in the scratch repository"], "without the prefix");
    assert!(
        events
            .iter()
            .all(|e| !matches!(e, WorkerEvent::Text { delta } if delta.get().starts_with("> "))),
        "no text event keeps a narration line: {events:?}"
    );
    cancel(&mut worker).await;
}

#[tokio::test]
async fn a_pooled_worker_takes_its_job_on_ready_and_invokes_a_skill() {
    let dir = Scratch::new();
    let mut worker = worker(&dir, "worker-skill.ndjson");
    let kind = JobKind::ComputerUse;
    let session = SessionSpec {
        kind,
        pool: Some(PoolClass::ComputerUse),
        builtin_tools: vec!["Skill".to_owned()],
        allowed_tools: vec!["Skill".to_owned(), "mcp__eileen__*".to_owned()],
        ..spec()
    };
    let start = WorkerCmd::Start(Box::new(session));
    timeout(HANG, worker.send(start.clone())).await.unwrap().unwrap();
    assert!(matches!(next(&mut worker).await, Some(WorkerEvent::Ready { pid }) if pid != 0));
    assert_eq!(worker.send(start).await, Err(DriverError::AlreadyStarted));
    let job = JobBinding { kind, task: "Move the playhead to 15:30".to_owned(), ..binding() };
    worker.send(WorkerCmd::Bind(job)).await.unwrap();
    let events = events_until(&mut worker, |e| matches!(e, WorkerEvent::TurnDone { .. })).await;
    assert!(matches!(events.first(), Some(WorkerEvent::Init { .. })));
    assert!(matches!(events.last(), Some(WorkerEvent::TurnDone { is_error: false, .. })));
    let skills: Vec<String> = events
        .iter()
        .filter(|e| matches!(e, WorkerEvent::SkillInvoked { .. }))
        .map(summary)
        .collect();
    assert_eq!(skills, ["skill eileen-learned:resolve-goto-offset 15:30"], "one skill call");
    cancel(&mut worker).await;
}

#[tokio::test]
async fn a_crash_ends_the_job_with_its_exit_code_and_no_turn_done() {
    let dir = Scratch::new();
    let mut worker = started(&dir, "worker-crash.ndjson").await;
    let events = rest(&mut worker).await;
    let summaries = summaries(&events);
    assert_eq!(summaries.last().map(String::as_str), Some("exited Some(3)"), "{summaries:?}");
    assert!(
        !events.iter().any(|e| matches!(e, WorkerEvent::TurnDone { .. })),
        "the turn never finished, so the core fails the job: {summaries:?}"
    );
    assert_eq!(
        worker.bind(binding()).await,
        Err(DriverError::NoSession),
        "a crashed session takes no job"
    );
}

#[tokio::test]
async fn cancel_kills_the_session_and_its_process_is_gone() {
    let dir = Scratch::new();
    let mut worker = worker(&dir, "driver-hold.ndjson");
    let pid = start_and_bind(&mut worker).await;
    let events = events_until(&mut worker, |e| matches!(e, WorkerEvent::Narration { .. })).await;
    assert!(
        matches!(events.first(), Some(WorkerEvent::Init { .. })),
        "the first turn's init comes first: {events:?}"
    );
    assert_eq!(summary(&events[1]), "narration Waiting for the build to finish", "held mid-job");
    // The stub now holds at `await_user`: only the kill ends it. The code is the kill's, not
    // the `None` the driver gives when the exit is not seen within its deadline: on Windows the
    // Job Object's termination code 1, on Linux none, since a signal ended it.
    let code = cancel(&mut worker).await;
    if cfg!(windows) {
        assert_eq!(code, Some(1), "terminated with its Job Object");
    } else {
        assert_eq!(code, None, "ended by a signal");
        let proc = PathBuf::from(format!("/proc/{pid}"));
        assert!(!proc.exists(), "the stub's process {pid} is gone and reaped");
    }
    assert_eq!(
        worker.send(WorkerCmd::Prompt { text: "go on".to_owned() }).await,
        Err(DriverError::NoSession),
        "a cancelled session takes no turn"
    );
}

#[tokio::test]
async fn a_sessions_process_is_in_the_runs_jobs_under_its_key_while_it_lives() {
    let dir = Scratch::new();
    let jobs = Jobs::new();
    let cfg =
        HarnessConfig { jobs: Some(jobs.clone()), ..config(&dir, "driver-hold.ndjson", HANG) };
    let mut worker = ClaudeWorker::new(cfg, Arc::new(Redactor::new()));
    let key = JobKey::Session(spec().session);
    start_and_bind(&mut worker).await;
    assert_eq!(jobs.count(key), 1, "the session's process, under its own key");
    assert_eq!(jobs.len(), 1, "and nothing else");
    cancel(&mut worker).await;
    assert!(jobs.is_empty(), "gone with its process");
}

#[tokio::test]
async fn a_new_session_after_a_cancel_gives_none_of_the_old_ones_events() {
    let dir = Scratch::new();
    let mut worker = started(&dir, "driver-hold.ndjson").await;
    events_until(&mut worker, |e| matches!(e, WorkerEvent::Narration { .. })).await;
    // Cancelled, and its `Exited` never read.
    timeout(HANG, worker.send(WorkerCmd::Cancel)).await.unwrap().unwrap();
    start_and_bind(&mut worker).await;
    let first = next(&mut worker).await;
    assert!(
        matches!(first, Some(WorkerEvent::Init { .. })),
        "the new session's init, not the old one's exit: {first:?}"
    );
    cancel(&mut worker).await;
    assert_eq!(recorded_envs(&dir).len(), 2, "two sessions");
}

#[tokio::test]
async fn a_later_turn_and_an_interrupt_reach_the_session() {
    let dir = Scratch::new();
    let mut worker = started(&dir, "driver-hold.ndjson").await;
    events_until(&mut worker, |e| matches!(e, WorkerEvent::Narration { .. })).await;
    // The first turn's init offers `interrupt_receipt_v1`, so the interrupt is written, and the
    // stub's reply settles it without an event.
    timeout(HANG, worker.send(WorkerCmd::Interrupt)).await.unwrap().unwrap();
    let text = "Carry on".to_owned();
    timeout(HANG, worker.send(WorkerCmd::Prompt { text })).await.unwrap().unwrap();
    let events = events_until(&mut worker, |e| matches!(e, WorkerEvent::Narration { .. })).await;
    assert_eq!(
        summaries(&events),
        ["narration Carrying on after the next user turn"],
        "the second turn plays, and the init the CLI writes again at it is not passed on"
    );
    cancel(&mut worker).await;
}

#[tokio::test]
async fn start_reports_a_failed_connection_but_a_deadline_only_exits() {
    let dir = Scratch::new();
    for (name, deadline, refused) in
        [("driver-no-eileen.ndjson", HANG, true), ("driver-pending.ndjson", SHORT_DEADLINE, false)]
    {
        let mut worker = worker_within(&dir, name, deadline);
        let start = WorkerCmd::Start(Box::new(spec()));
        timeout(HANG, worker.send(start)).await.unwrap().unwrap();
        let mut expected = Vec::new();
        if refused {
            expected.push(WorkerEvent::Refused { reason: WorkerRefusal::EileenNotConnected });
        }
        expected.push(WorkerEvent::Exited { code: None });
        assert_eq!(rest(&mut worker).await, expected, "{name}");
        assert_eq!(worker.bind(binding()).await, Err(DriverError::NoSession), "{name}");
    }
}

#[test]
fn a_session_without_eileen_connected_is_never_bound() {
    let dir = Scratch::new();
    let ((), logs) = with_logs(async {
        let mut worker = worker(&dir, "driver-no-eileen.ndjson");
        let started = timeout(HANG, worker.start(spec())).await.unwrap();
        assert_eq!(started.err(), Some(DriverError::EileenNotConnected), "refused at mcp_status");
        assert_eq!(worker.bind(binding()).await, Err(DriverError::NoSession), "never bound");
        assert_eq!(next(&mut worker).await, None, "no event from a refused session");
    });
    assert_eq!(
        refusals(&logs),
        [DriverError::EileenNotConnected.to_string()],
        "the refusal is logged with its reason"
    );
    assert!(faults(&logs).is_empty(), "a refusal is no fault");
    assert_eq!(recorded_envs(&dir).len(), 1, "started once: a missing server is not retried");
}

#[test]
fn a_session_whose_eileen_stays_pending_past_its_deadline_is_never_bound() {
    let dir = Scratch::new();
    let deadline = DriverError::ReadyDeadline { secs: SHORT_DEADLINE.as_secs() };
    let ((), logs) = with_logs(async {
        let mut worker = worker_within(&dir, "driver-pending.ndjson", SHORT_DEADLINE);
        let started = timeout(HANG, worker.start(spec())).await.unwrap();
        assert_eq!(started.err(), Some(deadline), "asked until the deadline passed");
        assert_eq!(worker.bind(binding()).await, Err(DriverError::NoSession), "never bound");
        assert_eq!(next(&mut worker).await, None, "no event from a session never ready");
    });
    assert_eq!(faults(&logs), [deadline.to_string()], "the missed deadline is logged");
    assert!(refusals(&logs).is_empty(), "a server still pending is no refusal");
    assert_eq!(recorded_envs(&dir).len(), 1, "started once, and killed at the deadline");
}

#[test]
fn a_session_whose_first_init_reports_a_memory_path_is_killed_at_that_line() {
    let dir = Scratch::new();
    let (events, logs) = with_logs(async {
        let mut worker = started(&dir, "driver-memory-path.ndjson").await;
        let events = rest(&mut worker).await;
        let prompt = WorkerCmd::Prompt { text: "go on".to_owned() };
        assert_eq!(worker.send(prompt).await, Err(DriverError::NoSession), "no further turn");
        events
    });
    assert_refused(&events, WorkerRefusal::MemoryPathReported);
    assert_eq!(
        refusals(&logs),
        [DriverError::MemoryPathReported.to_string()],
        "the kill is logged with its reason"
    );
    assert!(!quotes_the_memory_folder(&logs), "no log quotes the folder the CLI reported");
    let envs = recorded_envs(&dir);
    assert_eq!(envs.len(), 1, "not restarted: the task already reached it");
    assert_eq!(
        envs[0].get("CLAUDE_CODE_DISABLE_AUTO_MEMORY").map(String::as_str),
        Some("1"),
        "it ran with vendor memory off, and reported a folder anyway"
    );
}

#[test]
fn a_later_init_that_reports_a_memory_path_kills_the_session() {
    let dir = Scratch::new();
    let (events, logs) = with_logs(async {
        let mut worker = started(&dir, "driver-memory-later.ndjson").await;
        events_until(&mut worker, |e| matches!(e, WorkerEvent::Narration { .. })).await;
        let text = "Carry on".to_owned();
        timeout(HANG, worker.send(WorkerCmd::Prompt { text })).await.unwrap().unwrap();
        let events = rest(&mut worker).await;
        let prompt = WorkerCmd::Prompt { text: "go on".to_owned() };
        assert_eq!(worker.send(prompt).await, Err(DriverError::NoSession), "no further turn");
        events
    });
    assert_refused(&events, WorkerRefusal::MemoryPathReported);
    assert_eq!(
        refusals(&logs),
        [DriverError::MemoryPathReported.to_string()],
        "the kill is logged with its reason"
    );
    assert!(!quotes_the_memory_folder(&logs), "no log quotes the folder the CLI reported");
}

fn assert_refused(events: &[WorkerEvent], expected: WorkerRefusal) {
    let [WorkerEvent::Refused { reason }, WorkerEvent::Exited { .. }] = events else {
        panic!("only the refusal and exit may reach the core: {events:?}");
    };
    assert_eq!(*reason, expected);
}

#[tokio::test]
async fn a_lost_connection_at_the_second_init_refuses_before_narration() {
    let dir = Scratch::new();
    let turns = fs::read_to_string(script("driver-hold.ndjson")).unwrap();
    let (first, second) = turns.rsplit_once(r#""status":"connected""#).unwrap();
    let path = dir.join("disconnected.ndjson");
    fs::write(&path, format!(r#"{first}"status":"failed"{second}"#)).unwrap();
    let mut worker = started(&dir, path.to_str().unwrap()).await;
    events_until(&mut worker, |e| matches!(e, WorkerEvent::Narration { .. })).await;
    worker.send(WorkerCmd::Prompt { text: "Carry on".to_owned() }).await.unwrap();
    assert_refused(&rest(&mut worker).await, WorkerRefusal::EileenNotConnected);
}

#[test]
fn a_session_on_a_cli_whose_guard_may_fail_open_is_killed_at_its_first_init() {
    let dir = Scratch::new();
    let hold = fs::read_to_string(script("driver-hold.ndjson")).unwrap();
    let old =
        hold.replace(r#""claude_code_version":"2.1.304""#, r#""claude_code_version":"2.1.294""#);
    assert_ne!(old, hold, "the script names the CLI it was recorded on");
    let path = dir.join("old-cli.ndjson");
    fs::write(&path, old).unwrap();
    let (events, logs) = with_logs(async {
        let mut worker = started(&dir, path.to_str().unwrap()).await;
        rest(&mut worker).await
    });
    assert_refused(&events, WorkerRefusal::CliTooOld);
    assert_eq!(refusals(&logs), [DriverError::CliTooOld.to_string()], "logged with its reason");
}

#[test]
fn what_the_cli_did_not_load_is_logged_once_and_each_compaction_when_it_happens() {
    let dir = Scratch::new();
    let hold = fs::read_to_string(script("driver-hold.ndjson")).unwrap();
    let failing = hold.replace(
        r#""subtype":"init","#,
        r#""subtype":"init","plugin_errors":[{"plugin":"eileen-learned","type":"not-found","message":"no /Users/someone/skills"}],"#,
    );
    let narration = r#"{"kind":"narration""#;
    let compacted = r#"{"kind":"event","json":{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"auto","pre_tokens":155000}}}"#;
    // The second turn's init repeats the first error and adds one.
    let (first, second) = failing.rsplit_once(r#""plugin_errors":["#).unwrap();
    let late = r#"{"plugin":"late","type":"not-found"}"#;
    let failing = format!(r#"{first}"plugin_errors":[{late},{second}"#);
    let path = dir.join("notices.ndjson");
    let lines = failing.replacen(narration, &format!("{compacted}\n{narration}"), 1);
    assert_ne!(lines, failing, "the compaction went in");
    fs::write(&path, lines).unwrap();
    let ((), logs) = with_logs(async {
        let mut worker = started(&dir, path.to_str().unwrap()).await;
        events_until(&mut worker, |e| matches!(e, WorkerEvent::Narration { .. })).await;
        worker.send(WorkerCmd::Prompt { text: "Carry on".to_owned() }).await.unwrap();
        events_until(&mut worker, |e| matches!(e, WorkerEvent::Narration { .. })).await;
        worker.send(WorkerCmd::Cancel).await.unwrap();
        rest(&mut worker).await;
    });
    let failed = logs.events_named(names::WORKER_LOAD_FAILED);
    let parts: Vec<_> = failed.iter().map(|event| &event.fields["part_name"]).collect();
    assert_eq!(parts, ["eileen-learned", "late"], "each once, though the first came twice");
    assert_eq!(failed[0].fields["error_type"], "not-found");
    let compactions = logs.events_named(names::WORKER_COMPACTED);
    assert_eq!(compactions.len(), 1);
    assert_eq!(compactions[0].fields["trigger"], "auto");
    assert_eq!(compactions[0].fields["pre_tokens"], 155_000);
    assert!(!format!("{logs:?}").contains("someone"), "no message or path of the CLI's");
}

#[test]
fn a_first_turn_without_an_init_that_can_be_checked_ends_the_session() {
    let hold = fs::read_to_string(script("driver-hold.ndjson")).unwrap();
    let unreadable =
        hold.replace(r#""model":"claude-haiku-5-5","permissionMode""#, r#""permissionMode""#);
    let renamed = hold.replacen(r#""subtype":"init""#, r#""subtype":"started""#, 1);
    for script in [unreadable, renamed] {
        assert_ne!(script, hold, "its inits changed");
        let dir = Scratch::new();
        let path = dir.join("no-init.ndjson");
        fs::write(&path, script).unwrap();
        let (events, logs) = with_logs(async {
            let mut worker = started(&dir, path.to_str().unwrap()).await;
            rest(&mut worker).await
        });
        assert!(matches!(events[..], [WorkerEvent::Exited { .. }]), "nothing of it: {events:?}");
        assert_eq!(refusals(&logs), [DriverError::MissingInit.to_string()], "logged");
    }
}

#[tokio::test]
async fn a_signed_out_cli_fails_the_job_with_that_reason() {
    let hold = fs::read_to_string(script("driver-hold.ndjson")).unwrap();
    let text = "Not logged in \u{b7} Please run /login";
    for init_first in [true, false] {
        let dir = Scratch::new();
        let path = dir.join("signed-out.ndjson");
        fs::write(&path, signed_out(&hold, init_first, SIGN_IN, text)).unwrap();
        let mut worker = started(&dir, path.to_str().unwrap()).await;
        let events =
            events_until(&mut worker, |event| matches!(event, WorkerEvent::TurnDone { .. })).await;
        let [.., WorkerEvent::AuthFailed { message }, WorkerEvent::TurnDone { is_error: true, .. }] =
            &events[..]
        else {
            panic!("init first {init_first}: {events:?}")
        };
        assert_eq!(message.get(), text, "in the CLI's words");
        cancel(&mut worker).await;
    }
}

#[tokio::test]
async fn a_tool_input_that_quotes_the_session_tokens_is_redacted() {
    let dir = Scratch::new();
    let mut worker = started(&dir, "driver-token.ndjson").await;
    let events = events_until(&mut worker, |e| matches!(e, WorkerEvent::ToolUse { .. })).await;
    let Some(WorkerEvent::ToolUse { input, .. }) = events.last() else { panic!("{events:?}") };
    let text = input.get().to_string();
    for token in [SHIM_TOKEN, HOOK_TOKEN] {
        assert!(!text.contains(token), "{token} is redacted: {text}");
    }
    assert!(text.contains("echo [redacted"), "the rest of the command stays: {text}");
    cancel(&mut worker).await;
}

#[tokio::test]
async fn the_session_starts_in_its_folder_with_the_denylist_applied_and_memory_off() {
    let dir = Scratch::new();
    let mut worker = started(&dir, "worker-hello.ndjson").await;
    let run = dir.join("data").join("run").join(session_id().to_string());
    assert!(run.join("cwd").is_dir(), "the session's working folder");
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(run.join(SETTINGS_FILE)).unwrap()).unwrap();
    assert_eq!(settings["fileCheckpointingEnabled"], Value::Bool(false), "checkpointing off");
    let mcp: Value =
        serde_json::from_str(&fs::read_to_string(run.join(MCP_FILE)).unwrap()).unwrap();
    assert!(mcp["mcpServers"]["eileen"].is_object(), "Eileen's server in the MCP config");
    for file in [SETTINGS_FILE, MCP_FILE] {
        let text = fs::read_to_string(run.join(file)).unwrap();
        assert!(!text.contains("token-for-the-stub"), "{file} holds no token");
    }

    let envs = recorded_envs(&dir);
    assert_eq!(envs.len(), 1, "one process");
    let env = &envs[0];
    // The session's own variables are added after the denylist and some match it by name
    // (`EILEEN_HOOK_TOKEN`, `MCP_TOOL_TIMEOUT`); nothing else that matches it may be there.
    let denied: Vec<&String> = env
        .keys()
        .filter(|name| is_denylisted(name) && !SESSION_VARS.contains(&name.as_str()))
        .collect();
    assert!(denied.is_empty(), "no denylisted variable of the user's reaches the CLI: {denied:?}");
    for (name, _) in DENIED {
        assert!(!env.keys().any(|key| key.eq_ignore_ascii_case(name)), "{name} is removed");
    }
    let get = |name: &str| env.get(name).map(String::as_str);
    assert_eq!(get("CLAUDE_CODE_DISABLE_AUTO_MEMORY"), Some("1"), "vendor memory off (D77)");
    assert_eq!(get("CLAUDE_CODE_DISABLE_FILE_CHECKPOINTING"), Some("1"), "checkpointing off");
    assert_eq!(get("CLAUDE_CODE_DISABLE_WORKFLOWS"), Some("1"), "workflows off over the user's 0");
    assert_eq!(get("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS"), Some("1"), "background tasks off");
    assert_eq!(get("MAX_MCP_OUTPUT_TOKENS"), Some("25000"), "the spill line over the user's 5000");
    assert_eq!(get("ENABLE_CLAUDEAI_MCP_SERVERS"), Some("false"), "connectors off");
    assert_eq!(get("HTTPS_PROXY"), Some("http://127.0.0.1:3128"), "the pass-through list");
    assert_eq!(get("PATH"), Some(USER_PATH), "the user's PATH, as it is");
    assert_eq!(get("EILEEN_SESSION_ID"), Some(session_id().to_string().as_str()), "its id");
    let core = std::process::id().to_string();
    assert_eq!(get("EILEEN_CORE_PID"), Some(core.as_str()), "the process that started it");
    cancel(&mut worker).await;
}
