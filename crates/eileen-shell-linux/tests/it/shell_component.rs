//! The shell component as `eileen run` starts it: `component` on a bridge to the private bus,
//! driven through a `ComponentCtx` of the test's own (effects it sends, a shutdown it triggers,
//! an input sink that keeps what it takes and can refuse), against a notification server that
//! answers each toast by its title, and the `GlobalShortcuts` portal fake and the tray watcher
//! fake of `shortcuts` and `tray`. A toast is shown, refused, or held past its deadline; while
//! one is held, a full queue drops toasts without holding the component; without a session bus
//! the component takes every toast and runs until shutdown; at start it binds the mute hotkey
//! and shows the tray, each without the other's service, and each one's mute reaches the core
//! once, after a refusal too, while one never taken is offered on a timer until shutdown; with
//! `follow_hud` alone it claims the HUD's snapshots, and the tray shows their mute, the first
//! snapshot's from the start and the latest alone after a held toast, while a snapshot that
//! leaves the mute as it was draws nothing and costs no toast; and at shutdown, or once the
//! source closes, it ends with `Ok`, its bridge's connection leaving the bus. The component runs
//! inside the fakes' runtime or one of the test's own, on the test's thread or, while the test
//! plays the desktop, on a thread of its own, in real time, since its own thread and the
//! bridge's wait in real time. Its context's parts, the mute and the tray's reads are `pub(super)`
//! for the modules that run a component of their own or read the tray, as `core_mute` does.

use std::collections::HashMap;
use std::future::{Future, pending};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_contracts::core_io::{Effect, EffectFamily, Input, Toast, UserInput};
use eileen_contracts::hud::{Corner, HudLayout, HudState, Indicators, MicState, MuteMark};
use eileen_contracts::ids::{Envelope, MonoTime, SessionId, TraceCtx, WallTime};
use eileen_contracts::ports::{
    Backpressure, ComponentCtx, ComponentError, EffectSource, InputSink, ShutdownSignal,
};
use eileen_dbus_linux::testing::{PrivateBus, SilentBus};
use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE, METHOD_TIMEOUT, Names, owner_changes};
use eileen_platform::Deadline;
use eileen_shell_linux::{
    COMPONENT_STOP_WAIT, NotifierSettings, ShellConfig, TraySettings, component,
};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use zbus::message::Header;
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

use crate::keep_awake::left;
use crate::notifications::{NAME, PATH};
use crate::shell_host::Fakes;
use crate::shell_shortcuts::bind_of;
use crate::shortcuts::{FakeShortcuts, Mode, Modes, Report, listed, press, respond};
use crate::tray::{ITEM, ITEM_PATH, Registration, Rig};

/// The title the fake refuses.
pub(super) const REFUSED: &str = "Refused";
/// The title the fake never answers.
const SILENT: &str = "Silent";
/// The title the fake answers once the test lets it.
pub(super) const HELD: &str = "Held";
/// The tray's tooltip while the core's snapshots say muted.
pub(super) const MUTED: &str = "Microphone off";
/// A title the fake shows, and every toast's body.
pub(super) const SHOWN: &str = "Build finished";
const BODY: &str = "All 12 tests passed";
/// How the config names Eileen, unlike the notifier's defaults.
const DESKTOP_ENTRY: &str = "org.eileen.Eileen";
const ICON: &str = "eileen-tray";
/// The deadline of a test that holds a toast past it, in real time: a toast that is answered
/// takes milliseconds on a private bus, so it leaves them room on a loaded machine.
pub(super) const BOUND: Deadline = Deadline::after(Duration::from_secs(1));
/// A deadline no toast reaches within a test: nextest ends the test first.
const NEVER: Deadline = Deadline::after(Duration::from_secs(600));

/// The item's `ToolTip` as a host reads it, `(sa(iiay)ss)`: its icon, pixmaps, title and text.
type ToolTip = (String, Vec<(i32, i32, Vec<u8>)>, String, String);

/// One `Notify` as the fake received it.
#[derive(Debug, Clone)]
pub(super) struct Asked {
    sender: String,
    app_name: String,
    replaces_id: u32,
    app_icon: String,
    pub(super) summary: String,
    body: String,
    actions: Vec<String>,
    desktop_entry: Option<String>,
    expire_timeout: i32,
}

