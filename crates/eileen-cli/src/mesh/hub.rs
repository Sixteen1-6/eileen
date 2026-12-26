//! What stands where the core does in `eileen run`: a [`Hub`] gives Eileen's own drivers (the
//! harness, the loopback endpoint and the dispatcher) what a component needs, and joins each agent
//! to its session by a [`Line`] (BUILD.md sections 3.3.15 and 6.13).
//!
//! - **A line is one session's.** What the session does waits in the line's own queue, so an agent
//!   that falls behind holds up its own session and no other. What the line sends goes, in order,
//!   to the component that takes that kind of effect.
//! - **Dropping a line ends its session.** The cancel has had its place in the harness's queue
//!   since the line opened, so it never waits for room, and it never comes before the start.
//! - **Nobody is left waiting.** A hook or a call that no agent can take now is refused at once,
//!   and its component answers it.
//! - **The calls of the person's own sessions** are no agent's. They go to whoever made the hub, if
//!   they take them, and are refused at once if not.
//! - **The components run together.** One that ends by itself ends the run with its name, and that
//!   closes every line. A run that is dropped ends as one that is told to, so that each component
//!   still has its time to end what it started.
//!
//! # Prior art
//!
//! Zed's agent client (51241d4, `agent_servers/src/acp.rs`) finds the session of each message by
//! its id too, but behind one queue without a maximum, and it has to ask for the end of a session
//! that nobody took. Here a session that nobody holds is always told to end.

#[cfg(test)]
pub(super) mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::future::{Future, poll_fn};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;
use std::time::Duration;

use eileen_contracts::core_io::{Caller, Effect, EffectFamily, Input, ShimRole, ToolCallRequest};
use eileen_contracts::harness::WorkerCmd;
use eileen_contracts::ids::{
    CallId, Envelope, MonoTime, SessionId, TraceCtx, WallTime, WorkerSessionId,
};
use eileen_contracts::ports::{
    Backpressure, Component, ComponentCtx, ComponentError, EffectSource, InputSink, ShutdownSignal,
};
use eileen_rt::channel::{self, Receiver, Sender};
use eileen_runtime::driver::Shutdown;
use eileen_trace::names;
use tokio::sync::mpsc;
use tokio::task::{JoinError, JoinHandle};
use tokio::time::timeout;

use super::agent::Heard;

/// The most lines open at once: as many as the harness runs sessions.
pub const MAX_LINES: usize = 64;
/// The most effects that wait for one component, the place of each open line's cancel included.
const MAX_EFFECTS: usize = 256;
/// The most that waits for one agent.
const MAX_HEARD: NonZeroUsize = NonZeroUsize::new(256).unwrap();
/// How long the components have to end once they were told to.
const STOP_WITHIN: Duration = Duration::from_secs(5);
/// How long one that did not has to be gone once it is aborted.
const GONE_WITHIN: Duration = Duration::from_secs(1);
/// What an agent sends, so what some component has to take.
const SENT: [EffectFamily; 3] = [EffectFamily::Worker, EffectFamily::Hook, EffectFamily::ToolReply];
/// What a component hears that asks something nobody here takes.
const NOBODY: Backpressure = Backpressure { capacity: 0 };

/// Why the components of a hub cannot run, or no longer do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HubError {
    /// Two of them take the same effects.
    #[error("two components take the {0:?} effects")]
    Twice(EffectFamily),
    /// None of them takes what every agent sends.
    #[error("no component here takes the {0:?} effects")]
    Unserved(EffectFamily),
    /// One of them ended by itself. The log says how.
    #[error("the {0} component ended")]
    Ended(&'static str),
}

/// A call of one of the person's own sessions, and the id its answer comes under
/// ([`Effect::ToolReply`]).
pub type OwnersCall = (CallId, ToolCallRequest);

/// The components agents work through, made and not yet running.
pub struct Hub {
    components: Vec<(Box<dyn Component>, Effects)>,
    lines: Closing,
}

