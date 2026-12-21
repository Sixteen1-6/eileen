//! The shell component (BUILD.md section 3.3.15): what `eileen run` starts for the shell on
//! Linux, as `eileen-shell-win`'s `component` does on Windows. It claims `EffectFamily::Notify`
//! and shows each `Effect::Notify` toast with [`Notifier::notify`] on the session bus, through
//! `eileen-dbus-linux`'s [`Bridge`]; it binds the mute hotkey, shows the tray, and hands the
//! core `SetMute(true)` for each press of the one and each choice of the other's mute item.
//!
//! - **A thread of its own.** A bridge call blocks its caller until the job answers or passes
//!   its deadline, so no runtime worker makes one: the component starts the named thread
//!   `eileen-shell`, which makes every call, on the config's bridge or, with none, on a bridge
//!   it starts. The component's task makes no bridge call: it sends the mutes (below), and hands
//!   each toast to that thread through a queue of 16 without waiting, so a toast that finds the
//!   queue full is dropped, and a slow server costs toasts, never room in the core's effect queue.
//! - **The session bus at start.** The thread's first call connects the session bus within the
//!   config's deadline. When that fails, as where no session bus runs, or the bridge does not
//!   start, the thread ends and the component runs on idle: it takes every toast and drops it
//!   until shutdown or the source's close, so a machine without a desktop session never fails
//!   `eileen run`. The bus is not asked again in that run.
//! - **The hotkey and the tray.** Once the bus is there, the thread makes one [`LinuxShell`] on
//!   the bridge, with [`LinuxShell::with_inputs`], and keeps it for the run: it registers the
//!   config's mute chord as [`MUTE_HOTKEY`], then shows the tray with one item, [`MUTE_ITEM`]
//!   ("Mute microphone"), unmuted. Each call waits at most the config's deadline, and its answer
//!   is dropped unlogged, so neither stops the other: without the portal's `GlobalShortcuts`, as
//!   on Ubuntu 24.04's GNOME 46, the hotkey is `Unavailable` and the tray works, and without a
//!   tray watcher, as on GNOME without its `AppIndicator` extension, the tray is `Unavailable`
//!   and the hotkey works. The tray's item stays on the bus and registers once a watcher comes.
//! - **The mutes.** The shell hands each mute to a sink on the bridge's thread, which never
//!   blocks: it leaves one mute pending in a channel of one, which wakes the component's task.
//!   Every mute is the same `SetMute(true)`, so a mute that finds one pending adds nothing. The
//!   task sends `Input::User(SetMute(true))` to the core's input queue (`ComponentCtx::inputs`),
//!   and while the queue answers `Backpressure` offers it again every 20 ms, as the harness does
//!   a refused input, until the queue takes it or the run ends.
//! - **Each toast** is one bridge call within the config's deadline: a [`Notifier`] made on the
//!   bridge's thread from the session connection, as `LinuxShell`'s `toast` makes one, so the
//!   server's capabilities are read for each toast. `Effect::Notify` asks for nothing back, and
//!   no `Input` reports a toast, so one the server refuses, one that finds no server and one
//!   past its deadline are dropped, and the thread goes on to the next. Nothing is logged: the
//!   crate logs nothing yet, and a toast's text can be the user's.
//! - **The end.** At shutdown, or once the effect source closes, the component stops the toast
//!   under way, which answers at once, and closes the queue, whose toasts are dropped; the
//!   thread then ends and drops the shell, whose tray item and shortcuts leave the desktop, and
//!   its bridge handle, which the component waits for up to [`COMPONENT_STOP_WAIT`]. A mute not
//!   yet taken is dropped. It returns `Ok` whatever happened, since a component's error ends the
//!   run.
//!
//! Left out: unmute, approve, deny, the dictation key and notification actions. Each would be an
//! input to the core, and approve, deny and unmute count only when they came from a device
//! (BUILD.md sections 2.5 and 2.9), which nothing on Linux shows: any program on the session bus
//! can call the tray menu's `Event`, and a portal shortcut's press names no device, so those
//! wait for the owner's device rule (`docs/wp/WP10-linux.md`, Findings for other packages).
//! Muting needs no proof, so the hotkey and the tray's item mute alone, as the owner's Windows
//! shell does for a press or a click nothing vouches for. Nothing on Linux unmutes: until WP2's
//! store persists the core's snapshot (`CoreSnapshotV1::muted`), a restart unmutes, and after
//! that nothing does until the device rule's Linux form (a proposed decision record) is decided.
//!
//! Traps:
//!
//! - The tray's icon and tooltip keep the state shown at start, the microphone on, and its item
//!   has no check mark: the mute reaches only the one component that claims `Audio` and the one
//!   that claims `Hud`, never the shell (WP10's record, point 34), so the icon cannot follow it.
//! - The shell holds the process's `GlobalShortcuts` session, so a root that later needs
//!   `watch_input`'s dictation key takes it from this shell: a second shell opens a second
//!   session, binds its own set and shows the desktop's dialog again.
//! - The hotkey is registered once, at start: a session the portal closes ends the shell's
//!   holder, and the mute hotkey is off until the next run (`LinuxShell`'s Traps).
//! - Shutdown does not stop the start's two calls: each ends within the config's deadline, and
//!   past [`COMPONENT_STOP_WAIT`] the component ends and leaves the thread to end on its own.
//! - A session bus that comes up after the start is not used until the next run, and toasts
//!   past the queue's room while a server holds each to its deadline are lost.
//! - Dropped as the bridge's last handle, the thread's handle joins the bridge's thread, which
//!   happens on the shell's thread; with no thread (one that did not start), on the caller's.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::config::HotkeysConfig;
use eileen_contracts::core_io::{Effect, EffectFamily, Input, Toast, UserInput};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, EffectSource, InputSink};
use eileen_dbus_linux::{Bridge, Buses, DEFAULT_DEADLINE};
use eileen_platform::{Deadline, PlatformError, ShellHost, TrayItem, TrayState};
use tokio::sync::{mpsc, oneshot, watch};

