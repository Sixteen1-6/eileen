//! Claude brain readiness and turn boundaries against the supervised stub (WP3 acceptance 2).
//! Its script starts at `await_user`, so no init can make the session ready.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::harness::{
    BrainEvent, BrainExit, BrainSlot, Effort, EnvPolicy, FailedCall, ServiceProblem, SessionSpec,
};
use eileen_contracts::ids::TurnId;
use eileen_contracts::jobs::{JobKind, Route, Toolset};
use eileen_harness::session::HostEnv;
use eileen_harness::stream::control::SendError;
use eileen_harness::{AnyBrain, BrainBackend as _, DriverError, HarnessConfig, brain_for};
use eileen_stub_harness::SCRIPT_ENV;
use eileen_trace::{Redactor, names};
use serde_json::{Value, json};
use tokio::time::{self, timeout};

use super::signed_out::{ACCOUNTS, BUSY, SIGN_IN, failed_turn};
use super::worker::{Scratch, faults, refusals, script, spec, with_logs};

const HANG: Duration = Duration::from_secs(20);
/// The readiness deadline of the test whose stub never gets ready: a real wait, as in `it::worker`.
const SHORT_DEADLINE: Duration = Duration::from_secs(1);
const SLOT: BrainSlot = BrainSlot::Spare;
pub(super) const INSTANCE: u32 = 17;
pub(super) const TURN_ONE: TurnId = TurnId::from_parts(1, 1);
pub(super) const TURN_TWO: TurnId = TurnId::from_parts(1, 2);
pub(super) const TURNS: &str =
    include_str!("../../../../tests/harness-scripts/brain-two-turns.ndjson");

fn brain(dir: &Path, lines: &str) -> (AnyBrain, SessionSpec) {
    brain_running(dir, lines, PathBuf::from(env!("CARGO_BIN_EXE_eileen-stub-harness")), HANG)
}

/// [`brain`], with `claude_exe` as its CLI and `init_deadline` as its readiness deadline.
fn brain_running(
    dir: &Path,
    lines: &str,
    claude_exe: PathBuf,
    init_deadline: Duration,
) -> (AnyBrain, SessionSpec) {
    let spec = SessionSpec {
        kind: JobKind::Act,
        toolsets: vec![Toolset::Brain, Toolset::Act],
        env: EnvPolicy::ConstructedAllowlist,
        effort: Some(Effort::Low),
        append_system_prompt: "You are Eileen.".to_owned(),
        builtin_tools: Vec::new(),
        allowed_tools: Vec::new(),
        ..spec()
    };
    let cwd = dir.join(&spec.cwd);
    fs::create_dir_all(&cwd).unwrap();
    fs::write(cwd.join("stub.ndjson"), lines).unwrap();
    // The brain's allowlist must leave this out. A leaked variable would play a failed start.
    let failed = script("driver-no-eileen.ndjson").display().to_string();
    let mut vars = vec![(SCRIPT_ENV.to_owned(), failed)];
    if let Some(root) = std::env::var_os("SystemRoot") {
        vars.push(("SystemRoot".to_owned(), root.to_string_lossy().into_owned()));
    }
    let cfg = HarnessConfig {
        data_dir: dir.to_owned(),
        shim_exe: dir.join("eileen-shim"),
        claude_exe,
        host: HostEnv { vars, names_ignore_case: cfg!(windows), ..HostEnv::default() },
        init_deadline,
        ..HarnessConfig::default()
    };
    (brain_for(Route::CLAUDE, &cfg).unwrap(), spec)
}

pub(super) async fn next(brain: &mut AnyBrain) -> Option<BrainEvent> {
    timeout(HANG, brain.next_event()).await.expect("the brain hung")
}

