//! The shell component (BUILD.md section 3.3.15): what `eileen run` starts for the shell on
//! Linux, as `eileen-shell-win`'s `component` does on Windows. It claims `EffectFamily::Notify`
//! and shows each `Effect::Notify` toast with [`Notifier::notify`] on the session bus, through
//! `eileen-dbus-linux`'s [`Bridge`]; it binds the mute hotkey, shows the tray, and hands the
//! core `SetMute(true)` for each press of the one and each choice of the other's mute item. With
//! [`ShellConfig::follow_hud`] it claims `EffectFamily::Hud` too, the tray shows the mute, and a
//! press while the tray shows it asks `ToggleMute` instead, which unmutes.
//!
//! - **A thread of its own.** A bridge call blocks its caller until the job answers or passes
//!   its deadline, so no runtime worker makes one: the component starts the named thread
//!   `eileen-shell`, which makes every call, on the config's bridge or, with none, on a bridge
//!   it starts. The component's task makes no bridge call: it sends the inputs (below), and hands
//!   each toast, and each change of the tray, to that thread through a queue of 16 without
//!   waiting, so a toast that finds the queue full is dropped, and a slow server costs toasts,
//!   never room in the core's effect queue.
//! - **The session bus at start.** The thread's first call connects the session bus within the
//!   config's deadline. When that fails, as where no session bus runs, or the bridge does not
//!   start, the thread ends and the component runs on idle: it takes every toast and drops it
//!   until shutdown or the source's close, so a machine without a desktop session never fails
//!   `eileen run`. The bus is not asked again in that run.
//! - **The hotkey and the tray.** Once the bus is there, the thread makes one [`LinuxShell`] on
//!   the bridge, with [`LinuxShell::with_inputs`], and keeps it for the run: it registers the
//!   config's mute chord as [`MUTE_HOTKEY`], then shows the tray with one item, [`MUTE_ITEM`]
//!   ("Mute microphone"), unmuted unless a snapshot said muted (below). Each call waits at most
//!   the config's deadline, and its answer goes unlogged, so neither stops the other:
//!   without the portal's `GlobalShortcuts`, as on Ubuntu 24.04's GNOME 46, the hotkey is
//!   `Unavailable` and the tray works, and without a tray watcher, as on GNOME without its
//!   `AppIndicator` extension, the tray is `Unavailable` and the hotkey only mutes, since nothing
//!   shows that the core is muted. The tray's item stays on the bus and registers once a watcher
//!   comes, and from then on a press can unmute.
//! - **Later tries.** At sign-in the autostart entry can start Eileen before the portal is
//!   ready, and the hotkey's call then finds no portal, or none that answers within the
//!   deadline. The tray's call can fail too, as at its deadline on a busy bus, before its item is
//!   on the bus, which leaves none for a watcher to take. The thread tells the task, which waits
//!   the next of [`ShellConfig::hotkey_retry_after`] or [`ShellConfig::tray_retry_after`] and
//!   hands the thread the call as a job, between the toasts. The hotkey's go on until the desktop
//!   takes the hotkey or refuses it, the chord is one the portal cannot name, or the waits run
//!   out, which they soon do where the portal has no `GlobalShortcuts`. The tray's go on until
//!   a call answers in time with the item on the bus, with a watcher or without, or the waits run
//!   out. Then only a change of the mute asks for the tray again, which the hotkey, only muting,
//!   cannot bring to a core that is muted.
//! - **The inputs.** The shell hands each to a sink on the bridge's thread, which never blocks: it
//!   leaves one waiting and wakes the component's task. It is `SetMute(true)`, or `ToggleMute` for
//!   a press that may unmute (`host`'s doc, "Inputs"), and one that finds another waiting makes it
//!   `SetMute(true)`, so no mute is lost to a toggle beside it. The task sends it to the core's
//!   input queue (`ComponentCtx::inputs`). One the queue refuses (`Backpressure`) it offers again
//!   every 20 ms, as the harness does a refused input, until the queue takes it or the run ends,
//!   but as `SetMute(true)`: a toggle offered late could undo a mute that overtook it.
//! - **The mute on the tray**, with [`ShellConfig::follow_hud`]. The task reads each snapshot's
//!   `HudState::mic`, and ignores every other field: `MicState::Muted` makes the tray muted, its
//!   muted icon with the tooltip "Microphone off" and the mute item alone, and any other state
//!   the microphone on, as at start. It keeps the latest in a watch channel, so the latest wins,
//!   and hands the thread a job only when it changed, so a new `Hearing` level draws nothing.
//!   The thread reads the channel before each job and at start, and calls `set_tray` within the
//!   config's deadline when it changed: a change that finds the queue full shows once the job
//!   under way ends, and a core that starts muted, as `eileen run --muted`'s does, shows muted
//!   from its first snapshot. The claim is opt-in because the driver refuses a family two
//!   components claim, and no HUD runs on Linux yet: a root sets it only while nothing else it
//!   starts claims `Hud` (WP10's record, point 34).
//! - **Each toast** is one bridge call within the config's deadline: a [`Notifier`] made on the
//!   bridge's thread from the session connection, as `LinuxShell`'s `toast` makes one, so the
//!   server's capabilities are read for each toast. `Effect::Notify` asks for nothing back, and
//!   no `Input` reports a toast, so one the server refuses, one that finds no server and one
//!   past its deadline are dropped, and the thread goes on to the next. Nothing is logged: the
//!   crate logs nothing yet, and a toast's text can be the user's.
//! - **The end.** At shutdown, or once the effect source closes, the component stops the toast
//!   under way, which answers at once, and closes the queue, whose toasts are dropped; the
//!   thread then ends and drops the shell, whose tray item and shortcuts leave the desktop, and
//!   its bridge handle, which the component waits for up to [`COMPONENT_STOP_WAIT`]. An input not
//!   yet taken is dropped. It returns `Ok` whatever happened, since a component's error ends the
//!   run.
//!
//! Left out: approve, deny, an unmute from the tray, the dictation key and notification actions.
//! Approve, deny and unmute count only when they came from the user (BUILD.md sections 2.5 and
//! 2.9). Any program on the session bus can call the tray menu's `Event`, so its item only mutes,
//! as the owner's Windows shell has it for a click nothing vouches for. A portal shortcut's press
//! names no device, but only the connection that serves the shell's portal session can send one,
//! so it counts for unmute and for nothing more: approve and deny stay voice only. Without the
//! portal, as on Ubuntu 24.04, with one that gives its signals no times, as KDE Plasma's does
//! (kglobalacceld sends every one 0), and while no tray watcher has an item, nothing unmutes but
//! a restart without `--muted`, and once WP2's store persists the core's snapshot
//! (`CoreSnapshotV1::muted`) nothing does.
//!
//! Traps:
//!
//! - Without `follow_hud`, the tray's icon and tooltip keep the state shown at start, the
//!   microphone on: the mute reaches only the one component that claims `Audio` and the one that
//!   claims `Hud` (WP10's record, point 34). So no press unmutes there, since the shell cannot tell
//!   that the core is muted. Either way the item has no check mark.
//! - A toast under way holds the tray's change back, and with it what the shell knows of the
//!   mute, so until the change is drawn a press only mutes.
//! - With `follow_hud`, the rest of each snapshot is dropped, as it is when no one claims `Hud`:
//!   either way a reply the core puts on the panel alone counts as answered and is shown nowhere
//!   on Linux (WP10's record, Findings for other packages).
//! - The shell holds the process's `GlobalShortcuts` session, so a root that later needs
//!   `watch_input`'s dictation key takes it from this shell: a second shell opens a second
//!   session, binds its own set and shows the desktop's dialog again.
//! - Once the desktop has taken the hotkey, it is not registered again: the shell's holder binds
//!   it again when the portal restarts or crashes, but a session the portal closes ends the
//!   holder, and the mute hotkey is off until the next run (`LinuxShell`'s Traps). So it is when
//!   the portal first answers after the last of the hotkey's tries, or goes soon after each bind
//!   until the holder opens no more sessions.
//! - Each later try of the hotkey or the tray holds the thread, and the toasts behind it, for up
//!   to the config's deadline, as the start's does: a portal or a bus that is there and does not
//!   answer costs that much each time.
//! - Shutdown does not stop the start's two calls, a later try of either or a tray's change
//!   under way: each ends within the config's deadline, and past [`COMPONENT_STOP_WAIT`] the
//!   component ends and leaves the thread to end on its own.
//! - A session bus that comes up after the start is not used until the next run, and toasts
//!   past the queue's room while a server holds each to its deadline are lost.
//! - Dropped as the bridge's last handle, the thread's handle joins the bridge's thread, which
//!   happens on the shell's thread; with no thread (one that did not start), on the caller's.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eileen_contracts::config::HotkeysConfig;
use eileen_contracts::core_io::{Effect, EffectFamily, Input, Toast, UserInput};
use eileen_contracts::hud::MicState;
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, EffectSource, InputSink};
use eileen_dbus_linux::{Bridge, Buses, DEFAULT_DEADLINE};
use eileen_platform::{Deadline, PlatformError, ShellHost, TrayItem, TrayState};
use eileen_stdx::clock::Clock;
use tokio::sync::{Notify, mpsc, oneshot, watch};

