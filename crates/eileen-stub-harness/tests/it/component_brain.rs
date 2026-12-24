//! The harness component's brain slots against this stub (BUILD.md section 6.5, acceptance 2's
//! run through the component): the core's `BrainCmd`s go in as effects, its `BrainEvent`s come
//! out as inputs, and a fake registry records each brain instance's `open` and `close` and puts
//! the stub's script in the instance's scratch folder, since a brain's allowlist leaves out the
//! script variable.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::core_io::{Effect, Input, ShimRole};
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainSlot, HookEndpoint, ShimEndpoint};
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::ids::{Envelope, MonoTime, SessionId, TraceCtx, TurnId, WallTime};
use eileen_contracts::jobs::{CallOrigin, Route, TurnAuthority};
use eileen_contracts::ports::{ComponentCtx, ComponentError};
use eileen_harness::models::ModelError;
use eileen_harness::{
    BrainModel, BrainSetup, Doing, DriverError, EndpointError, HarnessConfig, SessionEndpoints,
    SessionGrounds, component,
};
use eileen_stub_harness::ENV_FILE_ENV;
use eileen_supervisor::ipc::{JobKey, Jobs};
use eileen_trace::Redactor;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::component::{Effects, Inputs, Shutdown};
use super::models::hanging_probe;
use super::worker::{HANG, Scratch, USER_PATH, config, faults, spec, with_logs};

const MODEL: &str = "claude-haiku-5-5";
const TURNS: &str = include_str!("../../../../tests/harness-scripts/brain-two-turns.ndjson");
const CRASH: &str = include_str!("../../../../tests/harness-scripts/brain-crash.ndjson");
const PENDING: &str = include_str!("../../../../tests/harness-scripts/driver-pending.ndjson");
/// Longer than any test, so a start held by `PENDING` is ended only by the test.
const LONG_START: Duration = Duration::from_secs(60);
/// The deadline a start held by `PENDING` misses: a real wait, as in `it::worker`.
const SHORT_START: Duration = Duration::from_secs(1);
const TURN_ONE: TurnId = TurnId::from_parts(1, 1);
const TURN_TWO: TurnId = TurnId::from_parts(1, 2);

/// The fake registry: each instance's `open` and `close`, numbered by the order of first open.
struct Endpoints {
    data_dir: PathBuf,
    script: &'static str,
    calls: Mutex<Vec<String>>,
    opened: Notify,
    seen: Mutex<Vec<WorkerSessionId>>,
    /// The grounds of each `open`, in order, with its session.
    grounds: Mutex<Vec<(WorkerSessionId, SessionGrounds)>>,
}

