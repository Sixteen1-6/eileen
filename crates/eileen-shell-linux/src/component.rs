//! The shell component (BUILD.md section 3.3.15): what `eileen run` starts for the shell on
//! Linux, as `eileen-shell-win`'s `component` does on Windows. It claims `EffectFamily::Notify`
//! and shows each `Effect::Notify` toast with [`Notifier::notify`] on the session bus, through
//! `eileen-dbus-linux`'s [`Bridge`].
//!
//! - **A thread of its own.** A bridge call blocks its caller until the job answers or passes
//!   its deadline, so no runtime worker makes one: the component starts the named thread
//!   `eileen-toasts`, which makes every call, on the config's bridge or, with none, on a bridge
//!   it starts. The component's task only takes effects and hands each toast to that thread
//!   through a queue of 16, without waiting: a toast that finds the queue full is dropped, so a
//!   server that answers slowly costs toasts, never room in the core's effect queue.
//! - **The session bus at start.** The thread's first call connects the session bus within the
//!   config's deadline. When that fails, as where no session bus runs, or the bridge does not
//!   start, the thread ends and the component runs on idle: it takes every toast and drops it
//!   until shutdown or the source's close, so a machine without a desktop session never fails
//!   `eileen run`. The bus is not asked again in that run.
//! - **Each toast** is one bridge call within the config's deadline: a [`Notifier`] made on the
//!   bridge's thread from the session connection, as `LinuxShell`'s `toast` makes one, so the
//!   server's capabilities are read for each toast. `Effect::Notify` asks for nothing back, and
//!   no `Input` reports a toast, so one the server refuses, one that finds no server and one
//!   past its deadline are dropped, and the thread goes on to the next. Nothing is logged: the
//!   crate logs nothing yet, and a toast's text can be the user's.
//! - **The end.** At shutdown, or once the effect source closes, the component stops the call
//!   under way, which answers at once, and closes the queue, whose toasts are dropped; the
//!   thread then ends and drops its bridge handle, which the component waits for up to
//!   [`COMPONENT_STOP_WAIT`]. It sends no input, and returns `Ok` whatever happened, since a
//!   component's error ends the run.
//!
//! Left out: the tray, the hotkeys, the dictation key, notification actions and mute. Each would
//! be an input to the core, and approve, deny and unmute count only when they came from a device
//! (BUILD.md sections 2.5 and 2.9), which nothing on Linux shows: any program on the session bus
//! can call the tray menu's `Event`, and a portal shortcut's press names no device, so those
//! wait for the owner (`docs/wp/WP10-linux.md`, Findings for other packages). Muting needs no
//! proof, and [`LinuxShell::with_inputs`](crate::LinuxShell::with_inputs) turns the mute hotkey
//! and the tray's mute item into mutes alone, which the component does not use yet. So the
//! component sends no input at all, and opens no way to unmute.
//!
//! Traps:
//!
//! - A session bus that comes up after the start is not used until the next run, and toasts
//!   past the queue's room while a server holds each to its deadline are lost.
//! - Dropped as the bridge's last handle, the thread's handle joins the bridge's thread, which
//!   happens on the toast thread; with no thread (one that did not start), on the caller's.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use eileen_contracts::core_io::{Effect, EffectFamily, Toast};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError};
use eileen_dbus_linux::{Bridge, Buses, DEFAULT_DEADLINE};
use eileen_platform::{Deadline, PlatformError};
use tokio::sync::{mpsc, oneshot, watch};

use crate::{Notifier, NotifierSettings};

/// How long the component's end waits for its thread to end, at most. The call under way
/// answers at once, and a bridge whose last handle the thread drops waits up to a second for
/// zbus's blocking threads as it ends; past this the thread ends on its own.
pub const COMPONENT_STOP_WAIT: Duration = Duration::from_secs(2);

/// The most toasts waiting for the thread.
const QUEUE: usize = 16;
/// The thread's name, within Linux's 15 bytes.
const THREAD: &str = "eileen-toasts";
/// The component's name, as Windows' shell component has it.
const NAME: &str = "shell";
/// What the calls' errors name.
const SESSION_BUS: &str = "session bus";
const TOAST: &str = "toast";
/// The answer of a call the component's end stopped, which nothing reads.
const ENDED: PlatformError =
    PlatformError::Refused { what: NAME, reason: "the shell component has ended" };

/// What the shell component reads at start, as `eileen-shell-win`'s `ShellConfig` on Windows.
#[derive(Debug, Clone)]
pub struct ShellConfig {
    /// The bridge the toasts' calls run on, a clone of the process's one bridge. `None`, the
    /// default, has the component's thread start one of its own ([`Bridge::start`]), which
    /// ends with the thread; one that does not start leaves the component idle.
    pub bridge: Option<Bridge>,
    /// How toasts name Eileen.
    pub notifier: NotifierSettings,
    /// How long the session bus's connect at start and each toast may take:
    /// [`DEFAULT_DEADLINE`] unless a caller, such as a test, sets another.
    pub deadline: Deadline,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self { bridge: None, notifier: NotifierSettings::default(), deadline: DEFAULT_DEADLINE }
    }
}