use crate::{
    LinuxShell, LinuxShellSettings, MUTE_HOTKEY, MUTE_ITEM, Notifier, NotifierSettings,
    PORTAL_RETRY_AFTER, ShortcutNames, TraySettings,
};

/// How long the component's end waits for its thread to end, at most. The call under way
/// answers at once, and a bridge whose last handle the thread drops waits up to a second for
/// zbus's blocking threads as it ends; past this the thread ends on its own.
pub const COMPONENT_STOP_WAIT: Duration = Duration::from_secs(2);

/// The most jobs, toasts and the tray's changes, waiting for the thread.
const QUEUE: usize = 16;
/// What the component claims: toasts, and with [`ShellConfig::follow_hud`] the HUD's snapshots.
const TOASTS: &[EffectFamily] = &[EffectFamily::Notify];
const TOASTS_AND_HUD: &[EffectFamily] = &[EffectFamily::Notify, EffectFamily::Hud];
/// The tray's tooltip while the microphone is muted.
const MUTED_TOOLTIP: &str = "Microphone off";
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
    /// How long the component waits before each later try of the mute hotkey, while no portal
    /// answers for it (the module's doc): 2, 10, 30 and 120 seconds by default, and after the
    /// last try the run goes on without the hotkey.
    pub hotkey_retry_after: Vec<Duration>,
    /// How long the component waits before each later try of the tray, while its calls leave no
    /// item on the bus (the module's doc): the hotkey's waits by default. An item that a watcher
    /// refused has [`TraySettings::retry_after`].
    pub tray_retry_after: Vec<Duration>,
    /// What the desktop's dialog shows beside the mute hotkey: "Mute microphone" by default.
    pub shortcut_names: ShortcutNames,
    /// The tray's icons, and how often its item is registered again with a watcher that refused
    /// it.
    pub tray: TraySettings,
    /// Whether the component claims `EffectFamily::Hud` too, so that the tray shows each
    /// snapshot's mute (the module's doc). `false` by default: the driver refuses a family two
    /// components claim, so a root sets it only while nothing else it starts claims `Hud`.
    pub follow_hud: bool,
}

