//! The speech process and its pipe (BUILD.md sections 3.3.7 and 6.4): the component that starts
//! and ends `eileen-speech` when the core says so, and the transport that hands its connections
//! to the audio component.
//!
//! [`new`] makes both around one pipe, which stays open for the whole session, across every
//! restart of the process. Each process gets a fresh token in its environment. A connection
//! counts only once it has sent that token in its `Hello` and the OS has said that the process
//! at its other end is `eileen-speech` from Eileen's own folder, inside the speech process's own
//! job. Nothing after the `Hello` is read here: those bytes are the audio component's.
//!
//! The core alone decides when a process starts or ends. It is told [`SidecarEvent::Ready`] when
//! the audio component takes a process's first connection, and [`SidecarEvent::Exited`] when the
//! process is gone or could not be started, in that order and never about a process it has
//! replaced. A start that keeps failing, as with no `eileen-speech` installed, is warned about
//! once, until one works.

use std::future::Future;
use std::mem::Discriminant;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::connectors::{
    ConnectorManifest, Platform, RunsIn, SidecarCmd, SidecarEvent, SidecarId,
};
use eileen_contracts::core_io::{Effect, EffectFamily, Input};
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{ConnectorId, Envelope, MonoTime, SessionId, TraceCtx, WallTime};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, InputSink};
use eileen_trace::Redactor;
use tokio::sync::{Notify, Semaphore, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::pipes::refusals::Refusals;
use crate::pipes::{self, Entrance, Image, Listener, Stream};
use crate::sessions::TokenSource;
use crate::trouble::Trouble;

mod door;
mod process;

use door::Refused;
pub(crate) use process::BINARY;
use process::Running;
pub use process::{Launch, OsLaunch, Process};

/// The component's name, for logs.
pub const NAME: &str = "sidecars";

/// The name of the speech pipe of the core session `session`.
#[must_use]
pub fn pipe_name(session: SessionId) -> String {
    format!("eileen-speech-{session}")
}

/// The transport's bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How long a connection may take to send its `Hello`.
    pub hello_within: Duration,
    /// How long the OS may take to say which process connected.
    pub check_within: Duration,
    /// The callers the OS is asked about at once.
    pub checks: usize,
    /// The connections that may wait to send their `Hello` at once; one more ends the longest
    /// waiting.
    pub silent: usize,
    /// How long the process may take to leave by itself once Eileen stops, and again once it is
    /// killed. The driver gives a component 5 s in all.
    pub leaves_within: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hello_within: Duration::from_secs(5),
            check_within: Duration::from_secs(5),
            checks: 4,
            silent: 8,
            leaves_within: Duration::from_secs(2),
        }
    }
}

/// What the transport is built with, beside its pipe.
pub struct Setup {
    /// The executable a connection must come from.
    pub image: Image,
    /// How a speech process is started.
    pub launch: Arc<dyn Launch>,
    /// Where each process's token comes from.
    pub random: Arc<dyn TokenSource>,
    /// Keeps each process's token out of this process's logs for as long as the process lives.
    pub redactor: Arc<Redactor>,
    /// The transport's bounds.
    pub limits: Limits,
}

impl std::fmt::Debug for Setup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Setup").field("limits", &self.limits).finish_non_exhaustive()
    }
}

/// The component over `pipe`, and the connections it makes for the audio component.
#[must_use]
pub fn new(pipe: Box<dyn Listener>, setup: Setup) -> (Sidecars, Connections) {
    let shared = Arc::new(Shared {
        checks: Arc::new(Semaphore::new(setup.limits.checks)),
        setup,
        state: Mutex::default(),
        changed: watch::Sender::new(()),
        owing: Notify::new(),
        refusals: Refusals::default(),
        starts: Mutex::new(Trouble::new("starting eileen-speech", "at the core's next restart")),
    });
    (Sidecars { pipe, closing: Closing(Arc::clone(&shared)) }, Connections(shared))
}

/// The sidecars as a component: it claims [`EffectFamily::Sidecar`], and runs the speech process.
/// No other sidecar has a client yet.
pub struct Sidecars {
    pipe: Box<dyn Listener>,
    /// From the start, so the audio side's wait ends even if the component never runs.
    closing: Closing,
}

impl std::fmt::Debug for Sidecars {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sidecars").field("setup", &self.closing.0.setup).finish_non_exhaustive()
    }
}

/// The speech process's connections, each verified, for the audio component.
#[derive(Clone)]
pub struct Connections(Arc<Shared>);

impl std::fmt::Debug for Connections {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connections").finish_non_exhaustive()
    }
}

