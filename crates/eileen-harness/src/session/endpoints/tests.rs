use std::future::{Future, pending, poll_fn, ready};
use std::io::ErrorKind;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::{
    AccountProblem, BrainExit, EnvPolicy, HookEndpoint, JobBinding, SessionSpec, SessionToken,
    ShimEndpoint, WorkerCmd, WorkerEvent, WorkerRefusal,
};
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::jobs::{JobKind, Route, Toolset};
use eileen_contracts::speech::LanguageSupport;

use super::{
    BrainEnd, EndpointError, SessionEndpoints, SessionGrounds, StartError, WorkerEnd, run_brain,
    run_worker,
};
use crate::session::tests::coding_worker;
use crate::{ClaudeWorker, DriverError, HarnessConfig, WorkerDriver, WorkerSession};

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Open(WorkerSessionId, ShimRole),
    Spawn,
    Cancel,
    Drop,
    Close(WorkerSessionId),
}

#[derive(Default)]
struct Registry {
    actions: Mutex<Vec<Action>>,
    /// The grounds of each `open`, in order.
    grounds: Mutex<Vec<SessionGrounds>>,
    /// Whether each start was under the bypass mode, in order.
    under_bypass: Mutex<Vec<bool>>,
    /// How `open` refuses, once `refuse_after` opens have succeeded.
    refuse: Option<EndpointError>,
    refuse_after: u32,
    /// How many opens have succeeded; the tokens of the last one end in it.
    generation: AtomicU32,
    start_error: Option<DriverError>,
}

impl Registry {
    fn record(&self, action: Action) {
        self.actions.lock().unwrap().push(action);
    }

    fn history(&self) -> Vec<Action> {
        std::mem::take(&mut *self.actions.lock().unwrap())
    }
}

impl SessionEndpoints for Registry {
    fn open(
        &self,
        session: WorkerSessionId,
        role: ShimRole,
        grounds: &SessionGrounds,
    ) -> Result<(HookEndpoint, ShimEndpoint), EndpointError> {
        self.record(Action::Open(session, role));
        self.grounds.lock().unwrap().push(grounds.clone());
        if let Some(reason) = self.refuse
            && self.generation.load(Ordering::Relaxed) >= self.refuse_after
        {
            return Err(reason);
        }
        let n = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        Ok((
            HookEndpoint {
                port: 46123,
                path: format!("v1/hooks/claude/{session}"),
                token: SessionToken::new(format!("fake-hook-{n}")),
            },
            ShimEndpoint {
                pipe: "dispatcher".to_owned(),
                token: SessionToken::new(format!("fake-shim-{n}")),
            },
        ))
    }

    fn close(&self, session: WorkerSessionId) {
        self.record(Action::Close(session));
    }

    fn let_through(&self, _session: WorkerSessionId, _call: &str) -> bool {
        false
    }
}

/// A coding worker's spec as the core sends it: no endpoints, and no build slot, which the
/// Claude driver does not carry out yet.
fn spec() -> SessionSpec {
    let mut spec = coding_worker();
    spec.build_slot = None;
    spec.hook_endpoint.port = 0;
    spec.hook_endpoint.path.clear();
    spec.hook_endpoint.token = SessionToken::new(String::new());
    spec.shim.pipe.clear();
    spec.shim.token = SessionToken::new(String::new());
    spec
}

/// How long a test waits for what is to come.
const HANG: Duration = Duration::from_secs(20);

/// Polls `task`, which does not end, until `endpoints` has recorded what `until` looks for.
async fn drive_until<T: std::fmt::Debug>(
    mut task: Pin<&mut impl Future<Output = T>>,
    endpoints: &Registry,
    until: impl Fn(&[Action]) -> bool,
) {
    let seen = poll_fn(|cx| {
        if let Poll::Ready(ended) = task.as_mut().poll(cx) {
            panic!("it ended: {ended:?}");
        }
        if until(&endpoints.actions.lock().unwrap()) {
            return Poll::Ready(());
        }
        // An `open` records on a thread of its own, which wakes nobody.
        cx.waker().wake_by_ref();
        Poll::Pending
    });
    tokio::time::timeout(HANG, seen).await.expect("it never came");
}

/// Checks that a future can move to another task, as the harness component's tasks need.
fn needs_send(_: &impl Send) {}

