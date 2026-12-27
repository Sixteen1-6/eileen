//! The harness component (sections 3.3.8 and 3.3.15): the worker sessions the core starts,
//! each driven by its own task from `WorkerCmd::Start` to its last exit, and the brain's slots
//! (`brains`), whose primary starts with the component when the config names a brain.
//!
//! - Each `Start` runs the session through [`run_worker`], so its endpoints are opened before
//!   every spawn and closed after every end, and a recycle opens fresh ones under the same `ws_`
//!   id. The session's `Ready` carries the new process's id; a start that had no process to
//!   drive gives the inputs [`StartError::events`] names, and a failed lookup of its model those
//!   of a start that failed in the same way. A general job's folder is made before its first process
//!   (`job_folders`), and a job that gets none is a start that failed.
//! - `Cancel` does not queue behind other commands: it sets the session's flag. A process that
//!   has reached `Ready` is cancelled through its driver, and the commands still queued behind
//!   the cancel, a `Recycle` among them, are ignored until its exit; a session still starting,
//!   a recycle's restart included, has its future dropped, which kills any process it spawned
//!   and closes its endpoints, and the core gets `Exited` with no code. A cancel for a session
//!   that already ended is the core's usual clean-up after an exit, and is ignored.
//! - The session's other commands reach its task through a channel of [`MAX_COMMANDS`]. The
//!   component never waits on it: a command that finds it full cancels the session, so the core
//!   sees an exit rather than waiting on a command that was lost. A `Bind` the driver refuses
//!   cancels the session too.
//! - At most [`MAX_SESSIONS`] sessions run at once; a `Start` past that, for another route, or
//!   whose spec names another session gives only `Exited`, sent from a task of its own. At most
//!   [`MAX_SESSIONS`] of those wait for the core's queue at once, and past that the exit is
//!   logged and dropped; each one waiting is a live job of the core, which holds far fewer. A
//!   `Start` for a session that still runs, or a command for one that does not, is logged as
//!   `worker.fault` and dropped.
//! - An input the core's queue refuses is offered again every [`RETRY_EVERY`] until it is
//!   taken, so the core sees every event in order and exactly one `Exited` for each `Start`.
//!   The component's own loop never waits on that queue, so it keeps taking effects, and the
//!   runtime keeps draining inputs.
//! - At shutdown, or once the effect source closes, every task is aborted first, which drops
//!   each driver (killing the process's Job Object) and closes its endpoints, then the
//!   component waits up to [`STOP_DEADLINE`] for all of them to finish. A component that goes
//!   without a shutdown, its own task aborted or panicked, aborts every task too, and waits for
//!   none.
//! - With no brain in the config, brain effects are logged as `effect.unserved` once, then
//!   dropped.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eileen_contracts::core_io::{Effect, EffectFamily, Input, ShimRole};
use eileen_contracts::harness::{HookEndpoint, SessionSpec, ShimEndpoint, WorkerCmd, WorkerEvent};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime, WorkerSessionId};
use eileen_contracts::jobs::Route;
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, InputSink};
use eileen_supervisor::watch::with_deadline;
use eileen_trace::{Redactor, names};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::doing::Entry;
use crate::session::endpoints::{
    EndpointError, SessionEndpoints, SessionGrounds, StartError, WorkerEnd, refused_start,
    run_worker,
};
use crate::session::session_grounds;

mod brains;
mod job_folders;
mod model_ids;
use crate::models::ModelError;
use crate::{ClaudeWorker, DriverError, HarnessConfig, WorkerDriver, WorkerSession};
use brains::Brains;
use eileen_contracts::harness::BrainSlot;
use job_folders::JobFolders;
use model_ids::ModelIds;

/// The most worker sessions running at once, and the most refusals waiting to reach the core.
pub const MAX_SESSIONS: usize = 64;

/// The most commands waiting for one session's task.
pub const MAX_COMMANDS: usize = 16;

/// How often an input the core's queue refused is offered again.
pub const RETRY_EVERY: Duration = Duration::from_millis(20);

/// How long the component waits, in all, for its aborted tasks to finish at shutdown.
pub const STOP_DEADLINE: Duration = Duration::from_secs(5);

