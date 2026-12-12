//! `ClaudeBrain` running turns against this stub in place of the claude CLI (BUILD.md section
//! 6.5, acceptance 2's brain line and acceptance 4's allowlist line, without the hot spare, the
//! harness component and its `SessionEndpoints`). Like `worker`, the tests live here because
//! Cargo names the stub's binary only to this package's tests.
//!
//! A brain instance starts with the constructed allowlist, which drops the variables that name
//! a worker's script and environment record, so each test puts its script in the instance's
//! working folder as `stub-script.ndjson`, and the stub records its environment beside it. The
//! scripts follow the real CLI's order: no `system/init` before the first user line, so a
//! `Ready` read before any turn shows it came from `initialize` and `mcp_status` alone. Nothing
//! here sleeps: the stub holds at `await_user` until the backend writes.

use std::collections::BTreeMap;
use std::fs;
use std::future::{Future as _, poll_fn};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;

use eileen_contracts::harness::{
    BrainEvent, BrainSlot, EnvPolicy, HookEndpoint, SessionSpec, SessionToken, ShimEndpoint,
};
use eileen_contracts::ids::{TraceCtx, TurnId, WorkerSessionId};
use eileen_contracts::jobs::{JobKind, Route, Toolset};
use eileen_harness::session::{BRAIN_ALLOWLIST, HostEnv};
use eileen_harness::stream::control::SendError;
use eileen_harness::{BrainBackend as _, BrainStart, ClaudeBrain, DriverError, HarnessConfig};
use eileen_stub_harness::{ENV_FILE, SCRIPT_FILE};
use eileen_trace::Redactor;
use tokio::time::timeout;

use super::worker::{HANG, SESSION_VARS, Scratch, USER_PATH, faults, refusals, script, with_logs};

/// The model the test's spec names, which is not the one the scripts' inits report: `Ready`
/// carries the id passed with `--model`.
const MODEL: &str = "claude-haiku-5-5-20260101";

/// What the user's environment holds besides the allowlisted names; none of it may reach a
/// brain instance.
const NOT_ALLOWED: [(&str, &str); 4] = [
    ("ANTHROPIC_API_KEY", "not-a-real-key"),
    ("HTTPS_PROXY", "http://127.0.0.1:3128"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "0"),
    ("EILEEN_STUB_SCRIPT", "/nowhere/script.ndjson"),
];

fn session_id() -> WorkerSessionId {
    WorkerSessionId::from_parts(1_700_000_000_000, 11)
}

fn turn(n: u128) -> TurnId {
    TurnId::from_parts(1_700_000_000_000, n)
}

/// The working folder of the test's brain instance under `dir`.
fn cwd(dir: &Path) -> PathBuf {
    dir.join("data").join("run").join(session_id().to_string()).join("cwd")
}

/// A brain backend whose `claude` is the stub, with `name` as the script in its instance's
/// working folder.
fn brain(dir: &Path, name: &str) -> ClaudeBrain {
    let cwd = cwd(dir);
    fs::create_dir_all(&cwd).unwrap();
    fs::copy(script(name), cwd.join(SCRIPT_FILE)).unwrap();
    let mut vars: Vec<(String, String)> =
        NOT_ALLOWED.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
    vars.push(("PATH".to_owned(), USER_PATH.to_owned()));
    // Windows loads system libraries from SystemRoot, which the allowlist keeps.
    if let Some(root) = std::env::var_os("SystemRoot") {
        vars.push(("SystemRoot".to_owned(), root.to_string_lossy().into_owned()));
    }
    let cfg = HarnessConfig {
        data_dir: dir.join("data"),
        shim_exe: dir.join("eileen-shim"),
        claude_exe: PathBuf::from(env!("CARGO_BIN_EXE_eileen-stub-harness")),
        host: HostEnv { vars, names_ignore_case: cfg!(windows), ..HostEnv::default() },
        init_deadline: HANG,
        ..HarnessConfig::default()
    };
    ClaudeBrain::new(cfg)
}