pub(super) async fn ready(dir: &Path, lines: &str) -> AnyBrain {
    let (mut brain, spec) = brain(dir, lines);
    let model = spec.model.clone();
    let redactor = Arc::new(Redactor::new());
    timeout(HANG, brain.start(spec, SLOT, INSTANCE, &redactor)).await.unwrap().unwrap();
    assert_eq!(
        next(&mut brain).await,
        Some(BrainEvent::Ready { which: SLOT, instance: INSTANCE, route: Route::CLAUDE, model }),
        "the control exchange gives Ready before any user line"
    );
    brain
}

pub(super) async fn prompt(brain: &mut AnyBrain, turn: TurnId, question: &str) {
    brain.turn(turn, question.to_owned()).await.unwrap();
    assert_eq!(
        brain.turn(TurnId::from_parts(1, 3), "another question".to_owned()).await,
        Err(DriverError::TurnInProgress),
        "a second prompt cannot take over the current answer"
    );
}

pub(super) async fn delta(brain: &mut AnyBrain, turn: TurnId, expected: &str) {
    let event = next(brain).await;
    assert!(
        matches!(&event, Some(BrainEvent::TextDelta { instance: INSTANCE, turn: id, text })
            if *id == turn && text.get() == expected),
        "only this turn's deltas, with no second Ready: {event:?}"
    );
}

/// The rest of an answer, word by word, and the end of its text.
pub(super) async fn finish_answer(brain: &mut AnyBrain, turn: TurnId, deltas: &[&str]) {
    for expected in deltas {
        delta(brain, turn, expected).await;
    }
    delta(brain, turn, "\n\n").await;
    done(brain, turn).await;
}

async fn done(brain: &mut AnyBrain, turn: TurnId) {
    let done = next(brain).await;
    assert!(
        matches!(done, Some(BrainEvent::TurnDone {
            instance: INSTANCE, turn: id, context_tokens: 5_192, is_error: false, ..
        }) if id == turn),
        "the result ends the same turn: {done:?}"
    );
}

async fn first_answer(brain: &mut AnyBrain) {
    prompt(brain, TURN_ONE, "What time is it?").await;
    finish_answer(brain, TURN_ONE, &["It is ", "half past three."]).await;
}

async fn exited(brain: &mut AnyBrain, why: BrainExit) {
    let event = next(brain).await;
    assert!(
        matches!(event, Some(BrainEvent::Exited { which: SLOT, instance: INSTANCE, reason, .. })
            if reason == why),
        "only the instance's exit, for {why:?}: {event:?}"
    );
    assert_eq!(next(brain).await, None, "the exit is final");
    assert_eq!(
        brain.turn(TURN_TWO, "go on".to_owned()).await,
        Err(DriverError::NoSession),
        "no more turns"
    );
}

#[tokio::test]
async fn ready_precedes_both_turns_and_never_repeats() {
    let dir = Scratch::new();
    let mut brain = ready(&dir, TURNS).await;
    assert_eq!(
        brain.interrupt().await,
        Err(DriverError::Interrupt(SendError::NotBegun)),
        "nothing runs yet"
    );
    first_answer(&mut brain).await;
    prompt(&mut brain, TURN_TWO, "What's next?").await;
    finish_answer(&mut brain, TURN_TWO, &["You have ", "one meeting ", "at four."]).await;
    timeout(HANG, brain.stop()).await.unwrap();
    exited(&mut brain, BrainExit::Ordered).await;
}

#[tokio::test]
async fn an_interrupted_turn_runs_until_its_own_result() {
    let dir = Scratch::new();
    let mut brain = ready(&dir, TURNS).await;
    prompt(&mut brain, TURN_ONE, "What time is it?").await;
    delta(&mut brain, TURN_ONE, "It is ").await;
    brain.interrupt().await.unwrap();
    assert_eq!(
        brain.turn(TURN_TWO, "What's next?".to_owned()).await,
        Err(DriverError::TurnInProgress),
        "the CLI could fold it into the answer it is ending"
    );
    // The script goes on with the old answer even after the interrupt.
    finish_answer(&mut brain, TURN_ONE, &["half past three."]).await;
    prompt(&mut brain, TURN_TWO, "What's next?").await;
    finish_answer(&mut brain, TURN_TWO, &["You have ", "one meeting ", "at four."]).await;
    timeout(HANG, brain.stop()).await.unwrap();
    exited(&mut brain, BrainExit::Ordered).await;
}