impl Endpoints {
    fn number(&self, session: WorkerSessionId) -> usize {
        let mut seen = self.seen.lock().unwrap();
        if let Some(at) = seen.iter().position(|known| *known == session) {
            return at + 1;
        }
        seen.push(session);
        seen.len()
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl SessionEndpoints for Endpoints {
    fn open(
        &self,
        session: WorkerSessionId,
        role: ShimRole,
        grounds: &SessionGrounds,
    ) -> Result<(HookEndpoint, ShimEndpoint), EndpointError> {
        assert_eq!(role, ShimRole::Brain, "a brain instance opens as the brain");
        self.grounds.lock().unwrap().push((session, grounds.clone()));
        let n = self.number(session);
        self.calls.lock().unwrap().push(format!("open {n}"));
        let cwd = self.data_dir.join("run").join(session.to_string()).join("cwd");
        fs::create_dir_all(&cwd).unwrap();
        fs::write(cwd.join("stub.ndjson"), self.script).unwrap();
        self.opened.notify_one();
        let filled = spec();
        Ok((filled.hook_endpoint, filled.shim))
    }

    fn close(&self, session: WorkerSessionId) {
        let n = self.number(session);
        self.calls.lock().unwrap().push(format!("close {n}"));
    }
}

/// The component with a brain whose fallback is `fallback`, running against the stub.
struct Harness {
    effects: mpsc::Sender<Envelope<Effect>>,
    inputs: mpsc::Receiver<Envelope<Input>>,
    stop: watch::Sender<bool>,
    run: JoinHandle<Result<(), ComponentError>>,
    endpoints: Arc<Endpoints>,
    /// The run's registry of jobs the brain's processes enter.
    jobs: Jobs,
    /// The record of the turn each brain is in, as the dispatcher reads it.
    doing: Doing,
}

/// Names `model` as the primary brain's.
fn name_primary(cfg: &mut HarnessConfig, model: &str) {
    cfg.brain.as_mut().unwrap().primary.model = model.to_owned();
}

/// Each turn's own trace context, which the events answering it must carry.
fn turn_ctx(turn: TurnId) -> TraceCtx {
    TraceCtx { turn: Some(turn), ..TraceCtx::default() }
}

impl Harness {
    fn new(dir: &Path, fallback: Option<&str>) -> Self {
        Self::playing(dir, fallback, TURNS, HANG)
    }

    /// The component whose brain processes play `script`, each ready within `init_deadline`.
    fn playing(
        dir: &Path,
        fallback: Option<&str>,
        script: &'static str,
        init_deadline: Duration,
    ) -> Self {
        Self::changed(dir, fallback, script, init_deadline, |_| {})
    }

    /// As [`Harness::playing`], with the primary naming `model`.
    fn naming(
        dir: &Path,
        model: &str,
        fallback: Option<&str>,
        script: &'static str,
        init_deadline: Duration,
    ) -> Self {
        Self::changed(dir, fallback, script, init_deadline, |cfg| name_primary(cfg, model))
    }

    /// As [`Harness::playing`], with what `change` does to its config.
    fn changed(
        dir: &Path,
        fallback: Option<&str>,
        script: &'static str,
        init_deadline: Duration,
        change: impl FnOnce(&mut HarnessConfig),
    ) -> Self {
        let mut cfg = config(dir, "brain-two-turns.ndjson", init_deadline);
        let brain = |model: &str| BrainModel { route: Route::CLAUDE, model: model.to_owned() };
        cfg.brain = Some(BrainSetup { primary: brain(MODEL), fallback: fallback.map(brain) });
        change(&mut cfg);
        let jobs = Jobs::new();
        cfg.jobs = Some(jobs.clone());
        let doing = cfg.doing.clone();
        let endpoints = Arc::new(Endpoints {
            data_dir: cfg.data_dir.clone(),
            script,
            calls: Mutex::default(),
            opened: Notify::new(),
            seen: Mutex::default(),
            grounds: Mutex::default(),
        });
        let registry: Arc<dyn SessionEndpoints> = Arc::<Endpoints>::clone(&endpoints);
        let harness = component(&cfg, registry, Arc::new(Redactor::new()));
        let (effects, effect_rx) = mpsc::channel(16);
        let (input_tx, inputs) = mpsc::channel(64);
        let (stop, stop_rx) = watch::channel(false);
        let ctx = ComponentCtx {
            inputs: Box::new(Inputs(input_tx)),
            effects: Box::new(Effects(effect_rx)),
            data_dir: dir.join("data"),
            session: SessionId::from_parts(1_700_000_000_000, 1),
            shutdown: Box::new(Shutdown(stop_rx)),
        };
        let run = eileen_rt::task::spawn("test.harness", harness.start(ctx));
        Self { effects, inputs, stop, run, endpoints, jobs, doing }
    }

    async fn send(&self, command: BrainCmd, ctx: TraceCtx) {
        let effect = Envelope {
            seq: 1,
            at: WallTime(1),
            mono: MonoTime(1),
            ctx,
            body: Effect::Brain(command),
        };
        self.effects.send(effect).await.unwrap();
    }

    async fn turn(&self, slot: BrainSlot, turn: TurnId, message: &str) {
        self.turn_as(slot, turn, message, TurnAuthority::Addressed).await;
    }

    async fn turn_as(
        &self,
        slot: BrainSlot,
        turn: TurnId,
        message: &str,
        authority: TurnAuthority,
    ) {
        let command = BrainCmd::Turn { slot, turn, message: message.to_owned(), authority };
        self.send(command, turn_ctx(turn)).await;
    }

    /// The next input, a brain event, with its trace context.
    async fn next(&mut self) -> (BrainEvent, TraceCtx) {
        let input = timeout(HANG, self.inputs.recv()).await.expect("the harness hung").unwrap();
        assert_eq!((input.seq, input.at, input.mono), (0, WallTime(0), MonoTime(0)), "unstamped");
        let Input::Brain(event) = input.body else {
            panic!("a brain's input: {:?}", input.body);
        };
        (event, input.ctx)
    }

    /// The next input, written short: `ready Primary 1`, `exited Spare 2 Ordered`,
    /// `text 1 It is`, `done 1 error=false`.
    async fn next_short(&mut self) -> String {
        let (event, ctx) = self.next().await;
        match event {
            BrainEvent::Ready { which, instance, route, model } => {
                assert_eq!(
                    (route, model.as_str(), ctx),
                    (Route::CLAUDE, MODEL, TraceCtx::default())
                );
                format!("ready {which:?} {instance}")
            }
            BrainEvent::Exited { which, instance, reason, .. } => {
                assert_eq!(ctx, TraceCtx::default(), "an exit answers no turn");
                format!("exited {which:?} {instance} {reason:?}")
            }
            BrainEvent::TextDelta { instance, turn, text } => {
                assert_eq!(ctx, turn_ctx(turn), "the turn's own context");
                format!("text {instance} {}", text.get())
            }
            BrainEvent::TurnDone { instance, turn, is_error, .. } => {
                assert_eq!(ctx, turn_ctx(turn), "the turn's own context");
                format!("done {instance} error={is_error}")
            }
            BrainEvent::RateLimit(usage) => format!("rate limit {usage:?}"),
        }
    }

    async fn expect(&mut self, inputs: &[&str]) {
        for expected in inputs {
            assert_eq!(self.next_short().await, *expected);
        }
    }

    /// Stops the component, checks that no input came after the last one read, and gives the
    /// registry's calls.
    async fn stop(mut self) -> Vec<String> {
        self.stop.send(true).unwrap();
        timeout(HANG, self.run).await.expect("the component hung").unwrap().unwrap();
        if let Ok(input) = self.inputs.try_recv() {
            panic!("an input after the last one read: {:?}", input.body);
        }
        self.endpoints.calls()
    }
}

#[tokio::test]
async fn the_primary_starts_with_the_component_and_answers_turns_in_their_context() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, None);
    harness.expect(&["ready Primary 1"]).await;
    assert_eq!(harness.endpoints.calls(), ["open 1"], "opened before the spawn");
    let opened = harness.endpoints.seen.lock().unwrap()[0];
    let key = JobKey::Session(opened);
    assert_eq!(harness.jobs.count(key), 1, "in the run's jobs under the id it opened with");
    harness.turn(BrainSlot::Primary, TURN_ONE, "What time is it?").await;
    harness.expect(&["text 1 It is ", "text 1 half past three.", "done 1 error=false"]).await;
    harness.turn(BrainSlot::Primary, TURN_TWO, "What's next?").await;
    harness
        .expect(&[
            "text 1 You have ",
            "text 1 one meeting ",
            "text 1 at four.",
            "done 1 error=false",
        ])
        .await;
    let jobs = harness.jobs.clone();
    assert_eq!(harness.stop().await, ["open 1", "close 1"], "closed once the process went");
    assert!(jobs.is_empty(), "out of the run's jobs with its process");
}

