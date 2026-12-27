//! The harness component running worker sessions against this stub (BUILD.md section 6.5,
//! acceptance 2's run through the component with a fake `SessionEndpoints`, without the pool
//! and the brain): the core's `WorkerCmd`s go in as effects, its `WorkerEvent`s come out as
//! inputs, and the fake records each `open` and `close`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::core_io::{Effect, Input, ShimRole};
use eileen_contracts::harness::{
    HookEndpoint, SessionSpec, SessionToken, ShimEndpoint, WorkerCmd, WorkerEvent, WorkerRefusal,
};
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::ids::{Envelope, JobId, MonoTime, SessionId, TraceCtx, WallTime};
use eileen_contracts::jobs::{CallOrigin, JobKind, Route};
use eileen_contracts::ports::{
    Backpressure, ComponentCtx, ComponentError, EffectSource, InputSink, ShutdownSignal,
};
use eileen_harness::component::MAX_COMMANDS;
use eileen_harness::{
    Doing, DriverError, EndpointError, HarnessConfig, SessionEndpoints, SessionGrounds, component,
};
use eileen_supervisor::ipc::{JobKey, Jobs};
use eileen_trace::Redactor;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::models::hanging_probe;
use super::signed_out::{ACCOUNTS, failed_turn};
use super::worker::{
    DENIED, HANG, SHORT_DEADLINE, Scratch, VENDOR_SESSION, binding, config, faults, recorded_envs,
    script, spec, summary, with_logs,
};

/// The init deadline of the tests that cancel a session while it starts: far past [`HANG`],
/// so a session that waited for its readiness check before ending would fail them.
const LONG_START: Duration = Duration::from_secs(60);

/// The fake session registry: what was opened and closed, in order, and whether `open` refuses.
/// `opened` is notified at each `open`, which comes just before the spawn.
#[derive(Default)]
struct Endpoints {
    calls: Mutex<Vec<String>>,
    /// The grounds of each `open`, in order.
    grounds: Mutex<Vec<SessionGrounds>>,
    refuse: bool,
    opened: Notify,
    /// Held by a test while an `open` waits, as one that reads a slow disk does. Waiting for it
    /// panics on a runtime thread.
    slow: tokio::sync::Mutex<()>,
}

impl Endpoints {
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
        assert_eq!(role, ShimRole::Worker(session), "a worker opens as itself");
        self.calls.lock().unwrap().push(format!("open {session}"));
        self.grounds.lock().unwrap().push(grounds.clone());
        self.opened.notify_one();
        drop(self.slow.blocking_lock());
        if self.refuse {
            return Err(EndpointError::AlreadyOpen);
        }
        let filled = spec();
        Ok((filled.hook_endpoint, filled.shim))
    }

    fn close(&self, session: WorkerSessionId) {
        self.calls.lock().unwrap().push(format!("close {session}"));
    }

    fn let_through(&self, _session: WorkerSessionId, _call: &str) -> bool {
        false
    }
}

pub(super) struct Effects(pub(super) mpsc::Receiver<Envelope<Effect>>);

impl EffectSource for Effects {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(self.0.recv())
    }
}

/// The core's queue, which the test reads. While it is `full` it takes nothing, and the test still
/// reads what it was offered.
pub(super) struct Inputs {
    pub(super) offered: mpsc::Sender<Envelope<Input>>,
    pub(super) full: Arc<AtomicBool>,
}

impl InputSink for Inputs {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        let offered = self.offered.try_send(input);
        if offered.is_err() || self.full.load(Ordering::Relaxed) {
            return Err(Backpressure { capacity: 64 });
        }
        Ok(())
    }
}

/// Waits until a session's process runs, which is some time after its endpoints were opened.
pub(super) async fn spawned(jobs: &Jobs) {
    let runs = async {
        while jobs.is_empty() {
            tokio::task::yield_now().await;
        }
    };
    timeout(HANG, runs).await.expect("no process started");
}

/// Waits until every task of the component has ended, since each one could still send an input, and
/// gives what they sent meanwhile.
pub(super) async fn last_inputs(inputs: &mut mpsc::Receiver<Envelope<Input>>) -> Vec<Input> {
    let mut last = Vec::new();
    let ended = async {
        while let Some(input) = inputs.recv().await {
            last.push(input.body);
        }
    };
    timeout(HANG, ended).await.expect("a session went on without the component");
    last
}

