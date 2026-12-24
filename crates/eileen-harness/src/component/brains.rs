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
//!   endpoints are closed and says why the process is gone: what stopped it (the core's order, or
//!   a full channel), or else the error that ended it, which is logged every time.
//! - `Turn` and `Interrupt` reach the task in order through the process's own channel of
//!   [`MAX_COMMANDS`], while it starts too: a turn sent before `Ready` waits for it. `Recycle`
//!   stops the slot's process and starts a fresh one in its place at once, with the core's
//!   summary after the prompt's dynamic boundary, so a turn sent after it waits for the fresh
//!   process; in an empty slot it only starts one. `Stop` ends the process.
//! - Every turn the harness took ends in a `TurnDone` or its process's `Exited`. A turn no
//!   process can take (an empty slot, a full channel, or one the process refuses) ends at once
//!   with `TurnDone` marked as an error, from instance 0 for an empty slot, which no process
//!   has. A turn still queued when its process ends, such as one sent to a brain that never got
//!   ready, and one that reaches a process already ending, end with the `Exited` alone: a
//!   `TurnDone` before it would end the user's question just before the reason comes. The channel
//!   is closed first, so a command the core sends once it has the `Exited` finds the slot empty
//!   and is never lost.
//! - `Promote` hands the primary's place to the named slot's process, which keeps its instance
//!   and says so with a fresh `Ready` as the `Primary` (or reports `Primary` in its first one
//!   when it is still starting); the old primary is stopped, and a promoted spare is replaced by
//!   a new one. The primary itself cannot be promoted. The core matches every `Exited` against
//!   the instance it holds for the slot, so the old primary's exit never clears the new one.
//! - Each event reaches the core under the trace context of the turn it answers, offered again
//!   every [`RETRY_EVERY`] while the core's queue is full. `Ready` and `Exited` name the slot the
//!   process holds when they are sent.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use super::model_ids::ModelIds;
use super::{MAX_COMMANDS, MAX_SESSIONS, RETRY_EVERY};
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

/// The turns whose trace context a process keeps for the events that answer them.
const TURN_CONTEXTS: usize = 4;