/// The id of the tool call turn one of [`held_turns`] makes.
const CALL: &str = "toolu_01TurnOne";

/// Turn one makes a tool call and stops after its first words until another user line comes, and
/// turn two stops after its first words for good, so the test can look while each is running.
fn held_turns() -> &'static str {
    let lines: Vec<&str> = TURNS.lines().collect();
    let first_words = |from: usize| {
        let found = lines.iter().skip(from).position(|line| line.contains("text_delta"));
        from + found.expect("each turn answers in words")
    };
    let second = lines.iter().rposition(|line| line.contains("await_user")).unwrap();
    let one = first_words(0);
    let hold = r#"{"kind":"delay","ms":600000}"#;
    let call = format!(
        r#"{{"kind":"event","json":{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"{CALL}","name":"mcp__eileen__jobs_control","input":{{}}}}]}},"parent_tool_use_id":null}}}}"#
    );
    let mut script = lines[..one].to_vec();
    script.extend([call.as_str(), lines[one]]);
    script.push(lines[second]);
    script.push(lines[second - 1]);
    script.extend(&lines[second + 1..=first_words(second)]);
    script.push(hold);
    script.join("\n").leak()
}

#[tokio::test]
async fn a_brains_calls_are_its_turns_and_nobodys_from_an_interrupt_until_that_turn_ends() {
    let dir = Scratch::new();
    let mut harness = Harness::playing(&dir, None, held_turns(), HANG);
    harness.expect(&["ready Primary 1"]).await;
    let session = harness.endpoints.seen.lock().unwrap()[0];
    let doing = harness.doing.clone();
    let origin = |turn, authority| Some(CallOrigin::Brain { turn, authority });
    assert_eq!(doing.origin(session, None), None, "ready and idle");
    let (ambient, addressed) = (TurnAuthority::Ambient, TurnAuthority::Addressed);
    harness.turn_as(BrainSlot::Primary, TURN_ONE, "A job finished.", ambient).await;
    harness.expect(&["text 1 It is "]).await;
    assert_eq!(doing.origin(session, None), origin(TURN_ONE, ambient), "with its own authority");
    assert_eq!(doing.origin(session, Some(CALL)), origin(TURN_ONE, ambient), "by its id as well");
    // Refused, since turn one is still running: it must leave no trace in the record.
    harness.turn_as(BrainSlot::Primary, TURN_TWO, "Yes, push it.", addressed).await;
    harness.expect(&["done 1 error=true"]).await;
    assert_eq!(
        doing.origin(session, None),
        origin(TURN_ONE, ambient),
        "a refused turn changes nothing"
    );
    harness.send(BrainCmd::Interrupt { slot: BrainSlot::Primary }, TraceCtx::default()).await;
    let interrupted = async {
        while doing.origin(session, None).is_some() {
            tokio::task::yield_now().await;
        }
    };
    timeout(HANG, interrupted).await.expect("an interrupted turn still had an origin");
    harness.turn_as(BrainSlot::Primary, TURN_TWO, "Yes, push it.", addressed).await;
    harness.expect(&["done 1 error=false", "text 1 You have "]).await;
    assert_eq!(doing.origin(session, None), origin(TURN_TWO, addressed), "once turn one has ended");
    assert_eq!(doing.origin(session, Some(CALL)), None, "turn one's call, read only now");
    let new = Some("toolu_01TurnTwo");
    assert_eq!(doing.origin(session, new), origin(TURN_TWO, addressed), "sooner than its block");
    harness.stop().await;
    assert_eq!(doing.origin(session, None), None, "gone with its process");
}