/// The spec of a brain instance, as the harness builds it.
fn brain_spec() -> SessionSpec {
    let mut spec = spec();
    spec.kind = JobKind::Act;
    spec.env = EnvPolicy::ConstructedAllowlist;
    spec.toolsets = vec![Toolset::Brain, Toolset::Act];
    spec
}

/// A driver that records its start, its cancel and its drop. It also stands in for a brain's
/// process, which the brain backend kills when it is dropped.
struct Worker<'a>(&'a Registry);

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        self.0.record(Action::Drop);
    }
}

impl WorkerDriver for Worker<'_> {
    fn route(&self) -> Route {
        Route::CLAUDE
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn start(
        &mut self,
        spec: SessionSpec,
    ) -> impl Future<Output = Result<WorkerSession, DriverError>> + Send {
        self.0.record(Action::Spawn);
        self.0.under_bypass.lock().unwrap().push(spec.bypass);
        let pid = self.0.generation.load(Ordering::Relaxed);
        assert_eq!(spec.hook_endpoint.token, SessionToken::new(format!("fake-hook-{pid}")));
        assert_eq!(spec.shim.token, SessionToken::new(format!("fake-shim-{pid}")));
        ready(match self.0.start_error {
            Some(error) => Err(error),
            None => Ok(WorkerSession { session: spec.session, pid }),
        })
    }

    fn send(&mut self, cmd: WorkerCmd) -> impl Future<Output = Result<(), DriverError>> + Send {
        assert_eq!(cmd, WorkerCmd::Cancel, "the driver ends the old process");
        self.0.record(Action::Cancel);
        ready(Ok(()))
    }

    fn bind(&mut self, _: JobBinding) -> impl Future<Output = Result<(), DriverError>> + Send {
        ready(Err(DriverError::NoSession))
    }

    fn next_event(&mut self) -> impl Future<Output = Option<WorkerEvent>> + Send {
        ready(Some(WorkerEvent::Exited { code: Some(9) }))
    }
}

/// The grounds a caller built for the session: what `open` must pass on unchanged.
fn grounds() -> SessionGrounds {
    SessionGrounds {
        cwd: r"C:\work\job".to_owned(),
        env: vec![("PATH".to_owned(), r"C:\Windows".to_owned())],
        job_folders: vec![r"C:\work\job".to_owned()],
        ..SessionGrounds::default()
    }
}

#[tokio::test]
async fn recycle_closes_before_reopening_the_same_worker_with_fresh_tokens() {
    let endpoints = Arc::new(Registry::default());
    let spec = spec();
    let id = spec.session;
    let exit = run_worker(
        &endpoints,
        &spec,
        &grounds(),
        || Worker(&endpoints),
        async |worker, started| {
            assert_eq!(started.session, id);
            if started.pid == 1 {
                return WorkerEnd::Recycle { covered: true };
            }
            let Some(WorkerEvent::Exited { code }) = worker.next_event().await else {
                panic!("the replacement exits");
            };
            WorkerEnd::Exited { code }
        },
    )
    .await;
    assert_eq!(exit, Ok(Some(9)));
    let grounds = endpoints.grounds.lock().unwrap().clone();
    assert_eq!(grounds, [self::grounds(), self::grounds()], "both processes open with its grounds");
    assert_eq!(
        endpoints.history(),
        [
            Action::Open(id, ShimRole::Worker(id)),
            Action::Spawn,
            Action::Cancel,
            Action::Drop,
            Action::Close(id),
            Action::Open(id, ShimRole::Worker(id)),
            Action::Spawn,
            Action::Drop,
            Action::Close(id),
        ]
    );
}

#[tokio::test]
async fn a_fresh_process_starts_under_the_bypass_mode_only_while_that_was_never_over() {
    for (spec_says, covered, starts) in [
        (true, [true, true], [true, true, true]),
        (true, [false, true], [true, false, false]),
        (true, [true, false], [true, true, false]),
        (false, [true, true], [false, false, false]),
    ] {
        let endpoints = Arc::new(Registry::default());
        let spec = SessionSpec { bypass: spec_says, ..spec() };
        let mut recycled = covered.into_iter();
        let exit = run_worker(
            &endpoints,
            &spec,
            &grounds(),
            || Worker(&endpoints),
            async |_, _| match recycled.next() {
                Some(covered) => WorkerEnd::Recycle { covered },
                None => WorkerEnd::Exited { code: Some(0) },
            },
        )
        .await;
        assert_eq!(exit, Ok(Some(0)));
        let under = endpoints.under_bypass.lock().unwrap().clone();
        assert_eq!(under, starts, "a spec that says {spec_says}, told {covered:?}");
    }
}