/// The brain's slots: the processes running, and the tasks still ending or still delivering a
/// refusal to the core.
pub(super) struct Brains {
    shared: Shared,
    slots: BTreeMap<BrainSlot, Slot>,
    ending: Vec<JoinHandle<()>>,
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

/// Why a process is to stop, once it is: `Ordered` by the core, `Other` for a full channel.
type Stop = Option<BrainExit>;

/// One occupied slot: where its process's commands go, its stop flag, the slot it reports, and
/// its task.
struct Slot {
    commands: mpsc::Sender<Command>,
    stop: watch::Sender<Stop>,
    which: watch::Sender<BrainSlot>,
    task: JoinHandle<()>,
}

impl Slot {
    /// Whether its process has ended, or is ending and takes no more commands.
    fn ended(&self) -> bool {
        self.commands.is_closed() || self.task.is_finished()
    }
}

/// What a process's task carries out, in order.
enum Command {
    Turn { turn: TurnId, message: String, authority: TurnAuthority, ctx: TraceCtx },
    Interrupt,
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
        self.ending.retain(|task| !task.is_finished());
        match command {
            // The authority is for the record of what the process is doing, not for the process.
            BrainCmd::Turn { slot, turn, message, authority } => {
                if !self.send(slot, Command::Turn { turn, message, authority, ctx }) {
                    self.refuse(failed(turn, 0), ctx);
                }
            }
            BrainCmd::Interrupt { slot } => {
                let _sent = self.send(slot, Command::Interrupt);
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
        let (commands, receiver) = mpsc::channel(MAX_COMMANDS);
        let (stop, stopped) = watch::channel(None);
        let (which, reported) = watch::channel(slot);
        let process = Process {
            instance,
            spec: brain_spec(brain_session(self.shared.session, instance), &model, summary),
            model,
            commands: receiver,
            stop: stopped,
            which: reported,
        };
        let task = eileen_rt::task::spawn("harness.brain", run(self.shared.clone(), process));
        self.slots.insert(slot, Slot { commands, stop, which, task });
    }

    /// The tasks to await at shutdown, aborted already, before their slots are dropped.
    pub(super) fn abort(self) -> Vec<JoinHandle<()>> {
        let Self { slots, ending, .. } = self;
        let mut tasks = Vec::with_capacity(slots.len().saturating_add(ending.len()));
        let mut held = Vec::with_capacity(slots.len());
        for (_, Slot { commands, stop, which, task }) in slots {
            task.abort();
            tasks.push(task);
            // Its commands go last: a task in the middle of a poll sees them close, and by then
            // `shut_down` tells it why.
            held.push((stop, which, commands));
        }
        for task in ending {
            task.abort();
            tasks.push(task);
        }
        drop(held);
        tasks
    }

    /// Queues `command` for the slot's process; false when no process took it.
    fn send(&self, slot: BrainSlot, command: Command) -> bool {
        let Some(running) = self.slots.get(&slot) else {
            fault("no process holds that slot");
            return false;
        };
        match running.commands.try_send(command) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => {
                fault("the slot's commands are full, so its process is stopped");
                running.stop.send_replace(Some(BrainExit::Other));
                false
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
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
            retired.stop.send_replace(Some(BrainExit::Ordered));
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
        self.ending.push(eileen_rt::task::spawn("harness.brain_refusal", deliver));
    }
}

/// One process as its task holds it.
struct Process {
    instance: u32,
    spec: SessionSpec,
    model: BrainModel,
    commands: mpsc::Receiver<Command>,
    stop: watch::Receiver<Stop>,
    which: watch::Receiver<BrainSlot>,
}

/// One process from its spawn to its `Exited`, which goes after its endpoints are closed and
/// ends every turn still queued for it. A task still running as the component stops says
/// nothing.
async fn run(shared: Shared, process: Process) {
    let Process { instance, mut spec, model, mut commands, stop, which } = process;
    let end = match crate::brain_for(model.route, &shared.cfg) {
        Ok(brain) => {
            // The model next, since only a full id reaches a command line; a stop ends the wait.
            let mut stopping = stop.clone();
            let resolved = tokio::select! {
                biased;
                _stopped = stopping.wait_for(Stop::is_some) => None,
                id = shared.ids.full_id(&model.model) => Some(id),
            };
            match resolved {
                Some(Ok(id)) => {
                    spec.model = id;
                    let held =
                        Held { commands: &mut commands, stop: &stop, which: &which, instance };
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
    // Closed first, so a command sent once the core has the `Exited` finds the slot empty.
    commands.close();
    // What stopped the process says why, whatever it had come to by then.
    let reason = stop.borrow().unwrap_or(end.reason);
    let exited = BrainEvent::Exited { which: *which.borrow(), instance, code: end.code, reason };
    shared.out.deliver(exited, TraceCtx::default()).await;
}

/// Whether the component is stopping: the slot has gone with no stop ordered. A slot the core
/// stops or replaces sets the flag before it goes, and one whose process ended goes only once
/// its commands are closed, so [`run`] asks this before it closes them.
fn shut_down(stop: &watch::Receiver<Stop>) -> bool {
    stop.has_changed().is_err() && stop.borrow().is_none()
}

/// What a process's task lends [`spawned`].
struct Held<'a> {
    commands: &'a mut mpsc::Receiver<Command>,
    stop: &'a watch::Receiver<Stop>,
    which: &'a watch::Receiver<BrainSlot>,
    instance: u32,
}

/// Spawns the process through `run_brain` and drives it; gives how it ended. A stop before it
/// is ready drops the start, which kills the process and closes its endpoints.
async fn spawned(shared: &Shared, brain: AnyBrain, spec: &SessionSpec, held: Held<'_>) -> BrainEnd {
    let Held { commands, stop, which, instance } = held;
    let ready = AtomicBool::new(false);
    let mut stopping = stop.clone();
    let driving = Driving {
        commands,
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
    commands: &'a mut mpsc::Receiver<Command>,
    stop: watch::Receiver<Stop>,
    which: watch::Receiver<BrainSlot>,
    instance: u32,
    /// The turn it is in, for the origin of its tool calls.
    doing: Entry,
    out: &'a Out,
}

/// A ready process, until it exits: its commands go in, its events go to the core, all but its
/// `Exited`, whose code and reason it gives.
async fn drive(brain: &mut AnyBrain, driving: Driving<'_>) -> Result<BrainEnd, DriverError> {
    let Driving { commands, mut stop, mut which, instance, doing, out } = driving;
    let mut contexts: VecDeque<(TurnId, TraceCtx)> = VecDeque::with_capacity(TURN_CONTEXTS);
    // The route and model its `Ready` named, once it was sent, for a promotion's `Ready`.
    let mut announced = None;
    let mut stopping = false;
    let mut slot_held = true;
    loop {
        tokio::select! {
            // First, so a stop is carried out before the commands queued with it.
            biased;
            _set = stop_set(&mut stop), if !stopping => {
                stopping = true;
                doing.idle();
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
            command = commands.recv(), if !stopping => match command {
                // The component is stopping.
                None => {
                    stopping = true;
                    doing.idle();
                    brain.stop().await;
                }
                Some(Command::Turn { turn, message, authority, ctx }) => {
                    if contexts.len() == TURN_CONTEXTS {
                        contexts.pop_front();
                    }
                    contexts.push_back((turn, ctx));
                    // Before the line is written, since a call can follow it at once.
                    doing.turn(turn, authority);
                    if let Err(error) = brain.turn(turn, message).await {
                        doing.ended(turn);
                        // Else its `Exited`, which comes next, ends the turn and says why.
                        if brain.running() {
                            tracing::warn!(name: names::WORKER_FAULT, instance, fault = %error);
                            out.deliver(failed(turn, instance), ctx).await;
                        }
                    }
                }
                Some(Command::Interrupt) => {
                    doing.interrupted();
                    if let Err(error) = brain.interrupt().await
                        && brain.running()
                    {
                        tracing::warn!(name: names::WORKER_FAULT, instance, fault = %error);
                    }
                }
            },
            event = brain.next_event() => {
                let (event, ctx) = match event {
                    None => return Ok(BrainEnd::default()),
                    Some(BrainEvent::Exited { code, reason, .. }) => {
                        return Ok(BrainEnd { code, reason });
                    }
                    Some(BrainEvent::Ready { instance, route, model, .. }) => {
                        // Read with the change marked seen, so a promotion before this
                        // `Ready` is said by it alone.
                        let now = *which.borrow_and_update();
                        announced = Some((route, model.clone()));
                        (BrainEvent::Ready { which: now, instance, route, model }, None)
                    }
                    Some(event @ (BrainEvent::TextDelta { turn, .. }
                    | BrainEvent::TurnDone { turn, .. })) => {
                        if matches!(event, BrainEvent::TurnDone { .. }) {
                            doing.ended(turn);
                        }
                        let ctx = contexts.iter().find(|(id, _)| *id == turn).map(|(_, ctx)| *ctx);
                        (event, ctx)
                    }
                    Some(event @ BrainEvent::RateLimit(_)) => (event, None),
                };
                out.deliver(event, ctx.unwrap_or_default()).await;
            }
        }
    }
}

/// Resolves once the slot is stopped while its process is not yet ready.
async fn stopped_while_starting(stop: &mut watch::Receiver<Stop>, ready: &AtomicBool) {
    // A ready process's loop sees the same flag and stops it. The flag's sender goes only when
    // the slot is dropped, after a shutdown's abort.
    if !stop_set(stop).await || ready.load(Ordering::Acquire) {
        std::future::pending::<()>().await;
    }
}

/// Waits for the stop flag: true once it is set, false once its sender has gone.
async fn stop_set(stop: &mut watch::Receiver<Stop>) -> bool {
    stop.wait_for(Stop::is_some).await.is_ok()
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