/// The harness component: the workers and the brain's slots.
pub(crate) struct HarnessComponent {
    cfg: HarnessConfig,
    endpoints: Arc<dyn SessionEndpoints>,
    redactor: Arc<Redactor>,
    /// The full ids of the models its sessions name, shared by every session it starts.
    ids: Arc<ModelIds>,
    /// The folders its general jobs work in, shared as `ids` is.
    folders: Arc<JobFolders>,
}

/// A task that ends with whoever holds it, since tokio lets the task of a dropped [`JoinHandle`]
/// run on, with nobody left to end it. It is tokio-util's type of that name in five lines.
struct AbortOnDropHandle(JoinHandle<()>);

impl Drop for AbortOnDropHandle {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One running session: its task, where its commands go, and its cancel flag. The task comes
/// first, so a session that is dropped is aborted before it could see its channels close.
struct Session {
    task: AbortOnDropHandle,
    commands: mpsc::Sender<WorkerCmd>,
    cancel: watch::Sender<bool>,
}

/// The component loop's tasks: the sessions, and the refusals still on their way to the core.
#[derive(Default)]
struct Tasks {
    sessions: BTreeMap<WorkerSessionId, Session>,
    refusals: Vec<AbortOnDropHandle>,
    /// The brain's slots, when the config names a brain.
    brains: Option<Brains>,
    /// Whether an effect the harness does not carry out was logged.
    unserved: bool,
}

impl Tasks {
    /// Every task the component has started and not yet seen end.
    fn all(&mut self) -> impl Iterator<Item = &mut JoinHandle<()>> {
        let sessions = self.sessions.values_mut().map(|session| &mut session.task);
        let brains = self.brains.iter_mut().flat_map(Brains::tasks);
        sessions.chain(&mut self.refusals).chain(brains).map(|task| &mut task.0)
    }
}

impl HarnessComponent {
    pub(crate) fn new(
        cfg: HarnessConfig,
        endpoints: Arc<dyn SessionEndpoints>,
        redactor: Arc<Redactor>,
    ) -> Self {
        let ids = Arc::new(ModelIds::new(&cfg));
        let folders = Arc::new(JobFolders::new(&cfg));
        Self { cfg, endpoints, redactor, ids, folders }
    }

    async fn run(self, ctx: ComponentCtx) -> Result<(), ComponentError> {
        let ComponentCtx { inputs, mut effects, shutdown, session, .. } = ctx;
        let inputs: Arc<dyn InputSink> = Arc::from(inputs);
        let mut tasks = Tasks {
            brains: Brains::new(
                &self.cfg,
                &self.endpoints,
                &self.redactor,
                &inputs,
                session,
                &self.ids,
            ),
            ..Tasks::default()
        };
        // Started before the first effect, so the brain is warm by the first turn.
        if let Some(brains) = &mut tasks.brains {
            brains.start(BrainSlot::Primary, "");
        }
        let mut stop = shutdown.wait();
        loop {
            let effect = tokio::select! {
                () = &mut stop => break,
                effect = effects.recv() => effect,
            };
            let Some(effect) = effect else {
                break;
            };
            tasks.sessions.retain(|_, session| !session.task.0.is_finished());
            tasks.refusals.retain(|task| !task.0.is_finished());
            self.route(effect, &mut tasks, &inputs);
        }
        // All of them before any is waited for. A session's senders stay until its task has ended,
        // so it never sees its channels close. A brain's slot goes now, so a process that ends by
        // itself meanwhile tells the core nothing.
        for task in tasks.all() {
            task.abort();
        }
        if let Some(brains) = &mut tasks.brains {
            brains.let_go();
        }
        // An aborted task ends at its next await; its error says only that it was aborted.
        let _stopped = tokio::time::timeout(STOP_DEADLINE, async {
            for task in tasks.all() {
                let _ended = task.await;
            }
        })
        .await;
        Ok(())
    }