#[tokio::test]
async fn a_refused_reopen_after_a_recycle_closes_only_the_old_process() {
    let endpoints = Arc::new(Registry {
        refuse: Some(EndpointError::Random),
        refuse_after: 1,
        ..Registry::default()
    });
    let spec = spec();
    let id = spec.session;
    let exit = run_worker(
        &endpoints,
        &spec,
        &grounds(),
        || Worker(&endpoints),
        async |_, _| WorkerEnd::Recycle { covered: true },
    )
    .await;
    assert_eq!(exit, Err(StartError::Endpoints(EndpointError::Random)));
    assert_eq!(
        endpoints.history(),
        [
            Action::Open(id, ShimRole::Worker(id)),
            Action::Spawn,
            Action::Cancel,
            Action::Drop,
            Action::Close(id),
            Action::Open(id, ShimRole::Worker(id)),
        ]
    );
}

#[tokio::test]
async fn dropping_the_worker_future_ends_the_driver_before_close() {
    let endpoints = Arc::new(Registry::default());
    let spec = spec();
    let id = spec.session;
    let grounds = grounds();
    let mut task = Box::pin(run_worker(
        &endpoints,
        &spec,
        &grounds,
        || Worker(&endpoints),
        async |_, _| pending().await,
    ));
    needs_send(&task);
    drive_until(task.as_mut(), &endpoints, |seen| seen.contains(&Action::Spawn)).await;
    drop(task);
    assert_eq!(
        endpoints.history(),
        [Action::Open(id, ShimRole::Worker(id)), Action::Spawn, Action::Drop, Action::Close(id)]
    );
}

#[tokio::test]
async fn a_failed_worker_start_closes_the_registration() {
    let endpoints = Arc::new(Registry::default());
    let spec = spec();
    let id = spec.session;
    let exit = run_worker(
        &endpoints,
        &spec,
        &grounds(),
        || ClaudeWorker::new(HarnessConfig::default(), Arc::default()),
        async |_, _| panic!("there is no executable"),
    )
    .await;
    assert_eq!(exit, Err(StartError::Driver(DriverError::NoExecutable)));
    assert_eq!(exit.unwrap_err().exit_code(), None);
    assert_eq!(endpoints.history(), [Action::Open(id, ShimRole::Worker(id)), Action::Close(id)]);
}

#[test]
fn a_start_error_the_user_can_be_told_is_refused_before_its_exit_and_others_only_exit() {
    let exited = WorkerEvent::Exited { code: None };
    let problem = AccountProblem::Unpaid;
    for (error, reason) in [
        (DriverError::EileenNotConnected, WorkerRefusal::EileenNotConnected),
        (DriverError::ReadyDeadline { secs: 120 }, WorkerRefusal::TimedOut),
        (DriverError::PermissionMode, WorkerRefusal::PermissionMode),
        (
            DriverError::ControlRefused { request: "set_permission_mode" },
            WorkerRefusal::PermissionMode,
        ),
        (DriverError::CliTooOld, WorkerRefusal::CliTooOld),
        (DriverError::Account(problem), WorkerRefusal::Account(problem)),
        (DriverError::NoExecutable, WorkerRefusal::CliNotFound),
        (DriverError::Spawn { kind: ErrorKind::NotFound }, WorkerRefusal::CliNotFound),
    ] {
        let refused = WorkerEvent::Refused { reason };
        assert_eq!(StartError::Driver(error).events(), [refused, exited.clone()], "{error:?}");
    }
    for other in [
        StartError::SpecKind,
        StartError::Endpoints(EndpointError::Random),
        StartError::Unfinished,
        StartError::Driver(DriverError::Spawn { kind: ErrorKind::PermissionDenied }),
        StartError::Driver(DriverError::MemoryPathReported),
        StartError::Driver(DriverError::ControlRefused { request: "initialize" }),
    ] {
        assert_eq!(other.events(), std::slice::from_ref(&exited), "{other:?}");
    }
}