pub(super) struct Shutdown(pub(super) watch::Receiver<bool>);

impl ShutdownSignal for Shutdown {
    fn wait(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        let mut stop = self.0.clone();
        Box::pin(async move {
            // An error means the sender is gone, which also ends the run.
            let _stopped = stop.wait_for(|stop| *stop).await;
        })
    }
}

/// The component running against the stub playing `script`, with the fake registry.
struct Harness {
    effects: mpsc::Sender<Envelope<Effect>>,
    inputs: mpsc::Receiver<Envelope<Input>>,
    /// Set while the core has no room for an input.
    full: Arc<AtomicBool>,
    stop: watch::Sender<bool>,
    run: JoinHandle<Result<(), ComponentError>>,
    endpoints: Arc<Endpoints>,
    /// The run's registry of jobs the sessions' processes enter.
    jobs: Jobs,
    /// The record of what each session is doing, as the dispatcher reads it.
    doing: Doing,
}

/// The trace context every effect here carries, which every input must carry back.
pub(super) fn trace() -> TraceCtx {
    TraceCtx { job: Some(JobId::from_parts(1_700_000_000_000, 9)), ..TraceCtx::default() }
}

impl Harness {
    fn new(dir: &Path, script: &str, endpoints: Endpoints) -> Self {
        Self::within(dir, script, endpoints, HANG)
    }

    /// [`Harness::new`], with `init_deadline` as each session's readiness deadline.
    fn within(dir: &Path, script: &str, endpoints: Endpoints, init_deadline: Duration) -> Self {
        Self::of(dir, config(dir, script, init_deadline), endpoints)
    }

    /// The component over `cfg`, with a registry of jobs and a record of its own.
    fn of(dir: &Path, cfg: HarnessConfig, endpoints: Endpoints) -> Self {
        let endpoints = Arc::new(endpoints);
        let jobs = Jobs::new();
        let doing = Doing::default();
        let cfg = HarnessConfig { jobs: Some(jobs.clone()), doing: doing.clone(), ..cfg };
        let registry: Arc<dyn SessionEndpoints> = Arc::<Endpoints>::clone(&endpoints);
        let harness = component(&cfg, registry, Arc::new(Redactor::new()));
        let (effects, effect_rx) = mpsc::channel(16);
        let (offered, inputs) = mpsc::channel(64);
        let full = Arc::new(AtomicBool::new(false));
        let (stop, stop_rx) = watch::channel(false);
        let ctx = ComponentCtx {
            inputs: Box::new(Inputs { offered, full: Arc::clone(&full) }),
            effects: Box::new(Effects(effect_rx)),
            data_dir: dir.join("data"),
            session: SessionId::from_parts(1_700_000_000_000, 1),
            shutdown: Box::new(Shutdown(stop_rx)),
        };
        let run = eileen_rt::task::spawn("test.harness", harness.start(ctx));
        Self { effects, inputs, full, stop, run, endpoints, jobs, doing }
    }

    async fn send(&self, command: WorkerCmd) {
        self.send_for(spec().session, command).await;
    }

    async fn send_for(&self, ws: WorkerSessionId, command: WorkerCmd) {
        let effect = Envelope {
            seq: 1,
            at: WallTime(1),
            mono: MonoTime(1),
            ctx: trace(),
            body: Effect::Worker(ws, command),
        };
        self.effects.send(effect).await.unwrap();
    }

    /// The next input, checked to be the session's, unstamped and in the effect's context.
    async fn next(&mut self) -> WorkerEvent {
        let input = timeout(HANG, self.inputs.recv()).await.expect("the harness hung").unwrap();
        assert_eq!((input.seq, input.at, input.mono), (0, WallTime(0), MonoTime(0)), "unstamped");
        assert_eq!(input.ctx, trace(), "the context of the effect that started the session");
        let Input::Worker(ws, event) = input.body else {
            panic!("a worker's input: {:?}", input.body);
        };
        assert_eq!(ws, spec().session);
        event
    }

