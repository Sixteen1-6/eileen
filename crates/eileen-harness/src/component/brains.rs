//! The brain's slots in the harness component (sections 2.3 and 3.3.8): up to three brain
//! processes, `Primary`, `Spare` and `Fallback`, each driven by a task of its own.
//!
//! - The primary starts with the component, before the core's first turn. Nothing else starts,
//!   stops or restarts on its own: `Start`, `Stop`, `Recycle` and `Promote` are the core's
//!   decisions, which see the user and the clock, and this part carries them out.
//! - Every process gets the next instance number, from 1 and never reused, so the core can drop a
//!   late answer from a process it moved away from, and a `ws_` id of its own, derived from the
//!   runtime's session id and the instance, under which it opens its endpoints.
//! - `Turn`, `Interrupt` and `Recycle` reach the slot's task in order, through a channel of
//!   [`MAX_COMMANDS`], while its process starts too: a turn sent before `Ready` waits for it. A
//!   turn with no process to take it (an empty slot, a full queue, or one the process refuses)
//!   ends at once with `TurnDone` marked as an error, so the core never waits on a turn nobody
//!   holds; one for an empty slot names instance 0, which no process has. A turn still queued
//!   when its process exits on its own is ended by that `Exited`, which the core treats as the
//!   end of the turn in flight; after a `Recycle` the queue carries over to the fresh process.
//! - The core matches every `Exited` against the instance it holds for the slot, so a retired
//!   primary's exit after a `Promote` never clears the promoted one.
//! - `Recycle` stops the slot's process and starts a fresh one carrying the summary after the
//!   prompt's dynamic boundary, or starts one in an empty slot. `Stop` ends the process. Either
//!   way the core gets the old instance's `Exited`, with its code.
//! - `Promote` hands the primary's place to the named slot's process, which keeps its instance
//!   and reports `Primary` from then on; the old primary is stopped, and a promoted spare is
//!   replaced by a new one. The primary itself cannot be promoted.
//! - Each event reaches the core under the trace context of the turn it answers, offered again
//!   every [`RETRY_EVERY`] while the core's queue is full. `Ready` and `Exited` name the slot the
//!   process holds when they are sent.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use eileen_contracts::core_io::Input;
use eileen_contracts::harness::{
    BrainCmd, BrainEvent, BrainSlot, Effort, EnvPolicy, HookEndpoint, SessionSpec, SessionToken,
    ShimEndpoint,
};
use eileen_contracts::ids::{
    Envelope, MonoTime, SessionId, TraceCtx, TurnId, WallTime, WorkerSessionId,
};
use eileen_contracts::jobs::{Cost, JobKind, Toolset};
use eileen_contracts::ports::InputSink;
use eileen_trace::{Redactor, names};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use super::{MAX_COMMANDS, MAX_SESSIONS, RETRY_EVERY};
use crate::session::endpoints::{SessionEndpoints, run_brain};
use crate::{AnyBrain, BrainBackend as _, BrainModel, BrainSetup, DriverError, HarnessConfig};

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
}

/// What every slot's task needs.
#[derive(Clone)]
struct Shared {
    cfg: HarnessConfig,
    setup: BrainSetup,
    endpoints: Arc<dyn SessionEndpoints>,
    redactor: Arc<Redactor>,
    out: Out,
    session: SessionId,
    next: Arc<AtomicU32>,
}

/// One occupied slot: where its commands go, its stop flag, the slot its process reports, and
/// its task.
struct Slot {
    commands: mpsc::Sender<Command>,
    stop: watch::Sender<bool>,
    which: watch::Sender<BrainSlot>,
    task: JoinHandle<()>,
}

/// What a slot's task carries out, in order.
enum Command {
    Turn { turn: TurnId, message: String, ctx: TraceCtx },
    Interrupt,
    Recycle { summary: String },
}

impl Brains {
    /// The slots for `cfg.brain`, none started; `None` when the config names no brain.
    pub(super) fn new(
        cfg: &HarnessConfig,
        endpoints: &Arc<dyn SessionEndpoints>,
        redactor: &Arc<Redactor>,
        inputs: &Arc<dyn InputSink>,
        session: SessionId,
    ) -> Option<Self> {
        let setup = cfg.brain.clone()?;
        let shared = Shared {
            cfg: cfg.clone(),
            setup,
            endpoints: Arc::clone(endpoints),
            redactor: Arc::clone(redactor),
            out: Out { inputs: Arc::clone(inputs) },
            session,
            next: Arc::new(AtomicU32::new(1)),
        };
        Some(Self { shared, slots: BTreeMap::new(), ending: Vec::new() })
    }