impl Hub {
    /// Joins `components`. `calls` takes the calls of the person's own sessions. Without it those
    /// are refused.
    ///
    /// # Errors
    ///
    /// [`HubError::Twice`] and [`HubError::Unserved`].
    pub fn new(
        components: Vec<Box<dyn Component>>,
        calls: Option<Sender<OwnersCall>>,
    ) -> Result<Self, HubError> {
        let mut queues = BTreeMap::new();
        let mut joined = Vec::with_capacity(components.len());
        for component in components {
            let (queue, effects) = mpsc::channel(MAX_EFFECTS);
            for &family in component.accepts() {
                if queues.insert(family, queue.clone()).is_some() {
                    return Err(HubError::Twice(family));
                }
            }
            joined.push((component, Effects(effects)));
        }
        if let Some(family) = SENT.into_iter().find(|family| !queues.contains_key(family)) {
            return Err(HubError::Unserved(family));
        }
        let open = Mutex::new(Some(BTreeMap::new()));
        let lines = Closing(Lines(Arc::new(Shared { queues, calls, open })));
        Ok(Self { components: joined, lines })
    }

    /// What opens this hub's lines.
    #[must_use]
    pub fn lines(&self) -> Lines {
        self.lines.0.clone()
    }

    /// Runs the components until `shutdown`, which it triggers itself when one of them ends and when
    /// this is dropped. Then it closes every line, tells every component to end, and aborts one that
    /// takes too long. For a run that is dropped, a task of its own does that, which takes up to
    /// 6 s and ends with the runtime. So a process that is about to end triggers the shutdown and
    /// awaits this.
    ///
    /// # Errors
    ///
    /// [`HubError::Ended`] with the first component that ended by itself.
    pub async fn run(
        self,
        data_dir: &Path,
        session: SessionId,
        shutdown: Shutdown,
    ) -> Result<(), HubError> {
        let _when_dropped = Trigger(shutdown.clone());
        let run = self.run_and_stop(data_dir.to_path_buf(), session, shutdown);
        // The task ends without a result only when this file has a fault, which the log then has.
        eileen_rt::task::spawn("mesh.hub", run).await.unwrap_or(Err(HubError::Ended("hub")))
    }

    async fn run_and_stop(
        self,
        data_dir: PathBuf,
        session: SessionId,
        shutdown: Shutdown,
    ) -> Result<(), HubError> {
        let Self { components, lines } = self;
        let mut running = Running(Vec::with_capacity(components.len()));
        for (component, effects) in components {
            let name = component.name();
            let ctx = ComponentCtx {
                inputs: Box::new(Inputs(lines.0.clone())),
                effects: Box::new(effects),
                data_dir: data_dir.clone(),
                session,
                shutdown: Box::new(shutdown.clone()),
            };
            running.0.push((name, eileen_rt::task::spawn(name, component.start(ctx))));
        }
        let ended = tokio::select! {
            // First, since components end when they are told to.
            biased;
            () = shutdown.wait() => Ok(()),
            (component, end) = running.first() => ended_first(component, &end, &shutdown),
        };
        drop(lines);
        shutdown.trigger();
        running.stop().await;
        ended
    }
}

/// What a run says when `component` is the first of its components to end. A shutdown wakes those who
/// wait for it one after the other, so a component on another thread can end before the run is woken.
/// Whether it was triggered can be read at once.
fn ended_first(component: &'static str, end: &End, shutdown: &Shutdown) -> Result<(), HubError> {
    if shutdown.is_triggered() {
        log_told(component, end);
        return Ok(());
    }
    log(component, end);
    Err(HubError::Ended(component))
}

impl fmt::Debug for Hub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.components.iter().map(|(component, _)| component.name()).collect();
        f.debug_struct("Hub").field("components", &names).finish_non_exhaustive()
    }
}

/// Opens a hub's lines. A clone is the same.
#[derive(Clone)]
pub struct Lines(Arc<Shared>);