    /// Inputs up to and including the first that `last` matches, written short.
    async fn until(&mut self, last: impl Fn(&WorkerEvent) -> bool) -> Vec<String> {
        let mut seen = Vec::new();
        loop {
            let event = self.next().await;
            let done = last(&event);
            seen.push(summary(&event));
            if done {
                return seen;
            }
        }
    }

    /// Waits for the registry's next `open`.
    async fn opened(&self) {
        timeout(HANG, self.endpoints.opened.notified()).await.expect("the session never opened");
    }

    /// Stops the component and waits for it, checks that no input came after the last one the
    /// test read (so no session gave a second `Exited`), then gives the registry's calls.
    async fn stop(mut self) -> Vec<String> {
        self.stop.send(true).unwrap();
        timeout(HANG, self.run).await.expect("the component hung").unwrap().unwrap();
        if let Ok(input) = self.inputs.try_recv() {
            panic!("an input after the last one read: {:?}", input.body);
        }
        self.endpoints.calls()
    }
}

/// The session as the core sends it: no endpoints until the harness opens them.
fn core_spec() -> Box<SessionSpec> {
    let mut spec = spec();
    spec.trace = trace();
    spec.hook_endpoint =
        HookEndpoint { port: 0, path: String::new(), token: SessionToken::new(String::new()) };
    spec.shim = ShimEndpoint { pipe: String::new(), token: SessionToken::new(String::new()) };
    Box::new(spec)
}

fn ws() -> String {
    spec().session.to_string()
}

#[tokio::test]
async fn a_job_runs_through_the_component_with_endpoints_open_only_while_its_process_lives() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, "worker-hello.ndjson", Endpoints::default());
    harness.send(WorkerCmd::Start(core_spec())).await;
    let WorkerEvent::Ready { pid } = harness.next().await else {
        panic!("readiness first");
    };
    assert_ne!(pid, 0);
    assert_eq!(harness.endpoints.calls(), [format!("open {}", ws())], "open before the spawn");
    let session = spec().session;
    let key = JobKey::Session(session);
    assert_eq!(harness.jobs.count(key), 1, "in the run's jobs under the id it opened with");
    assert_eq!(harness.doing.origin(session, None), None, "no job yet");
    harness.send(WorkerCmd::Bind(binding())).await;
    let events = harness.until(|event| matches!(event, WorkerEvent::TurnDone { .. })).await;
    assert_eq!(
        events,
        [
            format!("init {VENDOR_SESSION} eileen:connected"),
            "narration Creating hello.txt in the scratch repository".to_owned(),
            "tool_use Bash".to_owned(),
            "tool_result ok=true".to_owned(),
            "text Created hello.txt containing hi.".to_owned(),
            "turn_done error=false Created hello.txt containing hi.".to_owned(),
        ],
        "the job's events, as the driver gives them"
    );
    assert_eq!(harness.endpoints.calls(), [format!("open {}", ws())], "open while it runs");
    let origin = CallOrigin::Worker { job: binding().job, session, route: Route::CLAUDE };
    assert_eq!(harness.doing.origin(session, None), Some(origin), "its calls are its job's");
    harness.send(WorkerCmd::Cancel).await;
    let exit = harness.until(|event| matches!(event, WorkerEvent::Exited { .. })).await;
    assert_eq!(harness.doing.origin(session, None), None, "no job once it is cancelled");
    assert!(exit.len() == 1 && exit[0].starts_with("exited "), "{exit:?}");
    let both = [format!("open {}", ws()), format!("close {}", ws())];
    assert_eq!(harness.endpoints.calls(), both, "closed once the process ended");
    assert!(harness.jobs.is_empty(), "out of the run's jobs with its process");
    assert_eq!(recorded_envs(&dir).len(), 1, "one process");
    assert_eq!(harness.stop().await, both);
}