    /// Carries out one of the core's commands, without waiting on anything.
    pub(super) fn command(&mut self, command: BrainCmd, ctx: TraceCtx) {
        self.slots.retain(|_, slot| !slot.task.is_finished());
        self.ending.retain(|task| !task.is_finished());
        match command {
            // The dispatcher holds each turn's authority; the process needs none of it.
            BrainCmd::Turn { slot, turn, message, authority: _ } => {
                if !self.send(slot, Command::Turn { turn, message, ctx }) {
                    self.refuse(failed(turn, 0), ctx);
                }
            }
            BrainCmd::Interrupt { slot } => {
                let _sent = self.send(slot, Command::Interrupt);
            }
            BrainCmd::Recycle { slot, summary } => {
                if self.slots.contains_key(&slot) {
                    let _sent = self.send(slot, Command::Recycle { summary });
                } else {
                    self.start(slot, summary);
                }
            }
            BrainCmd::Promote { slot } => self.promote(slot),
            BrainCmd::Start { slot } => {
                if self.slots.contains_key(&slot) {
                    fault("a start for a slot whose process still runs");
                } else {
                    self.start(slot, String::new());
                }
            }
            BrainCmd::Stop { slot } => self.retire(slot),
        }
    }

    /// Starts a process in the empty `slot`, carrying `summary`.
    pub(super) fn start(&mut self, slot: BrainSlot, summary: String) {
        let model = match slot {
            BrainSlot::Primary | BrainSlot::Spare => Some(self.shared.setup.primary.clone()),
            BrainSlot::Fallback => self.shared.setup.fallback.clone(),
        };
        let Some(model) = model else {
            fault("no fallback brain differs from the primary, so none starts");
            let instance = self.shared.next.fetch_add(1, Ordering::Relaxed);
            self.refuse(
                BrainEvent::Exited { which: slot, instance, code: None },
                TraceCtx::default(),
            );
            return;
        };
        let (commands, receiver) = mpsc::channel(MAX_COMMANDS);
        let (stop, stopped) = watch::channel(false);
        let (which, reported) = watch::channel(slot);
        let occupant = Occupant { model, commands: receiver, stop: stopped, which: reported };
        let task =
            eileen_rt::task::spawn("harness.brain", occupy(self.shared.clone(), occupant, summary));
        self.slots.insert(slot, Slot { commands, stop, which, task });
    }

    /// The tasks to abort and await at shutdown, aborted already.
    pub(super) fn abort(self) -> Vec<JoinHandle<()>> {
        let tasks: Vec<JoinHandle<()>> =
            self.slots.into_values().map(|slot| slot.task).chain(self.ending).collect();
        for task in &tasks {
            task.abort();
        }
        tasks
    }

    /// Queues `command` for the slot's task; false when no task took it.
    fn send(&self, slot: BrainSlot, command: Command) -> bool {
        let Some(running) = self.slots.get(&slot) else {
            fault("no process holds that slot");
            return false;
        };
        match running.commands.try_send(command) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => {
                fault("the slot's commands are full, so its process is stopped");
                running.stop.send_replace(true);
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
            self.start(BrainSlot::Spare, String::new());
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
        self.ending.push(eileen_rt::task::spawn("harness.brain_refusal", deliver));
    }
}

/// What a slot's task holds: its model, its commands, its stop flag and the slot it reports.
struct Occupant {
    model: BrainModel,
    commands: mpsc::Receiver<Command>,
    stop: watch::Receiver<bool>,
    which: watch::Receiver<BrainSlot>,
}

/// The slot's processes, one after another while the core recycles them.
async fn occupy(shared: Shared, mut occupant: Occupant, mut summary: String) {
    loop {
        let instance = shared.next.fetch_add(1, Ordering::Relaxed);
        match one_process(&shared, &mut occupant, instance, &summary).await {
            Some(next) => summary = next,
            None => return,
        }
    }
}

/// One process from its spawn to its exit. Gives the summary of a recycle, which starts the
/// next one.
async fn one_process(
    shared: &Shared,
    occupant: &mut Occupant,
    instance: u32,
    summary: &str,
) -> Option<String> {
    let session = brain_session(shared.session, instance);
    let spec = brain_spec(session, &occupant.model, summary);
    let which = occupant.which.clone();
    let exited = |code| BrainEvent::Exited { which: *which.borrow(), instance, code };
    let brain = match crate::brain_for(occupant.model.route, &shared.cfg) {
        Ok(brain) => brain,
        Err(error) => {
            fault_with(session, &error);
            shared.out.deliver(exited(None), TraceCtx::default()).await;
            return None;
        }
    };
    let ready = AtomicBool::new(false);
    let mut recycle = None;
    let mut stop = occupant.stop.clone();
    let driving = Driving {
        commands: &mut occupant.commands,
        stop: occupant.stop.clone(),
        which: occupant.which.clone(),
        instance,
        out: &shared.out,
        recycle: &mut recycle,
    };
    let (ready_ref, redactor) = (&ready, &shared.redactor);
    let start_which = *occupant.which.borrow();
    // The brain moves into the spawn, so it is dropped, killing its process, before
    // `run_brain` closes the endpoints.
    let run = run_brain(&*shared.endpoints, &spec, async move |launch| {
        let mut brain = brain;
        brain.start(launch, start_which, instance, redactor).await?;
        ready_ref.store(true, Ordering::Release);
        drive(&mut brain, driving).await
    });
    let ended = tokio::select! {
        biased;
        () = stopped_while_starting(&mut stop, &ready) => None,
        result = run => Some(result),
    };
    match ended {
        None => shared.out.deliver(exited(None), TraceCtx::default()).await,
        Some(Ok(_code)) => {}
        Some(Err(error)) => {
            shared.out.deliver(exited(error.exit_code()), TraceCtx::default()).await;
        }
    }
    recycle
}

/// What [`drive`] needs beside the brain.
struct Driving<'a> {
    commands: &'a mut mpsc::Receiver<Command>,
    stop: watch::Receiver<bool>,
    which: watch::Receiver<BrainSlot>,
    instance: u32,
    out: &'a Out,
    recycle: &'a mut Option<String>,
}