#[tokio::test]
async fn a_brain_opens_with_its_own_folder_and_the_brain_environment_without_tokens() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, None);
    harness.expect(&["ready Primary 1"]).await;
    let opened = harness.endpoints.grounds.lock().unwrap().clone();
    let [(session, grounds)] = opened.as_slice() else { panic!("one open: {opened:?}") };
    let cwd = dir.join("data").join(format!("run/{session}/cwd")).display().to_string();
    assert_eq!(grounds.cwd, cwd, "the folder the brain's files start it in");
    assert_eq!(grounds.job_folders, [cwd], "its scratch folder is its job's");
    let env: BTreeMap<&str, &str> =
        grounds.env.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
    assert_eq!(env.get("EILEEN_SESSION_ID").copied(), Some(session.to_string().as_str()));
    assert_eq!(env.get("PATH").copied(), Some(USER_PATH), "an allowlisted variable is kept");
    for left_out in ["EILEEN_HOOK_TOKEN", "EILEEN_SHIM_TOKEN", ENV_FILE_ENV] {
        assert!(!env.contains_key(left_out), "{left_out} is not in a brain's grounds");
    }
    harness.stop().await;
}

#[tokio::test]
async fn a_turn_nobody_can_take_ends_at_once_and_an_unset_fallback_only_exits() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, None);
    harness.expect(&["ready Primary 1"]).await;
    harness.turn(BrainSlot::Fallback, TURN_ONE, "What time is it?").await;
    harness.expect(&["done 0 error=true"]).await;
    harness.send(BrainCmd::Start { slot: BrainSlot::Fallback }, TraceCtx::default()).await;
    harness.expect(&["exited Fallback 2 Other"]).await;
    harness.send(BrainCmd::Interrupt { slot: BrainSlot::Spare }, TraceCtx::default()).await;
    harness.send(BrainCmd::Stop { slot: BrainSlot::Spare }, TraceCtx::default()).await;
    assert_eq!(harness.stop().await, ["open 1", "close 1"], "nothing else spawned");
}