impl Connections {
    /// The next connection, its `Hello` read and nothing after it, or `None` once there will be
    /// no more. Dropping the future takes none. Dropping a connection closes it, and does no
    /// more: what follows is the core's decision.
    pub async fn next(&self) -> Option<Box<dyn Stream>> {
        // Subscribed before the first look, so no arrival falls between the two.
        let mut changed = self.0.changed.subscribe();
        loop {
            {
                let mut state = self.0.state();
                if let Some(stream) = state.hand_over(&self.0.owing) {
                    return Some(stream);
                }
                if state.closed {
                    return None;
                }
            }
            if changed.changed().await.is_err() {
                return None;
            }
        }
    }
}

/// What the component, the connections' tasks and the audio side share.
struct Shared {
    setup: Setup,
    state: Mutex<State>,
    /// Marked when a connection waits, and at the end.
    changed: watch::Sender<()>,
    /// Told when the core's queue refused an input.
    owing: Notify,
    /// A place for each caller being checked, a check that ran out of time included until the
    /// OS lets it end.
    checks: Arc<Semaphore>,
    refusals: Refusals<Discriminant<Refused>>,
    /// Whether the last start failed. The core asks again for as long as Eileen runs, so a
    /// missing executable is said once.
    starts: Mutex<Trouble>,
}

#[derive(Default)]
struct State {
    /// The process connections may come from now.
    expected: Option<Expected>,
    /// How many processes there have been.
    spawns: u64,
    /// The newest verified connection the audio side has not taken yet.
    waiting: Option<Box<dyn Stream>>,
    /// Where the core's inputs go, once the component has started.
    inputs: Option<Box<dyn InputSink>>,
    /// Inputs about the process there is that the core's queue refused, oldest first: at most its
    /// `Ready` and its `Exited`.
    owed: Vec<Input>,
    closed: bool,
}

struct Expected {
    spawn: u64,
    token: SessionToken,
    /// Whether the core has been told it is ready.
    ready: bool,
}

impl State {
    /// The waiting connection, for the audio side. Its process is reported ready first, so the
    /// core hears of it before anything the audio side says, unless its queue is full just then:
    /// the core leaves alone a heartbeat that comes before its `Ready`.
    fn hand_over(&mut self, owing: &Notify) -> Option<Box<dyn Stream>> {
        let stream = self.waiting.take()?;
        if let Some(expected) = &mut self.expected
            && !std::mem::replace(&mut expected.ready, true)
            && let Some(ready) = ready()
        {
            self.report(ready, owing);
        }
        Some(stream)
    }

    /// Sends the core an input, after every one it is still owed.
    fn report(&mut self, input: Input, owing: &Notify) {
        self.owed.push(input);
        if !self.pay() {
            owing.notify_one();
        }
    }

    /// Sends the core what it is owed, and whether it took all of it.
    fn pay(&mut self) -> bool {
        let Some(inputs) = &self.inputs else { return self.owed.is_empty() };
        let refused = self.owed.iter().position(|input| {
            let body = input.clone();
            let at = (WallTime(0), MonoTime(0));
            let input = Envelope { seq: 0, at: at.0, mono: at.1, ctx: TraceCtx::default(), body };
            inputs.send(input).is_err()
        });
        self.owed.drain(..refused.unwrap_or(self.owed.len()));
        self.owed.is_empty()
    }
}

/// The speech process's `Ready`. It serves no MCP, so its manifest is written here, with no
/// tools.
fn ready() -> Option<Input> {
    let manifest = ConnectorManifest {
        id: ConnectorId::new("pc.speech").ok()?,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        runs: RunsIn::Sidecar { binary: BINARY.to_owned() },
        platforms: vec![Platform::Windows, Platform::Linux],
        tools: Vec::new(),
        events: Vec::new(),
        checks: Vec::new(),
        senses_room: false,
        requires_opt_in: false,
    };
    Some(Input::Sidecar(SidecarId::Speech, SidecarEvent::Ready { manifest: Box::new(manifest) }))
}

/// How long to wait before the core's full queue is tried again.
const PAY_AGAIN: Duration = Duration::from_millis(50);

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Expects connections from a new process with `token`, and from no earlier one.
    fn expect(&self, token: SessionToken) {
        let mut state = self.state();
        state.spawns += 1;
        state.expected = Some(Expected { spawn: state.spawns, token, ready: false });
        state.waiting = None;
    }

    /// Takes no connection of the process there is, and drops one that waits.
    fn forget(&self) {
        let mut state = self.state();
        state.expected = None;
        state.waiting = None;
    }

    /// The process there was is gone.
    fn exited(&self, code: Option<i32>) {
        self.forget();
        let exited = Input::Sidecar(SidecarId::Speech, SidecarEvent::Exited { code });
        self.state().report(exited, &self.owing);
    }

    /// Makes no more connections.
    fn close(&self) {
        self.forget();
        self.state().closed = true;
        self.changed.send_replace(());
    }

    /// Tries again to tell the core what its full queue refused.
    async fn keep_paying(&self) -> ! {
        loop {
            self.owing.notified().await;
            while !self.state().pay() {
                tokio::time::sleep(PAY_AGAIN).await;
            }
        }
    }
}