#[tokio::test]
async fn a_turn_takes_no_interrupt_before_its_own_init() {
    let dir = Scratch::new();
    let mut brain = ready(&dir, TURNS).await;
    let refused = Err(DriverError::Interrupt(SendError::NotBegun));
    prompt(&mut brain, TURN_ONE, "What time is it?").await;
    assert_eq!(brain.interrupt().await, refused);
    finish_answer(&mut brain, TURN_ONE, &["It is ", "half past three."]).await;
    assert_eq!(brain.interrupt().await, refused, "nothing runs");
    prompt(&mut brain, TURN_TWO, "What's next?").await;
    assert_eq!(
        brain.interrupt().await,
        refused,
        "the first turn's init offered it, not this one's"
    );
    delta(&mut brain, TURN_TWO, "You have ").await;
    brain.interrupt().await.unwrap();
    timeout(HANG, brain.stop()).await.unwrap();
    exited(&mut brain, BrainExit::Ordered).await;
}

/// A turn that gives these lines after its init. The stub leaves stdout open with nothing more to
/// say.
fn turn_with(events: &[Value]) -> String {
    let mut script = TURNS.lines().take(2).collect::<Vec<_>>().join("\n");
    for event in events {
        write!(script, "\n{}", json!({"kind": "event", "json": event})).unwrap();
    }
    script
}

/// The first line of the script that has `what` in it.
fn line_with(what: &str) -> &'static str {
    TURNS.lines().find(|line| line.contains(what)).unwrap()
}

/// The delta proves the driver has read the init and any preceding tool events.
async fn stalled(dir: &Path, events: &[Value]) -> AnyBrain {
    let script = format!("{}\n{}", turn_with(events), line_with("text_delta"));
    let mut brain = ready(dir, &script).await;
    prompt(&mut brain, TURN_ONE, "What time is it?").await;
    delta(&mut brain, TURN_ONE, "It is ").await;
    brain
}

/// Drop a read as a command arriving in a select would. Advance explicitly because a
/// Windows pipe may keep a blocking thread busy and prevent automatic clock advances.
async fn still_answering(brain: &mut AnyBrain, seconds: u64) {
    tokio::select! {
        biased;
        event = brain.next_event() => panic!("turn ended early: {event:?}"),
        () = time::advance(Duration::from_secs(seconds)) => {}
    }
    assert_eq!(brain.turn(TURN_TWO, "another".to_owned()).await, Err(DriverError::TurnInProgress));
}

#[tokio::test]
async fn a_silent_turn_expires_even_when_reads_are_dropped() {
    let dir = Scratch::new();
    let mut brain = stalled(&dir, &[]).await;
    time::pause();
    for seconds in [10, 10, 9] {
        still_answering(&mut brain, seconds).await;
    }
    time::advance(Duration::from_secs(2)).await;
    // The OS waits for the child on the real clock.
    time::resume();
    exited(&mut brain, BrainExit::TimedOut).await;
}

#[tokio::test]
async fn only_outstanding_eileen_tools_pause_the_silence_deadline() {
    let dir = Scratch::new();
    let mut events = vec![
        json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","name":"mcp__eileen__apps_resolve","id":"slow"},
            {"type":"tool_use","name":"mcp__eileen__jobs_status","id":"fast"},
            {"type":"tool_use","name":"other","id":"unrelated"}
        ]}}),
        json!({"type":"user","message":{"content":[
            {"type":"tool_result","tool_use_id":"fast"}
        ]}}),
    ];
    let mut brain = stalled(&dir, &events).await;
    time::pause();
    // The second tool is done. The first can still be waiting for Resolve's bridge.
    still_answering(&mut brain, 60).await;
    // Even a lost result pauses for at most MCP_TOOL_TIMEOUT (150 s by default).
    time::advance(Duration::from_secs(121)).await;
    time::resume();
    exited(&mut brain, BrainExit::TimedOut).await;

    // An error also finishes the call. An unrelated tool buys no extra time.
    events.push(json!({"type":"user","message":{"content":[
        {"type":"tool_result","tool_use_id":"slow","is_error":true}
    ]}}));
    let mut brain = stalled(&dir, &events).await;
    time::pause();
    time::advance(Duration::from_secs(31)).await;
    time::resume();
    exited(&mut brain, BrainExit::TimedOut).await;
}