/// A notification server that reports each `Notify` as it comes and answers it by the toast's
/// title: [`REFUSED`] with an error, [`SILENT`] never, [`HELD`] once the test lets it, any other
/// with an id. Every method takes `&self`, so a call that never ends holds no other back.
pub(super) struct Desktop {
    asked: mpsc::Sender<Asked>,
    /// True, or dropped, once the test lets [`HELD`] be answered.
    released: watch::Receiver<bool>,
}

impl Desktop {
    /// A server, what it is asked, and the switch that lets it answer [`HELD`].
    pub(super) fn new() -> (Self, mpsc::Receiver<Asked>, watch::Sender<bool>) {
        let (asked, reports) = mpsc::channel(8);
        let (release, released) = watch::channel(false);
        (Self { asked, released }, reports, release)
    }
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Desktop {
    #[expect(clippy::unused_self, reason = "an interface method takes self")]
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".to_owned()]
    }

    #[expect(clippy::too_many_arguments, reason = "the specification's Notify takes eight")]
    async fn notify(
        &self,
        #[zbus(header)] header: Header<'_>,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        expire_timeout: i32,
    ) -> zbus::fdo::Result<u32> {
        let desktop_entry = match hints.get("desktop-entry").map(|hint| &**hint) {
            Some(Variant::Str(entry)) => Some(entry.as_str().to_owned()),
            _ => None,
        };
        let sender = header.sender().map(ToString::to_string).unwrap_or_default();
        let answer = summary.clone();
        let asked = Asked {
            sender,
            app_name,
            replaces_id,
            app_icon,
            summary,
            body,
            actions,
            desktop_entry,
            expire_timeout,
        };
        let _ignored = self.asked.send(asked).await;
        match answer.as_str() {
            REFUSED => Err(zbus::fdo::Error::Failed("not now".to_owned())),
            SILENT => pending().await,
            HELD => {
                let _released = self.released.clone().wait_for(|&released| released).await.is_ok();
                Ok(1)
            }
            _ => Ok(1),
        }
    }
}

/// The effects the test sends, as the runtime's queue hands them over.
pub(super) struct Effects(pub(super) mpsc::Receiver<Envelope<Effect>>);

impl EffectSource for Effects {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(self.0.recv())
    }
}

/// The run's shutdown, once the test sets it.
pub(super) struct Shutdown(pub(super) watch::Receiver<bool>);

impl ShutdownSignal for Shutdown {
    fn wait(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        let mut shutdown = self.0.clone();
        Box::pin(async move {
            // The test dropping its end shuts nothing down.
            if shutdown.wait_for(|&set| set).await.is_err() {
                pending::<()>().await;
            }
        })
    }
}

/// The core's input queue as the component sees it: it keeps when each input was offered,
/// refuses the first `refusals` with `Backpressure`, and passes on what it takes.
#[derive(Clone)]
pub(super) struct Inputs {
    offered: Arc<watch::Sender<Vec<Instant>>>,
    refusals: usize,
    taken: mpsc::Sender<Input>,
}

impl Inputs {
    /// A queue that refuses the first `refusals` inputs, and what it takes.
    pub(super) fn refusing(refusals: usize) -> (Self, mpsc::Receiver<Input>) {
        let (taken, received) = mpsc::channel(16);
        let offered = Arc::new(watch::Sender::new(Vec::new()));
        (Self { offered, refusals, taken }, received)
    }

    /// How many inputs the component has offered, taken or not.
    pub(super) fn count(&self) -> usize {
        self.offered.borrow().len()
    }

    /// When each of the first `offers` inputs was offered, once that many have been.
    pub(super) async fn offered(&self, offers: usize) -> Vec<Instant> {
        let mut offered = self.offered.subscribe();
        let times = offered.wait_for(|times| times.len() >= offers).await.unwrap();
        times[..offers].to_vec()
    }
}

impl InputSink for Inputs {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        let mut before = 0;
        self.offered.send_modify(|times| {
            before = times.len();
            times.push(Instant::now());
        });
        if before < self.refusals {
            return Err(Backpressure { capacity: 1 });
        }
        let _ignored = self.taken.try_send(input.body);
        Ok(())
    }
}

/// A started component: its run, and what the test drives it with.
pub(super) struct Started {
    pub(super) run: Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>>,
    pub(super) effects: mpsc::Sender<Envelope<Effect>>,
    pub(super) shutdown: watch::Sender<bool>,
    inputs: Inputs,
}

