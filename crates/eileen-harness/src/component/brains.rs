//! The brain's slots in the harness component (sections 2.3 and 3.3.8): up to three brain
//! processes, `Primary`, `Spare` and `Fallback`, each driven by a task of its own.
//!
//! - The primary starts with the component, before the core's first turn. Nothing else starts,
//!   stops or restarts on its own: `Start`, `Stop`, `Recycle` and `Promote` are the core's
//!   decisions, which see the user and the clock, and this part carries them out.
//! - A process's model is resolved to its full id in its own task, before its spawn, through
//!   the ids the workers share; a model that cannot be resolved ends the process with
//!   `Exited`, as a failed spawn does.
//! - Every process gets the next instance number, from 1 and never reused, so the core can drop a
//!   late answer from a process it moved away from, and a `ws_` id of its own, derived from the
//!   runtime's session id and the instance, under which it opens its endpoints.
//! - One task drives one process, from its spawn to its `Exited`, which comes after its
//!   endpoints are closed and says why the process is gone: the core's order, or else the error
//!   that ended it, which is logged every time.
//! - A slot holds one question, the one the core wants answered now: a `Turn` takes the place of
//!   any before it, and an `Interrupt` leaves none. Nothing queues, so a question that is replaced
//!   while its process starts, or while another is being answered, is never asked. The task keeps
//!   the process in line with it, one turn at a time: a turn that is not wanted any more is
//!   interrupted once the backend has begun it, since an interrupt before that can be lost, and
//!   the question waiting is asked when that turn has ended. A backend that takes no interrupt
//!   finishes its turn first. The slot lets go of a question's words as it is asked, or with its
//!   process, since they may come from a call, and of those nothing is kept (section 2.12).
//! - `Recycle` stops the slot's process and starts a fresh one in its place at once, with the
//!   core's summary after the prompt's dynamic boundary, so a turn sent after it waits for the
//!   fresh process; in an empty slot it only starts one. `Stop` ends the process.
//! - A turn the core still wants ends in a `TurnDone` or its process's `Exited`. One no process can
//!   take (an empty slot, or one the process refuses) ends at once with `TurnDone` marked as an
//!   error, from instance 0 for an empty slot, which no process has. One still waiting when its
//!   process ends, such as one sent to a brain that never got ready, and one that reaches a
//!   process already ending, end with the `Exited` alone: a `TurnDone` before it would end the
//!   user's question just before the reason comes. The slot takes no question from just before the
//!   `Exited`, so one the core sends once it has that finds the slot empty and is never lost.
//! - `Promote` hands the primary's place to the named slot's process, which keeps its instance
//!   and says so with a fresh `Ready` as the `Primary` (or reports `Primary` in its first one
//!   when it is still starting); the old primary is stopped, and a promoted spare is replaced by
//!   a new one. The primary itself cannot be promoted. The core matches every `Exited` against
//!   the instance it holds for the slot, so the old primary's exit never clears the new one.
//! - Each event reaches the core under the trace context of the turn it answers, offered again
//!   every [`RETRY_EVERY`] while the core's queue is full. `Ready` and `Exited` name the slot the
//!   process holds when they are sent.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use eileen_contracts::core_io::Input;
use eileen_contracts::harness::{
    BrainCmd, BrainEvent, BrainExit, BrainSlot, Effort, EnvPolicy, HookEndpoint, SessionSpec,
    SessionToken, ShimEndpoint,
};
use eileen_contracts::ids::{
    Envelope, MonoTime, SessionId, TraceCtx, TurnId, WallTime, WorkerSessionId,
};
use eileen_contracts::jobs::{Cost, JobKind, Toolset, TurnAuthority};
use eileen_contracts::ports::InputSink;
use eileen_trace::{Redactor, names};
use tokio::sync::watch;