#[tokio::test]
async fn a_recycle_ends_the_instance_and_starts_a_fresh_one_under_a_new_session() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, None);
    harness.expect(&["ready Primary 1"]).await;
    let summary = "The user asked the time.".to_owned();
    harness
        .send(BrainCmd::Recycle { slot: BrainSlot::Primary, summary }, TraceCtx::default())
        .await;
    // The fresh process starts as the old one is stopped, so the two run side by side briefly.
    let mut seen = vec![harness.next_short().await, harness.next_short().await];
    seen.sort();
    assert_eq!(seen, ["exited Primary 1 Ordered", "ready Primary 2"], "the fresh one comes");
    let mut calls = harness.endpoints.calls();
    calls.sort();
    assert_eq!(calls, ["close 1", "open 1", "open 2"], "the old one closed, the fresh one open");
    harness.turn(BrainSlot::Primary, TURN_ONE, "What time is it?").await;
    harness.expect(&["text 2 It is ", "text 2 half past three.", "done 2 error=false"]).await;
    harness.send(BrainCmd::Stop { slot: BrainSlot::Primary }, TraceCtx::default()).await;
    harness.expect(&["exited Primary 2 Ordered"]).await;
    harness.turn(BrainSlot::Primary, TURN_TWO, "What's next?").await;
    harness.expect(&["done 0 error=true"]).await;
    harness
        .send(
            BrainCmd::Recycle { slot: BrainSlot::Primary, summary: String::new() },
            TraceCtx::default(),
        )
        .await;
    harness.expect(&["ready Primary 3"]).await;
    let mut calls = harness.stop().await;
    let last = calls.split_off(3);
    assert_eq!(last, ["close 2", "open 3", "close 3"], "a recycle of an empty slot starts one");
}