#[tokio::test]
async fn a_worker_opens_with_the_folder_and_environment_its_process_starts_with() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, "worker-hello.ndjson", Endpoints::default());
    harness.send(WorkerCmd::Start(core_spec())).await;
    assert!(matches!(harness.next().await, WorkerEvent::Ready { .. }), "readiness first");
    let grounds = harness.endpoints.grounds.lock().unwrap().clone();
    let [grounds] = grounds.as_slice() else { panic!("one open: {grounds:?}") };
    let cwd = dir.join("data").join(format!("run/{}/cwd", ws())).display().to_string();
    assert_eq!(grounds.cwd, cwd, "the folder the session's files start it in");
    assert_eq!(grounds.job_folders, [cwd], "its scratch folder is its job's");
    let [mut process] = recorded_envs(&dir).try_into().expect("one process");
    for token in ["EILEEN_HOOK_TOKEN", "EILEEN_SHIM_TOKEN"] {
        assert!(process.remove(token).is_some(), "the process has {token}");
    }
    let kept: BTreeMap<String, String> = grounds.env.iter().cloned().collect();
    assert_eq!(kept, process, "the environment the process got, but its two tokens");
    for (denied, _) in DENIED {
        assert!(!kept.contains_key(denied), "the denylist ran before the grounds");
    }
    harness.stop().await;
}

/// The session of a general job, as the core sends it.
fn general_spec() -> Box<SessionSpec> {
    let cwd = format!("jobs/{}/2026-12-23-hello-txt", ws());
    Box::new(SessionSpec { kind: JobKind::General, cwd, ..*core_spec() })
}

#[tokio::test]
async fn a_general_job_works_in_its_own_folder_in_the_jobs_folder_and_a_fresh_process_too() {
    let dir = Scratch::new();
    let jobs = dir.join("home").join(".eileen").join("jobs");
    let base = config(&dir, "driver-hold.ndjson", HANG);
    let cfg = HarnessConfig { jobs_dir: Some(jobs.clone()), ..base };
    let mut harness = Harness::of(&dir, cfg, Endpoints::default());
    harness.send(WorkerCmd::Start(general_spec())).await;
    assert!(matches!(harness.next().await, WorkerEvent::Ready { .. }), "readiness first");
    harness.send(WorkerCmd::Recycle).await;
    assert!(matches!(harness.next().await, WorkerEvent::Ready { .. }), "the fresh process");
    let folder = jobs.join("2026-12-23-hello-txt").display().to_string();
    let grounds = harness.endpoints.grounds.lock().unwrap().clone();
    assert_eq!(grounds.len(), 2, "two processes");
    for grounds in grounds {
        assert_eq!(grounds.cwd, folder, "where it starts");
        assert_eq!(grounds.job_folders, [folder.as_str()], "nothing else of the jobs folder");
    }
    assert_eq!(fs::read_dir(&jobs).unwrap().count(), 1, "one folder for the one job");
    harness.stop().await;
}

#[test]
fn a_general_job_whose_folder_cannot_be_made_only_exits_and_the_log_names_no_path() {
    let dir = Scratch::new();
    let home = dir.join("home-of-ada");
    fs::write(&home, "a file where the home goes").unwrap();
    let base = config(&dir, "worker-hello.ndjson", HANG);
    let cfg = HarnessConfig { jobs_dir: Some(home.join("jobs")), ..base };
    let ((), logs) = with_logs(async {
        let mut harness = Harness::of(&dir, cfg, Endpoints::default());
        harness.send(WorkerCmd::Start(general_spec())).await;
        assert_eq!(harness.next().await, WorkerEvent::Exited { code: None });
        // The harness goes on: another job starts and ends.
        harness.send(WorkerCmd::Start(core_spec())).await;
        assert!(matches!(harness.next().await, WorkerEvent::Ready { .. }));
        assert_eq!(harness.stop().await.len(), 2, "endpoints for the second alone");
    });
    let faults = faults(&logs);
    let [fault] = faults.as_slice() else { panic!("one fault: {faults:?}") };
    assert!(fault.contains("folder in the jobs folder"), "{fault}");
    assert!(!format!("{logs:?}").contains("home-of-ada"), "{logs:?}");
}

#[tokio::test]
async fn a_refused_open_or_another_route_gives_only_an_exit_and_spawns_nothing() {
    let dir = Scratch::new();
    let refusing = Endpoints { refuse: true, ..Endpoints::default() };
    let mut harness = Harness::new(&dir, "worker-hello.ndjson", refusing);
    harness.send(WorkerCmd::Start(core_spec())).await;
    assert_eq!(harness.next().await, WorkerEvent::Exited { code: None });
    let mut codex = core_spec();
    codex.route = Route::CODEX;
    harness.send(WorkerCmd::Start(codex)).await;
    assert_eq!(harness.next().await, WorkerEvent::Exited { code: None });
    assert!(recorded_envs(&dir).is_empty(), "no process ran");
    let calls = harness.stop().await;
    assert_eq!(calls, [format!("open {}", ws())], "a refused open is never closed");
}