use super::model_ids::ModelIds;
use super::{AbortOnDropHandle, MAX_SESSIONS, RETRY_EVERY};
use crate::brain::Heard;
use crate::doing::Entry;
use crate::session::endpoints::{BrainEnd, SessionEndpoints, StartError, run_brain};
use crate::session::session_grounds;
use crate::{AnyBrain, BrainBackend as _, BrainModel, DriverError, HarnessConfig};

/// The brain's fixed instructions (section 2.3), under 1,500 tokens. The turn carries the
/// name, the personality and everything else that changes, so this part stays cached.
const PROMPT: &str = include_str!("brain-prompt.txt");

/// The line between the prompt's fixed part and what changes per spawn, so the CLI caches the
/// fixed part (CLI 2.1.275 and later).
const BOUNDARY: &str = "__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__";

/// The brain's slots: the processes running, and the tasks still ending or still delivering a
/// refusal to the core.
pub(super) struct Brains {
    shared: Shared,
    slots: BTreeMap<BrainSlot, Slot>,
    ending: Vec<AbortOnDropHandle>,
    /// The last instance number given out.
    last: u32,
}

/// What every process's task needs.
#[derive(Clone)]
struct Shared {
    cfg: HarnessConfig,
    endpoints: Arc<dyn SessionEndpoints>,
    redactor: Arc<Redactor>,
    out: Out,
    session: SessionId,
    /// The full ids of the models the slots name, shared with the workers.
    ids: Arc<ModelIds>,
}

/// A question as the core sent it.
struct Question {
    turn: TurnId,
    message: Mutex<String>,
    /// For the record of what the process is doing, not for the process.
    authority: TurnAuthority,
    ctx: TraceCtx,
}