impl Default for ShellConfig {
    fn default() -> Self {
        let hotkeys = BTreeMap::from([(MUTE_HOTKEY, MUTE_LABEL.to_owned())]);
        let retry_after = [2, 10, 30, 120].map(Duration::from_secs).to_vec();
        Self {
            bridge: None,
            notifier: NotifierSettings::default(),
            deadline: DEFAULT_DEADLINE,
            mute_chord: HotkeysConfig::default().mute,
            hotkey_retry_after: retry_after.clone(),
            tray_retry_after: retry_after,
            shortcut_names: ShortcutNames { hotkeys, ..ShortcutNames::default() },
            tray: TraySettings::default(),
            follow_hud: false,
        }
    }
}

/// The shell component, as `config` says; the module's doc says what it does. It starts nothing
/// until the runtime starts it.
#[must_use]
pub fn component(config: &ShellConfig) -> Box<dyn Component> {
    component_with_clock(config, Arc::new(*eileen_stdx::clock::system()))
}

/// As [`component`], with `clock` for what times the mute hotkey's presses and the mutes: a
/// test's own, for the second of doubt.
#[must_use]
pub fn component_with_clock(config: &ShellConfig, clock: Arc<dyn Clock>) -> Box<dyn Component> {
    Box::new(Shell { config: config.clone(), clock })
}