/// The spec names its model as the settings do, and the CLI that could say which one is meant never
/// answers: a session that asked it would be refused for the time that took.
#[test]
fn a_route_without_a_driver_is_refused_before_a_model_is_looked_up_or_an_endpoint_opened() {
    let dir = Scratch::new();
    hanging_probe(&dir);
    let ((), logs) = with_logs(async {
        let mut harness =
            Harness::within(&dir, "worker-hello.ndjson", Endpoints::default(), SHORT_DEADLINE);
        for route in [Route::CODEX, Route::GROK, Route::new("qwen").unwrap()] {
            let start = SessionSpec { route, model: "fast".to_owned(), ..*core_spec() };
            harness.send(WorkerCmd::Start(Box::new(start))).await;
            assert_eq!(harness.next().await, WorkerEvent::Exited { code: None }, "{route}");
        }
        assert_eq!(harness.stop().await, Vec::<String>::new(), "no endpoints opened");
    });
    assert!(recorded_envs(&dir).is_empty(), "no process ran");
    let refused =
        ["Codex", "Grok", "qwen"].map(|name| format!("the {name} route is not available"));
    assert_eq!(faults(&logs), refused);
}

#[tokio::test]
async fn a_model_no_name_or_alias_resolves_gives_only_an_exit_and_opens_nothing() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, "worker-hello.ndjson", Endpoints::default());
    let mut unknown = core_spec();
    unknown.model = "fastest".to_owned();
    harness.send(WorkerCmd::Start(unknown)).await;
    assert_eq!(harness.next().await, WorkerEvent::Exited { code: None });
    assert!(recorded_envs(&dir).is_empty(), "no process ran");
    assert_eq!(harness.stop().await, Vec::<String>::new(), "no endpoints opened");
}

#[tokio::test]
async fn a_cancel_while_the_model_resolves_ends_the_session_with_no_endpoints() {
    let dir = Scratch::new();
    // The probe never answers, so the resolution would wait out `LONG_START`.
    hanging_probe(&dir);
    let mut harness =
        Harness::within(&dir, "worker-hello.ndjson", Endpoints::default(), LONG_START);
    let mut fast = core_spec();
    fast.model = "fast".to_owned();
    harness.send(WorkerCmd::Start(fast)).await;
    harness.send(WorkerCmd::Cancel).await;
    assert_eq!(harness.next().await, WorkerEvent::Exited { code: None });
    assert!(recorded_envs(&dir).is_empty(), "no session process ran");
    assert_eq!(harness.stop().await, Vec::<String>::new(), "no endpoints opened");
}

#[tokio::test]
async fn a_model_lookup_that_never_ends_took_too_long_to_start() {
    let dir = Scratch::new();
    hanging_probe(&dir);
    let mut harness =
        Harness::within(&dir, "worker-hello.ndjson", Endpoints::default(), SHORT_DEADLINE);
    let mut fast = core_spec();
    fast.model = "fast".to_owned();
    harness.send(WorkerCmd::Start(fast)).await;
    let refused = WorkerEvent::Refused { reason: WorkerRefusal::TimedOut };
    assert_eq!(harness.next().await, refused);
    assert_eq!(harness.next().await, WorkerEvent::Exited { code: None });
    assert!(recorded_envs(&dir).is_empty(), "no session process ran");
    assert_eq!(harness.stop().await, Vec::<String>::new(), "no endpoints opened");
}