impl Question {
    /// Its words, once: the slot holds the question longer than they may be kept.
    fn take_message(&self) -> String {
        std::mem::take(&mut *self.message.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The question the core wants a process to answer now, if any.
type Wanted = Option<Arc<Question>>;

/// One occupied slot: its process's task, whether the core has stopped the process, the slot it
/// reports, and the question for it. They go in this order when the slot is dropped: the task is
/// aborted first, and its questions go last, since a task in the middle of a poll sees them close,
/// and by then [`shut_down`] tells it why.
struct Slot {
    task: AbortOnDropHandle,
    stop: watch::Sender<bool>,
    which: watch::Sender<BrainSlot>,
    wanted: watch::Sender<Wanted>,
}

impl Slot {
    /// Whether its process has ended, or is ending and takes no more questions.
    fn ended(&self) -> bool {
        self.wanted.is_closed() || self.task.0.is_finished()
    }
}

impl Brains {
    /// The slots for `cfg.brain`, none started, resolving their models through `ids`, which
    /// the workers share; `None` when the config names no brain.
    pub(super) fn new(
        cfg: &HarnessConfig,
        endpoints: &Arc<dyn SessionEndpoints>,
        redactor: &Arc<Redactor>,
        inputs: &Arc<dyn InputSink>,
        session: SessionId,
        ids: &Arc<ModelIds>,
    ) -> Option<Self> {
        cfg.brain.as_ref()?;
        let shared = Shared {
            cfg: cfg.clone(),
            endpoints: Arc::clone(endpoints),
            redactor: Arc::clone(redactor),
            out: Out { inputs: Arc::clone(inputs) },
            session,
            ids: Arc::clone(ids),
        };
        Some(Self { shared, slots: BTreeMap::new(), ending: Vec::new(), last: 0 })
    }

    /// Carries out one of the core's commands, without waiting on anything.
    pub(super) fn command(&mut self, command: BrainCmd, ctx: TraceCtx) {
        let ended: Vec<BrainSlot> =
            self.slots.iter().filter(|(_, slot)| slot.ended()).map(|(which, _)| *which).collect();
        for which in ended {
            if let Some(slot) = self.slots.remove(&which) {
                self.ending.push(slot.task);
            }
        }
        self.ending.retain(|task| !task.0.is_finished());
        match command {
            BrainCmd::Turn { slot, turn, message, authority } => {
                let question = Question { turn, message: Mutex::new(message), authority, ctx };
                if !self.want(slot, Some(Arc::new(question))) {
                    self.refuse(failed(turn, 0), ctx);
                }
            }
            BrainCmd::Interrupt { slot } => {
                let _heard = self.want(slot, None);
            }
            BrainCmd::Recycle { slot, summary } => {
                self.retire(slot);
                self.start(slot, &summary);
            }
            BrainCmd::Promote { slot } => self.promote(slot),
            BrainCmd::Start { slot } => {
                if self.slots.contains_key(&slot) {
                    fault("a start for a slot whose process still runs");
                } else {
                    self.start(slot, "");
                }
            }
            BrainCmd::Stop { slot } => self.retire(slot),
        }
    }

    /// Starts a process in the empty `slot`, carrying `summary`.
    pub(super) fn start(&mut self, slot: BrainSlot, summary: &str) {
        self.last = self.last.saturating_add(1);
        let instance = self.last;
        let Some(setup) = &self.shared.cfg.brain else { return };
        let model = match slot {
            BrainSlot::Primary | BrainSlot::Spare => Some(setup.primary.clone()),
            BrainSlot::Fallback => setup.fallback.clone(),
        };
        let Some(model) = model else {
            fault("no fallback brain differs from the primary, so none starts");
            let exited =
                BrainEvent::Exited { which: slot, instance, code: None, reason: BrainExit::Other };
            self.refuse(exited, TraceCtx::default());
            return;
        };
        let (wanted, asked) = watch::channel(None);
        let (stop, stopped) = watch::channel(false);
        let (which, reported) = watch::channel(slot);
        let process = Process {
            instance,
            spec: brain_spec(brain_session(self.shared.session, instance), &model, summary),
            model,
            wanted: asked,
            stop: stopped,
            which: reported,
        };
        let task = eileen_rt::task::spawn("harness.brain", run(self.shared.clone(), process));
        let task = AbortOnDropHandle(task);
        self.slots.insert(slot, Slot { task, stop, which, wanted });
    }

    /// The tasks of its processes, those still ending among them, and of its refusals.
    pub(super) fn tasks(&mut self) -> impl Iterator<Item = &mut AbortOnDropHandle> {
        self.slots.values_mut().map(|slot| &mut slot.task).chain(&mut self.ending)
    }

    /// Lets go of the slots as the component stops, once their tasks are aborted, but keeps the
    /// tasks. One in the middle of a poll then knows why it ends ([`shut_down`]).
    pub(super) fn let_go(&mut self) {
        let slots = std::mem::take(&mut self.slots);
        self.ending.extend(slots.into_values().map(|slot| slot.task));
    }

    /// Has the slot's process answer `question` and nothing else from now on; false when no process
    /// is there to hear it.
    fn want(&self, slot: BrainSlot, question: Wanted) -> bool {
        let Some(running) = self.slots.get(&slot) else {
            fault("no process holds that slot");
            return false;
        };
        running.wanted.send(question).is_ok()
    }

    /// Hands the primary's place to the process in `slot`.
    fn promote(&mut self, slot: BrainSlot) {
        if slot == BrainSlot::Primary {
            fault("the primary cannot be promoted");
            return;
        }
        let Some(promoted) = self.slots.remove(&slot) else {
            fault("no process holds that slot");
            return;
        };
        self.retire(BrainSlot::Primary);
        promoted.which.send_replace(BrainSlot::Primary);
        self.slots.insert(BrainSlot::Primary, promoted);
        if slot == BrainSlot::Spare {
            self.start(BrainSlot::Spare, "");
        }
    }

    /// Stops the slot's process, if one runs; its task sends the `Exited`.
    fn retire(&mut self, slot: BrainSlot) {
        if let Some(retired) = self.slots.remove(&slot) {
            retired.stop.send_replace(true);
            self.ending.push(retired.task);
        }
    }

    /// Sends `event` to the core from a task of its own, at most [`MAX_SESSIONS`] at once.
    fn refuse(&mut self, event: BrainEvent, ctx: TraceCtx) {
        if self.ending.len() >= MAX_SESSIONS {
            fault("too many brain events wait for the core, so this one was dropped");
            return;
        }
        let out = self.shared.out.clone();
        let deliver = async move { out.deliver(event, ctx).await };
        let task = eileen_rt::task::spawn("harness.brain_refusal", deliver);
        self.ending.push(AbortOnDropHandle(task));
    }
}

/// One process as its task holds it.
struct Process {
    instance: u32,
    spec: SessionSpec,
    model: BrainModel,
    wanted: watch::Receiver<Wanted>,
    stop: watch::Receiver<bool>,
    which: watch::Receiver<BrainSlot>,
}

/// One process from its spawn to its `Exited`, which goes after its endpoints are closed and
/// ends the question still waiting for it. A task still running as the component stops says
/// nothing.
async fn run(shared: Shared, process: Process) {
    let Process { instance, mut spec, model, mut wanted, stop, which } = process;
    let end = match crate::brain_for(model.route, &shared.cfg) {
        Ok(brain) => {
            // The model next, since only a full id reaches a command line; a stop ends the wait.
            let mut stopping = stop.clone();
            let resolved = tokio::select! {
                biased;
                _stopped = stop_set(&mut stopping) => None,
                id = shared.ids.full_id(&model.model) => Some(id),
            };
            match resolved {
                Some(Ok(id)) => {
                    spec.model = id;
                    let held = Held { wanted: &mut wanted, stop: &stop, which: &which, instance };
                    spawned(&shared, brain, &spec, held).await
                }
                Some(Err(error)) => {
                    super::unresolved(spec.session, error);
                    BrainEnd { code: None, reason: error.brain_exit() }
                }
                None => BrainEnd::default(),
            }
        }
        Err(error) => {
            fault_with(spec.session, &error);
            BrainEnd { code: None, reason: error.brain_exit() }
        }
    };
    // The core has stopped listening: an exit now would be read as a crash.
    if shut_down(&stop) {
        return;
    }
    // The slot may stay until the next question, with one in it that was never asked.
    if let Some(question) = &*wanted.borrow() {
        drop(question.take_message());
    }
    // Closed first, so a question sent once the core has the `Exited` finds the slot empty.
    drop(wanted);
    // An ordered stop is what the exit says, whatever the process had come to by then.
    let reason = if *stop.borrow() { BrainExit::Ordered } else { end.reason };
    let exited = BrainEvent::Exited { which: *which.borrow(), instance, code: end.code, reason };
    shared.out.deliver(exited, TraceCtx::default()).await;
}

/// Whether the component has gone: its slot went with no stop ordered. A slot the core stops or
/// replaces sets the flag before it goes, and one whose process ended goes only once it takes no
/// more questions, so [`run`] asks this before it closes them.
fn shut_down(stop: &watch::Receiver<bool>) -> bool {
    stop.has_changed().is_err() && !*stop.borrow()
}

/// What a process's task lends [`spawned`].
struct Held<'a> {
    wanted: &'a mut watch::Receiver<Wanted>,
    stop: &'a watch::Receiver<bool>,
    which: &'a watch::Receiver<BrainSlot>,
    instance: u32,
}

/// Spawns the process through `run_brain` and drives it; gives how it ended. A stop before it
/// is ready drops the start, which kills the process and closes its endpoints.
async fn spawned(shared: &Shared, brain: AnyBrain, spec: &SessionSpec, held: Held<'_>) -> BrainEnd {
    let Held { wanted, stop, which, instance } = held;
    let ready = AtomicBool::new(false);
    let mut stopping = stop.clone();
    let driving = Driving {
        wanted,
        stop: stop.clone(),
        which: which.clone(),
        instance,
        doing: shared.cfg.doing.enter(spec.session),
        out: &shared.out,
    };
    let (ready_ref, redactor) = (&ready, &shared.redactor);
    let start_which = *which.borrow();
    // The brain moves into the spawn, so it is dropped, killing its process, before
    // `run_brain` closes the endpoints.
    let grounds = session_grounds(spec, &shared.cfg);
    let run = run_brain(&*shared.endpoints, spec, &grounds, async move |launch| {
        let mut brain = brain;
        brain.start(launch, start_which, instance, redactor).await?;
        ready_ref.store(true, Ordering::Release);
        drive(&mut brain, driving).await
    });
    tokio::select! {
        biased;
        () = stopped_while_starting(&mut stopping, &ready) => BrainEnd::default(),
        // `run_brain` or the driver logged a start that failed.
        end = run => end.unwrap_or_else(StartError::brain_end),
    }
}

/// What [`drive`] needs beside the brain.
struct Driving<'a> {
    wanted: &'a mut watch::Receiver<Wanted>,
    stop: watch::Receiver<bool>,
    which: watch::Receiver<BrainSlot>,
    instance: u32,
    /// The turn it is in, for the origin of its tool calls.
    doing: Entry,
    out: &'a Out,
}

/// A ready process, until it exits: the core's questions go in, its events go to the core, all but
/// its `Exited`, whose code and reason it gives.
async fn drive(brain: &mut AnyBrain, driving: Driving<'_>) -> Result<BrainEnd, DriverError> {
    let Driving { wanted, mut stop, mut which, instance, doing, out } = driving;
    let mut answering = Answering { doing, out, instance, asked: None, next: None };
    // The route and model its `Ready` named, once it was sent, for a promotion's `Ready`.
    let mut announced = None;
    let mut stopping = false;
    let mut slot_held = true;
    loop {
        tokio::select! {
            // First, so a stop is carried out before the question that came with it.
            biased;
            _set = stop_set(&mut stop), if !stopping => {
                stopping = true;
                answering.doing.idle();
                brain.stop().await;
            }
            changed = which.changed(), if slot_held => match changed {
                Ok(()) => {
                    let now = *which.borrow_and_update();
                    if let (Some((route, model)), BrainSlot::Primary) = (&announced, now) {
                        let (route, model) = (*route, String::clone(model));
                        let ready = BrainEvent::Ready { which: now, instance, route, model };
                        out.deliver(ready, TraceCtx::default()).await;
                    }
                }
                Err(_) => slot_held = false,
            },
            // Once stopping, only the exit is awaited.
            changed = wanted.changed(), if !stopping => if changed.is_ok() {
                answering.want(wanted.borrow_and_update().clone());
            } else {
                // The component has gone.
                stopping = true;
                answering.doing.idle();
                brain.stop().await;
            },
            // After the look at `wanted`, so a question replaced by now is not asked.
            Some(due) = std::future::ready(answering.due()), if !stopping => match due {
                Due::Interrupt => answering.interrupt(brain).await,
                Due::Question(question) => answering.ask(brain, &question).await,
            },
            heard = brain.heard() => {
                let (event, ctx) = match heard {
                    None => return Ok(BrainEnd::default()),
                    Some(Heard::Begun) => {
                        answering.begun();
                        continue;
                    }
                    Some(Heard::Event(BrainEvent::Exited { code, reason, .. })) => {
                        return Ok(BrainEnd { code, reason });
                    }
                    Some(Heard::Event(BrainEvent::Ready { instance, route, model, .. })) => {
                        // Read with the change marked seen, so a promotion before this
                        // `Ready` is said by it alone.
                        let now = *which.borrow_and_update();
                        announced = Some((route, model.clone()));
                        (BrainEvent::Ready { which: now, instance, route, model }, None)
                    }
                    Some(Heard::Event(
                        event @ (BrainEvent::TextDelta { turn, .. }
                        | BrainEvent::Service { turn, .. }),
                    )) => (event, answering.ctx(turn)),
                    Some(Heard::Event(event @ BrainEvent::TurnDone { turn, .. })) => {
                        let ctx = answering.ctx(turn);
                        answering.ended(turn);
                        (event, ctx)
                    }
                    Some(Heard::Event(event @ BrainEvent::RateLimit(_))) => (event, None),
                };
                out.deliver(event, ctx.unwrap_or_default()).await;
            }
        }
    }
}

/// What a ready process is answering, and what it answers next.
struct Answering<'a> {
    /// The turn it is in, for the origin of its tool calls.
    doing: Entry,
    out: &'a Out,
    instance: u32,
    asked: Option<Asked>,
    /// The question to ask once `asked` has ended.
    next: Wanted,
}

