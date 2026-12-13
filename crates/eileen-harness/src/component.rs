//! The harness component (sections 3.3.8 and 3.3.15): the worker sessions the core starts,
//! each driven by its own task from `WorkerCmd::Start` to its last exit. The brain's slots are
//! not built yet: brain commands are logged and dropped.
//!
//! - Each `Start` runs the session through [`run_worker`], so its endpoints are opened before
//!   every spawn and closed after every end, and a recycle opens fresh ones under the same `ws_`
//!   id. The session's `Ready` carries the new process's id; a start that had no process to
//!   drive gives the inputs [`StartError::events`] names.
//! - The session's later commands reach its task through a channel of [`MAX_COMMANDS`]; a full
//!   one makes the component wait, so no command is dropped. A `Bind` that fails cancels the
//!   session, so the core sees its exit rather than waiting for a job that never began.
//! - At most [`MAX_SESSIONS`] sessions run at once; a `Start` past that gives only `Exited`.
//!   A `Start` for a session that still runs, or a command for one that does not, is logged
//!   as `worker.fault` and dropped.
//! - An input the core's queue refuses is offered again every [`RETRY_EVERY`] until
//!   [`RETRY_FOR`] has passed, then logged and dropped.
//! - At shutdown, or once the effect source closes, every session task is aborted, which drops
//!   its driver (killing the process's Job Object) and closes its endpoints, and the component
//!   waits up to [`STOP_DEADLINE`] for each to finish.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::{Effect, EffectFamily, Input};
use eileen_contracts::harness::{SessionSpec, WorkerCmd, WorkerEvent};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime, WorkerSessionId};
use eileen_contracts::jobs::Route;
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, InputSink};
use eileen_trace::{Redactor, names};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::session::endpoints::{SessionEndpoints, StartError, WorkerEnd, run_worker};
use crate::{ClaudeWorker, DriverError, HarnessConfig, WorkerDriver, WorkerSession};

/// The most worker sessions running at once.
pub const MAX_SESSIONS: usize = 64;

/// The most commands waiting for one session's task.
pub const MAX_COMMANDS: usize = 16;

/// How often an input the core's queue refused is offered again.
pub const RETRY_EVERY: Duration = Duration::from_millis(20);

/// How long an input the core's queue keeps refusing is offered before it is dropped.
pub const RETRY_FOR: Duration = Duration::from_secs(2);

/// How long the component waits for each session task to finish once it is aborted.
pub const STOP_DEADLINE: Duration = Duration::from_secs(5);

/// The harness component: the workers now, the brain's slots later.
pub(crate) struct HarnessComponent {
    cfg: HarnessConfig,
    endpoints: Arc<dyn SessionEndpoints>,
    redactor: Arc<Redactor>,
}

/// One running session: where its commands go, and its task.
struct Session {
    commands: mpsc::Sender<WorkerCmd>,
    task: JoinHandle<()>,
}

impl HarnessComponent {
    pub(crate) fn new(
        cfg: HarnessConfig,
        endpoints: Arc<dyn SessionEndpoints>,
        redactor: Arc<Redactor>,
    ) -> Self {
        Self { cfg, endpoints, redactor }
    }

    async fn run(self, ctx: ComponentCtx) -> Result<(), ComponentError> {
        let ComponentCtx { inputs, mut effects, shutdown, .. } = ctx;
        let inputs: Arc<dyn InputSink> = Arc::from(inputs);
        let mut sessions = BTreeMap::new();
        let mut stop = shutdown.wait();
        loop {
            let effect = tokio::select! {
                () = &mut stop => break,
                effect = effects.recv() => effect,
            };
            let Some(effect) = effect else {
                break;
            };
            sessions.retain(|_, session: &mut Session| !session.task.is_finished());
            self.route(effect, &mut sessions, &inputs).await;
        }
        for session in sessions.into_values() {
            session.task.abort();
            // An aborted task ends at its next await; its error says only that it was aborted.
            let _ended = tokio::time::timeout(STOP_DEADLINE, session.task).await;
        }
        Ok(())
    }

    /// Carries out one effect routed to the harness.
    async fn route(
        &self,
        effect: Envelope<Effect>,
        sessions: &mut BTreeMap<WorkerSessionId, Session>,
        inputs: &Arc<dyn InputSink>,
    ) {
        let Envelope { ctx, body, .. } = effect;
        // Logged without its content, which can hold what the user said.
        let Effect::Worker(ws, command) = body else {
            tracing::warn!("an effect the harness does not carry out yet was dropped");
            return;
        };
        let out = Outbox { inputs: Arc::clone(inputs), ws, ctx };
        match command {
            WorkerCmd::Start(spec) => self.start(ws, spec, sessions, out).await,
            command @ (WorkerCmd::Bind(_)
            | WorkerCmd::Prompt { .. }
            | WorkerCmd::Interrupt
            | WorkerCmd::Cancel
            | WorkerCmd::Recycle
            | WorkerCmd::RemoveWorktree
            | WorkerCmd::RestoreSnapshot { .. }) => match sessions.get(&ws) {
                // A send fails only once the task has ended, and then the command has no
                // process to reach.
                Some(session) => {
                    if session.commands.send(command).await.is_err() {
                        fault(ws, "the session ended before the command reached it");
                    }
                }
                None => fault(ws, "no session runs under that id"),
            },
        }
    }