#[tokio::test]
async fn a_promoted_spare_answers_as_the_primary_and_a_new_spare_takes_its_place() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, Some(MODEL));
    harness.expect(&["ready Primary 1"]).await;
    harness.send(BrainCmd::Start { slot: BrainSlot::Spare }, TraceCtx::default()).await;
    harness.expect(&["ready Spare 2"]).await;
    harness.send(BrainCmd::Promote { slot: BrainSlot::Spare }, TraceCtx::default()).await;
    let mut seen = Vec::new();
    for _ in 0..3 {
        seen.push(harness.next_short().await);
    }
    seen.sort();
    let expected = ["exited Primary 1 Ordered", "ready Primary 2", "ready Spare 3"];
    assert_eq!(seen, expected, "the spare says it is the primary, the old one goes, a spare comes");
    harness.turn(BrainSlot::Primary, TURN_ONE, "What time is it?").await;
    harness.expect(&["text 2 It is ", "text 2 half past three.", "done 2 error=false"]).await;
    harness.send(BrainCmd::Start { slot: BrainSlot::Fallback }, TraceCtx::default()).await;
    harness.expect(&["ready Fallback 4"]).await;
    harness.send(BrainCmd::Stop { slot: BrainSlot::Primary }, TraceCtx::default()).await;
    harness.expect(&["exited Primary 2 Ordered"]).await;
    let mut calls = harness.stop().await;
    calls.sort();
    let all = ["close 1", "close 2", "close 3", "close 4", "open 1", "open 2", "open 3", "open 4"];
    assert_eq!(calls, all, "every instance opened once and closed once");
}

#[tokio::test]
async fn a_stop_while_the_brain_starts_ends_it_at_once_and_closes_its_endpoints() {
    let dir = Scratch::new();
    // The stub keeps `eileen` pending, so the readiness check would wait out `LONG_START`.
    let mut harness = Harness::playing(&dir, None, PENDING, LONG_START);
    timeout(HANG, harness.endpoints.opened.notified()).await.expect("the brain never opened");
    harness.turn(BrainSlot::Primary, TURN_ONE, "What time is it?").await;
    harness.send(BrainCmd::Stop { slot: BrainSlot::Primary }, TraceCtx::default()).await;
    harness.expect(&["exited Primary 1 Ordered"]).await;
    assert_eq!(harness.endpoints.calls(), ["open 1", "close 1"], "closed before the exit");
    assert_eq!(harness.stop().await, ["open 1", "close 1"], "the exit ended the turn too");
}

#[tokio::test]
async fn a_turn_waiting_for_a_brain_that_never_gets_ready_ends_with_the_exit_that_says_why() {
    // Its start takes too long: `eileen` stays pending, or its model's lookup never answers.
    for model in [MODEL, "fast"] {
        let dir = Scratch::new();
        hanging_probe(&dir);
        let mut harness = Harness::naming(&dir, model, None, PENDING, SHORT_START);
        harness.turn(BrainSlot::Primary, TURN_ONE, "What time is it?").await;
        harness.expect(&["exited Primary 1 TimedOut"]).await;
        harness.stop().await;
    }
}

#[test]
fn a_brain_that_cannot_start_says_why_and_logs_it_once() {
    let missing: fn(&Path) -> PathBuf = |dir| dir.join("no-such-claude");
    let not_located: fn(&Path) -> PathBuf = |_| PathBuf::new();
    let stub: fn(&Path) -> PathBuf = |_| PathBuf::from(env!("CARGO_BIN_EXE_eileen-stub-harness"));
    let kind = std::io::ErrorKind::NotFound;
    for (exe, model, reason, fault) in [
        (missing, MODEL, "CliNotFound", DriverError::Spawn { kind }.to_string()),
        // The lookup of its model's full id meets it first.
        (missing, "fast", "CliNotFound", ModelError::Spawn { kind }.to_string()),
        (not_located, "fast", "CliNotFound", ModelError::NoExecutable.to_string()),
        (stub, "no-such-name", "BadSetting", ModelError::UnknownName.to_string()),
    ] {
        let dir = Scratch::new();
        let ((), logs) = with_logs(async {
            let mut harness = Harness::changed(&dir, None, TURNS, HANG, |cfg| {
                cfg.claude_exe = exe(&dir);
                name_primary(cfg, model);
            });
            harness.expect(&[&format!("exited Primary 1 {reason}")]).await;
            harness.stop().await;
        });
        assert_eq!(faults(&logs), [fault]);
    }
}