/// The component, holding its config and clock until it starts.
struct Shell {
    config: ShellConfig,
    clock: Arc<dyn Clock>,
}

impl Component for Shell {
    fn name(&self) -> &'static str {
        NAME
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        if self.config.follow_hud { TOASTS_AND_HUD } else { TOASTS }
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(run(self.config, self.clock, ctx))
    }
}

/// Takes effects, handing each toast and each change of the mute to the thread, sends the core
/// what the thread's shell asks of it, and has the thread try the hotkey again when no portal
/// answered for it, and the tray when it has no item, until shutdown or the source's close.
async fn run(
    config: ShellConfig,
    clock: Arc<dyn Clock>,
    ctx: ComponentCtx,
) -> Result<(), ComponentError> {
    let ComponentCtx { inputs, mut effects, shutdown, .. } = ctx;
    let asked = Arc::new(Asked::default());
    let (missed, mut unbound) = mpsc::channel(1);
    let (tray_missed, mut no_item) = mpsc::channel(1);
    let (follow_hud, waits) = (config.follow_hud, config.hotkey_retry_after.clone());
    let tray_waits = config.tray_retry_after.clone();
    let given = Given { clock, asked: Arc::clone(&asked), missed, tray_missed };
    let thread = ShellThread::start(config, given);
    tokio::select! {
        biased;
        () = shutdown.wait() => {}
        () = take_effects(&mut *effects, &thread, follow_hud) => {}
        never = send_asked(&*inputs, &asked) => never,
        () = retry_hotkey(&thread.queue, &waits, &mut unbound) => {}
        () = retry(&thread.queue, &tray_waits, &mut no_item, || Job::TrayAgain) => {}
    }
    thread.end().await;
    Ok(())
}

/// What the component hands its thread.
enum Job {
    /// A toast to show.
    Toast(Toast),
    /// The mute changed: the thread shows what [`ShellThread::mic`] holds by then.
    Tray,
    /// The mute hotkey's next try is due.
    Hotkey,
    /// The tray's next try is due, unless its item has come to be on the bus since.
    TrayAgain,
}

/// Hands each toast `effects` brings to the thread, and with `follow_hud` each snapshot's mute
/// when it changes, until the source closes.
async fn take_effects(effects: &mut dyn EffectSource, thread: &ShellThread, follow_hud: bool) {
    while let Some(effect) = effects.recv().await {
        let job = if let Effect::Notify(toast) = effect.body {
            Job::Toast(toast)
        } else if let Effect::Hud(state) = effect.body
            && follow_hud
        {
            let muted = state.mic == MicState::Muted;
            // The latest wins, and a snapshot that leaves the mute as it was, such as a new
            // `Hearing` level, hands the thread nothing.
            let changed = |shown: &mut bool| std::mem::replace(shown, muted) != muted;
            if !thread.mic.send_if_modified(changed) {
                continue;
            }
            Job::Tray
        } else {
            eileen_stdx::never!(true, "the shell was routed an effect it does not claim");
            continue;
        };
        // Full, or closed once the thread has ended: the job is dropped. A dropped `Tray` still
        // shows, since the thread reads the mute before each job it takes.
        let _ignored = thread.queue.try_send(job);
    }
}

/// The input the shell last asked of the core, until the core's queue is offered it: a mute, or
/// the toggle of a press that may unmute. One that finds another waiting makes it a mute, since
/// a toggle is right only for the state its press was made in.
#[derive(Default)]
struct Asked {
    waiting: Mutex<Option<UserInput>>,
    come: Notify,
}

impl Asked {
    /// Leaves `input` waiting, or a mute when one was already, and wakes the component's task.
    fn ask(&self, input: UserInput) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        *waiting = Some(if waiting.is_none() { input } else { UserInput::SetMute(true) });
        drop(waiting);
        self.come.notify_one();
    }

    /// Takes what waits, if anything.
    fn take(&self) -> Option<UserInput> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Sends `inputs` what `asked` brings, for the driver to stamp. One the queue refuses waits