/// The component of `config`, started, with a queue that takes every input.
pub(super) fn start(config: ShellConfig) -> Started {
    start_with(config, Inputs::refusing(0).0)
}

/// The component of `config`, started, sending to `inputs`. The test's copy of the config, and
/// so of its bridge, is dropped first: the component holds the bridge's last handle.
fn start_with(config: ShellConfig, inputs: Inputs) -> Started {
    let (shell, follows) = (component(&config), config.follow_hud);
    drop(config);
    assert_eq!(shell.name(), "shell", "named as Windows' shell component is");
    let claims = &[EffectFamily::Notify, EffectFamily::Hud][..=usize::from(follows)];
    assert_eq!(shell.accepts(), claims, "toasts, and the HUD's snapshots as the config says");
    let (effects, source) = mpsc::channel(1);
    let (shutdown, signal) = watch::channel(false);
    let ctx = ComponentCtx {
        inputs: Box::new(inputs.clone()),
        effects: Box::new(Effects(source)),
        data_dir: PathBuf::from("data"),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(Shutdown(signal)),
    };
    Started { run: shell.start(ctx), effects, shutdown, inputs }
}

/// A component running on a thread of the test's own, inside a runtime of that thread's, so that
/// the test's thread can play the desktop meanwhile with the rig's blocking calls.
pub(super) struct Running {
    run: JoinHandle<Result<(), ComponentError>>,
    effects: mpsc::Sender<Envelope<Effect>>,
    shutdown: watch::Sender<bool>,
    inputs: Inputs,
    /// What the core's queue took.
    pub(super) taken: mpsc::Receiver<Input>,
}

impl Running {
    /// The component of `config`, running, its queue refusing the first `refusals` inputs.
    pub(super) fn start(config: ShellConfig, refusals: usize) -> Self {
        let (inputs, taken) = Inputs::refusing(refusals);
        let Started { run, effects, shutdown, inputs } = start_with(config, inputs);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let run = eileen_stdx::thread::spawn_named("component-run", move || runtime.block_on(run));
        Self { run: run.unwrap(), effects, shutdown, inputs, taken }
    }

    /// Shows a toast through the component and waits until `asked` has it, which answers its
    /// title.
    pub(super) fn toast(&self, asked: &mut mpsc::Receiver<Asked>) -> String {
        self.effects.blocking_send(notify(SHOWN)).unwrap();
        asked.blocking_recv().unwrap().summary
    }

    /// Shuts the component down, and answers how it ended, how many inputs it offered and every
    /// input the queue took.
    pub(super) fn end(self) -> (Result<(), ComponentError>, usize, Vec<Input>) {
        let Self { run, effects: _effects, shutdown, inputs, mut taken } = self;
        shutdown.send(true).unwrap();
        let outcome = run.join().unwrap();
        (outcome, inputs.count(), std::iter::from_fn(|| taken.try_recv().ok()).collect())
    }
}

/// A config on a bridge to `bus`, with `deadline`.
pub(super) fn config_on(bus: &PrivateBus, deadline: Deadline) -> ShellConfig {
    let notifier =
        NotifierSettings { desktop_entry: DESKTOP_ENTRY.to_owned(), app_icon: ICON.to_owned() };
    let bridge = Some(Bridge::on_private_bus(bus).unwrap());
    ShellConfig { bridge, notifier, deadline, ..ShellConfig::default() }
}

/// What the tray's mute item and a press that cannot unmute ask for.
pub(super) fn muted() -> Input {
    Input::User(UserInput::SetMute(true))
}

/// A notification server on `bus`, served by `fakes`, and what it is asked.
pub(super) fn desktop_on(bus: &PrivateBus, fakes: &mut Fakes) -> mpsc::Receiver<Asked> {
    let (desktop, asked, _release) = Desktop::new();
    fakes.serve(bus, NAME, PATH, desktop);
    asked
}

/// The effect of a toast titled `title`, as the core sends it.
pub(super) fn notify(title: &str) -> Envelope<Effect> {
    let toast = Toast { title: title.to_owned(), body: BODY.to_owned(), job: None };
    effect(Effect::Notify(toast))
}

/// The core's snapshot with the microphone `mic` and nothing else to show.
pub(super) fn hud(mic: MicState) -> Envelope<Effect> {
    let state = HudState {
        v: 1,
        layout: HudLayout {
            corner: Corner::default(),
            scale_pct: 100,
            opacity_pct: 100,
            show_transcript: true,
            high_contrast: false,
        },
        mic,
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
    effect(Effect::Hud(Box::new(state)))
}

/// `body` as the core sends an effect, for the driver to have stamped.
fn effect(body: Effect) -> Envelope<Effect> {
    Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body }
}