/// A brain instance's session, as the harness component will build one, with its endpoints
/// filled in.
fn spec() -> SessionSpec {
    let session = session_id();
    SessionSpec {
        session,
        pool: None,
        kind: JobKind::Act,
        route: Route::Claude,
        model: MODEL.to_owned(),
        effort: None,
        cwd: format!("run/{session}/cwd"),
        worktree: None,
        snapshot_ref: None,
        append_system_prompt: "You are Eileen.".to_owned(),
        toolsets: vec![Toolset::Brain, Toolset::Act],
        allowed_tools: Vec::new(),
        extra_mcp_servers: Vec::new(),
        builtin_tools: Vec::new(),
        disallowed_tools: Vec::new(),
        plugin_dirs: Vec::new(),
        snapshot: None,
        resume_session: None,
        chrome: false,
        env: EnvPolicy::ConstructedAllowlist,
        build_slot: None,
        memory_limit_mb: None,
        trace: TraceCtx::default(),
        hook_endpoint: HookEndpoint {
            port: 47_001,
            path: "hooks".to_owned(),
            token: SessionToken::new("hook-token-for-the-stub".to_owned()),
        },
        shim: ShimEndpoint {
            pipe: "eileen-test-pipe".to_owned(),
            token: SessionToken::new("shim-token-for-the-stub".to_owned()),
        },
    }
}

/// Starts instance `instance` of the primary on `brain`.
async fn start(brain: &mut ClaudeBrain, instance: u32) -> Result<(), DriverError> {
    let start = BrainStart { spec: spec(), which: BrainSlot::Primary, instance };
    timeout(HANG, brain.start(start, &Arc::new(Redactor::new()))).await.expect("the start hung")
}

async fn next(brain: &mut ClaudeBrain) -> Option<BrainEvent> {
    timeout(HANG, brain.next_event()).await.expect("the brain hung")
}

/// Sends `message` as turn `n` and gives the events up to and including its `TurnDone`.
async fn answer(brain: &mut ClaudeBrain, n: u128, message: &str) -> Vec<String> {
    timeout(HANG, brain.turn(turn(n), message.to_owned())).await.unwrap().unwrap();
    let mut events = Vec::new();
    while let Some(event) = next(brain).await {
        let done = matches!(event, BrainEvent::TurnDone { .. });
        events.push(summary(&event));
        if done {
            return events;
        }
    }
    panic!("the instance ended before the turn was done: {events:?}");
}

/// Every event left, to the end of the instance.
async fn rest(brain: &mut ClaudeBrain) -> Vec<String> {
    let mut events = Vec::new();
    while let Some(event) = next(brain).await {
        events.push(summary(&event));
    }
    events
}

/// Each event written short, with the instance it is stamped with and, for a turn's events,
/// the number of its turn.
fn summary(event: &BrainEvent) -> String {
    let number = |turn: &TurnId| turn.ulid().0 & 0xff;
    match event {
        BrainEvent::Ready { which, instance, route, model } => {
            format!("ready {which:?} #{instance} {route:?} {model}")
        }
        BrainEvent::TextDelta { instance, turn, text } => {
            format!("delta #{instance} turn {} {}", number(turn), text.get())
        }
        BrainEvent::TurnDone { instance, turn, is_error, .. } => {
            format!("turn_done #{instance} turn {} error={is_error}", number(turn))
        }
        BrainEvent::Exited { which, instance, code } => {
            format!("exited {which:?} #{instance} {code:?}")
        }
        BrainEvent::RateLimit(usage) => format!("rate_limit {usage:?}"),
    }
}

/// The exit code the kill of a held stub gives: on Windows the Job Object's termination code,
/// on Linux none, since a signal ended it.
const KILLED: Option<i32> = if cfg!(windows) { Some(1) } else { None };