use crate::{
    LinuxShell, LinuxShellSettings, MUTE_HOTKEY, MUTE_ITEM, Notifier, NotifierSettings,
    ShortcutNames, TraySettings,
};

/// How long the component's end waits for its thread to end, at most. The call under way
/// answers at once, and a bridge whose last handle the thread drops waits up to a second for
/// zbus's blocking threads as it ends; past this the thread ends on its own.
pub const COMPONENT_STOP_WAIT: Duration = Duration::from_secs(2);

/// The most toasts waiting for the thread.
const QUEUE: usize = 16;
/// How long a mute the core's input queue refused waits before it is offered again.
const RETRY: Duration = Duration::from_millis(20);
/// The thread's name, within Linux's 15 bytes.
const THREAD: &str = "eileen-shell";
/// The component's name, as Windows' shell component has it.
const NAME: &str = "shell";
/// What the tray's mute item says, and the desktop's dialog beside the mute hotkey.
const MUTE_LABEL: &str = "Mute microphone";
/// What the calls' errors name.
const SESSION_BUS: &str = "session bus";
const TOAST: &str = "toast";
/// The answer of a call the component's end stopped, which nothing reads.
const ENDED: PlatformError =
    PlatformError::Refused { what: NAME, reason: "the shell component has ended" };

/// What the shell component reads at start, as `eileen-shell-win`'s `ShellConfig` on Windows.
#[derive(Debug, Clone)]
pub struct ShellConfig {
    /// The bridge every call runs on, a clone of the process's one bridge. `None`, the default,
    /// has the component's thread start one of its own ([`Bridge::start`]), which ends with the
    /// thread; one that does not start leaves the component idle.
    pub bridge: Option<Bridge>,
    /// How toasts name Eileen; its desktop entry is the app's ID for the shortcuts and the tray.
    pub notifier: NotifierSettings,
    /// How long the session bus's connect at start, the hotkey's and the tray's calls and each
    /// toast may take: [`DEFAULT_DEADLINE`] unless a caller, such as a test, sets another.
    pub deadline: Deadline,
    /// The chord registered as [`MUTE_HOTKEY`] at start: the configuration's `hotkeys.mute`,
    /// `ctrl+alt+m` by default (`HotkeysConfig`). `None`, as for a mute left unbound, registers
    /// no hotkey.
    pub mute_chord: Option<String>,
    /// What the desktop's dialog shows beside the mute hotkey: "Mute microphone" by default.
    pub shortcut_names: ShortcutNames,
    /// The tray's icons, and how often its item is registered again with a watcher that refused
    /// it.
    pub tray: TraySettings,
}