    /// Carries out one effect routed to the harness, without waiting on anything.
    fn route(&self, effect: Envelope<Effect>, tasks: &mut Tasks, inputs: &Arc<dyn InputSink>) {
        let Envelope { ctx, body, .. } = effect;
        let family = body.family();
        let body = match (body, &mut tasks.brains) {
            (Effect::Brain(command), Some(brains)) => {
                brains.command(command, ctx);
                return;
            }
            (body, _) => body,
        };
        // Logged without its content, which can hold what the user said.
        let Effect::Worker(ws, command) = body else {
            if !tasks.unserved {
                tasks.unserved = true;
                tracing::info!(
                    name: names::EFFECT_UNSERVED,
                    family = ?family,
                    component = "harness",
                    "the harness does not carry out these effects yet, so they are dropped",
                );
            }
            return;
        };
        let out = Outbox { inputs: Arc::clone(inputs), ws, ctx };
        match command {
            WorkerCmd::Start(spec) => self.start(ws, spec, tasks, out),
            WorkerCmd::Cancel => {
                // No session: it ended, and the core's clean-up after its exit cancels it.
                if let Some(session) = tasks.sessions.get(&ws) {
                    session.cancel.send_replace(true);
                }
            }
            command @ (WorkerCmd::Bind(_)
            | WorkerCmd::Prompt { .. }
            | WorkerCmd::Interrupt
            | WorkerCmd::SetBypass { .. }
            | WorkerCmd::Recycle
            | WorkerCmd::RemoveWorktree
            | WorkerCmd::RestoreSnapshot { .. }) => match tasks.sessions.get(&ws) {
                Some(session) => match session.commands.try_send(command) {
                    Ok(()) => {}
                    Err(mpsc::error::TrySendError::Full(_)) => {
                        fault(ws, "the session's commands are full, so it is cancelled");
                        session.cancel.send_replace(true);
                    }
                    Err(mpsc::error::TrySendError::Closed(_)) => {
                        fault(ws, "the session ended before the command reached it");
                    }
                },
                None => fault(ws, "no session runs under that id"),
            },
        }
    }

