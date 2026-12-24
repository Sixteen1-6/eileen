use std::sync::{Arc, Mutex};

use eileen_contracts::core_io::{Input, ShimRole};
use eileen_contracts::harness::{
    BrainEvent, BrainExit, BrainSlot, EnvPolicy, HookEndpoint, ShimEndpoint,
};
use eileen_contracts::ids::{Envelope, SessionId, TraceCtx, TurnId, WorkerSessionId};
use eileen_contracts::jobs::{Route, Toolset, TurnAuthority};
use eileen_contracts::ports::{Backpressure, InputSink};
use eileen_trace::Redactor;
use eileen_trace::names;
use eileen_trace::test_support::capture;
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;

use super::{
    BOUNDARY, BrainEnd, Command, Driving, ModelIds, Out, PROMPT, Process, Shared, Stop,
    brain_session, brain_spec, drive, prompt, run,
};
use crate::brain::tests::brain_on;
use crate::session::{is_brain, shim_role};
use crate::stream::control::SendError;
use crate::worker::claude::ClaudeSession;
use crate::worker::claude::tests::{HANG, refused, runtime, torn};
use crate::{
    BrainModel, Doing, DriverError, EndpointError, HarnessConfig, SessionEndpoints, SessionGrounds,
};

fn model() -> BrainModel {
    BrainModel { route: Route::CLAUDE, model: "claude-haiku-5-5".to_owned() }
}

#[test]
fn each_instance_has_its_own_session_and_another_run_has_others() {
    let run = SessionId::from_parts(1_700_000_000_000, 41);
    let (one, two) = (brain_session(run, 1), brain_session(run, 2));
    assert_ne!(one, two, "two instances");
    assert_eq!(one, brain_session(run, 1), "the same instance of the same run");
    let next_run = SessionId::from_parts(1_700_000_000_000, 9_000);
    assert_ne!(one, brain_session(next_run, 1), "another run");
    let edge = SessionId::from_parts(5, (1 << 80) - 1);
    assert_ne!(brain_session(edge, 1), brain_session(edge, 2), "the random part wraps");
}

#[test]
fn the_spec_is_a_brain_with_the_allowlist_in_its_own_scratch_folder() {
    let session = brain_session(SessionId::from_parts(1_700_000_000_000, 41), 3);
    let spec = brain_spec(session, &model(), "");
    assert!(is_brain(&spec), "the brain toolset");
    assert_eq!(spec.toolsets, [Toolset::Brain, Toolset::Act], "and act, nothing else");
    assert_eq!(shim_role(&spec), ShimRole::Brain, "its shim's role");
    assert_eq!(spec.env, EnvPolicy::ConstructedAllowlist, "no user environment");
    assert_eq!(spec.cwd, format!("run/{session}/cwd"), "a folder of its own");
    assert_eq!(spec.model, "claude-haiku-5-5", "the resolved id");
    assert!(spec.hook_endpoint.path.is_empty() && spec.shim.pipe.is_empty(), "no endpoint yet");
}

#[test]
fn a_summary_goes_after_the_boundary_and_the_fixed_part_stays_the_same() {
    let fresh = prompt("  ");
    assert_eq!(fresh, PROMPT.trim_end(), "no boundary with nothing after it");
    let recycled = prompt("The user asked about rivers.");
    let (fixed, rest) = recycled.split_once(&format!("\n{BOUNDARY}\n")).expect("the boundary");
    assert_eq!(fixed, fresh, "the cached part is unchanged");
    assert_eq!(rest, "[summary] The user asked about rivers.", "a labelled block, as data");
    assert!(PROMPT.contains("[summary]"), "which the prompt names as background");
}

#[test]
fn the_prompt_is_short_and_plain() {
    // About four characters a token: the plan caps the prompt at 1,500 tokens.
    assert!(PROMPT.len() < 6_000, "{} bytes", PROMPT.len());
    // The markers of section 2.3's turn and reply format, which the core writes or cuts at.
    for marker in ["---hud---", "---ignore---", "[addressee: unsure]", "[interrupted]"] {
        assert!(PROMPT.contains(marker), "the prompt names {marker}");
    }
    assert!(!PROMPT.contains(['\u{2013}', '\u{2014}']), "no dashes");
    assert!(!PROMPT.contains(BOUNDARY), "the boundary is added per spawn");
}

/// Keeps what the harness tells the core.
#[derive(Default)]
struct Told(Mutex<Vec<Input>>);

impl InputSink for Told {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        self.0.lock().unwrap().push(input.body);
        Ok(())
    }
}

/// Opens nothing: these processes end before they need an endpoint.
struct Closed;