#[test]
fn a_start_that_fails_with_a_reason_is_refused_then_exits_and_its_endpoints_close() {
    let both = [format!("open {}", ws()), format!("close {}", ws())];
    let missed = DriverError::ReadyDeadline { secs: SHORT_DEADLINE.as_secs() }.to_string();
    for (script, deadline, reason, logged) in [
        ("driver-no-eileen.ndjson", HANG, WorkerRefusal::EileenNotConnected, vec![]),
        ("driver-pending.ndjson", SHORT_DEADLINE, WorkerRefusal::TimedOut, vec![missed]),
    ] {
        let dir = Scratch::new();
        let ((), logs) = with_logs(async {
            let mut harness = Harness::within(&dir, script, Endpoints::default(), deadline);
            harness.send(WorkerCmd::Start(core_spec())).await;
            assert_eq!(harness.next().await, WorkerEvent::Refused { reason }, "{script}");
            assert!(matches!(harness.next().await, WorkerEvent::Exited { .. }));
            assert_eq!(harness.endpoints.calls(), both, "closed once the process ended");
            // The core cancels a job's session after its exit, when the session has ended.
            harness.send(WorkerCmd::Cancel).await;
            assert_eq!(harness.stop().await, both);
        });
        assert_eq!(faults(&logs), logged, "{script}: a refusal and a late cancel are no fault");
    }
}

/// Gone since Eileen started, as an update leaves the release it replaced, or never found. The same
/// CLI looks a model's name up before the session starts.
#[tokio::test]
async fn a_cli_that_is_not_there_is_refused_then_exits() {
    let full_id = core_spec().model;
    for (gone, model) in [(true, &*full_id), (true, "fast"), (false, &*full_id), (false, "fast")] {
        let dir = Scratch::new();
        let claude_exe = if gone { dir.join("no-such-claude") } else { PathBuf::new() };
        let cfg = HarnessConfig { claude_exe, ..config(&dir, "worker-hello.ndjson", HANG) };
        let mut harness = Harness::of(&dir, cfg, Endpoints::default());
        let mut start = core_spec();
        start.model = model.to_owned();
        harness.send(WorkerCmd::Start(start)).await;
        let refused = WorkerEvent::Refused { reason: WorkerRefusal::CliNotFound };
        assert_eq!(harness.next().await, refused, "gone: {gone}, {model}");
        assert_eq!(harness.next().await, WorkerEvent::Exited { code: None });
        harness.stop().await;
    }
}

/// The refusal of a session that had its job passes through as that of a failed start does.
#[tokio::test]
async fn a_job_whose_account_is_not_served_is_refused_then_exits() {
    let dir = Scratch::new();
    let hold = fs::read_to_string(script("driver-hold.ndjson")).unwrap();
    let (problem, cause, text) = ACCOUNTS[0];
    let path = dir.join("failed-turn.ndjson");
    fs::write(&path, failed_turn(&hold, true, cause, text)).unwrap();
    let mut harness = Harness::new(&dir, path.to_str().unwrap(), Endpoints::default());
    harness.send(WorkerCmd::Start(core_spec())).await;
    assert!(matches!(harness.next().await, WorkerEvent::Ready { .. }));
    harness.send(WorkerCmd::Bind(binding())).await;
    assert!(matches!(harness.next().await, WorkerEvent::Init { .. }));
    let refused = WorkerEvent::Refused { reason: WorkerRefusal::Account(problem) };
    assert_eq!(harness.next().await, refused);
    assert!(matches!(harness.next().await, WorkerEvent::Exited { .. }));
    let both = [format!("open {}", ws()), format!("close {}", ws())];
    assert_eq!(harness.endpoints.calls(), both, "closed once the process ended");
    assert_eq!(harness.stop().await, both);
}

#[tokio::test]
async fn a_bind_the_driver_refuses_cancels_the_session_so_the_core_sees_it_exit() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, "driver-hold.ndjson", Endpoints::default());
    harness.send(WorkerCmd::Start(core_spec())).await;
    assert!(matches!(harness.next().await, WorkerEvent::Ready { .. }));
    let mut unnamed = binding();
    unnamed.inline_skill = Some("steps with no skill named".to_owned());
    harness.send(WorkerCmd::Bind(unnamed)).await;
    assert!(matches!(harness.next().await, WorkerEvent::Exited { .. }), "the exit comes next");
    let both = [format!("open {}", ws()), format!("close {}", ws())];
    assert_eq!(harness.endpoints.calls(), both, "closed once the process ended");
    assert_eq!(harness.stop().await, both);
}