impl Default for ShellConfig {
    fn default() -> Self {
        let hotkeys = BTreeMap::from([(MUTE_HOTKEY, MUTE_LABEL.to_owned())]);
        Self {
            bridge: None,
            notifier: NotifierSettings::default(),
            deadline: DEFAULT_DEADLINE,
            mute_chord: HotkeysConfig::default().mute,
            shortcut_names: ShortcutNames { hotkeys, ..ShortcutNames::default() },
            tray: TraySettings::default(),
        }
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

/// Takes effects, handing each toast to the thread, and sends the core the mutes the thread's
/// shell hears, until shutdown or the source's close.
async fn run(config: ShellConfig, ctx: ComponentCtx) -> Result<(), ComponentError> {
    let ComponentCtx { inputs, mut effects, shutdown, .. } = ctx;
    let (mutes, mut pending) = mpsc::channel(1);
    let thread = ShellThread::start(config, mutes);
    tokio::select! {
        biased;
        () = shutdown.wait() => {}
        () = take_effects(&mut *effects, &thread.queue) => {}
        () = send_mutes(&*inputs, &mut pending) => {}
    }
    thread.end().await;
    Ok(())
}

/// Hands each toast `effects` brings to `queue`, until the source closes.
async fn take_effects(effects: &mut dyn EffectSource, queue: &mpsc::Sender<Toast>) {
    while let Some(effect) = effects.recv().await {
        let Effect::Notify(toast) = effect.body else {
            eileen_stdx::never!(true, "the shell was routed an effect outside the Notify family");
            continue;
        };
        // Full, or closed once the thread has ended: the toast is dropped.
        let _ignored = queue.try_send(toast);
    }
}

/// Sends `inputs` a mute for each one `pending` brings, offering it again every [`RETRY`] while
/// the queue refuses it. Once the thread has ended, or ended without a shell, no mute can come,
/// and it waits for the run's end.
async fn send_mutes(inputs: &dyn InputSink, pending: &mut mpsc::Receiver<()>) {
    while pending.recv().await.is_some() {
        while inputs.send(mute()).is_err() {
            tokio::time::sleep(RETRY).await;
        }
    }
    std::future::pending::<()>().await;
}

/// The mute the shell's hotkey and tray item ask for, for the driver to stamp.
fn mute() -> Envelope<Input> {
    let body = Input::User(UserInput::SetMute(true));
    Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body }
}

/// The component's end of its thread.
struct ShellThread {
    /// Where toasts go; closed once the thread has ended, or never started.
    queue: mpsc::Sender<Toast>,
    /// Dropped at the end, which stops the call under way.
    stop: watch::Sender<()>,
    /// Closed once the thread has ended.
    ended: oneshot::Receiver<()>,
}

impl ShellThread {
    /// Starts the thread on `config`, its shell leaving each mute in `mutes`. A thread that does
    /// not start drops its ends of the channels, as one that has ended does, so the component
    /// runs on idle.
    fn start(config: ShellConfig, mutes: mpsc::Sender<()>) -> Self {
        let (queue, toasts) = mpsc::channel(QUEUE);
        let (stop, stopped) = watch::channel(());
        let (ending, ended) = oneshot::channel::<()>();
        let _ignored = eileen_stdx::thread::spawn_named(THREAD, move || {
            serve(config, mutes, toasts, &stopped);
            drop(ending);
        });
        Self { queue, stop, ended }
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

/// The thread's work: connects the session bus, makes the shell and shows the hotkey and the
/// tray, then shows each toast in turn until the queue closes or the component ends. It returns
/// at once when the bus is not there, which leaves the component idle, and drops the shell, then
/// its bridge handle, as it returns.
fn serve(
    config: ShellConfig,
    mutes: mpsc::Sender<()>,
    mut toasts: mpsc::Receiver<Toast>,
    stop: &watch::Receiver<()>,
) {
    let ShellConfig { bridge, notifier, deadline, mute_chord, shortcut_names, tray } = config;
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
    // The component never asks for the autostart entry, so the shell has no folder for it.
    let settings = LinuxShellSettings {
        notifier: notifier.clone(),
        autostart_dir: None,
        autostart_id: String::new(),
        program: PathBuf::new(),
        arguments: Vec::new(),
        deadline,
        shortcut_names,
        tray,
    };
    let shell = LinuxShell::new(bridge.clone(), settings).with_inputs(mute_sink(mutes));
    show(&shell, mute_chord.as_deref(), stop);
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

/// Registers `chord`, if any, as the mute hotkey and shows the tray, each unless the component
/// has ended. Their answers are dropped: either may be `Unavailable` while the other works.
fn show(shell: &LinuxShell, chord: Option<&str>, stop: &watch::Receiver<()>) {
    if let Some(chord) = chord
        && !ended(stop)
    {
        let _ignored = shell.register_hotkey(chord, MUTE_HOTKEY);
    }
    if !ended(stop) {
        let _ignored = shell.set_tray(tray_state());
    }
}

/// What the tray shows for the run: the microphone on, and the mute item, with no check mark,
/// since nothing tells the component the core's mute (the module's Traps).
fn tray_state() -> TrayState {
    let mute = TrayItem { id: MUTE_ITEM.to_owned(), label: MUTE_LABEL.to_owned(), checked: None };
    TrayState { muted: false, tooltip: String::new(), menu: vec![mute] }
}

/// The shell's sink for its inputs, on the bridge's thread, so it never blocks: it leaves one
/// mute pending in `mutes`, a channel of one, which a mute that finds one pending leaves as it
/// is. `mute_input` makes no input but `SetMute(true)`, and another would not be sent.
fn mute_sink(mutes: mpsc::Sender<()>) -> Arc<dyn Fn(UserInput) + Send + Sync> {
    Arc::new(move |input| {
        if input == UserInput::SetMute(true) {
            // Full, a mute is pending already; closed, the component has ended.
            let _ignored = mutes.try_send(());
        }
    })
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