/// The environments the stub recorded beside its script, one per process it ran as.
fn recorded_envs(dir: &Path) -> Vec<BTreeMap<String, String>> {
    let text = fs::read_to_string(cwd(dir).join(ENV_FILE)).unwrap_or_default();
    text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

#[tokio::test]
async fn a_brain_is_ready_before_its_first_turn_and_answers_two_turns() {
    let dir = Scratch::new();
    let mut brain = brain(&dir, "brain-two-turns.ndjson");
    start(&mut brain, 3).await.unwrap();
    // The stub has written no `system/init` yet: it writes one only after a user line.
    let ready = next(&mut brain).await.map(|event| summary(&event));
    assert_eq!(
        ready,
        Some(format!("ready Primary #3 Claude {MODEL}")),
        "ready from the readiness check, with the model the spec named"
    );
    assert_eq!(
        answer(&mut brain, 1, "What time is it?").await,
        [
            "delta #3 turn 1 It is ",
            "delta #3 turn 1 half past three.",
            "turn_done #3 turn 1 error=false"
        ],
        "the first turn's text and end, and no Ready at its init"
    );
    assert_eq!(
        answer(&mut brain, 2, "What is on today?").await,
        [
            "delta #3 turn 2 You have ",
            "delta #3 turn 2 one meeting ",
            "delta #3 turn 2 at four.",
            "turn_done #3 turn 2 error=false"
        ],
        "the second turn's, under its own turn id"
    );
    timeout(HANG, brain.stop()).await.unwrap();
    assert_eq!(rest(&mut brain).await, [format!("exited Primary #3 {KILLED:?}")], "stopped");
}

#[tokio::test]
async fn an_interrupt_waits_for_an_init_to_offer_it() {
    let dir = Scratch::new();
    let mut brain = brain(&dir, "brain-two-turns.ndjson");
    start(&mut brain, 1).await.unwrap();
    assert_eq!(
        brain.interrupt().await,
        Err(DriverError::Interrupt(SendError::NotOffered)),
        "before the first turn's init nothing says the CLI takes an interrupt"
    );
    answer(&mut brain, 1, "What time is it?").await;
    // The first turn's init offered `interrupt_receipt_v1`, so the interrupt is written, and
    // the stub's reply settles it without an event.
    timeout(HANG, brain.interrupt()).await.unwrap().unwrap();
    let second = answer(&mut brain, 2, "What is on today?").await;
    assert_eq!(
        second.last().map(String::as_str),
        Some("turn_done #1 turn 2 error=false"),
        "the next turn plays after the interrupt: {second:?}"
    );
    timeout(HANG, brain.stop()).await.unwrap();
}

#[test]
fn a_brain_whose_eileen_server_failed_is_never_ready() {
    let dir = Scratch::new();
    let (events, logs) = with_logs(async {
        let mut brain = brain(&dir, "driver-no-eileen.ndjson");
        let started = start(&mut brain, 5).await;
        assert_eq!(started, Err(DriverError::EileenNotConnected), "refused at mcp_status");
        let message = "What time is it?".to_owned();
        assert_eq!(brain.turn(turn(1), message).await, Err(DriverError::NoSession), "no turn");
        rest(&mut brain).await
    });
    assert_eq!(events.len(), 1, "no Ready, only the exit: {events:?}");
    assert!(events[0].starts_with("exited Primary #5 "), "stamped with its instance: {events:?}");
    assert_eq!(refusals(&logs), [DriverError::EileenNotConnected.to_string()], "logged");
    assert!(faults(&logs).is_empty(), "a refusal is no fault");
    assert_eq!(recorded_envs(&dir).len(), 1, "started once: a missing server is not retried");
}

#[test]
fn a_turns_init_that_reports_a_memory_folder_kills_the_brain_at_that_line() {
    let dir = Scratch::new();
    let (events, logs) = with_logs(async {
        let mut brain = brain(&dir, "driver-memory-path.ndjson");
        start(&mut brain, 2).await.unwrap();
        let message = "What time is it?".to_owned();
        timeout(HANG, brain.turn(turn(1), message.clone())).await.unwrap().unwrap();
        let events = rest(&mut brain).await;
        assert_eq!(brain.turn(turn(2), message).await, Err(DriverError::NoSession), "gone");
        events
    });
    assert_eq!(
        events,
        [format!("ready Primary #2 Claude {MODEL}"), format!("exited Primary #2 {KILLED:?}")],
        "nothing of the turn after its init, only the exit"
    );
    assert_eq!(refusals(&logs), [DriverError::MemoryPathReported.to_string()], "logged");
    assert!(!format!("{logs:?}").contains("<data>"), "no log quotes the folder the CLI reported");
}

#[tokio::test]
async fn a_crash_mid_turn_gives_exited_with_its_code_and_no_turn_done() {
    let dir = Scratch::new();
    let mut brain = brain(&dir, "worker-crash.ndjson");
    start(&mut brain, 7).await.unwrap();
    timeout(HANG, brain.turn(turn(1), "Do it".to_owned())).await.unwrap().unwrap();
    assert_eq!(
        rest(&mut brain).await,
        [format!("ready Primary #7 Claude {MODEL}"), "exited Primary #7 Some(3)".to_owned()],
        "the core swaps a brain that exits mid-turn"
    );
}

#[tokio::test]
async fn a_new_instance_starts_after_a_stop_and_the_old_ones_exit_is_still_given() {
    let dir = Scratch::new();
    let mut brain = brain(&dir, "brain-two-turns.ndjson");
    start(&mut brain, 1).await.unwrap();
    assert_eq!(start(&mut brain, 2).await, Err(DriverError::AlreadyStarted), "one at a time");
    // Stopped, and neither its `Ready` nor its `Exited` read.
    timeout(HANG, brain.stop()).await.unwrap();
    start(&mut brain, 2).await.unwrap();
    assert_eq!(
        answer(&mut brain, 1, "What time is it?").await,
        [
            format!("exited Primary #1 {KILLED:?}"),
            format!("ready Primary #2 Claude {MODEL}"),
            "delta #2 turn 1 It is ".to_owned(),
            "delta #2 turn 1 half past three.".to_owned(),
            "turn_done #2 turn 1 error=false".to_owned(),
        ],
        "the old instance's exit, then the new instance's events under its own number"
    );
    timeout(HANG, brain.stop()).await.unwrap();
    assert_eq!(recorded_envs(&dir).len(), 2, "two processes");
}

#[tokio::test]
async fn a_start_dropped_before_it_returns_still_gives_its_instances_exit() {
    let dir = Scratch::new();
    let mut brain = brain(&dir, "brain-two-turns.ndjson");
    {
        let start = BrainStart { spec: spec(), which: BrainSlot::Primary, instance: 4 };
        let redactor = Arc::new(Redactor::new());
        let mut starting = pin!(brain.start(start, &redactor));
        let polled = poll_fn(|cx| Poll::Ready(starting.as_mut().poll(cx))).await;
        assert!(polled.is_pending(), "the start waits for the instance to be ready");
    }
    assert_eq!(
        rest(&mut brain).await,
        ["exited Primary #4 None"],
        "the core is told the instance it asked for will never be ready"
    );
    start(&mut brain, 5).await.unwrap();
    let ready = next(&mut brain).await.map(|event| summary(&event));
    assert_eq!(ready, Some(format!("ready Primary #5 Claude {MODEL}")), "the next one starts");
    timeout(HANG, brain.stop()).await.unwrap();
}

#[tokio::test]
async fn a_brain_instance_starts_with_only_the_allowlist_and_vendor_memory_off() {
    let dir = Scratch::new();
    let mut brain = brain(&dir, "brain-two-turns.ndjson");
    start(&mut brain, 1).await.unwrap();
    let envs = recorded_envs(&dir);
    assert_eq!(envs.len(), 1, "one process");
    let env = &envs[0];
    // A name starting with `=` is Windows' own record of a drive's folder, not a variable.
    let extra: Vec<&String> = env
        .keys()
        .filter(|name| !name.starts_with('='))
        .filter(|name| {
            let listed = |list: &[&str]| list.iter().any(|known| known.eq_ignore_ascii_case(name));
            !listed(&BRAIN_ALLOWLIST) && !listed(&SESSION_VARS)
        })
        .collect();
    assert!(extra.is_empty(), "only the allowlist and the session's own variables: {extra:?}");
    let get = |name: &str| env.get(name).map(String::as_str);
    assert_eq!(get("PATH"), Some(USER_PATH), "an allowlisted variable is kept");
    assert_eq!(get("CLAUDE_CODE_DISABLE_AUTO_MEMORY"), Some("1"), "vendor memory off (D77)");
    assert_eq!(get("ENABLE_CLAUDEAI_MCP_SERVERS"), Some("false"), "connectors off");
    assert_eq!(get("EILEEN_SESSION_ID"), Some(session_id().to_string().as_str()), "its id");
    timeout(HANG, brain.stop()).await.unwrap();
}