/// A question the process was sent, until its answer ends.
struct Asked {
    turn: TurnId,
    ctx: TraceCtx,
    /// Whether the core still waits for its answer.
    wanted: bool,
    stage: Stage,
}

#[derive(PartialEq, Eq)]
enum Stage {
    /// Its line was written.
    Sent,
    /// The backend has begun it, so an interrupt reaches it.
    Begun,
    /// It was to be interrupted, so its end is awaited.
    Interrupted,
}

/// What a process is to be told now.
enum Due {
    Interrupt,
    Question(Arc<Question>),
}

impl Answering<'_> {
    /// The core wants `next` answered now, or nothing: the question being answered no longer. No
    /// tool call is that one's from here on.
    fn want(&mut self, next: Wanted) {
        self.next = next;
        if let Some(asked) = &mut self.asked {
            asked.wanted = false;
            self.doing.interrupted();
        }
    }

    const fn begun(&mut self) {
        if let Some(asked) = &mut self.asked {
            asked.stage = Stage::Begun;
        }
    }

    fn ended(&mut self, turn: TurnId) {
        self.doing.ended(turn);
        self.asked = None;
    }

    /// The trace context of `turn`, for an event that answers it.
    fn ctx(&self, turn: TurnId) -> Option<TraceCtx> {
        self.asked.as_ref().filter(|asked| asked.turn == turn).map(|asked| asked.ctx)
    }

    /// The interrupt of a question that is not wanted any more, once it has begun; the next
    /// question, once none is being answered.
    fn due(&self) -> Option<Due> {
        match &self.asked {
            Some(asked) if !asked.wanted && asked.stage == Stage::Begun => Some(Due::Interrupt),
            Some(_) => None,
            None => self.next.clone().map(Due::Question),
        }
    }

    /// Interrupts the question being answered. A backend that takes no interrupt answers it to
    /// its end.
    async fn interrupt(&mut self, brain: &mut AnyBrain) {
        if let Some(asked) = &mut self.asked {
            asked.stage = Stage::Interrupted;
        }
        if let Err(error) = brain.interrupt().await
            && brain.running()
        {
            self.fault(&error);
        }
    }

    async fn ask(&mut self, brain: &mut AnyBrain, question: &Question) {
        let Question { turn, authority, ctx, .. } = *question;
        self.next = None;
        // Before the line is written, since a call can follow it at once.
        self.doing.turn(turn, authority);
        match brain.turn(turn, question.take_message()).await {
            Ok(()) => self.asked = Some(Asked { turn, ctx, wanted: true, stage: Stage::Sent }),
            Err(error) => {
                self.doing.ended(turn);
                // Else its `Exited`, which comes next, ends the turn and says why.
                if brain.running() {
                    self.fault(&error);
                    self.out.deliver(failed(turn, self.instance), ctx).await;
                }
            }
        }
    }

    fn fault(&self, error: &DriverError) {
        let instance = self.instance;
        tracing::warn!(name: names::WORKER_FAULT, instance, fault = %error);
    }
}