/// A config on a bridge to `bus`, with `deadline`, whose component follows the HUD's snapshots.
pub(super) fn following(bus: &PrivateBus, deadline: Deadline) -> ShellConfig {
    ShellConfig { follow_hud: true, ..config_on(bus, deadline) }
}

/// The icon and the tooltip's text the tray item `item` shows, as a host reads them.
pub(super) fn shown(rig: &Rig, item: &str) -> (String, String) {
    let icon = String::try_from(rig.property(item, ITEM_PATH, ITEM, "IconName")).unwrap();
    let tooltip = rig.property(item, ITEM_PATH, ITEM, "ToolTip");
    (icon, ToolTip::try_from(tooltip).unwrap().3)
}

/// How many threads the process has now.
fn threads() -> usize {
    std::fs::read_dir("/proc/self/task").unwrap().count()
}

#[test]
fn a_toast_is_shown_and_a_closed_source_ends_the_component_and_its_connection() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let Started { run, effects, shutdown: _shutdown, inputs } =
        start(config_on(&bus, DEFAULT_DEADLINE));
    let (outcome, shown, left_the_bus) = fakes.runtime.block_on(async {
        let observer = bus.connect().await;
        let script = async {
            effects.send(notify(SHOWN)).await.unwrap();
            let shown = asked.recv().await.unwrap();
            let leaving = owner_changes(&observer, Names::Name(&shown.sender)).await.unwrap();
            // What the runtime does once it has stopped routing.
            drop(effects);
            (shown, leaving)
        };
        let (outcome, (shown, mut leaving)) = tokio::join!(run, script);
        (outcome, shown, left(&mut leaving).await)
    });
    assert_eq!(outcome, Ok(()), "a closed source ends the component well");
    assert_eq!(
        (shown.app_name.as_str(), shown.summary.as_str(), shown.body.as_str()),
        ("Eileen", SHOWN, BODY),
        "the core's toast, as Eileen's"
    );
    assert_eq!(
        (shown.app_icon.as_str(), shown.desktop_entry.as_deref()),
        (ICON, Some(DESKTOP_ENTRY)),
        "named as the config's notifier settings say"
    );
    assert_eq!(
        (shown.replaces_id, shown.actions.as_slice(), shown.expire_timeout),
        (0, [].as_slice(), -1),
        "a new notification with no actions to answer, for the server's own time"
    );
    assert!(left_the_bus, "the bridge, whose last handle the component held, left the bus");
    assert_eq!(inputs.count(), 0, "a toast has no answer, so the core hears nothing");
}

#[test]
fn a_refused_toast_is_dropped_and_the_next_is_shown() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let Started { run, effects, shutdown: _shutdown, inputs } =
        start(config_on(&bus, DEFAULT_DEADLINE));
    let (outcome, titles) = fakes.runtime.block_on(async {
        let script = async {
            effects.send(notify(REFUSED)).await.unwrap();
            effects.send(notify(SHOWN)).await.unwrap();
            let refused = asked.recv().await.unwrap();
            let shown = asked.recv().await.unwrap();
            drop(effects);
            [refused.summary, shown.summary]
        };
        tokio::join!(run, script)
    });
    assert_eq!(titles, [REFUSED, SHOWN], "the refusal ended that toast, and the next went on");
    assert_eq!(outcome, Ok(()), "a refusal fails nothing");
    assert_eq!(inputs.count(), 0, "nor tells the core");
}

#[test]
fn a_toast_past_its_deadline_is_dropped_and_the_next_is_shown() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let Started { run, effects, shutdown: _shutdown, inputs } = start(config_on(&bus, BOUND));
    let (outcome, (titles, waited)) = fakes.runtime.block_on(async {
        let script = async {
            let sent = Instant::now();
            effects.send(notify(SILENT)).await.unwrap();
            effects.send(notify(SHOWN)).await.unwrap();
            let silent = asked.recv().await.unwrap();
            let shown = asked.recv().await.unwrap();
            let waited = sent.elapsed();
            drop(effects);
            ([silent.summary, shown.summary], waited)
        };
        tokio::join!(run, script)
    });
    assert_eq!(titles, [SILENT, SHOWN], "the silent toast was given up, and the next went on");
    // The silent call began after `sent`, and the next toast waited for it to end.
    assert!(waited >= BOUND.budget(), "the silent toast was held to its deadline: {waited:?}");
    assert!(
        waited < METHOD_TIMEOUT,
        "its own deadline ended it, not the connection's method timeout: {waited:?}"
    );
    assert_eq!(outcome, Ok(()), "a toast past its deadline fails nothing");
    assert_eq!(inputs.count(), 0, "nor tells the core");
}