struct Shared {
    /// The queue of the component that takes each kind of effect.
    queues: BTreeMap<EffectFamily, mpsc::Sender<Envelope<Effect>>>,
    calls: Option<Sender<OwnersCall>>,
    /// The open lines. `None` once the hub has closed.
    open: Mutex<Option<BTreeMap<WorkerSessionId, Sender<Heard>>>>,
}

impl Lines {
    /// Opens the line of a new `session`, which is not started yet. What it sends carries `ctx`.
    /// `None` when too many are open, or the hub has closed.
    pub async fn open(&self, session: WorkerSessionId, ctx: TraceCtx) -> Option<Line> {
        let harness = self.0.queues.get(&EffectFamily::Worker)?.clone();
        let cancel = Some(harness.reserve_owned().await.ok()?);
        let (sender, heard) = channel::bounded("mesh.line", MAX_HEARD);
        let mut open = self.lock();
        let lines = open.as_mut().filter(|lines| lines.len() < MAX_LINES)?;
        lines.insert(session, sender);
        drop(open);
        Some(Line { session, ctx, lines: self.clone(), heard, cancel })
    }

    /// Sends `effect` to the component that takes its kind, once there is room. After the hub has
    /// closed it goes nowhere.
    pub async fn send(&self, ctx: TraceCtx, effect: Effect) {
        let family = effect.family();
        let queue = self.0.queues.get(&family);
        eileen_stdx::always!(queue.is_some(), "no component here takes the {family:?} effects");
        if let Some(queue) = queue {
            drop(queue.send(envelope(ctx, effect)).await);
        }
    }

    /// Gives a session's line what it has to hear. `None` when it has no line.
    fn give(&self, session: WorkerSessionId, heard: Heard) -> Option<Result<(), Backpressure>> {
        let line = self.lock().as_ref()?.get(&session)?.clone();
        Some(line.try_send(heard).map_err(|_| Backpressure { capacity: line.capacity() }))
    }

    fn lock(&self) -> MutexGuard<'_, Option<BTreeMap<WorkerSessionId, Sender<Heard>>>> {
        self.0.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for Lines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let open = self.lock().as_ref().map(BTreeMap::len);
        f.debug_struct("Lines").field("open", &open).finish_non_exhaustive()
    }
}

/// An agent's way to its session and back. Dropping it cancels the session.
pub struct Line {
    session: WorkerSessionId,
    ctx: TraceCtx,
    lines: Lines,
    heard: Receiver<Heard>,
    /// The cancel's place in the harness's queue.
    cancel: Option<mpsc::OwnedPermit<Envelope<Effect>>>,
}

impl Line {
    /// The next thing the session does or asks. `None` once the hub has closed.
    pub async fn next(&mut self) -> Option<Heard> {
        self.heard.recv().await
    }

    /// Sends what the agent does ([`Lines::send`]).
    pub async fn send(&self, effect: Effect) {
        self.lines.send(self.ctx, effect).await;
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        if let Some(lines) = self.lines.lock().as_mut() {
            lines.remove(&self.session);
        }
        if let Some(place) = self.cancel.take() {
            // The harness ignores it for a session that has ended.
            let cancel = Effect::Worker(self.session, WorkerCmd::Cancel);
            drop(place.send(envelope(self.ctx, cancel)));
        }
    }
}

impl fmt::Debug for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Line").field("session", &self.session).finish_non_exhaustive()
    }
}

/// The core stamps what it sends, for its recordings. A node makes none.
const fn envelope(ctx: TraceCtx, body: Effect) -> Envelope<Effect> {
    Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx, body }
}

/// Triggers a shutdown when it is dropped.
struct Trigger(Shutdown);

impl Drop for Trigger {
    fn drop(&mut self) {
        self.0.trigger();
    }
}

/// Closes every line when it is dropped.
struct Closing(Lines);

impl Drop for Closing {
    fn drop(&mut self) {
        *self.0.lock() = None;
    }
}

/// Where a component's inputs go.
struct Inputs(Lines);