/// Ends the audio side's wait however the component ends.
struct Closing(Arc<Shared>);

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// The process the core asked for, and those it has replaced that are still going.
#[derive(Default)]
struct Processes {
    current: Option<Running>,
    replaced: Vec<JoinHandle<Option<i32>>>,
}

impl Component for Sidecars {
    fn name(&self) -> &'static str {
        NAME
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[EffectFamily::Sidecar]
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(self.run(ctx))
    }
}

impl Sidecars {
    async fn run(self, ctx: ComponentCtx) -> Result<(), ComponentError> {
        let Self { pipe, closing } = self;
        let shared = Arc::clone(&closing.0);
        let ComponentCtx { inputs, mut effects, shutdown, .. } = ctx;
        shared.state().inputs = Some(inputs);
        let (stop, stopped) = watch::channel(false);
        let door = eileen_rt::task::spawn("speech.accept", {
            let silent = shared.setup.limits.silent;
            let entrance =
                Entrance { what: "accepting on the speech pipe", task: "speech.hello", silent };
            let shared = Arc::clone(&shared);
            pipes::serve(pipe, entrance, stopped, move |incoming, spoke| {
                let shared = Arc::clone(&shared);
                async move { shared.admit(incoming, spoke).await }
            })
        });
        let mut processes = Processes::default();
        {
            let mut paying = std::pin::pin!(shared.keep_paying());
            let mut waiting = std::pin::pin!(shutdown.wait());
            loop {
                tokio::select! {
                    () = &mut waiting => break,
                    never = &mut paying => never,
                    effect = effects.recv() => match effect {
                        Some(effect) => processes.obey(&effect.body, &shared),
                        None => break,
                    },
                    code = processes.ended() => shared.exited(code),
                }
            }
        }
        let _sent = stop.send(true);
        let _ended = door.await;
        drop(closing);
        processes.leave(shared.setup.limits.leaves_within).await;
        Ok(())
    }
}

impl Processes {
    /// Does what the core says.
    fn obey(&mut self, effect: &Effect, shared: &Arc<Shared>) {
        let Effect::Sidecar(which, cmd) = effect else { return };
        match (which, cmd) {
            (SidecarId::Speech, SidecarCmd::Start | SidecarCmd::Restart) => self.start(shared),
            (SidecarId::Speech, SidecarCmd::HangDumpThenKill) => {
                // The guard writes hang dumps, and it is not built yet.
                tracing::warn!(sidecar = BINARY, "killed, and no hang dump was written");
                shared.forget();
                if let Some(current) = &mut self.current {
                    current.kill();
                }
            }
            (SidecarId::Desktop | SidecarId::Apps | SidecarId::Hud, _) => {
                tracing::warn!(?which, "this sidecar has no client yet");
            }
        }
    }

    /// Starts a process, in place of any there is.
    fn start(&mut self, shared: &Arc<Shared>) {
        self.replaced.retain(|task| !task.is_finished());
        // The core asked for this one without waiting for what it is still owed about the last,
        // and would take that for news of this one.
        shared.state().owed.clear();
        if let Some(mut old) = self.current.take() {
            tracing::warn!("a speech process was still there when another was asked for");
            old.kill();
            self.replaced.push(old.task);
        }
        match crate::sessions::mint(&*shared.setup.random) {
            Ok(token) => {
                shared.expect(token.clone());
                self.current = Some(Running::start(Arc::clone(shared), token));
            }
            Err(error) => {
                tracing::warn!(%error, "no speech process was started, for want of a token");
                shared.exited(None);
            }
        }
    }

    /// Waits for the process there is to end, and returns its exit code. Waits for ever while
    /// there is none. Dropping the future loses nothing.
    async fn ended(&mut self) -> Option<i32> {
        let Some(current) = &mut self.current else { return std::future::pending().await };
        let code = (&mut current.task).await.unwrap_or_default();
        self.current = None;
        code
    }

    /// Ends every process: the current one by itself if it can, since it leaves once its
    /// connection has closed, and killed otherwise.
    async fn leave(mut self, within: Duration) {
        if let Some(mut current) = self.current.take()
            && timeout(within, &mut current.task).await.is_err()
        {
            tracing::info!("the speech process did not leave by itself and is killed");
            current.kill();
            if timeout(within, &mut current.task).await.is_err() {
                self.replaced.push(current.task);
            }
        }
        for task in self.replaced {
            // The process dies with its task.
            task.abort();
            let _ended = task.await;
        }
    }
}

#[cfg(test)]
mod tests;