#[tokio::test]
async fn a_recycle_reopens_the_session_and_a_shutdown_ends_what_still_runs() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, "driver-hold.ndjson", Endpoints::default());
    harness.send(WorkerCmd::Start(core_spec())).await;
    let WorkerEvent::Ready { pid: first } = harness.next().await else {
        panic!("readiness first");
    };
    harness.send(WorkerCmd::Start(core_spec())).await;
    harness.send(WorkerCmd::Recycle).await;
    let WorkerEvent::Ready { pid: second } = harness.next().await else {
        panic!("the duplicate start gave nothing, the recycle a fresh process");
    };
    assert_ne!(first, second, "a new process");
    let open = format!("open {}", ws());
    let close = format!("close {}", ws());
    let expected = [open.clone(), close.clone(), open.clone()];
    assert_eq!(harness.endpoints.calls(), expected, "closed before the fresh open");
    assert_eq!(recorded_envs(&dir).len(), 2, "two processes");
    let calls = harness.stop().await;
    assert_eq!(calls, [open.clone(), close.clone(), open, close], "the shutdown closed the rest");
}

/// What came of telling the session that the mode is on. A process that started outside the mode
/// cannot enter the bypass, so the answer shows how this one started.
async fn started_under_the_bypass_mode(harness: &mut Harness) -> bool {
    harness.send(WorkerCmd::SetBypass { on: true }).await;
    let WorkerEvent::Bypass { on } = harness.next().await else { panic!("what came of it") };
    on
}

#[tokio::test]
async fn a_recycle_starts_under_the_bypass_mode_again_unless_that_is_over() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, "driver-hold.ndjson", Endpoints::default());
    let under = SessionSpec { bypass: true, ..*core_spec() };
    harness.send(WorkerCmd::Start(Box::new(under))).await;
    assert!(matches!(harness.next().await, WorkerEvent::Ready { .. }), "in the bypass");
    // What the session is told before each recycle, and whether the fresh process may enter the
    // bypass. One that may not is told the same as before, and never may again.
    for (told, may) in
        [(vec![], true), (vec![false, true], true), (vec![false], false), (vec![true], false)]
    {
        for on in &told {
            harness.send(WorkerCmd::SetBypass { on: *on }).await;
            assert!(matches!(harness.next().await, WorkerEvent::Bypass { .. }), "{told:?}: {on}");
        }
        harness.send(WorkerCmd::Recycle).await;
        assert!(matches!(harness.next().await, WorkerEvent::Ready { .. }), "{told:?}: a fresh one");
        assert_eq!(started_under_the_bypass_mode(&mut harness).await, may, "{told:?}");
    }
    assert_eq!(recorded_envs(&dir).len(), 5, "five processes");
    harness.stop().await;
}

#[tokio::test]
async fn a_cancel_while_the_session_starts_ends_it_at_once_and_closes_its_endpoints() {
    let dir = Scratch::new();
    // The stub keeps `eileen` pending, so the readiness check would wait out `LONG_START`.
    let mut harness =
        Harness::within(&dir, "driver-pending.ndjson", Endpoints::default(), LONG_START);
    harness.send(WorkerCmd::Start(core_spec())).await;
    harness.opened().await;
    harness.send(WorkerCmd::Cancel).await;
    assert_eq!(harness.next().await, WorkerEvent::Exited { code: None }, "no readiness first");
    let both = [format!("open {}", ws()), format!("close {}", ws())];
    assert_eq!(harness.endpoints.calls(), both, "closed before the exit was sent");
    assert_eq!(harness.stop().await, both);
}

#[tokio::test]
async fn a_cancel_while_the_endpoints_open_ends_the_session_once_they_are_closed() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, "worker-hello.ndjson", Endpoints::default());
    let endpoints = Arc::clone(&harness.endpoints);
    let disk = endpoints.slow.lock().await;
    harness.send(WorkerCmd::Start(core_spec())).await;
    harness.opened().await;
    harness.send(WorkerCmd::Cancel).await;
    let early = timeout(Duration::from_millis(200), harness.inputs.recv()).await;
    assert!(early.is_err(), "no exit while its endpoints still open: {early:?}");
    drop(disk);
    assert_eq!(harness.next().await, WorkerEvent::Exited { code: None });
    let both = [format!("open {}", ws()), format!("close {}", ws())];
    assert_eq!(harness.endpoints.calls(), both, "closed before the exit was sent");
    assert_eq!(harness.stop().await, both);
    assert!(recorded_envs(&dir).is_empty(), "no process ran");
}