/// A ready process, until it exits: the slot's commands go in, its events go to the core.
async fn drive(brain: &mut AnyBrain, driving: Driving<'_>) -> Result<Option<i32>, DriverError> {
    let Driving { commands, mut stop, which, instance, out, recycle } = driving;
    let mut contexts: VecDeque<(TurnId, TraceCtx)> = VecDeque::with_capacity(TURN_CONTEXTS);
    let mut stopping = false;
    loop {
        tokio::select! {
            // First, so a stop is carried out before the commands queued with it.
            biased;
            _set = stop_set(&mut stop), if !stopping => {
                stopping = true;
                brain.stop().await;
            }
            // Once stopping, only the exit is awaited.
            command = commands.recv(), if !stopping => match command {
                // The slot was given up or the component is stopping.
                None => {
                    stopping = true;
                    brain.stop().await;
                }
                Some(Command::Turn { turn, message, ctx }) => {
                    if contexts.len() == TURN_CONTEXTS {
                        contexts.pop_front();
                    }
                    contexts.push_back((turn, ctx));
                    if let Err(error) = brain.turn(turn, message).await {
                        tracing::warn!(name: names::WORKER_FAULT, instance, fault = %error);
                        out.deliver(failed(turn, instance), ctx).await;
                    }
                }
                Some(Command::Interrupt) => {
                    if let Err(error) = brain.interrupt().await {
                        tracing::warn!(name: names::WORKER_FAULT, instance, fault = %error);
                    }
                }
                Some(Command::Recycle { summary }) => {
                    *recycle = Some(summary);
                    stopping = true;
                    brain.stop().await;
                }
            },
            event = brain.next_event() => {
                let now = *which.borrow();
                let (event, ctx) = match event {
                    None => (BrainEvent::Exited { which: now, instance, code: None }, None),
                    Some(BrainEvent::Exited { code, .. }) => {
                        (BrainEvent::Exited { which: now, instance, code }, None)
                    }
                    Some(BrainEvent::Ready { instance, route, model, .. }) => {
                        (BrainEvent::Ready { which: now, instance, route, model }, None)
                    }
                    Some(event @ (BrainEvent::TextDelta { turn, .. }
                    | BrainEvent::TurnDone { turn, .. })) => {
                        let ctx = contexts.iter().find(|(id, _)| *id == turn).map(|(_, ctx)| *ctx);
                        (event, ctx)
                    }
                    Some(event @ BrainEvent::RateLimit(_)) => (event, None),
                };
                let code = if let BrainEvent::Exited { code, .. } = event { Some(code) } else { None };
                out.deliver(event, ctx.unwrap_or_default()).await;
                if let Some(code) = code {
                    return Ok(code);
                }
            }
        }
    }
}

/// Resolves once the slot is stopped while its process is not yet ready.
async fn stopped_while_starting(stop: &mut watch::Receiver<bool>, ready: &AtomicBool) {
    // A ready process's loop sees the same flag and stops it. The flag's sender goes only when
    // the slot is dropped, which a shutdown's abort comes with.
    if !stop_set(stop).await || ready.load(Ordering::Acquire) {
        std::future::pending::<()>().await;
    }
}

/// Waits for the stop flag: true once it is set, false once its sender has gone.
async fn stop_set(stop: &mut watch::Receiver<bool>) -> bool {
    stop.wait_for(|stopped| *stopped).await.is_ok()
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

/// The prompt, with `summary` after the dynamic boundary when there is one.
fn prompt(summary: &str) -> String {
    let fixed = PROMPT.trim_end();
    let summary = summary.trim();
    if summary.is_empty() {
        fixed.to_owned()
    } else {
        format!("{fixed}\n{BOUNDARY}\nEarlier in this conversation, in short: {summary}")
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