impl SessionEndpoints for Closed {
    fn open(
        &self,
        session: WorkerSessionId,
        _role: ShimRole,
        _grounds: &SessionGrounds,
    ) -> Result<(HookEndpoint, ShimEndpoint), EndpointError> {
        panic!("{session} opened")
    }

    fn close(&self, session: WorkerSessionId) {
        panic!("{session} closed")
    }
}

/// Runs a process whose route has no driver, so it ends at once, and gives what the core was
/// told. `slot` does what the component does to the slot's stop flag first.
async fn told(slot: impl FnOnce(watch::Sender<Stop>) -> Option<watch::Sender<Stop>>) -> Vec<Input> {
    let session = SessionId::from_parts(1_700_000_000_000, 41);
    let cfg = HarnessConfig::default();
    let told = Arc::new(Told::default());
    let inputs: Arc<dyn InputSink> = Arc::<Told>::clone(&told);
    let shared = Shared {
        ids: Arc::new(ModelIds::new(&cfg)),
        cfg,
        endpoints: Arc::new(Closed),
        redactor: Arc::new(Redactor::new()),
        out: Out { inputs },
        session,
    };
    let model = BrainModel { route: Route::CODEX, model: "gpt".to_owned() };
    let (_commands, commands) = mpsc::channel(1);
    let (stop, stopped) = watch::channel(None);
    let (_which, which) = watch::channel(BrainSlot::Primary);
    let spec = brain_spec(brain_session(session, 1), &model, "");
    let _held = slot(stop);
    run(shared, Process { instance: 1, spec, model, commands, stop: stopped, which }).await;
    std::mem::take(&mut *told.0.lock().unwrap())
}

#[tokio::test]
async fn a_process_that_ends_as_the_component_stops_tells_the_core_nothing() {
    let why = |inputs: Vec<Input>| match inputs[..] {
        [Input::Brain(BrainEvent::Exited { instance: 1, reason, .. })] => Some(reason),
        _ => None,
    };
    // Its route is not built.
    assert_eq!(why(told(Some).await), Some(BrainExit::BadSetting), "its slot is still held");
    for reason in [BrainExit::Ordered, BrainExit::Other] {
        let stopped = told(|stop| {
            stop.send_replace(Some(reason));
            None
        });
        assert_eq!(why(stopped.await), Some(reason), "what stopped it, and its slot has gone");
    }
    assert!(told(|_stop| None).await.is_empty(), "the component let go of the slot");
}

/// How a ready process on `cli` ends when an interrupt and a turn wait for it, and what the core
/// is told before its `Exited`.
async fn asked(cli: ClaudeSession) -> (BrainEnd, Vec<Input>) {
    let told = Arc::new(Told::default());
    let out = Out { inputs: Arc::<Told>::clone(&told) };
    let (sender, mut commands) = mpsc::channel(2);
    let (turn, message) = (TurnId::from_parts(1, 1), "What time is it?".to_owned());
    let (authority, ctx) = (TurnAuthority::Addressed, TraceCtx::default());
    sender.try_send(Command::Interrupt).unwrap();
    sender.try_send(Command::Turn { turn, message, authority, ctx }).unwrap();
    let (_stop, stop) = watch::channel(None);
    let (_which, which) = watch::channel(BrainSlot::Primary);
    let doing = Doing::default().enter(WorkerSessionId::from_parts(1, 1));
    let driving = Driving { commands: &mut commands, stop, which, instance: 1, doing, out: &out };
    let end = timeout(HANG, drive(&mut brain_on(cli), driving)).await.unwrap().unwrap();
    (end, std::mem::take(&mut *told.0.lock().unwrap()))
}

#[test]
fn a_question_that_finds_the_process_ending_is_left_to_the_exit_that_says_why() {
    // A failed `result` had it killed, and it is not seen to exit yet.
    let signed_out: fn() -> ClaudeSession = || refused(DriverError::SignedOut);
    let broken = DriverError::Write { kind: std::io::ErrorKind::Interrupted };
    for (cli, why, faults) in [
        (signed_out, BrainExit::SignedOut, vec![]),
        // Its stdin fails as the question is written. The interrupt came while it still ran.
        (torn, BrainExit::Other, vec![SendError::NotOffered.to_string(), broken.to_string()]),
    ] {
        let ((end, told), logs) = capture(|| runtime().block_on(async { asked(cli()).await }));
        assert_eq!(end.reason, why);
        assert!(told.is_empty(), "an end of the turn before the reason: {told:?}");
        let logged = logs.events_named(names::WORKER_FAULT);
        let logged: Vec<&str> =
            logged.iter().filter_map(|event| event.fields.get("fault")?.as_str()).collect();
        assert_eq!(logged, faults, "{why:?}: each fault once");
    }
}