#[tokio::test]
async fn a_component_whose_task_is_aborted_leaves_no_session_that_is_still_starting() {
    let dir = Scratch::new();
    let mut harness =
        Harness::within(&dir, "driver-pending.ndjson", Endpoints::default(), LONG_START);
    harness.send(WorkerCmd::Start(core_spec())).await;
    spawned(&harness.jobs).await;
    harness.run.abort();
    assert_eq!(last_inputs(&mut harness.inputs).await, [], "it says no more than at a shutdown");
    let both = [format!("open {}", ws()), format!("close {}", ws())];
    assert_eq!(harness.endpoints.calls(), both, "its endpoints are closed");
    assert!(harness.jobs.is_empty(), "its process is gone");
}

#[tokio::test]
async fn a_component_whose_task_is_aborted_leaves_nothing_that_waits_for_the_cores_queue() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, "driver-hold.ndjson", Endpoints::default());
    harness.full.store(true, Ordering::Relaxed);
    let mut codex = core_spec();
    codex.route = Route::CODEX;
    harness.send(WorkerCmd::Start(codex)).await;
    assert_eq!(harness.next().await, WorkerEvent::Exited { code: None }, "a refused start's exit");
    harness.send(WorkerCmd::Start(core_spec())).await;
    harness.until(|event| matches!(event, WorkerEvent::Ready { .. })).await;
    harness.run.abort();
    last_inputs(&mut harness.inputs).await;
    let both = [format!("open {}", ws()), format!("close {}", ws())];
    assert_eq!(harness.endpoints.calls(), both, "the ready session's endpoints are closed");
    assert!(harness.jobs.is_empty(), "its process is gone");
}

#[test]
fn a_command_past_a_full_queue_cancels_the_session_rather_than_losing_it() {
    let dir = Scratch::new();
    let both = [format!("open {}", ws()), format!("close {}", ws())];
    let ((), logs) = with_logs(async {
        let mut harness =
            Harness::within(&dir, "driver-pending.ndjson", Endpoints::default(), LONG_START);
        harness.send(WorkerCmd::Start(core_spec())).await;
        harness.opened().await;
        // A session that is still starting takes no command but a cancel.
        for _ in 0..=MAX_COMMANDS {
            harness.send(WorkerCmd::Interrupt).await;
        }
        assert_eq!(harness.next().await, WorkerEvent::Exited { code: None });
        assert_eq!(harness.endpoints.calls(), both, "closed before the exit was sent");
        assert_eq!(harness.stop().await, both);
    });
    assert_eq!(faults(&logs), ["the session's commands are full, so it is cancelled"]);
}

#[tokio::test]
async fn a_cancel_sent_with_a_recycle_ends_the_session_without_a_fresh_process() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, "driver-hold.ndjson", Endpoints::default());
    harness.send(WorkerCmd::Start(core_spec())).await;
    assert!(matches!(harness.next().await, WorkerEvent::Ready { .. }));
    harness.send(WorkerCmd::Recycle).await;
    harness.send(WorkerCmd::Cancel).await;
    assert!(matches!(harness.next().await, WorkerEvent::Exited { .. }), "no second readiness");
    let both = [format!("open {}", ws()), format!("close {}", ws())];
    assert_eq!(harness.endpoints.calls(), both, "never reopened");
    assert_eq!(recorded_envs(&dir).len(), 1, "one process");
    assert_eq!(harness.stop().await, both);
}

#[tokio::test]
async fn a_cancel_during_a_recycles_restart_ends_the_session_at_once() {
    let dir = Scratch::new();
    let mut harness = Harness::new(&dir, "driver-hold.ndjson", Endpoints::default());
    harness.send(WorkerCmd::Start(core_spec())).await;
    harness.opened().await;
    assert!(matches!(harness.next().await, WorkerEvent::Ready { .. }));
    harness.send(WorkerCmd::Recycle).await;
    harness.opened().await;
    harness.send(WorkerCmd::Cancel).await;
    assert_eq!(harness.next().await, WorkerEvent::Exited { code: None }, "no second readiness");
    let open = format!("open {}", ws());
    let close = format!("close {}", ws());
    let calls = [open.clone(), close.clone(), open, close];
    assert_eq!(harness.endpoints.calls(), calls, "the fresh endpoints closed before the exit");
    assert_eq!(harness.stop().await, calls);
}