/// Resolves once the slot is stopped while its process is not yet ready.
async fn stopped_while_starting(stop: &mut watch::Receiver<bool>, ready: &AtomicBool) {
    // A ready process's loop sees the same flag and stops it. The flag's sender goes only when
    // the slot is dropped, after its task's abort.
    if !stop_set(stop).await || ready.load(Ordering::Acquire) {
        std::future::pending::<()>().await;
    }
}

/// Waits for the stop flag: true once it is set, false once its sender has gone.
async fn stop_set(stop: &mut watch::Receiver<bool>) -> bool {
    stop.wait_for(|stop| *stop).await.is_ok()
}

/// A turn that ended unanswered.
fn failed(turn: TurnId, instance: u32) -> BrainEvent {
    BrainEvent::TurnDone {
        instance,
        turn,
        cost: Cost::default(),
        context_tokens: 0,
        is_error: true,
    }
}

/// The `ws_` id of brain instance `instance`: the runtime's session id with the instance added
/// to its random part, so it differs from every other instance's and from another run's.
fn brain_session(session: SessionId, instance: u32) -> WorkerSessionId {
    let ulid = session.ulid();
    WorkerSessionId::from_parts(
        ulid.timestamp_ms(),
        ulid.random().wrapping_add(u128::from(instance)),
    )
}