/// Without a session bus at start the component's thread ends at once, and the bridge's with
/// it, since the component held the bridge's last handle; the component then takes every toast
/// and drops it until shutdown. The test counts the process's threads to see both end: on a
/// runtime of the test thread's own, nothing else starts one meanwhile. It yields between counts,
/// with no timer; nextest ends a test whose threads never end.
#[test]
fn without_a_session_bus_the_component_takes_every_toast_and_runs_until_shutdown() {
    let before = threads();
    // A folder with no bus in it: the session bus is not there at start.
    let silent = SilentBus::start();
    let nowhere = format!("unix:path={}", silent.dir().join("no-bus-here").display());
    let bridge = Bridge::on_addresses(&nowhere, &nowhere).unwrap();
    let Started { mut run, effects, shutdown, inputs } =
        start(ShellConfig { bridge: Some(bridge), ..ShellConfig::default() });
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let outcome = runtime.block_on(async {
        let idle_then_toasts = async {
            // The component's first poll, before this, started its thread.
            while threads() > before {
                tokio::task::yield_now().await;
            }
            // Each sent once the one before is taken. The thread has ended, so the queue is
            // closed, not full: `a_full_queue_drops_toasts_and_shutdown_still_ends_the_component`
            // shows a full one.
            for _ in 0..40 {
                effects.send(notify(SHOWN)).await.unwrap();
            }
        };
        tokio::select! {
            biased;
            outcome = &mut run => panic!("the component ended before shutdown: {outcome:?}"),
            () = idle_then_toasts => {}
        }
        shutdown.send(true).unwrap();
        run.await
    });
    assert_eq!(outcome, Ok(()), "a missing session bus never fails the run");
    assert_eq!(inputs.count(), 0, "and tells the core nothing");
}

#[test]
fn shutdown_stops_the_toast_under_way_and_ends_the_component_and_its_connection() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let Started { run, effects, shutdown, inputs } = start(config_on(&bus, NEVER));
    let (outcome, ending, left_the_bus) = fakes.runtime.block_on(async {
        let observer = bus.connect().await;
        let script = async {
            effects.send(notify(SILENT)).await.unwrap();
            let silent = asked.recv().await.unwrap();
            let leaving = owner_changes(&observer, Names::Name(&silent.sender)).await.unwrap();
            shutdown.send(true).unwrap();
            (Instant::now(), leaving)
        };
        let (outcome, (shut_down, mut leaving)) = tokio::join!(run, script);
        let ending = shut_down.elapsed();
        (outcome, ending, left(&mut leaving).await)
    });
    assert_eq!(outcome, Ok(()), "shutdown ends the component well");
    // A toast left running would hold the thread, and the end would wait out the whole wait.
    assert!(
        ending < COMPONENT_STOP_WAIT,
        "the toast under way stopped at once, and the thread with it: {ending:?}"
    );
    assert!(left_the_bus, "the bridge, whose last handle the component held, left the bus");
    assert_eq!(inputs.count(), 0, "a toast has no answer, so the core hears nothing");
    drop(effects);
}

/// While the server holds a toast, the component keeps taking effects and drops what its full
/// queue cannot hold, rather than waiting for room. Every send goes through the effects channel
/// of one, so the sends past the queue's room finish only if the component goes on taking
/// effects; one that waited for room would hold them, and nextest would end the test, with no
/// timer of the test's own.
#[test]
fn a_full_queue_drops_toasts_and_shutdown_still_ends_the_component() {
    /// More than the component's queue of 16 holds, with room for the one the effects channel
    /// buffers and the one a component that waited would be stuck on.
    const MORE: usize = 40;
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let Started { run, effects, shutdown, inputs } = start(config_on(&bus, NEVER));
    let (outcome, ending, notified) = fakes.runtime.block_on(async {
        let script = async {
            effects.send(notify(SILENT)).await.unwrap();
            // The thread is held by the silent toast from here on.
            let silent = asked.recv().await.unwrap();
            for _ in 0..MORE {
                effects.send(notify(SHOWN)).await.unwrap();
            }
            shutdown.send(true).unwrap();
            (Instant::now(), silent.summary)
        };
        let (outcome, (shut_down, silent)) = tokio::join!(run, script);
        (outcome, shut_down.elapsed(), silent)
    });
    assert_eq!(notified, SILENT, "the held toast reached the server");
    assert_eq!(outcome, Ok(()), "shutdown ends the component well");
    assert!(
        ending < COMPONENT_STOP_WAIT,
        "the component was taking effects, not waiting for room, when shutdown came: {ending:?}"
    );
    assert!(
        asked.try_recv().is_err(),
        "the server was asked for the held toast alone: the queued toasts were dropped at the end"
    );
    assert_eq!(inputs.count(), 0, "dropped toasts tell the core nothing");
    drop(effects);
}