/// The shell component, as `config` says; the module's doc says what it does. It starts nothing
/// until the runtime starts it.
#[must_use]
pub fn component(config: &ShellConfig) -> Box<dyn Component> {
    Box::new(Shell { config: config.clone() })
}

/// The component, holding its config until it starts.
struct Shell {
    config: ShellConfig,
}

impl Component for Shell {
    fn name(&self) -> &'static str {
        NAME
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[EffectFamily::Notify]
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(run(self.config, ctx))
    }
}

/// Takes effects until shutdown or the source's close, handing each toast to the thread.
async fn run(config: ShellConfig, ctx: ComponentCtx) -> Result<(), ComponentError> {
    let ComponentCtx { mut effects, shutdown, .. } = ctx;
    let thread = ToastThread::start(config);
    let mut stop = shutdown.wait();
    loop {
        let effect = tokio::select! {
            biased;
            () = &mut stop => break,
            effect = effects.recv() => effect,
        };
        let Some(effect) = effect else {
            break;
        };
        thread.offer(effect.body);
    }
    thread.end().await;
    Ok(())
}

/// The component's end of its thread.
struct ToastThread {
    /// Where toasts go; closed once the thread has ended, or never started.
    queue: mpsc::Sender<Toast>,
    /// Dropped at the end, which stops the call under way.
    stop: watch::Sender<()>,
    /// Closed once the thread has ended.
    ended: oneshot::Receiver<()>,
}

impl ToastThread {
    /// Starts the thread on `config`. A thread that does not start drops its ends of the
    /// channels, as one that has ended does, so the component runs on idle.
    fn start(config: ShellConfig) -> Self {
        let (queue, toasts) = mpsc::channel(QUEUE);
        let (stop, stopped) = watch::channel(());
        let (ending, ended) = oneshot::channel::<()>();
        let _ignored = eileen_stdx::thread::spawn_named(THREAD, move || {
            serve(config, toasts, &stopped);
            drop(ending);
        });
        Self { queue, stop, ended }
    }

    /// Hands `effect`'s toast to the thread without waiting, or drops it when the queue is full
    /// or closed.
    fn offer(&self, effect: Effect) {
        let Effect::Notify(toast) = effect else {
            eileen_stdx::never!(true, "the shell was routed an effect outside the Notify family");
            return;
        };
        let _ignored = self.queue.try_send(toast);
    }

    /// Stops the call under way, closes the queue, and waits up to [`COMPONENT_STOP_WAIT`] for
    /// the thread to end.
    async fn end(self) {
        let Self { queue, stop, ended } = self;
        drop(stop);
        drop(queue);
        let _ignored = tokio::time::timeout(COMPONENT_STOP_WAIT, ended).await;
    }
}

/// The thread's work: connects the session bus, then shows each toast in turn until the queue
/// closes or the component ends. It returns at once when the bus is not there, which leaves the
/// component idle, and drops its bridge handle as it returns.
fn serve(config: ShellConfig, mut toasts: mpsc::Receiver<Toast>, stop: &watch::Receiver<()>) {
    let ShellConfig { bridge, notifier, deadline } = config;
    let Some(bridge) = bridge.or_else(|| Bridge::start().ok()) else {
        return;
    };
    let stopped = stop.clone();
    let connect = move |buses: Buses| {
        unless_ended(stopped, async move {
            // A clone: the bridge keeps the connection for the toasts.
            let _ignored = buses.session().await?;
            Ok(())
        })
    };
    if bridge.call(SESSION_BUS, deadline, connect).is_err() {
        return;
    }
    while let Some(toast) = toasts.blocking_recv() {
        if ended(stop) {
            break;
        }
        let (stopped, settings) = (stop.clone(), notifier.clone());
        let show = move |buses: Buses| {
            unless_ended(stopped, async move {
                let session = buses.session().await?;
                Notifier::new(&session, &settings).notify(&toast).await?;
                Ok(())
            })
        };
        // Refused, unanswered or past its deadline, the toast is dropped.
        let _ignored = bridge.call(TOAST, deadline, show);
    }
}

/// Whether the component has ended: its end of `stop` is gone.
fn ended(stop: &watch::Receiver<()>) -> bool {
    stop.has_changed().is_err()
}

/// What `work` answers, or [`ENDED`] at once once the component ends, whichever comes first.
async fn unless_ended(
    mut stop: watch::Receiver<()>,
    work: impl Future<Output = Result<(), PlatformError>>,
) -> Result<(), PlatformError> {
    tokio::select! {
        biased;
        // Nothing is ever sent, so this resolves only once the sender has gone.
        _ended = stop.changed() => Err(ENDED),
        answer = work => answer,
    }
}