/// The prompt, with `summary` after the dynamic boundary as a labelled block when there is one.
fn prompt(summary: &str) -> String {
    let fixed = PROMPT.trim_end();
    let summary = summary.trim();
    if summary.is_empty() {
        fixed.to_owned()
    } else {
        format!("{fixed}\n{BOUNDARY}\n[summary] {summary}")
    }
}

/// A brain instance's session (section 2.3): the `brain` and `act` toolsets, the constructed
/// allowlist and low effort; the harness adds the brain's own flags for a spec with `brain`.
fn brain_spec(session: WorkerSessionId, model: &BrainModel, summary: &str) -> SessionSpec {
    SessionSpec {
        session,
        pool: None,
        kind: JobKind::Act,
        route: model.route,
        model: model.model.clone(),
        effort: Some(Effort::Low),
        cwd: format!("run/{session}/cwd"),
        worktree: None,
        snapshot_ref: None,
        append_system_prompt: prompt(summary),
        toolsets: vec![Toolset::Brain, Toolset::Act],
        allowed_tools: Vec::new(),
        extra_mcp_servers: Vec::new(),
        builtin_tools: Vec::new(),
        disallowed_tools: Vec::new(),
        plugin_dirs: Vec::new(),
        snapshot: None,
        resume_session: None,
        chrome: false,
        bypass: false,
        env: EnvPolicy::ConstructedAllowlist,
        build_slot: None,
        memory_limit_mb: None,
        trace: TraceCtx::default(),
        hook_endpoint: HookEndpoint {
            port: 0,
            path: String::new(),
            token: SessionToken::new(String::new()),
        },
        shim: ShimEndpoint { pipe: String::new(), token: SessionToken::new(String::new()) },
    }
}

/// Where the brain's events go: the core's input queue.
#[derive(Clone)]
struct Out {
    inputs: Arc<dyn InputSink>,
}

impl Out {
    /// Sends `event`, offering it again every [`RETRY_EVERY`] while the queue is full.
    async fn deliver(&self, event: BrainEvent, ctx: TraceCtx) {
        loop {
            let body = Input::Brain(event.clone());
            let input = Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx, body };
            if self.inputs.send(input).is_ok() {
                return;
            }
            tokio::time::sleep(RETRY_EVERY).await;
        }
    }
}

fn fault(fault: &'static str) {
    tracing::warn!(name: names::WORKER_FAULT, component = "brain", fault);
}

fn fault_with(session: WorkerSessionId, error: &DriverError) {
    tracing::warn!(name: names::WORKER_FAULT, ws_id = %session, fault = %error);
}

#[cfg(test)]
mod tests;