    fn start(&self, ws: WorkerSessionId, spec: Box<SessionSpec>, tasks: &mut Tasks, out: Outbox) {
        if tasks.sessions.contains_key(&ws) {
            fault(ws, "a start for a session that still runs");
            return;
        }
        let refused = if spec.session != ws {
            fault(ws, "the spec names another session");
            true
        } else if spec.route != Route::CLAUDE {
            fault_with(ws, DriverError::RouteUnavailable { route: spec.route });
            true
        } else if tasks.sessions.len() >= MAX_SESSIONS {
            fault(ws, "too many sessions run already");
            true
        } else {
            false
        };
        if refused {
            if tasks.refusals.len() >= MAX_SESSIONS {
                fault(ws, "too many refusals wait for the core, so this exit was dropped");
                return;
            }
            let exit = async move { out.deliver(WorkerEvent::Exited { code: None }).await };
            let task = eileen_rt::task::spawn("harness.refusal", exit);
            tasks.refusals.push(AbortOnDropHandle(task));
            return;
        }
        let (commands, receiver) = mpsc::channel(MAX_COMMANDS);
        let (cancel, cancelled) = watch::channel(false);
        let task = eileen_rt::task::spawn(
            "harness.worker",
            drive(
                Arc::clone(&self.endpoints),
                spec,
                Driving {
                    cfg: self.cfg.clone(),
                    redactor: Arc::clone(&self.redactor),
                    commands: receiver,
                    cancel: cancelled,
                    ids: Arc::clone(&self.ids),
                    folders: Arc::clone(&self.folders),
                },
                out,
            ),
        );
        let task = AbortOnDropHandle(task);
        tasks.sessions.insert(ws, Session { task, commands, cancel });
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

/// What a session's task drives its processes with.
struct Driving {
    cfg: HarnessConfig,
    redactor: Arc<Redactor>,
    commands: mpsc::Receiver<WorkerCmd>,
    cancel: watch::Receiver<bool>,
    ids: Arc<ModelIds>,
    folders: Arc<JobFolders>,
}

/// The session's `spec` as its processes start from it, with the full id of its model and its
/// job's folder, or the core's inputs for a session that cannot start, which is logged. The model
/// comes first, so a session that has none makes no folder.
async fn settle(
    spec: SessionSpec,
    ids: &ModelIds,
    folders: &JobFolders,
) -> Result<SessionSpec, Vec<WorkerEvent>> {
    let ws = spec.session;
    let model = match ids.full_id(&spec.model).await {
        Ok(model) => model,
        Err(error) => {
            unresolved(ws, error);
            let refused = refused_start(error.brain_exit());
            let refused = refused.map(|reason| WorkerEvent::Refused { reason });
            let exited = WorkerEvent::Exited { code: None };
            return Err(refused.into_iter().chain([exited]).collect());
        }
    };
    folders.settle(SessionSpec { model, ..spec }).await.map_err(|error| {
        fault_with(ws, error);
        StartError::Driver(error).events()
    })
}

/// One session from its start to its last end.
async fn drive(
    endpoints: Arc<dyn SessionEndpoints>,
    spec: Box<SessionSpec>,
    driving: Driving,
    out: Outbox,
) {
    let Driving { cfg, redactor, mut commands, mut cancel, ids, folders } = driving;
    // Set while a process of the session is past `Ready`; its own loop carries a cancel out.
    let ready = Arc::new(AtomicBool::new(false));
    // A cancel ends the wait for the session's model and for its job's folder.
    let settled = tokio::select! {
        biased;
        () = cancelled_while_starting(&mut cancel, &ready) => {
            Err(vec![WorkerEvent::Exited { code: None }])
        }
        settled = settle(*spec, &ids, &folders) => settled,
    };
    let spec = match settled {
        Ok(spec) => spec,
        Err(events) => {
            for event in events {
                out.deliver(event).await;
            }
            return;
        }
    };
    let grounds = session_grounds(&spec, &cfg);
    let new_driver = || ClaudeWorker::new(cfg.clone(), Arc::clone(&redactor));
    let events = out.clone();
    let mut process_cancel = cancel.clone();
    let process_ready = Arc::clone(&ready);
    let work = Work { entry: cfg.doing.enter(spec.session), route: spec.route };
    let run = async move |driver: &mut ClaudeWorker, started: WorkerSession| {
        process_ready.store(true, Ordering::Release);
        events.deliver(WorkerEvent::Ready { pid: started.pid }).await;
        let end = drive_process(driver, &mut commands, &mut process_cancel, &work, &events).await;
        // Its process has ended or is about to; a fresh one has no job until it is bound.
        work.entry.idle();
        // A recycle's restart is a start again, which a cancel ends by dropping it.
        process_ready.store(false, Ordering::Release);
        end
    };
    // Both futures are dropped when this ends, so a cancelled start's process and endpoints
    // are gone before its exit is sent, once an `open` that was under way has ended.
    let (alive, mut gone) = mpsc::channel(1);
    let endpoints = Arc::new(Lent { endpoints, _alive: alive });
    let ended = tokio::select! {
        biased;
        () = cancelled_while_starting(&mut cancel, &ready) => None,
        result = run_worker(&endpoints, &spec, &grounds, new_driver, run) => Some(result),
    };
    drop(endpoints);
    if ended.is_none() {
        let _closed = with_deadline("harness.close", STOP_DEADLINE, gone.recv()).await;
    }
    match ended {
        None => out.deliver(WorkerEvent::Exited { code: None }).await,
        Some(Ok(_code)) => {}
        Some(Err(error)) => {
            for event in StartError::events(error) {
                out.deliver(event).await;
            }
        }
    }
}

/// The run's endpoints as one session's task lends them, whose channel ends with the last use of
/// them: an `open` outlives the start it was for when that is dropped.
struct Lent {
    endpoints: Arc<dyn SessionEndpoints>,
    _alive: mpsc::Sender<()>,
}

impl SessionEndpoints for Lent {
    fn open(
        &self,
        session: WorkerSessionId,
        role: ShimRole,
        grounds: &SessionGrounds,
    ) -> Result<(HookEndpoint, ShimEndpoint), EndpointError> {
        self.endpoints.open(session, role, grounds)
    }

    fn close(&self, session: WorkerSessionId) {
        self.endpoints.close(session);
    }

    fn let_through(&self, session: WorkerSessionId, call: &str) -> bool {
        self.endpoints.let_through(session, call)
    }
}

/// Resolves once the session is cancelled while none of its processes is past `Ready`.
async fn cancelled_while_starting(cancel: &mut watch::Receiver<bool>, ready: &AtomicBool) {
    // A ready process's loop sees the same flag first and ends the session, so this need not
    // look again. The flag's sender goes only with the component, which aborts this task.
    if !cancel_set(cancel).await || ready.load(Ordering::Acquire) {
        std::future::pending::<()>().await;
    }
}

/// Waits for the session's cancel flag: true once it is set, false once the component that
/// holds its sender has gone.
async fn cancel_set(cancel: &mut watch::Receiver<bool>) -> bool {
    cancel.wait_for(|cancelled| *cancelled).await.is_ok()
}

/// Where a session's task records its job, for the origin of the session's tool calls.
struct Work {
    entry: Entry,
    route: Route,
}

/// One process of a session, from its `Ready` to its exit or a recycle.
async fn drive_process<D: WorkerDriver>(
    driver: &mut D,
    commands: &mut mpsc::Receiver<WorkerCmd>,
    cancel: &mut watch::Receiver<bool>,
    work: &Work,
    out: &Outbox,
) -> WorkerEnd {
    let mut cancelled = false;
    // Whether the user's bypass mode may still cover the session, for a process in its place.
    let mut covered = true;
    loop {
        tokio::select! {
            // First, so a cancel is carried out before a recycle queued with it.
            biased;
            _set = cancel_set(cancel), if !cancelled => {
                cancelled = true;
                work.entry.idle();
                if let Err(error) = driver.send(WorkerCmd::Cancel).await {
                    fault_with(out.ws, error);
                }
            }
            // Once cancelled, only the exit is awaited: a queued recycle must not restart the
            // session, and other commands have no process to reach.
            command = commands.recv(), if !cancelled => match command {
                // The component has gone; dropping the driver kills the process.
                None => return WorkerEnd::Exited { code: None },
                Some(WorkerCmd::Recycle) => return WorkerEnd::Recycle { covered },
                Some(WorkerCmd::Start(_)) => fault(out.ws, "a start for a session that still runs"),
                Some(
                    command @ (WorkerCmd::Bind(_)
                    | WorkerCmd::Prompt { .. }
                    | WorkerCmd::Interrupt
                    | WorkerCmd::SetBypass { .. }
                    | WorkerCmd::Cancel
                    | WorkerCmd::RemoveWorktree
                    | WorkerCmd::RestoreSnapshot { .. }),
                ) => {
                    if let WorkerCmd::SetBypass { on } = command {
                        covered = on;
                    }
                    let binding = if let WorkerCmd::Bind(binding) = &command {
                        // Before its line is written, since a call can follow it at once.
                        work.entry.job(binding.job, work.route);
                        true
                    } else {
                        false
                    };
                    if let Err(error) = driver.send(command).await {
                        fault_with(out.ws, error);
                        if binding {
                            work.entry.idle();
                            if let Err(error) = driver.send(WorkerCmd::Cancel).await {
                                fault_with(out.ws, error);
                            }
                        }
                    }
                }
            },
            event = driver.next_event() => match event {
                Some(WorkerEvent::Exited { code }) => {
                    work.entry.idle();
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
    /// Sends `event`, offering it again every [`RETRY_EVERY`] while the queue is full. The wait
    /// is on this process's runtime, not another process, and the component's end aborts it.
    async fn deliver(&self, event: WorkerEvent) {
        loop {
            let body = Input::Worker(self.ws, event.clone());
            let input =
                Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: self.ctx, body };
            if self.inputs.send(input).is_ok() {
                return;
            }
            tokio::time::sleep(RETRY_EVERY).await;
        }
    }
}

fn fault(ws: WorkerSessionId, fault: &'static str) {
    tracing::warn!(name: names::WORKER_FAULT, ws_id = %ws, fault);
}

fn fault_with(ws: WorkerSessionId, error: DriverError) {
    tracing::warn!(name: names::WORKER_FAULT, ws_id = %ws, fault = %error);
}

/// The session's model could not be resolved, so it never starts.
pub(super) fn unresolved(ws: WorkerSessionId, error: ModelError) {
    tracing::warn!(name: names::WORKER_FAULT, ws_id = %ws, fault = %error);
}