#[tokio::test]
async fn a_brain_stopped_for_a_full_queue_was_not_ordered_to_stop() {
    let dir = Scratch::new();
    // It never gets ready, so each turn waits in its queue, and one more than the queue holds.
    let mut harness = Harness::playing(&dir, None, PENDING, LONG_START);
    timeout(HANG, harness.endpoints.opened.notified()).await.expect("the brain never opened");
    for _ in 0..17 {
        harness.turn(BrainSlot::Primary, TURN_ONE, "What time is it?").await;
    }
    let mut seen = vec![harness.next_short().await, harness.next_short().await];
    seen.sort();
    assert_eq!(seen, ["done 0 error=true", "exited Primary 1 Other"], "the exit ends the rest");
    harness.stop().await;
}

#[tokio::test]
async fn a_stop_while_the_brains_model_resolves_ends_it_with_no_endpoints() {
    let dir = Scratch::new();
    // The probe never answers, so the resolution would wait out `LONG_START`.
    hanging_probe(&dir);
    let mut harness = Harness::naming(&dir, "fast", None, PENDING, LONG_START);
    harness.send(BrainCmd::Stop { slot: BrainSlot::Primary }, TraceCtx::default()).await;
    harness.expect(&["exited Primary 1 Ordered"]).await;
    assert_eq!(harness.stop().await, Vec::<String>::new(), "no endpoints opened");
}

// On worker threads, as the runtime runs, so the core's next command can race the task that
// sent the `Exited`: it must still find the slot empty.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_brain_that_dies_mid_answer_exits_once_and_waits_for_the_core_to_restart_it() {
    let dir = Scratch::new();
    let mut harness = Harness::playing(&dir, None, CRASH, HANG);
    harness.expect(&["ready Primary 1"]).await;
    harness.turn(BrainSlot::Primary, TURN_ONE, "What time is it?").await;
    harness.expect(&["text 1 It is ", "exited Primary 1 Other"]).await;
    assert_eq!(harness.endpoints.calls(), ["open 1", "close 1"], "nothing restarts on its own");
    harness.turn(BrainSlot::Primary, TURN_TWO, "What's next?").await;
    harness.expect(&["done 0 error=true"]).await;
    harness.send(BrainCmd::Start { slot: BrainSlot::Primary }, TraceCtx::default()).await;
    harness.expect(&["ready Primary 2"]).await;
    assert_eq!(harness.stop().await, ["open 1", "close 1", "open 2", "close 2"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_sent_right_after_a_recycle_waits_for_the_fresh_process() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, None);
    harness.expect(&["ready Primary 1"]).await;
    let summary = "The user asked the time.".to_owned();
    harness
        .send(BrainCmd::Recycle { slot: BrainSlot::Primary, summary }, TraceCtx::default())
        .await;
    harness.turn(BrainSlot::Primary, TURN_ONE, "What time is it?").await;
    // The old process may still be closing while the fresh one answers, so its exit can come
    // anywhere among the fresh one's inputs; those keep their own order.
    let mut fresh = Vec::new();
    for _ in 0..5 {
        fresh.push(harness.next_short().await);
    }
    let exit =
        fresh.iter().position(|input| input == "exited Primary 1 Ordered").expect("the old exit");
    fresh.remove(exit);
    let expected =
        ["ready Primary 2", "text 2 It is ", "text 2 half past three.", "done 2 error=false"];
    assert_eq!(fresh, expected, "the turn waited for the fresh process");
    let mut calls = harness.stop().await;
    calls.sort();
    assert_eq!(calls, ["close 1", "close 2", "open 1", "open 2"]);
}