#[test]
fn the_start_binds_the_mute_hotkey_and_each_press_mutes_once_without_a_tray() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let mut asked = desktop_on(&bus, &mut fakes);
    let mut running = Running::start(config_on(&bus, DEFAULT_DEADLINE), 0);
    let bind = bind_of(&mut reports, 1);
    let mute = listed(&[("hotkey-1", Some("Mute microphone"), Some("CTRL+ALT+m"))]);
    assert_eq!(bind.shortcuts, mute, "the configuration's default chord, as the mute hotkey");
    let send = |member: &str| {
        fakes.runtime.block_on(press(&portal, &bind.caller, member, &bind.session, "hotkey-1"));
    };
    send("Activated");
    assert_eq!(running.taken.blocking_recv(), Some(muted()), "the press, as a mute");
    send("Deactivated");
    send("Activated");
    assert_eq!(running.taken.blocking_recv(), Some(muted()), "the next press, as a mute");
    assert_eq!(running.toast(&mut asked), SHOWN, "toasts still show, with no tray");
    let (outcome, offered, more) = running.end();
    assert_eq!(outcome, Ok(()), "a desktop without a tray watcher fails nothing");
    assert_eq!((offered, more), (2, vec![]), "one mute for each press, and nothing else");
}

#[test]
fn the_start_shows_the_tray_whose_mute_item_mutes_once_without_a_portal() {
    let mut rig = Rig::new();
    let mut registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&rig.bus, &mut fakes);
    let mut running = Running::start(config_on(&rig.bus, DEFAULT_DEADLINE), 0);
    let Registration { service: item, icon, .. } = rig.registered(&mut registrations);
    let on = TraySettings::default().icon;
    assert_eq!(icon, Some(on), "the microphone on, as the core starts");
    let (_revision, root) = rig.layout(&item, 0, -1);
    assert_eq!(root.labels(), ["Mute microphone"], "one item, the mute");
    let mute = &root.children[0];
    assert_eq!(mute.check, None, "with no check mark, which no effect could keep true");
    // The root's events, a host's `opened` among them, choose nothing.
    rig.menu_event(&item, 0, "opened").unwrap();
    rig.menu_event(&item, mute.id, "clicked").unwrap();
    assert_eq!(running.taken.blocking_recv(), Some(muted()), "the choice, as a mute");
    assert_eq!(running.toast(&mut asked), SHOWN, "toasts still show, with no portal");
    let (outcome, offered, more) = running.end();
    assert_eq!(outcome, Ok(()), "a desktop without the shortcuts portal fails nothing");
    assert_eq!((offered, more), (1, vec![]), "one mute for the one choice, and nothing else");
}

#[test]
fn a_mute_the_core_refuses_is_offered_again_until_it_is_taken() {
    let mut rig = Rig::new();
    let mut registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&rig.bus, &mut fakes);
    let mut running = Running::start(config_on(&rig.bus, DEFAULT_DEADLINE), 1);
    let Registration { service: item, .. } = rig.registered(&mut registrations);
    let (_revision, root) = rig.layout(&item, 0, -1);
    assert_eq!(root.children.len(), 1, "the mute item alone");
    rig.menu_event(&item, root.children[0].id, "clicked").unwrap();
    assert_eq!(running.taken.blocking_recv(), Some(muted()), "the mute, once the queue had room");
    assert_eq!(running.toast(&mut asked), SHOWN, "the component went on meanwhile");
    let (outcome, offered, more) = running.end();
    assert_eq!(outcome, Ok(()), "a full queue fails nothing");
    assert_eq!((offered, more), (2, vec![]), "refused once, then taken, and nothing else");
}