/// Text that comes word by word.
pub(super) fn streamed(text: &str) -> Value {
    json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,
        "delta":{"type":"text_delta","text":text}}})
}

/// The start or the end of something in a message that streams.
pub(super) fn partial(kind: &str) -> Value {
    json!({"type":"stream_event","event":{"type":kind}})
}

/// A block the model has finished. The CLI writes it whole, before the end of the block's stream
/// (the vendor's page on streamed output).
fn whole(block: &Value) -> Value {
    json!({"type":"assistant","message":{"role":"assistant","content":[block]}})
}

/// A turn in which she says something, looks something up and has a table for the answer.
fn looks_it_up() -> [Vec<Value>; 2] {
    let (before, after) = ("Let me check that.", "---hud---\n| Four | A meeting |");
    let text = |text: &str| whole(&json!({"type":"text","text":text}));
    let call = json!({"type":"tool_use","name":"mcp__eileen__jobs_status","id":"call","input":{}});
    let result = json!({"type":"user","message":{"content":[
        {"type":"tool_result","tool_use_id":"call","content":"One meeting."}
    ]}});
    let start = [partial("message_start"), partial("content_block_start")];
    let mut asks = start.to_vec();
    asks.extend([streamed("Let me "), streamed("check that."), text(before)]);
    asks.extend([partial("content_block_stop"), partial("content_block_start"), whole(&call)]);
    asks.extend([partial("content_block_stop"), partial("message_stop")]);
    let mut answers = vec![result];
    answers.extend(start);
    answers.extend([streamed(after), text(after), partial("content_block_stop")]);
    [asks, answers]
}

