use std::collections::BTreeMap;
use std::future::pending;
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
use tokio::sync::watch;
use tokio::time::timeout;

use super::{
    AbortOnDropHandle, Answering, Asked, BOUNDARY, BrainEnd, Brains, Driving, Due, ModelIds, Out,
    PROMPT, Process, Question, Shared, Slot, Stage, brain_session, brain_spec, drive, prompt, run,
    shut_down,
};
use crate::brain::tests::brain_on;
use crate::session::{is_brain, shim_role};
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

    fn let_through(&self, _session: WorkerSessionId, _call: &str) -> bool {
        false
    }
}

/// A question as the component puts it in a slot.
fn question(turn: u128) -> Arc<Question> {
    let (authority, ctx) = (TurnAuthority::Addressed, TraceCtx::default());
    let message = Mutex::new("What time is it?".to_owned());
    Arc::new(Question { turn: TurnId::from_parts(1, turn), message, authority, ctx })
}

/// What every process's task needs, with `told` in the core's place.
fn shared(told: &Arc<Told>) -> Shared {
    let cfg = HarnessConfig::default();
    let inputs: Arc<dyn InputSink> = Arc::<Told>::clone(told);
    Shared {
        ids: Arc::new(ModelIds::new(&cfg)),
        cfg,
        endpoints: Arc::new(Closed),
        redactor: Arc::new(Redactor::new()),
        out: Out { inputs },
        session: SessionId::from_parts(1_700_000_000_000, 41),
    }
}

/// Runs a process whose route has no driver, so it ends at once with a question waiting for it,
/// and gives what the core was told. `slot` does what the component does to the slot's stop flag
/// first.
async fn told(slot: impl FnOnce(watch::Sender<bool>) -> Option<watch::Sender<bool>>) -> Vec<Input> {
    let told = Arc::new(Told::default());
    let shared = shared(&told);
    let model = BrainModel { route: Route::CODEX, model: "gpt".to_owned() };
    let waiting = question(1);
    let (_asks, wanted) = watch::channel(Some(Arc::clone(&waiting)));
    let (stop, stopped) = watch::channel(false);
    let (_which, which) = watch::channel(BrainSlot::Primary);
    let spec = brain_spec(brain_session(shared.session, 1), &model, "");
    let _held = slot(stop);
    run(shared, Process { instance: 1, spec, model, wanted, stop: stopped, which }).await;
    let told = std::mem::take(&mut *told.0.lock().unwrap());
    let kept = waiting.message.lock().unwrap();
    assert!(told.is_empty() || kept.is_empty(), "the slot still holds what was never asked");
    drop(kept);
    told
}

#[tokio::test]
async fn a_process_that_ends_as_the_component_stops_tells_the_core_nothing() {
    let why = |inputs: Vec<Input>| match inputs[..] {
        [Input::Brain(BrainEvent::Exited { instance: 1, reason, .. })] => Some(reason),
        _ => None,
    };
    // Its route is not built.
    assert_eq!(why(told(Some).await), Some(BrainExit::BadSetting), "its slot is still held");
    let stopped = told(|stop| {
        stop.send_replace(true);
        None
    });
    let ordered = Some(BrainExit::Ordered);
    assert_eq!(why(stopped.await), ordered, "the core stopped it, and its slot has gone");
    assert!(told(|_stop| None).await.is_empty(), "the component let go of the slot");
}

#[tokio::test]
async fn as_the_component_stops_the_slots_go_and_their_tasks_are_still_waited_for() {
    let (stop, stopped) = watch::channel(false);
    let (which, _which) = watch::channel(BrainSlot::Primary);
    let (wanted, _asked) = watch::channel(None);
    let task = AbortOnDropHandle(eileen_rt::task::spawn("test.brain", pending()));
    let slots = BTreeMap::from([(BrainSlot::Primary, Slot { task, stop, which, wanted })]);
    let shared = shared(&Arc::default());
    let mut brains = Brains { shared, slots, ending: Vec::new(), last: 1 };
    assert!(!shut_down(&stopped), "the component holds the slot");
    brains.let_go();
    assert!(shut_down(&stopped), "so a process that ends from now on tells the core nothing");
    let tasks: Vec<_> = brains.tasks().map(|task| task.0.is_finished()).collect();
    assert_eq!(tasks, [false], "its task is there to be waited for");
}

/// How a ready process on `cli` ends when a question waits for it, and what the core is told
/// before its `Exited`.
async fn asked(cli: ClaudeSession) -> (BrainEnd, Vec<Input>) {
    let told = Arc::new(Told::default());
    let out = Out { inputs: Arc::<Told>::clone(&told) };
    let (asks, mut wanted) = watch::channel(None);
    let sent = question(1);
    asks.send_replace(Some(Arc::clone(&sent)));
    let (_stop, stop) = watch::channel(false);
    let (_which, which) = watch::channel(BrainSlot::Primary);
    let doing = Doing::default().enter(WorkerSessionId::from_parts(1, 1));
    let driving = Driving { wanted: &mut wanted, stop, which, instance: 1, doing, out: &out };
    let end = timeout(HANG, drive(&mut brain_on(cli), driving)).await.unwrap().unwrap();
    assert_eq!(*sent.message.lock().unwrap(), "", "the slot still holds what was asked");
    (end, std::mem::take(&mut *told.0.lock().unwrap()))
}

#[test]
fn a_question_not_wanted_any_more_has_no_calls_and_one_taken_back_is_never_due() {
    let (doing, session) = (Doing::default(), WorkerSessionId::from_parts(1, 1));
    let out = Out { inputs: Arc::new(Told::default()) };
    let (first, second) = (question(1), question(2));
    let entry = doing.enter(session);
    entry.turn(first.turn, first.authority);
    let asked = Asked { turn: first.turn, ctx: first.ctx, wanted: true, stage: Stage::Begun };
    let mut answering =
        Answering { doing: entry, out: &out, instance: 1, asked: Some(asked), next: None };
    assert!(doing.origin(session, None).is_some(), "a call of its own turn");
    assert!(answering.due().is_none(), "it is being answered");
    answering.want(Some(second));
    assert_eq!(doing.origin(session, None), None, "nobody's, before any interrupt is written");
    assert!(matches!(answering.due(), Some(Due::Interrupt)), "it has begun");
    answering.want(None);
    answering.ended(first.turn);
    assert!(answering.due().is_none(), "nothing waits behind it any more");
}

#[test]
fn a_question_that_finds_the_process_ending_is_left_to_the_exit_that_says_why() {
    // A failed `result` had it killed, and it is not seen to exit yet.
    let signed_out: fn() -> ClaudeSession = || refused(DriverError::SignedOut);
    let broken = DriverError::Write { kind: std::io::ErrorKind::Interrupted };
    for (cli, why, faults) in [
        (signed_out, BrainExit::SignedOut, vec![]),
        // Its stdin fails as the question is written.
        (torn, BrainExit::Other, vec![broken.to_string()]),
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