/// A queue that never takes the mute: the component offers it again only after each
/// [`RETRY`]'s wait, goes on with its toasts meanwhile, and still ends at once at shutdown. A
/// loop that offered again without a wait would never yield, so the toast and the shutdown would
/// never be seen, and nextest would end the test.
#[test]
fn a_mute_the_core_always_refuses_is_offered_every_20_ms_until_shutdown() {
    /// The component's wait between two offers.
    const RETRY: Duration = Duration::from_millis(20);
    let mut rig = Rig::new();
    let mut registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&rig.bus, &mut fakes);
    let running = Running::start(config_on(&rig.bus, DEFAULT_DEADLINE), usize::MAX);
    let Registration { service: item, .. } = rig.registered(&mut registrations);
    let (_revision, root) = rig.layout(&item, 0, -1);
    rig.menu_event(&item, root.children[0].id, "clicked").unwrap();
    let offers = fakes.runtime.block_on(running.inputs.offered(3));
    for pair in offers.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(gap >= RETRY, "each offer waited for the retry's timer: {gap:?}");
    }
    assert_eq!(running.toast(&mut asked), SHOWN, "the component went on while it retried");
    let shut_down = Instant::now();
    let (outcome, offered, taken) = running.end();
    let ending = shut_down.elapsed();
    assert_eq!(outcome, Ok(()), "a queue that stays full fails nothing");
    assert!(ending < COMPONENT_STOP_WAIT, "shutdown ended the retries at once: {ending:?}");
    assert!(offered >= 3, "offered again and again: {offered}");
    assert_eq!(taken, vec![], "and never taken");
}

#[test]
fn by_default_the_component_claims_toasts_alone() {
    let config = ShellConfig::default();
    assert!(!config.follow_hud, "the HUD's snapshots are left to a HUD unless a root asks");
    assert_eq!(component(&config).accepts(), [EffectFamily::Notify], "toasts alone");
    let following = ShellConfig { follow_hud: true, ..config };
    let claims = [EffectFamily::Notify, EffectFamily::Hud];
    assert_eq!(component(&following).accepts(), claims, "toasts, and the HUD's snapshots");
}

/// Each snapshot's mute shows on the tray, and one that leaves it as it was, as a new `Hearing`
/// level does, draws nothing: the thread takes its jobs in order and reads the mute before each,
/// so once the toast sent after those snapshots is shown, any redraw they caused has happened.
#[test]
fn the_tray_shows_each_snapshots_mute_and_a_new_level_draws_nothing() {
    let mut rig = Rig::new();
    // The test's streams drop inside the runtime's context, a panicking test's included.
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&rig.bus, &mut fakes);
    let running = Running::start(following(&rig.bus, DEFAULT_DEADLINE), 0);
    let Registration { service: item, icon, .. } = rig.registered(&mut registrations);
    let TraySettings { icon: on, muted_icon, .. } = TraySettings::default();
    assert_eq!(icon, Some(on.clone()), "the microphone on, before any snapshot");
    let mut icons = rig.signals(&item, ITEM_PATH, ITEM, "NewIcon");
    let mut tooltips = rig.signals(&item, ITEM_PATH, ITEM, "NewToolTip");
    let send = |mic| running.effects.blocking_send(hud(mic)).unwrap();
    send(MicState::Muted);
    rig.runtime.block_on(async { (icons.next().await, tooltips.next().await) });
    assert_eq!(shown(&rig, &item), (muted_icon, MUTED.to_owned()), "muted, as the snapshot says");
    let (_revision, root) = rig.layout(&item, 0, -1);
    assert_eq!(root.labels(), ["Mute microphone"], "the mute item alone, as at start");
    send(MicState::Listening);
    rig.runtime.block_on(async { (icons.next().await, tooltips.next().await) });
    assert_eq!(shown(&rig, &item), (on, String::new()), "the microphone on again");
    for level_pct in [10, 40, 70] {
        send(MicState::Hearing { level_pct });
    }
    assert_eq!(running.toast(&mut asked), SHOWN, "the toast after the levels");
    assert!(rig.nothing_more(&mut icons, &item), "a new level is no new icon");
    assert!(rig.nothing_more(&mut tooltips, &item), "nor a new tooltip");
    let (outcome, offered, taken) = running.end();
    assert_eq!(outcome, Ok(()), "following the HUD fails nothing");
    assert_eq!((offered, taken), (0, vec![]), "a snapshot asks the core for nothing");
}