/// [`RETRY`] and is offered again as a mute, whatever it was: a toggle offered late could meet a
/// mute that overtook it. It never ends: once the thread has, nothing more is asked.
async fn send_asked(inputs: &dyn InputSink, asked: &Asked) -> ! {
    loop {
        asked.come.notified().await;
        while let Some(input) = asked.take() {
            let (at, body) = (WallTime(0), Input::User(input));
            let input = Envelope { seq: 0, at, mono: MonoTime(0), ctx: TraceCtx::default(), body };
            if inputs.send(input).is_err() {
                asked.ask(UserInput::SetMute(true));
                tokio::time::sleep(RETRY).await;
            }
        }
    }
}

/// [`retry`] for the mute hotkey, whose misses are the tries that no portal answered.
async fn retry_hotkey(
    queue: &mpsc::Sender<Job>,
    waits: &[Duration],
    misses: &mut mpsc::Receiver<()>,
) {
    retry(queue, waits, misses, || Job::Hotkey).await;
}

/// Hands the thread `job` to try again, the next of `waits` after each of its `misses`, so at most
/// once for each wait. Then, or once the thread has no more to miss, it waits for the run's end.
async fn retry(
    queue: &mpsc::Sender<Job>,
    waits: &[Duration],
    misses: &mut mpsc::Receiver<()>,
    job: fn() -> Job,
) {
    for wait in waits {
        if misses.recv().await.is_none() {
            break;
        }
        tokio::time::sleep(*wait).await;
        // It waits for room, since a try dropped would be the last: nothing would miss again. An
        // error means that the thread has ended.
        let _ignored = queue.send(job()).await;
    }
    std::future::pending::<()>().await;
}

/// What the component gives its thread beside the config.
struct Given {
    /// What the shell times the hotkey's presses and the mutes by.
    clock: Arc<dyn Clock>,
    /// Where the shell leaves what it asks of the core.
    asked: Arc<Asked>,
    /// Where the thread leaves each try of the hotkey that no portal answered.
    missed: mpsc::Sender<()>,
    /// Where the thread leaves each call of the tray that left no item on the bus.
    tray_missed: mpsc::Sender<()>,
}

/// The component's end of its thread.
struct ShellThread {
    /// Where jobs go; closed once the thread has ended, or never started.
    queue: mpsc::Sender<Job>,
    /// Whether the latest snapshot had the microphone muted: `false`, as at start, until one
    /// says so, and always without [`ShellConfig::follow_hud`].
    mic: watch::Sender<bool>,
    /// Dropped at the end, which stops the call under way.
    stop: watch::Sender<()>,
    /// Closed once the thread has ended.
    ended: oneshot::Receiver<()>,
}

impl ShellThread {
    /// Starts the thread on `config` and what it is `given`. A thread that does not start drops
    /// its ends of the channels, as one that has ended does, so the component runs on idle.
    fn start(config: ShellConfig, given: Given) -> Self {
        let (queue, jobs) = mpsc::channel(QUEUE);
        let (mic, shown) = watch::channel(false);
        let (stop, stopped) = watch::channel(());
        let (ending, ended) = oneshot::channel::<()>();
        let _ignored = eileen_stdx::thread::spawn_named(THREAD, move || {
            serve(config, given, jobs, shown, &stopped);
            drop(ending);
        });
        Self { queue, mic, stop, ended }
    }

    /// Stops the call under way, closes the queue, and waits up to [`COMPONENT_STOP_WAIT`] for
    /// the thread to end.
    async fn end(self) {
        let Self { queue, mic, stop, ended } = self;
        drop(stop);
        drop(queue);
        drop(mic);
        let _ignored = tokio::time::timeout(COMPONENT_STOP_WAIT, ended).await;
    }
}

/// The mute hotkey while the desktop has neither taken nor refused it.
struct Unbound {
    chord: String,
    /// Where a try that no portal answered is left, which has the component wait and hand the
    /// thread the next ([`retry_hotkey`]).
    missed: mpsc::Sender<()>,
}