#[tokio::test]
async fn an_exit_before_readiness_keeps_its_code_and_closes_the_registration() {
    let endpoints = Arc::new(Registry {
        start_error: Some(DriverError::EndedBeforeReady { code: Some(29) }),
        ..Registry::default()
    });
    let spec = spec();
    let id = spec.session;
    let exit = run_worker(
        &endpoints,
        &spec,
        &grounds(),
        || Worker(&endpoints),
        async |_, _| panic!("the worker never became ready"),
    )
    .await;
    assert_eq!(exit.unwrap_err().exit_code(), Some(29));
    assert_eq!(exit.unwrap_err().events(), [WorkerEvent::Exited { code: Some(29) }]);
    assert_eq!(
        endpoints.history(),
        [Action::Open(id, ShimRole::Worker(id)), Action::Spawn, Action::Drop, Action::Close(id)]
    );
}

#[tokio::test]
async fn a_duplicate_open_neither_spawns_nor_closes_the_live_session() {
    let refuse = Some(EndpointError::AlreadyOpen);
    let endpoints = Arc::new(Registry { refuse, ..Registry::default() });
    let mut spec = spec();
    spec.kind = JobKind::Librarian;
    spec.env = EnvPolicy::ConstructedAllowlist;
    let exit = run_worker(
        &endpoints,
        &spec,
        &grounds(),
        || -> ClaudeWorker { panic!("a refused open cannot start a driver") },
        async |_, _| panic!("a refused open cannot start a worker"),
    )
    .await;
    assert_eq!(exit, Err(StartError::Endpoints(EndpointError::AlreadyOpen)));
    assert_eq!(endpoints.history(), [Action::Open(spec.session, ShimRole::Librarian)]);
}

#[tokio::test]
async fn a_worker_and_a_brain_cannot_open_each_others_role() {
    let endpoints = Arc::new(Registry::default());
    let exit = run_brain(&*endpoints, &spec(), &grounds(), async |_| {
        panic!("a worker spec cannot start the brain")
    })
    .await;
    assert_eq!(exit, Err(StartError::SpecKind));

    let exit = run_worker(
        &endpoints,
        &brain_spec(),
        &grounds(),
        || -> ClaudeWorker { panic!("a brain spec cannot start a worker") },
        async |_, _| panic!("a brain spec cannot be bound to a job"),
    )
    .await;
    assert_eq!(exit, Err(StartError::SpecKind));
    assert!(endpoints.history().is_empty(), "the registry never sees a mismatched role");
}

#[tokio::test]
async fn each_brain_instance_gets_its_own_endpoints_before_spawn() {
    let endpoints = Registry::default();
    let mut spec = brain_spec();
    let end = BrainEnd { code: Some(7), reason: BrainExit::Other };
    for instance in 1..=3 {
        let id = WorkerSessionId::from_parts(1_790_000_000_000, instance);
        spec.session = id;
        let exit = run_brain(&endpoints, &spec, &grounds(), async |launch| {
            endpoints.record(Action::Spawn);
            assert_eq!(launch.hook_endpoint.path, format!("v1/hooks/claude/{id}"));
            assert_eq!(launch.shim.pipe, "dispatcher");
            Ok(end)
        })
        .await;
        assert_eq!(exit, Ok(end));
        assert_eq!(
            endpoints.history(),
            [Action::Open(id, ShimRole::Brain), Action::Spawn, Action::Close(id)]
        );
    }
}

#[tokio::test]
async fn a_refused_brain_open_spawns_nothing_and_closes_nothing() {
    let endpoints = Registry { refuse: Some(EndpointError::Random), ..Registry::default() };
    let spec = brain_spec();
    let exit =
        run_brain(&endpoints, &spec, &grounds(), async |_| panic!("no spawn after a refused open"))
            .await;
    assert_eq!(exit, Err(StartError::Endpoints(EndpointError::Random)));
    assert_eq!(endpoints.history(), [Action::Open(spec.session, ShimRole::Brain)]);
}

#[tokio::test]
async fn a_failed_brain_spawn_closes_its_registration() {
    let endpoints = Registry::default();
    let spec = brain_spec();
    let id = spec.session;
    let exit = run_brain(&endpoints, &spec, &grounds(), async |_| {
        endpoints.record(Action::Spawn);
        Err(DriverError::EileenNotConnected)
    })
    .await;
    assert_eq!(exit, Err(StartError::Driver(DriverError::EileenNotConnected)));
    assert_eq!(
        endpoints.history(),
        [Action::Open(id, ShimRole::Brain), Action::Spawn, Action::Close(id)]
    );
}