/// The thread waits in the hotkey's call, which comes before the tray, until the test has the
/// portal make its session; meanwhile the component takes the core's first snapshot, muted, as
/// a core restarted muted sends it, so the first icon a host reads is the muted one.
#[test]
fn a_first_snapshot_that_is_muted_shows_the_tray_muted_from_the_start() {
    let mut rig = Rig::new();
    let mut registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes { create: Mode::Later, ..Modes::GRANT });
    let portal = fakes.shortcuts(&rig.bus, fake);
    let running = Running::start(following(&rig.bus, NEVER), 0);
    let session = loop {
        if let Some(Report::Created(session)) = reports.blocking_recv() {
            break session;
        }
    };
    // The effects channel holds one, so the third send waits until the component has taken the
    // second, after it handled the first.
    for _ in 0..3 {
        running.effects.blocking_send(hud(MicState::Muted)).unwrap();
    }
    fakes.runtime.block_on(grant(&portal, &session));
    let Registration { service: item, icon, .. } = rig.registered(&mut registrations);
    let TraySettings { muted_icon, .. } = TraySettings::default();
    assert_eq!(icon, Some(muted_icon.clone()), "the tray's first draw is muted");
    assert_eq!(shown(&rig, &item), (muted_icon, MUTED.to_owned()), "with its tooltip");
    let (outcome, offered, taken) = running.end();
    assert_eq!(outcome, Ok(()), "a muted start fails nothing");
    assert_eq!((offered, taken), (0, vec![]), "and asks the core for nothing");
}

/// While a toast holds the thread, the component takes 40 snapshots that leave the mute as it
/// was, more than the queue of 16 holds, then three that change it, then a toast. None of the
/// 40 takes room, so the toast is shown once the hold ends, and the tray draws only the latest
/// mute: one new icon, the microphone on between never drawn.
#[test]
fn a_held_thread_shows_only_the_latest_mute_and_unchanged_snapshots_cost_no_toast() {
    let mut rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let (desktop, mut asked, release) = Desktop::new();
    fakes.serve(&rig.bus, NAME, PATH, desktop);
    let running = Running::start(following(&rig.bus, DEFAULT_DEADLINE), 0);
    let Registration { service: item, .. } = rig.registered(&mut registrations);
    let mut icons = rig.signals(&item, ITEM_PATH, ITEM, "NewIcon");
    let send = |effect| running.effects.blocking_send(effect).unwrap();
    send(notify(HELD));
    assert_eq!(asked.blocking_recv().unwrap().summary, HELD, "the thread is held from here");
    let levels = (0..40).map(|level_pct| MicState::Hearing { level_pct });
    let mics = levels.chain([MicState::Muted, MicState::Listening, MicState::Muted]);
    mics.for_each(|mic| send(hud(mic)));
    send(notify(SHOWN));
    // Two more that change nothing: once the second is sent, all before it have been handled.
    (0..2).for_each(|_| send(hud(MicState::Muted)));
    release.send(true).unwrap();
    assert_eq!(asked.blocking_recv().unwrap().summary, SHOWN, "the toast had its room");
    rig.runtime.block_on(icons.next()).unwrap();
    let TraySettings { muted_icon, .. } = TraySettings::default();
    assert_eq!(shown(&rig, &item), (muted_icon, MUTED.to_owned()), "the latest, muted");
    assert!(rig.nothing_more(&mut icons, &item), "drawn once: the change between never was");
    let (outcome, offered, taken) = running.end();
    assert_eq!(outcome, Ok(()), "a held thread fails nothing");
    assert_eq!((offered, taken), (0, vec![]), "and the snapshots ask the core for nothing");
}

/// Grants the `CreateSession` that made `session`, from the portal's connection: the fake names
/// the request and the session from the caller's unique name, `:1.42` as `1_42`, and one token.
async fn grant(portal: &zbus::Connection, session: &OwnedObjectPath) {
    let path = session.as_str();
    let request = OwnedObjectPath::try_from(path.replacen("/session/", "/request/", 1)).unwrap();
    let caller = format!(":{}", path.rsplit('/').nth(1).unwrap().replace('_', "."));
    let results = HashMap::from([("session_handle", Variant::from(path))]);
    respond(portal, &caller, &request, 0, results).await;
}
