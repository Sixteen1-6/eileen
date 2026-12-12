use std::future::{Future, pending, ready};
use std::pin::pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::{Context, Waker};

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::{
    BrainEvent, BrainSlot, EnvPolicy, HookEndpoint, JobBinding, SessionSpec, SessionToken,
    ShimEndpoint, WorkerCmd, WorkerEvent,
};
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::jobs::{JobKind, Route, Toolset};
use eileen_contracts::speech::LanguageSupport;

use super::{EndpointError, SessionEndpoints, WorkerEnd, run_brain, run_worker};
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
    refuse: Option<EndpointError>,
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
    ) -> Result<(HookEndpoint, ShimEndpoint), EndpointError> {
        self.record(Action::Open(session, role));
        if let Some(reason) = self.refuse {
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
}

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

struct Worker<'a>(&'a Registry);

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        self.0.record(Action::Drop);
    }
}

impl WorkerDriver for Worker<'_> {
    fn route(&self) -> Route {
        Route::Claude
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn start(
        &mut self,
        spec: SessionSpec,
    ) -> impl Future<Output = Result<WorkerSession, DriverError>> + Send {
        self.0.record(Action::Spawn);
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

#[tokio::test]
async fn recycle_closes_before_reopening_the_same_worker_with_fresh_tokens() {
    let endpoints = Registry::default();
    let spec = spec();
    let id = spec.session;
    let exit = run_worker(
        &endpoints,
        &spec,
        || Worker(&endpoints),
        async |worker, started| {
            assert_eq!(started.session, id);
            if started.pid == 1 {
                return WorkerEnd::Recycle;
            }
            let Some(WorkerEvent::Exited { code }) = worker.next_event().await else {
                panic!("the replacement exits");
            };
            WorkerEnd::Exited { code }
        },
    )
    .await;
    assert_eq!(exit, WorkerEvent::Exited { code: Some(9) });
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
    assert!(spec.hook_endpoint.token.expose().is_empty(), "no hook token on the core spec");
    assert!(spec.shim.token.expose().is_empty(), "no shim token on the core spec");
}

#[test]
fn dropping_the_worker_future_ends_the_driver_before_close() {
    let endpoints = Registry::default();
    let spec = spec();
    let id = spec.session;
    {
        let mut task = pin!(run_worker(
            &endpoints,
            &spec,
            || Worker(&endpoints),
            async |_, _| pending().await,
        ));
        fn needs_send(_: &impl Send) {}
        needs_send(&task);
        assert!(
            task.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending(),
            "live worker"
        );
    }
    assert_eq!(
        endpoints.history(),
        [Action::Open(id, ShimRole::Worker(id)), Action::Spawn, Action::Drop, Action::Close(id)]
    );
}

#[tokio::test]
async fn a_failed_worker_start_closes_the_registration() {
    let endpoints = Registry::default();
    let spec = spec();
    let id = spec.session;
    let exit = run_worker(
        &endpoints,
        &spec,
        || ClaudeWorker::new(HarnessConfig::default(), std::sync::Arc::default()),
        async |_, _| panic!("there is no executable"),
    )
    .await;
    assert_eq!(exit, WorkerEvent::Exited { code: None });
    assert_eq!(endpoints.history(), [Action::Open(id, ShimRole::Worker(id)), Action::Close(id)]);
}

#[tokio::test]
async fn an_exit_before_readiness_keeps_its_code_and_revokes_both_tokens() {
    let endpoints = Registry {
        start_error: Some(DriverError::EndedBeforeReady { code: Some(29) }),
        ..Registry::default()
    };
    let spec = spec();
    let id = spec.session;
    let exit = run_worker(
        &endpoints,
        &spec,
        || Worker(&endpoints),
        async |_, _| panic!("the worker never became ready"),
    )
    .await;
    assert_eq!(exit, WorkerEvent::Exited { code: Some(29) });
    assert_eq!(
        endpoints.history(),
        [Action::Open(id, ShimRole::Worker(id)), Action::Spawn, Action::Drop, Action::Close(id)]
    );
}

#[tokio::test]
async fn a_duplicate_open_neither_spawns_nor_closes_the_live_session() {
    let endpoints = Registry { refuse: Some(EndpointError::AlreadyOpen), ..Registry::default() };
    let mut spec = spec();
    spec.kind = JobKind::Librarian;
    spec.env = EnvPolicy::ConstructedAllowlist;
    let exit = run_worker(
        &endpoints,
        &spec,
        || -> ClaudeWorker { panic!("a refused open cannot start a driver") },
        async |_, _| panic!("a refused open cannot start a worker"),
    )
    .await;
    assert_eq!(exit, WorkerEvent::Exited { code: None });
    assert_eq!(endpoints.history(), [Action::Open(spec.session, ShimRole::Librarian)]);
}

#[tokio::test]
async fn a_worker_and_a_brain_cannot_open_each_others_role() {
    let endpoints = Registry::default();
    let mut spec = spec();
    let which = BrainSlot::Primary;
    let exit = run_brain(&endpoints, &spec, which, 1, async |_| {
        panic!("a worker spec cannot start the brain")
    })
    .await;
    assert_eq!(exit, BrainEvent::Exited { which, instance: 1, code: None });

    spec.toolsets = vec![Toolset::Brain];
    spec.env = EnvPolicy::ConstructedAllowlist;
    let exit = run_worker(
        &endpoints,
        &spec,
        || -> ClaudeWorker { panic!("a brain spec cannot start a worker") },
        async |_, _| panic!("a brain spec cannot be bound to a job"),
    )
    .await;
    assert_eq!(exit, WorkerEvent::Exited { code: None });
    assert!(endpoints.history().is_empty(), "the registry never sees a mismatched role");
}

#[tokio::test]
async fn each_brain_instance_gets_its_own_endpoints_before_spawn() {
    let endpoints = Registry::default();
    let mut spec = spec();
    spec.kind = JobKind::Act;
    spec.env = EnvPolicy::ConstructedAllowlist;
    spec.toolsets = vec![Toolset::Brain, Toolset::Act];
    for (instance, which) in
        [(1_u32, BrainSlot::Primary), (2, BrainSlot::Spare), (3, BrainSlot::Fallback)]
    {
        let id = WorkerSessionId::from_parts(1_790_000_000_000, u128::from(instance));
        spec.session = id;
        let exit = run_brain(&endpoints, &spec, which, instance, async |launch| {
            endpoints.record(Action::Spawn);
            assert_eq!(launch.hook_endpoint.path, format!("v1/hooks/claude/{id}"));
            assert_eq!(launch.shim.pipe, "dispatcher");
            Ok(Some(7))
        })
        .await;
        assert_eq!(exit, BrainEvent::Exited { which, instance, code: Some(7) });
        assert_eq!(
            endpoints.history(),
            [Action::Open(id, ShimRole::Brain), Action::Spawn, Action::Close(id)]
        );
        assert_eq!(spec.hook_endpoint.port, 0, "the core's copy keeps no endpoints");
    }
}

#[tokio::test]
async fn a_failed_brain_start_closes_only_its_own_registration() {
    let mut spec = spec();
    spec.toolsets = vec![Toolset::Brain];
    spec.env = EnvPolicy::ConstructedAllowlist;
    let id = spec.session;
    let which = BrainSlot::Spare;
    let instance = 5;
    let endpoints = Registry { refuse: Some(EndpointError::Random), ..Registry::default() };
    let exit = run_brain(&endpoints, &spec, which, instance, async |_| {
        panic!("no spawn after a failed open")
    })
    .await;
    assert_eq!(exit, BrainEvent::Exited { which, instance, code: None });
    assert_eq!(endpoints.history(), [Action::Open(id, ShimRole::Brain)]);

    let endpoints = Registry::default();
    let exit = run_brain(&endpoints, &spec, which, instance, async |_| {
        endpoints.record(Action::Spawn);
        Err(DriverError::EileenNotConnected)
    })
    .await;
    assert_eq!(exit, BrainEvent::Exited { which, instance, code: None });
    assert_eq!(
        endpoints.history(),
        [Action::Open(id, ShimRole::Brain), Action::Spawn, Action::Close(id)]
    );
}
