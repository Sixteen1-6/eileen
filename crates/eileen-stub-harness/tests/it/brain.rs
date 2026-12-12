//! Claude brain readiness and turn boundaries against the supervised stub (WP3 acceptance 2).
//! Its script starts at `await_user`, so no init can make the session ready.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::harness::{BrainEvent, BrainSlot, Effort, EnvPolicy, SessionSpec};
use eileen_contracts::ids::TurnId;
use eileen_contracts::jobs::{JobKind, Route, Toolset};
use eileen_harness::session::HostEnv;
use eileen_harness::stream::control::SendError;
use eileen_harness::{AnyBrain, BrainBackend as _, DriverError, HarnessConfig, brain_for};
use eileen_stub_harness::SCRIPT_ENV;
use eileen_trace::Redactor;
use tokio::time::timeout;

use super::worker::{Scratch, script, spec};

const HANG: Duration = Duration::from_secs(20);
const SLOT: BrainSlot = BrainSlot::Spare;
const INSTANCE: u32 = 17;
const TURN_ONE: TurnId = TurnId::from_parts(1, 1);
const TURN_TWO: TurnId = TurnId::from_parts(1, 2);
const TURNS: &str = include_str!("../../../../tests/harness-scripts/brain-two-turns.ndjson");

fn brain(dir: &Path, lines: &str) -> (AnyBrain, SessionSpec) {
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
        claude_exe: PathBuf::from(env!("CARGO_BIN_EXE_eileen-stub-harness")),
        host: HostEnv { vars, names_ignore_case: cfg!(windows), ..HostEnv::default() },
        init_deadline: HANG,
        ..HarnessConfig::default()
    };
    (brain_for(Route::Claude, &cfg).unwrap(), spec)
}

async fn next(brain: &mut AnyBrain) -> Option<BrainEvent> {
    timeout(HANG, brain.next_event()).await.expect("the brain hung")
}

async fn ready(dir: &Path, lines: &str) -> AnyBrain {
    let (mut brain, spec) = brain(dir, lines);
    let model = spec.model.clone();
    let redactor = Arc::new(Redactor::new());
    timeout(HANG, brain.start(spec, SLOT, INSTANCE, &redactor)).await.unwrap().unwrap();
    assert_eq!(
        next(&mut brain).await,
        Some(BrainEvent::Ready { which: SLOT, instance: INSTANCE, route: Route::Claude, model }),
        "the control exchange gives Ready before any user line"
    );
    brain
}

async fn answer(brain: &mut AnyBrain, turn: TurnId, question: &str, deltas: &[&str]) {
    brain.turn(turn, question.to_owned()).await.unwrap();
    assert_eq!(
        brain.turn(TurnId::from_parts(1, 3), "another question".to_owned()).await,
        Err(DriverError::TurnInProgress),
        "a second prompt cannot take over the current answer"
    );
    for (index, expected) in deltas.iter().enumerate() {
        let event = next(brain).await;
        assert!(
            matches!(&event, Some(BrainEvent::TextDelta { instance: INSTANCE, turn: id, text })
                if *id == turn && text.get() == *expected),
            "only this turn's deltas, with no second Ready: {event:?}"
        );
        if index == 0 && turn == TURN_ONE {
            // The stub acknowledges the interrupt and keeps playing the recorded turn.
            brain.interrupt().await.expect("the first checked init offers interrupt");
        }
    }
    let done = next(brain).await;
    assert!(
        matches!(done, Some(BrainEvent::TurnDone {
            instance: INSTANCE, turn: id, context_tokens: 5_192, is_error: false, ..
        }) if id == turn),
        "the result ends the same turn: {done:?}"
    );
}

async fn exited(brain: &mut AnyBrain) {
    let event = next(brain).await;
    assert!(
        matches!(event, Some(BrainEvent::Exited { which: SLOT, instance: INSTANCE, .. })),
        "only the instance's exit: {event:?}"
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
        Err(DriverError::Interrupt(SendError::NotOffered)),
        "readiness alone says nothing about interrupt support"
    );
    answer(&mut brain, TURN_ONE, "What time is it?", &["It is ", "half past three."]).await;
    answer(&mut brain, TURN_TWO, "What's next?", &["You have ", "one meeting ", "at four."]).await;
    timeout(HANG, brain.stop()).await.unwrap();
    exited(&mut brain).await;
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
        Some(BrainEvent::Exited { which: SLOT, instance: INSTANCE, code: Some(3) })
    );
    assert_eq!(next(&mut brain).await, None);
}

#[tokio::test]
async fn a_second_turn_cannot_use_the_first_turns_init() {
    let dir = Scratch::new();
    let (first, second) = TURNS.rsplit_once(r#""subtype":"init""#).unwrap();
    let lines = format!(r#"{first}"subtype":"notice"{second}"#);
    let mut brain = ready(&dir, &lines).await;
    answer(&mut brain, TURN_ONE, "What time is it?", &["It is ", "half past three."]).await;
    brain.turn(TURN_TWO, "What's next?".to_owned()).await.unwrap();
    exited(&mut brain).await;
}

#[tokio::test]
async fn a_worker_spec_cannot_start_a_brain() {
    let dir = Scratch::new();
    let (mut brain, _) = brain(&dir, TURNS);
    let redactor = Arc::new(Redactor::new());
    assert_eq!(brain.start(spec(), SLOT, INSTANCE, &redactor).await, Err(DriverError::NotBrain));
    assert_eq!(redactor.literal_count(), 0);
    exited(&mut brain).await;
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
    exited(&mut brain).await;
}

#[tokio::test]
async fn a_memory_path_on_the_first_turn_stops_the_brain_before_its_text() {
    let dir = Scratch::new();
    let lines =
        TURNS.replacen(r#""tools":[]"#, r#""tools":[],"memory_paths":{"auto":"unexpected"}"#, 1);
    let mut brain = ready(&dir, &lines).await;
    brain.turn(TURN_ONE, "What time is it?".to_owned()).await.unwrap();
    exited(&mut brain).await;
}

#[tokio::test]
async fn losing_eileen_at_the_second_init_stops_the_brain_before_its_text() {
    let dir = Scratch::new();
    let (first, second) = TURNS.rsplit_once(r#""status":"connected""#).unwrap();
    let lines = format!(r#"{first}"status":"failed"{second}"#);
    let mut brain = ready(&dir, &lines).await;
    answer(&mut brain, TURN_ONE, "What time is it?", &["It is ", "half past three."]).await;
    brain.turn(TURN_TWO, "What's next?".to_owned()).await.unwrap();
    exited(&mut brain).await;
}