#[test]
fn dropping_the_brain_future_ends_its_process_before_close() {
    let endpoints = Registry::default();
    let spec = brain_spec();
    let id = spec.session;
    let grounds = grounds();
    let mut task = Box::pin(run_brain(&endpoints, &spec, &grounds, async |_| {
        let _process = Worker(&endpoints);
        endpoints.record(Action::Spawn);
        pending().await
    }));
    needs_send(&task);
    assert!(task.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending(), "live brain");
    drop(task);
    assert_eq!(
        endpoints.history(),
        [Action::Open(id, ShimRole::Brain), Action::Spawn, Action::Drop, Action::Close(id)]
    );
}

/// A registry whose `open` waits, as one that reads a disk may, until the test lets it go.
struct Slow {
    registry: Registry,
    go: Mutex<Receiver<()>>,
}

impl Slow {
    fn new() -> (Arc<Self>, SyncSender<()>) {
        let (let_go, go) = sync_channel(1);
        (Arc::new(Self { registry: Registry::default(), go: Mutex::new(go) }), let_go)
    }
}

impl SessionEndpoints for Slow {
    fn open(
        &self,
        session: WorkerSessionId,
        role: ShimRole,
        grounds: &SessionGrounds,
    ) -> Result<(HookEndpoint, ShimEndpoint), EndpointError> {
        let opened = self.registry.open(session, role, grounds);
        self.go.lock().unwrap().recv_timeout(HANG).map_err(|_| EndpointError::Random)?;
        opened
    }

    fn close(&self, session: WorkerSessionId) {
        self.registry.close(session);
    }

    fn let_through(&self, session: WorkerSessionId, call: &str) -> bool {
        self.registry.let_through(session, call)
    }
}

/// On one runtime thread, so an `open` that held it would keep the test from letting it go.
#[tokio::test]
async fn an_open_that_waits_for_a_disk_holds_no_runtime_thread() {
    let (endpoints, let_go) = Slow::new();
    let (spec, grounds) = (spec(), grounds());
    let worker = async |_: &mut Worker<'_>, _| WorkerEnd::Exited { code: Some(0) };
    let new = || Worker(&endpoints.registry);
    let mut task = Box::pin(run_worker(&endpoints, &spec, &grounds, new, worker));
    let opening = |seen: &[Action]| matches!(seen, [Action::Open(..)]);
    drive_until(task.as_mut(), &endpoints.registry, opening).await;
    let_go.send(()).unwrap();
    assert_eq!(task.await, Ok(Some(0)));
}

#[tokio::test]
async fn a_start_dropped_while_it_opens_closes_what_was_opened() {
    let (endpoints, let_go) = Slow::new();
    let (spec, grounds) = (spec(), grounds());
    let worker = async |_: &mut Worker<'_>, _| panic!("a dropped start drives nothing");
    let new = || Worker(&endpoints.registry);
    let mut task = Box::pin(run_worker(&endpoints, &spec, &grounds, new, worker));
    let opening = |seen: &[Action]| matches!(seen, [Action::Open(..)]);
    drive_until(task.as_mut(), &endpoints.registry, opening).await;
    drop(task);
    assert_eq!(endpoints.registry.actions.lock().unwrap().len(), 1, "nothing to close yet");
    let_go.send(()).unwrap();
    let id = spec.session;
    let both = [Action::Open(id, ShimRole::Worker(id)), Action::Close(id)];
    let closed = |seen: &[Action]| *seen == both;
    let nobody = pin!(pending::<()>());
    drive_until(nobody, &endpoints.registry, closed).await;
}

/// A registry whose `open` panics, so its task on the blocking pool gives no answer.
struct Broken;

impl SessionEndpoints for Broken {
    fn open(
        &self,
        _: WorkerSessionId,
        _: ShimRole,
        _: &SessionGrounds,
    ) -> Result<(HookEndpoint, ShimEndpoint), EndpointError> {
        panic!("a registry that breaks")
    }

    fn close(&self, _: WorkerSessionId) {
        panic!("nothing was opened");
    }

    fn let_through(&self, _: WorkerSessionId, _: &str) -> bool {
        panic!("nothing was opened");
    }
}

#[tokio::test]
async fn an_open_that_panics_spawns_nothing_and_ends_the_start() {
    let (spec, grounds) = (spec(), grounds());
    let worker = async |_: &mut Worker<'_>, _| panic!("a start with no endpoints drives nothing");
    let new = || panic!("no driver is made");
    let ended = run_worker(&Arc::new(Broken), &spec, &grounds, new, worker).await;
    assert_eq!(ended, Err(StartError::Unfinished));
}