#[tokio::test]
async fn what_she_says_before_a_tool_call_ends_while_the_tool_runs() {
    let dir = Scratch::new();
    let [asks, answers] = looks_it_up();
    let mut brain = ready(&dir, &turn_with(&asks)).await;
    prompt(&mut brain, TURN_ONE, "What's next?").await;
    // The tool never answers here, and the core speaks a sentence once it knows that it is over.
    for text in ["Let me ", "check that.", "\n\n"] {
        delta(&mut brain, TURN_ONE, text).await;
    }
    timeout(HANG, brain.stop()).await.unwrap();

    // The marker for the screen counts only at the start of a line.
    let turn = [asks, answers].concat();
    let script = format!("{}\n{}", turn_with(&turn), line_with(r#""type":"result""#));
    let mut brain = ready(&dir, &script).await;
    prompt(&mut brain, TURN_ONE, "What's next?").await;
    let text = ["Let me ", "check that.", "\n\n", "---hud---\n| Four | A meeting |"];
    finish_answer(&mut brain, TURN_ONE, &text).await;
}

/// The CLI can ask again without streaming after a damaged stream, and some gateways never stream.
#[tokio::test]
async fn an_answer_that_did_not_stream_is_told_whole() {
    let dir = Scratch::new();
    let answer = [whole(&json!({"type":"text","text":"It is half past three."}))];
    let script = format!("{}\n{}", turn_with(&answer), line_with(r#""type":"result""#));
    let mut brain = ready(&dir, &script).await;
    prompt(&mut brain, TURN_ONE, "What time is it?").await;
    delta(&mut brain, TURN_ONE, "It is half past three.\n\n").await;
    done(&mut brain, TURN_ONE).await;
}

#[tokio::test]
async fn a_crash_after_ready_keeps_the_instances_exit_code() {
    let dir = Scratch::new();
    let start = TURNS.lines().take(2).collect::<Vec<_>>().join("\n");
    let lines = format!("{start}\n{{\"kind\":\"crash\",\"code\":3}}\n");
    let mut brain = ready(&dir, &lines).await;
    brain.turn(TURN_ONE, "What time is it?".to_owned()).await.unwrap();
    assert_eq!(
        next(&mut brain).await,
        Some(BrainEvent::Exited {
            which: SLOT,
            instance: INSTANCE,
            code: Some(3),
            reason: BrainExit::Other
        })
    );
    assert_eq!(next(&mut brain).await, None);
}

#[test]
fn a_second_turn_cannot_use_the_first_turns_init() {
    let dir = Scratch::new();
    let (first, second) = TURNS.rsplit_once(r#""subtype":"init""#).unwrap();
    let lines = format!(r#"{first}"subtype":"notice"{second}"#);
    let ((), logs) = with_logs(async {
        let mut brain = ready(&dir, &lines).await;
        first_answer(&mut brain).await;
        prompt(&mut brain, TURN_TWO, "What's next?").await;
        exited(&mut brain, BrainExit::Other).await;
    });
    assert_eq!(refusals(&logs), [DriverError::MissingInit.to_string()]);
    assert!(!format!("{logs:?}").contains("You have "), "no CLI text in the log");
}

#[test]
fn an_extra_server_at_init_stops_the_brain_before_its_text() {
    let dir = Scratch::new();
    let lines = TURNS.replacen(
        r#""mcp_servers":["#,
        r#""mcp_servers":[{"name":"unexpected-connector","status":"connected"},"#,
        1,
    );
    let ((), logs) = with_logs(async {
        let mut brain = ready(&dir, &lines).await;
        prompt(&mut brain, TURN_ONE, "What time is it?").await;
        exited(&mut brain, BrainExit::Other).await;
    });
    assert_eq!(refusals(&logs), [DriverError::UnexpectedMcpServer.to_string()]);
    assert!(!format!("{logs:?}").contains("unexpected-connector"));
}

#[test]
fn a_worker_spec_cannot_start_a_brain() {
    let dir = Scratch::new();
    let ((), logs) = with_logs(async {
        let (mut brain, _) = brain(&dir, TURNS);
        let redactor = Arc::new(Redactor::new());
        let started = brain.start(spec(), SLOT, INSTANCE, &redactor).await;
        assert_eq!(started, Err(DriverError::NotBrain));
        assert_eq!(redactor.literal_count(), 0);
        exited(&mut brain, BrainExit::Other).await;
    });
    assert_eq!(faults(&logs), [DriverError::NotBrain.to_string()]);
}

#[test]
fn a_cli_that_is_not_there_is_the_reason_and_is_logged_once() {
    let dir = Scratch::new();
    let gone = DriverError::Spawn { kind: std::io::ErrorKind::NotFound };
    // Gone since Eileen started, as an update leaves the release it replaced, and never found.
    for (exe, error) in
        [(dir.join("no-such-claude"), gone), (PathBuf::new(), DriverError::NoExecutable)]
    {
        let ((), logs) = with_logs(async {
            let (mut brain, spec) = brain_running(&dir, TURNS, exe, HANG);
            let redactor = Arc::new(Redactor::new());
            let started = brain.start(spec, SLOT, INSTANCE, &redactor).await;
            assert_eq!(started, Err(error));
            assert_eq!(redactor.literal_count(), 0, "the session released its tokens");
            exited(&mut brain, BrainExit::CliNotFound).await;
        });
        assert_eq!(faults(&logs), [error.to_string()]);
        assert!(!format!("{logs:?}").contains("no-such-claude"), "no path in the log");
    }
}

#[test]
fn a_brain_not_ready_by_its_deadline_took_too_long() {
    let dir = Scratch::new();
    let pending = fs::read_to_string(script("driver-pending.ndjson")).unwrap();
    let ((), logs) = with_logs(async {
        let exe = PathBuf::from(env!("CARGO_BIN_EXE_eileen-stub-harness"));
        let (mut brain, spec) = brain_running(&dir, &pending, exe, SHORT_DEADLINE);
        let redactor = Arc::new(Redactor::new());
        let started = timeout(HANG, brain.start(spec, SLOT, INSTANCE, &redactor)).await.unwrap();
        assert_eq!(started, Err(DriverError::ReadyDeadline { secs: 1 }));
        exited(&mut brain, BrainExit::TimedOut).await;
    });
    assert_eq!(faults(&logs), [DriverError::ReadyDeadline { secs: 1 }.to_string()]);
}

/// The brain whose first question fails as [`failed_turn`] plays it ends for `why`. The log has
/// `error`, and none of the CLI's words.
#[track_caller]
fn failed_turn_ends_the_brain(
    (init_first, cause, text): (bool, &str, &str),
    why: BrainExit,
    error: DriverError,
) {
    let dir = Scratch::new();
    let ((), logs) = with_logs(async {
        let mut brain = ready(&dir, &failed_turn(TURNS, init_first, cause, text)).await;
        brain.turn(TURN_ONE, "What time is it?".to_owned()).await.unwrap();
        exited(&mut brain, why).await;
    });
    assert_eq!(refusals(&logs), [error.to_string()]);
    assert_eq!(faults(&logs), [format!("a call to the model failed: {cause}")]);
    assert!(!format!("{logs:?}").contains(text), "no CLI text in the log");
}

#[test]
fn a_signed_out_cli_ends_the_brain_with_that_reason() {
    let never = "Not logged in \u{b7} Please run /login";
    let expired = "Failed to authenticate: OAuth session expired and could not be refreshed";
    // The words change with the CLI, and it does not mark every missing sign-in as one.
    let marked = "Your session has ended.";
    let unmarked = "Login expired \u{b7} Run /login to sign in again";
    for (init_first, cause, text) in [
        (true, SIGN_IN, never),
        (true, SIGN_IN, expired),
        (true, SIGN_IN, marked),
        (true, "invalid_request", unmarked),
        (false, SIGN_IN, never),
    ] {
        let turn = (init_first, cause, text);
        failed_turn_ends_the_brain(turn, BrainExit::SignedOut, DriverError::SignedOut);
    }
}

#[test]
fn an_account_the_vendor_does_not_serve_ends_the_brain_with_that_reason() {
    for (problem, cause, text) in ACCOUNTS {
        for init_first in [true, false] {
            let turn = (init_first, cause, text);
            let (why, error) = (BrainExit::Account(problem), DriverError::Account(problem));
            failed_turn_ends_the_brain(turn, why, error);
        }
    }
}

/// Another failure is the turn's end alone, but not before the init: the turn never began, and
/// nothing says that the process is any use.
#[test]
fn a_failed_call_that_is_no_missing_sign_in_is_not_told_as_one() {
    let dir = Scratch::new();
    let (cause, text) = BUSY;
    for init_first in [true, false] {
        let ((), logs) = with_logs(async {
            let mut brain = ready(&dir, &failed_turn(TURNS, init_first, cause, text)).await;
            brain.turn(TURN_ONE, "What time is it?".to_owned()).await.unwrap();
            let busy =
                FailedCall { problem: ServiceProblem::Busy, retry_in_ms: None, starts_over: false };
            let (instance, turn, failed) = (INSTANCE, TURN_ONE, Some(busy));
            assert_eq!(
                next(&mut brain).await,
                Some(BrainEvent::Service { instance, turn, failed })
            );
            if init_first {
                let end = next(&mut brain).await;
                assert!(
                    matches!(end, Some(BrainEvent::TurnDone { is_error: true, .. })),
                    "{end:?}"
                );
                timeout(HANG, brain.stop()).await.unwrap();
                exited(&mut brain, BrainExit::Ordered).await;
            } else {
                exited(&mut brain, BrainExit::Other).await;
            }
        });
        let missing = DriverError::MissingInit.to_string();
        assert_eq!(refusals(&logs), if init_first { vec![] } else { vec![missing] });
        assert_eq!(faults(&logs), [format!("a call to the model failed: {cause}")]);
    }
}

#[tokio::test]
async fn a_failed_readiness_check_gives_only_exited() {
    let dir = Scratch::new();
    let lines = fs::read_to_string(script("driver-no-eileen.ndjson")).unwrap();
    let (mut brain, spec) = brain(&dir, &lines);
    let redactor = Arc::new(Redactor::new());
    let started = timeout(HANG, brain.start(spec, SLOT, INSTANCE, &redactor)).await.unwrap();
    assert_eq!(started, Err(DriverError::EileenNotConnected), "failed at mcp_status");
    assert_eq!(redactor.literal_count(), 0, "the session released its tokens");
    exited(&mut brain, BrainExit::Other).await;
}

#[tokio::test]
async fn a_memory_path_on_the_first_turn_stops_the_brain_before_its_text() {
    let dir = Scratch::new();
    let lines =
        TURNS.replacen(r#""tools":[]"#, r#""tools":[],"memory_paths":{"auto":"unexpected"}"#, 1);
    let mut brain = ready(&dir, &lines).await;
    brain.turn(TURN_ONE, "What time is it?".to_owned()).await.unwrap();
    exited(&mut brain, BrainExit::Other).await;
}

#[test]
fn a_brains_compaction_is_logged_and_a_refused_init_still_says_what_did_not_load() {
    let dir = Scratch::new();
    let compacted = r#"{"kind":"event","json":{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"manual"}}}"#;
    let (first, second) = TURNS.rsplit_once(r#""status":"connected""#).unwrap();
    let (start, rest) = second.split_once(r#""model":"#).unwrap();
    let error = r#""mcp_server_errors":[{"name":"eileen","type":"invalid-config"}],"model":"#;
    let script = format!(r#"{first}"status":"failed"{start}{error}{rest}"#);
    let mut lines: Vec<&str> = script.lines().collect();
    lines.insert(2, compacted);
    let ((), logs) = with_logs(async {
        let mut brain = ready(&dir, &lines.join("\n")).await;
        first_answer(&mut brain).await;
        brain.turn(TURN_TWO, "What's next?".to_owned()).await.unwrap();
        exited(&mut brain, BrainExit::Other).await;
    });
    assert_eq!(logs.events_named(names::WORKER_COMPACTED)[0].fields["trigger"], "manual");
    assert_eq!(refusals(&logs), [DriverError::EileenNotConnected.to_string()]);
    let failed = logs.events_named(names::WORKER_LOAD_FAILED);
    assert_eq!(failed[0].fields["part_name"], "eileen", "logged before the refusal");
    assert_eq!(failed[0].fields["error_type"], "invalid-config");
}

#[tokio::test]
async fn a_cli_whose_guard_may_fail_open_stops_the_brain_before_its_text() {
    let dir = Scratch::new();
    let lines =
        TURNS.replace(r#""claude_code_version":"2.1.304""#, r#""claude_code_version":"2.1.294""#);
    assert_ne!(lines, TURNS, "the script names the CLI it was recorded on");
    let mut brain = ready(&dir, &lines).await;
    brain.turn(TURN_ONE, "What time is it?".to_owned()).await.unwrap();
    exited(&mut brain, BrainExit::CliTooOld).await;
}

#[tokio::test]
async fn losing_eileen_at_the_second_init_stops_the_brain_before_its_text() {
    let dir = Scratch::new();
    let (first, second) = TURNS.rsplit_once(r#""status":"connected""#).unwrap();
    let lines = format!(r#"{first}"status":"failed"{second}"#);
    let mut brain = ready(&dir, &lines).await;
    first_answer(&mut brain).await;
    brain.turn(TURN_TWO, "What's next?".to_owned()).await.unwrap();
    exited(&mut brain, BrainExit::Other).await;
}