impl InputSink for Inputs {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        match input.body {
            // A session outlives its line by a moment, and nobody asks what it still does.
            Input::Worker(session, event) => {
                self.0.give(session, Heard::Did(event)).unwrap_or(Ok(()))
            }
            Input::Hook(session, request) => {
                self.0.give(session, Heard::Hook(request)).unwrap_or(Err(NOBODY))
            }
            Input::ToolCall(request) => self.call(input.ctx.call.ok_or(NOBODY)?, request),
            // An agent has no use for these, and a node's components send none of them.
            Input::Voice(_)
            | Input::Playback(_)
            | Input::Brain(_)
            | Input::ToolResult(..)
            | Input::Sidecar(..)
            | Input::Learn(_)
            | Input::User(_)
            | Input::Activity(_)
            | Input::Memory(_)
            | Input::Settings(_)
            | Input::Store(_)
            | Input::Timer(_)
            | Input::Machine(_) => Ok(()),
        }
    }
}

impl Inputs {
    fn call(&self, id: CallId, request: ToolCallRequest) -> Result<(), Backpressure> {
        match request.caller {
            Caller::Shim { role: ShimRole::Worker(session), .. } => {
                self.0.give(session, Heard::Call(id, request)).unwrap_or(Err(NOBODY))
            }
            Caller::Shim { role: ShimRole::Session, .. } => {
                let calls = self.0.0.calls.as_ref().ok_or(NOBODY)?;
                let full = |_| Backpressure { capacity: calls.capacity() };
                calls.try_send((id, request)).map_err(full)
            }
            Caller::Shim {
                role: ShimRole::Brain | ShimRole::Librarian | ShimRole::Dev, ..
            }
            | Caller::Internal => Err(NOBODY),
        }
    }
}

/// Where a component's effects come from.
struct Effects(Receiver<Envelope<Effect>>);

impl EffectSource for Effects {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(self.0.recv())
    }
}

/// How a component ended.
type End = Result<Result<(), ComponentError>, JoinError>;

/// The components that run.
struct Running(Vec<(&'static str, JoinHandle<Result<(), ComponentError>>)>);

impl Running {
    /// Takes out the first one to end.
    async fn first(&mut self) -> (&'static str, End) {
        let (at, end) = poll_fn(|cx| {
            for (at, (_, task)) in self.0.iter_mut().enumerate() {
                if let Poll::Ready(end) = Pin::new(task).poll(cx) {
                    return Poll::Ready((at, end));
                }
            }
            Poll::Pending
        })
        .await;
        (self.0.swap_remove(at).0, end)
    }

    /// Waits for all of them to end, and aborts those that take too long.
    async fn stop(mut self) {
        let ended = timeout(STOP_WITHIN, async {
            while !self.0.is_empty() {
                let (component, end) = self.first().await;
                log_told(component, &end);
            }
        });
        if ended.await.is_ok() {
            return;
        }
        for (component, task) in &self.0 {
            task.abort();
            tracing::warn!(name: names::COMPONENT_ENDED, component, outcome = "aborted");
        }
        let gone = timeout(GONE_WITHIN, async {
            while !self.0.is_empty() {
                drop(self.first().await);
            }
        });
        // One that blocks its thread cannot be ended from here. The program ends soon.
        _ = gone.await;
    }
}

/// Logs how a component that was told to end did, unless it did so without a fault.
fn log_told(component: &'static str, end: &End) {
    if !matches!(end, Ok(Ok(()))) {
        log(component, end);
    }
}

/// Logs how a component ended.
fn log(component: &'static str, end: &End) {
    match end {
        Ok(Ok(())) => {
            tracing::warn!(name: names::COMPONENT_ENDED, component, outcome = "returned");
        }
        Ok(Err(error)) => tracing::error!(
            name: names::COMPONENT_ENDED,
            component,
            outcome = "error",
            "pii.message" = %error.message,
        ),
        Err(end) => {
            let outcome = if end.is_panic() { "panicked" } else { "cancelled" };
            tracing::error!(name: names::COMPONENT_ENDED, component, outcome);
        }
    }
}