/// The thread's work: connects the session bus, makes the shell and shows the hotkey and the
/// tray, then takes each job in turn until the queue closes or the component ends, showing the
/// tray again first when `mic` changed or its next try is due. It returns at once when the bus is
/// not there, which leaves the component idle, and drops the shell, then its bridge handle, as it
/// returns.
fn serve(
    config: ShellConfig,
    given: Given,
    mut jobs: mpsc::Receiver<Job>,
    mut mic: watch::Receiver<bool>,
    stop: &watch::Receiver<()>,
) {
    let ShellConfig { bridge, notifier, deadline, mute_chord, shortcut_names, tray, .. } = config;
    let Given { clock, asked, missed, tray_missed } = given;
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
        portal_retry_after: PORTAL_RETRY_AFTER.to_vec(),
        tray,
    };
    let shell =
        LinuxShell::new(bridge.clone(), settings).with_clock(clock).with_inputs(input_sink(asked));
    let mut hotkey = mute_chord.map(|chord| Unbound { chord, missed });
    if !ended(stop) {
        register(&shell, &mut hotkey);
    }
    let mut on_bus = ended(stop) || redraw(&shell, &mut mic, &tray_missed);
    while let Some(job) = jobs.blocking_recv() {
        if ended(stop) {
            break;
        }
        let again = matches!(job, Job::TrayAgain) && !on_bus;
        // Changed since the thread last read it; an error, once the component has ended, is no
        // change.
        if again || mic.has_changed().unwrap_or(false) {
            on_bus = redraw(&shell, &mut mic, &tray_missed);
        }
        let toast = match job {
            Job::Toast(toast) => toast,
            Job::Tray | Job::TrayAgain => continue,
            Job::Hotkey => {
                register(&shell, &mut hotkey);
                continue;
            }
        };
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

/// Registers the mute hotkey, while it is `unbound`: a try that no portal answered is left in its
/// `missed` for another later, and any other answer is the last, taken or refused, and is dropped.
fn register(shell: &LinuxShell, unbound: &mut Option<Unbound>) {
    let Some(Unbound { chord, missed }) = unbound else { return };
    match shell.register_hotkey(chord, MUTE_HOTKEY) {
        Err(error) if worth_another_try(&error) => {
            // Full or closed, no other try is to come.
            let _ignored = missed.try_send(());
        }
        Ok(()) | Err(_) => *unbound = None,
    }
}

/// Whether a later try of the hotkey can end otherwise than in `error`: no portal was there, none
/// answered in time, or the holder that had the call ended with a portal that was going. A chord
/// the portal cannot name and a refusal stay as they are.
const fn worth_another_try(error: &PlatformError) -> bool {
    match error {
        PlatformError::Unavailable { .. }
        | PlatformError::DeadlineExceeded { .. }
        | PlatformError::Io { .. } => true,
        PlatformError::Os { .. }
        | PlatformError::Refused { .. }
        | PlatformError::NotFound { .. }
        | PlatformError::Invalid { .. } => false,
    }
}

/// Shows the tray as `mic` has it now, marks that seen, and answers whether its item is on the
/// bus, to register by itself once a watcher comes; if not, it leaves a miss in `missed`. An
/// `Unavailable` can mean either, so the tray's holder tells. Past the deadline a holder still
/// starting may be about to end, so that is a miss: to ask one that did start again is harmless.
fn redraw(shell: &LinuxShell, mic: &mut watch::Receiver<bool>, missed: &mpsc::Sender<()>) -> bool {
    // Read on its own, so the channel is not held through the call: the task's send would wait.
    let muted = *mic.borrow_and_update();
    let late =
        matches!(shell.set_tray(tray_state(muted)), Err(PlatformError::DeadlineExceeded { .. }));
    let on_bus = !late && shell.holds_tray();
    if !on_bus {
        // Full or closed, another try is to come already, or none is.
        let _ignored = missed.try_send(());
    }
    on_bus
}

/// What the tray shows: the mute item alone, with no check mark, and the microphone on, as at
/// start, or, while `muted`, off, with its own tooltip.
fn tray_state(muted: bool) -> TrayState {
    let mute = TrayItem { id: MUTE_ITEM.to_owned(), label: MUTE_LABEL.to_owned(), checked: None };
    let tooltip = if muted { MUTED_TOOLTIP.to_owned() } else { String::new() };
    TrayState { muted, tooltip, menu: vec![mute] }
}

/// The shell's sink for its inputs, on the bridge's thread, so it never blocks: it leaves each in
/// `asked`. `mute_input` makes no input but these two, and another would not be sent.
fn input_sink(asked: Arc<Asked>) -> Arc<dyn Fn(UserInput) + Send + Sync> {
    Arc::new(move |input| {
        if matches!(input, UserInput::SetMute(true) | UserInput::ToggleMute) {
            asked.ask(input);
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

#[cfg(test)]
mod tests {
    use std::task::{Context, Waker};

    use eileen_contracts::hud::{Corner, HudLayout, HudState, Indicators, MuteMark};
    use eileen_contracts::ports::Backpressure;
    use eileen_dbus_linux::{Names, owner_changes, testing::PrivateBus};
    use eileen_stdx::soft_assert::{self, Mode};

    use super::*;

    /// Brings each of its effects in turn, then closes.
    struct Source(Vec<Envelope<Effect>>);

    impl EffectSource for Source {
        fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
            Box::pin(std::future::ready(self.0.pop()))
        }
    }

    /// The core's snapshot with the microphone muted and nothing else to show.
    fn muted() -> Envelope<Effect> {
        let state = HudState {
            v: 1,
            layout: HudLayout {
                corner: Corner::default(),
                scale_pct: 100,
                opacity_pct: 100,
                show_transcript: true,
                high_contrast: false,
            },
            mic: MicState::Muted,
            mute: MuteMark::default(),
            conversation: None,
            heard: None,
            speaking: None,
            jobs: Vec::new(),
            approvals: Vec::new(),
            intent: None,
            input_lock: None,
            lease: None,
            watch: None,
            panel: None,
            suggestions: Vec::new(),
            first_run: None,
            indicators: Indicators::default(),
        };
        let body = Effect::Hud(Box::new(state));
        Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body }
    }

    /// Takes one muted snapshot with `follow_hud`, the soft assertions reporting: whether the
    /// mute the thread reads changed, whether the thread was handed a job, and how many soft
    /// assertions failed.
    fn take_muted(follow_hud: bool) -> (bool, bool, u64) {
        let (queue, mut jobs) = mpsc::channel(QUEUE);
        let (mic, shown) = watch::channel(false);
        let (stop, _stopped) = watch::channel(());
        let (_ending, ended) = oneshot::channel();
        let thread = ShellThread { queue, mic, stop, ended };
        let mut source = Source(vec![muted()]);
        let before = soft_assert::failures();
        let taken = soft_assert::with_mode(Mode::Report, || {
            let taking = std::pin::pin!(take_effects(&mut source, &thread, follow_hud));
            taking.poll(&mut Context::from_waker(Waker::noop()))
        });
        assert!(taken.is_ready(), "the source closes after its one snapshot");
        let failed = soft_assert::failures().saturating_sub(before);
        (*shown.borrow(), jobs.try_recv().is_ok(), failed)
    }

    /// Each miss is followed by its wait, then the next try; with no miss there is none, and after
    /// the last wait there is none whatever is missed, so a desktop without the portal's
    /// `GlobalShortcuts` is not asked for ever.
    #[tokio::test(start_paused = true)]
    async fn the_hotkey_is_tried_once_after_each_wait_and_only_when_a_try_was_missed() {
        let waits = [2, 10].map(Duration::from_secs);
        let hour = Duration::from_secs(3_600);
        let (queue, mut jobs) = mpsc::channel(QUEUE);
        let (missed, mut unbound) = mpsc::channel(1);
        let script = async {
            let none = tokio::time::timeout(hour, jobs.recv()).await;
            assert!(none.is_err(), "a try before any was missed");
            for wait in waits {
                missed.send(()).await.unwrap();
                let since = tokio::time::Instant::now();
                assert!(matches!(jobs.recv().await, Some(Job::Hotkey)), "the next try");
                assert_eq!(since.elapsed(), wait, "after its wait");
                let none = tokio::time::timeout(hour, jobs.recv()).await;
                assert!(none.is_err(), "a second try for one miss");
            }
            missed.send(()).await.unwrap();
            let none = tokio::time::timeout(hour, jobs.recv()).await;
            assert!(none.is_err(), "a try after the last wait");
        };
        tokio::select! {
            () = script => {}
            () = retry_hotkey(&queue, &waits, &mut unbound) => panic!("it ended the run"),
        }
    }

    #[test]
    fn only_a_portal_that_did_not_answer_is_worth_another_try() {
        let what = "global hotkey";
        for again in [
            PlatformError::Unavailable { what },
            PlatformError::DeadlineExceeded { call: what },
            PlatformError::Io { what, detail: "it ended without answering".to_owned() },
        ] {
            assert!(worth_another_try(&again), "{again}");
        }
        for last in [
            PlatformError::Refused { what, reason: "refused or cancelled" },
            PlatformError::Invalid { what, detail: "no such key".to_owned() },
        ] {
            assert!(!worth_another_try(&last), "{last}");
        }
    }

    /// Its call answers `Unavailable`, as one that reached no bus does, but its item is there. The
    /// bus shows no second call, so the test looks for the miss that asks for one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_tray_that_waits_for_a_watcher_is_not_tried_again() {
        let bus = PrivateBus::start();
        let conn = bus.connect().await;
        let mut items = owner_changes(&conn, Names::Namespace("org.kde")).await.unwrap();
        let bridge = Some(Bridge::on_private_bus(&bus).unwrap());
        let config = ShellConfig { bridge, mute_chord: None, ..ShellConfig::default() };
        let ((_, jobs), (_mic, shown)) = (mpsc::channel(1), watch::channel(false));
        let (_stop, stopped) = watch::channel(());
        let ((missed, _unbound), (tray_missed, mut no_item)) = (mpsc::channel(1), mpsc::channel(1));
        let clock = Arc::new(*eileen_stdx::clock::system());
        let given = Given { clock, asked: Arc::default(), missed, tray_missed };
        tokio::task::block_in_place(|| serve(config, given, jobs, shown, &stopped));
        tokio::time::timeout(DEFAULT_DEADLINE.budget(), items.next()).await.expect("no item came");
        assert!(no_item.try_recv().is_err(), "a miss, though the item is on the bus");
    }

    #[test]
    fn an_input_that_finds_another_waiting_makes_it_a_mute() {
        let (toggle, mute) = (UserInput::ToggleMute, UserInput::SetMute(true));
        for (asks, sent) in [
            (vec![toggle.clone()], toggle.clone()),
            (vec![mute.clone()], mute.clone()),
            (vec![toggle.clone(), mute.clone()], mute.clone()),
            (vec![mute.clone(), toggle.clone()], mute.clone()),
            (vec![toggle.clone(), toggle], mute),
        ] {
            let asked = Asked::default();
            for input in asks.clone() {
                asked.ask(input);
            }
            assert_eq!(asked.take(), Some(sent), "{asks:?}, none taken between");
            assert_eq!(asked.take(), None, "{asks:?} sent one input");
        }
    }

    /// The core's queue, refusing the first input it is offered, and all it was offered.
    #[derive(Default)]
    struct Refusing(Mutex<Vec<Input>>);

    impl InputSink for Refusing {
        fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
            let mut offered = self.0.lock().unwrap();
            offered.push(input.body);
            if offered.len() == 1 { Err(Backpressure { capacity: 1 }) } else { Ok(()) }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_toggle_the_core_refuses_is_offered_again_as_a_mute() {
        let (inputs, asked) = (Refusing::default(), Asked::default());
        asked.ask(UserInput::ToggleMute);
        tokio::select! {
            biased;
            never = send_asked(&inputs, &asked) => never,
            () = tokio::time::sleep(RETRY * 5) => {}
        }
        let offered = inputs.0.into_inner().unwrap();
        let user = |input| Input::User(input);
        assert_eq!(
            offered,
            [user(UserInput::ToggleMute), user(UserInput::SetMute(true))],
            "refused once, then a mute, which cannot meet a mute that overtook it"
        );
    }

    #[test]
    fn a_snapshot_reaches_the_tray_only_with_follow_hud_and_otherwise_fails_a_soft_assertion() {
        assert_eq!(take_muted(true), (true, true, 0), "followed: the mute changes, one job");
        assert_eq!(take_muted(false), (false, false, 1), "not claimed: refused, as before");
    }
}