    async fn start(
        &self,
        ws: WorkerSessionId,
        spec: Box<SessionSpec>,
        sessions: &mut BTreeMap<WorkerSessionId, Session>,
        out: Outbox,
    ) {
        if sessions.contains_key(&ws) {
            fault(ws, "a start for a session that still runs");
            return;
        }
        let refusal = if spec.session != ws {
            Some("the spec names another session")
        } else if spec.route != Route::Claude {
            Some("the route is not available")
        } else if sessions.len() >= MAX_SESSIONS {
            Some("too many sessions run already")
        } else {
            None
        };
        if let Some(refusal) = refusal {
            fault(ws, refusal);
            out.deliver(WorkerEvent::Exited { code: None }).await;
            return;
        }
        let (commands, receiver) = mpsc::channel(MAX_COMMANDS);
        let task = eileen_rt::task::spawn(
            "harness.worker",
            drive(
                Arc::clone(&self.endpoints),
                spec,
                self.cfg.clone(),
                Arc::clone(&self.redactor),
                receiver,
                out,
            ),
        );
        sessions.insert(ws, Session { commands, task });
    }
}

impl Component for HarnessComponent {
    fn name(&self) -> &'static str {
        "harness"
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[EffectFamily::Brain, EffectFamily::Worker]
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(self.run(ctx))
    }
}

/// One session from its start to its last end.
async fn drive(
    endpoints: Arc<dyn SessionEndpoints>,
    spec: Box<SessionSpec>,
    cfg: HarnessConfig,
    redactor: Arc<Redactor>,
    mut commands: mpsc::Receiver<WorkerCmd>,
    out: Outbox,
) {
    let new_driver = || ClaudeWorker::new(cfg.clone(), Arc::clone(&redactor));
    let events = out.clone();
    let run = async move |driver: &mut ClaudeWorker, started: WorkerSession| {
        events.deliver(WorkerEvent::Ready { pid: started.pid }).await;
        drive_process(driver, &mut commands, &events).await
    };
    if let Err(error) = run_worker(&*endpoints, &spec, new_driver, run).await {
        for event in StartError::events(error) {
            out.deliver(event).await;
        }
    }
}

/// One process of a session, from its `Ready` to its exit or a recycle.
async fn drive_process<D: WorkerDriver>(
    driver: &mut D,
    commands: &mut mpsc::Receiver<WorkerCmd>,
    out: &Outbox,
) -> WorkerEnd {
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                // The component is stopping; dropping the driver kills the process.
                None => return WorkerEnd::Exited { code: None },
                Some(WorkerCmd::Recycle) => return WorkerEnd::Recycle,
                Some(WorkerCmd::Start(_)) => fault(out.ws, "a start for a session that still runs"),
                Some(
                    command @ (WorkerCmd::Bind(_)
                    | WorkerCmd::Prompt { .. }
                    | WorkerCmd::Interrupt
                    | WorkerCmd::Cancel
                    | WorkerCmd::RemoveWorktree
                    | WorkerCmd::RestoreSnapshot { .. }),
                ) => {
                    let binding = matches!(command, WorkerCmd::Bind(_));
                    if let Err(error) = driver.send(command).await {
                        fault_with(out.ws, error);
                        if binding
                            && let Err(error) = driver.send(WorkerCmd::Cancel).await
                        {
                            fault_with(out.ws, error);
                        }
                    }
                }
            },
            event = driver.next_event() => match event {
                Some(WorkerEvent::Exited { code }) => {
                    out.deliver(WorkerEvent::Exited { code }).await;
                    return WorkerEnd::Exited { code };
                }
                Some(event) => out.deliver(event).await,
                None => {
                    out.deliver(WorkerEvent::Exited { code: None }).await;
                    return WorkerEnd::Exited { code: None };
                }
            },
        }
    }
}

/// Where one session's events go: the core's input queue, under the session's id and the
/// trace context of the effect that started it.
#[derive(Clone)]
struct Outbox {
    inputs: Arc<dyn InputSink>,
    ws: WorkerSessionId,
    ctx: TraceCtx,
}

impl Outbox {
    /// Sends `event`, offering it again while the queue is full, up to [`RETRY_FOR`].
    async fn deliver(&self, event: WorkerEvent) {
        let mut waited = Duration::ZERO;
        loop {
            let body = Input::Worker(self.ws, event.clone());
            let input =
                Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: self.ctx, body };
            let Err(full) = self.inputs.send(input) else {
                return;
            };
            if waited >= RETRY_FOR {
                tracing::warn!(name: names::WORKER_FAULT, ws_id = %self.ws, fault = %full);
                return;
            }
            tokio::time::sleep(RETRY_EVERY).await;
            waited = waited.saturating_add(RETRY_EVERY);
        }
    }
}

fn fault(ws: WorkerSessionId, fault: &'static str) {
    tracing::warn!(name: names::WORKER_FAULT, ws_id = %ws, fault);
}

fn fault_with(ws: WorkerSessionId, error: DriverError) {
    tracing::warn!(name: names::WORKER_FAULT, ws_id = %ws, fault = %error);
}
