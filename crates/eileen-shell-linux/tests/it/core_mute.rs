//! The shell component with the real core behind it, as `eileen run` is to compose them on Linux:
//! `eileen-runtime`'s driver runs `eileen-core`'s core, with the stand-in ports of `core_ports`
//! (each panics when called), the shell `component` with `follow_hud` on a bridge to the private
//! bus, a stand-in for the audio component that claims `Audio` and passes each command on, and a
//! component that hands the core each input the test gives it, one that changes nothing among them
//! (a mark).
//! The `GlobalShortcuts` portal fake and the tray watcher fake of `shortcuts` and `tray` play the
//! desktop. A press of the mute hotkey, or a choice of the tray's mute item, reaches the core as
//! one mute; the core sends audio its earcon and capture off, and the tray shows the mute from the
//! core's HUD snapshot, waited for through the item's change signals, so the driver's hold on
//! snapshots (`HUD_EVERY`) costs no timer here; a second press then reaches the core as one
//! `MutePress` that names that mute, which turns capture on again, or leaves the core muted when
//! it has muted anew since the tray last drew, while a second choice reaches it as a mute too and
//! asks audio for nothing more, which the test counts once the core has stepped a mark sent after
//! it and the run has ended; and a shutdown ends the run with `Ok`, the shell's connection leaving
//! the bus. The driver runs on a thread of the test's own, in real time, since the shell's thread
//! and the bridge's wait in real time, while the test's thread plays the desktop.

use std::future::{Future, pending};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_contracts::core_io::{
    ActivityEvent, AudioCmd, Earcon, Effect, EffectFamily, Input, UserInput,
};
use eileen_contracts::hud::MuteMark;
use eileen_contracts::ids::{Envelope, MonoTime, PressId, SessionId, TraceCtx, WallTime};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, EffectSource};
use eileen_contracts::record::InputRecord;
use eileen_core::CoreConfig;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_dbus_linux::{DEFAULT_DEADLINE, Names, Signals, owner_changes};
use eileen_runtime::driver::{Driver, Limits, RunError, Setup, Shutdown};
use eileen_shell_linux::{COMPONENT_STOP_WAIT, TraySettings, component, component_with_clock};
use eileen_stdx::clock::{ManualClock, SystemClock};
use eileen_stdx::rng::CoreRng;
use tokio::sync::{broadcast, mpsc};
use tokio::time::Instant;

use crate::core_ports;
use crate::keep_awake::left;
use crate::notifications::{NAME, PATH};
use crate::shell_component::{Desktop, HELD, MUTED, SHOWN, following, muted, notify, shown};
use crate::shell_host::Fakes;
use crate::shell_shortcuts::bind_of;
use crate::shell_unmute::unmute;
use crate::shortcuts::{FakeShortcuts, Modes, press_at};
use crate::tray::{ITEM, ITEM_PATH, Registration, Rig};

/// The mute hotkey's id as the portal knows it.
const HOTKEY: &str = "hotkey-1";

/// What a first mute asks of audio: its earcon, played while audio is still allowed, then
/// capture off.
fn muting() -> [AudioCmd; 2] {
    [AudioCmd::Earcon(Earcon::Muted), AudioCmd::SetCapture(false)]
}

/// What an unmute asks of audio: capture on again, then its earcon.
fn unmuting() -> [AudioCmd; 2] {
    [AudioCmd::SetCapture(true), AudioCmd::Earcon(Earcon::Unmuted)]
}

/// The input the marks component hands the core: activity, which the core takes and acts on
/// not at all.
fn mark() -> Input {
    Input::Activity(ActivityEvent::PhysicalInput)
}

/// A stand-in for the audio component: it claims `Audio` alone, and passes on each command until
/// the driver closes its queue at the end of the run, so that by the time the run has returned it
/// has passed on every command the run routed to it.
struct Audio(mpsc::Sender<AudioCmd>);

impl Component for Audio {
    fn name(&self) -> &'static str {
        "audio"
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[EffectFamily::Audio]
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        let Self(heard) = *self;
        let ComponentCtx { mut effects, .. } = ctx;
        Box::pin(async move {
            while let Some(effect) = effects.recv().await {
                let Effect::Audio(command) = effect.body else {
                    panic!("audio was routed an effect outside its family");
                };
                let _ignored = heard.send(command).await;
            }
            Ok(())
        })
    }
}

/// Hands the core each input the test gives it, a [`mark`] among them, until shutdown. It claims
/// nothing.
struct Marks(mpsc::Receiver<Input>);

impl Component for Marks {
    fn name(&self) -> &'static str {
        "marks"
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[]
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        let Self(mut asked) = *self;
        let ComponentCtx { inputs, shutdown, .. } = ctx;
        Box::pin(async move {
            let marking = async {
                while let Some(body) = asked.recv().await {
                    let input = Envelope {
                        seq: 0,
                        at: WallTime(0),
                        mono: MonoTime(0),
                        ctx: TraceCtx::default(),
                        body,
                    };
                    inputs.send(input).unwrap();
                }
                pending::<()>().await;
            };
            tokio::select! {
                () = shutdown.wait() => {}
                () = marking => {}
            }
            Ok(())
        })
    }
}

/// The shell's component with toasts of the test's own among its effects, and word of each
/// snapshot's mute once the component has taken the snapshot.
struct Tapped {
    shell: Box<dyn Component>,
    toasts: mpsc::Receiver<Envelope<Effect>>,
    taken: mpsc::Sender<MuteMark>,
}

impl Component for Tapped {
    fn name(&self) -> &'static str {
        self.shell.name()
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        self.shell.accepts()
    }

    fn start(
        self: Box<Self>,
        mut ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        let Self { shell, toasts, taken } = *self;
        ctx.effects = Box::new(Tap { effects: ctx.effects, toasts, taken, last: None });
        shell.start(ctx)
    }
}

/// The effects of a [`Tapped`] component.
struct Tap {
    effects: Box<dyn EffectSource>,
    toasts: mpsc::Receiver<Envelope<Effect>>,
    taken: mpsc::Sender<MuteMark>,
    /// The mute of the snapshot handed over last, which the component has taken once it asks for
    /// the next effect.
    last: Option<MuteMark>,
}

impl EffectSource for Tap {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(async move {
            if let Some(mute) = self.last.take() {
                self.taken.send(mute).await.unwrap();
            }
            let effect = tokio::select! {
                effect = self.effects.recv() => effect,
                Some(toast) = self.toasts.recv() => Some(toast),
            };
            if let Some(Envelope { body: Effect::Hud(state), .. }) = &effect {
                self.last = Some(state.mute);
            }
            effect
        })
    }
}

/// The real core behind the driver, with the shell component following its snapshots on a
/// bridge to the bus, the audio stand-in and the marks, running on a thread of the test's own
/// inside a runtime of that thread's.
struct Driven {
    run: JoinHandle<Result<(), RunError>>,
    shutdown: Shutdown,
    /// Each input the core steps, in its order, from the driver's tap.
    steps: broadcast::Receiver<Arc<InputRecord>>,
    /// What the audio stand-in passed on.
    audio: mpsc::Receiver<AudioCmd>,
    /// Hands the marks component what the core is to step.
    marks: mpsc::Sender<Input>,
}

impl Driven {
    /// The driver of a fresh core, running with its three components on `bus`. The test's copy
    /// of the shell's config, and so of its bridge, is dropped first: the component holds the
    /// bridge's last handle.
    fn start(bus: &PrivateBus) -> Self {
        let config = following(bus, DEFAULT_DEADLINE);
        let shell = component(&config);
        drop(config);
        Self::start_with(shell)
    }

    /// The driver of a fresh core, running with `shell` and the two others.
    fn start_with(shell: Box<dyn Component>) -> Self {
        let (heard, audio) = mpsc::channel(16);
        let (marks, asked) = mpsc::channel(1);
        let components: Vec<Box<dyn Component>> =
            vec![shell, Box::new(Audio(heard)), Box::new(Marks(asked))];
        let setup = Setup {
            // No component here reads or writes it.
            data_dir: PathBuf::from("data"),
            session: SessionId::from_parts(1, 1),
            clock: Arc::new(SystemClock::new()),
            rng: CoreRng::from_seed(7),
            snapshot: None,
            limits: Limits::DEFAULT,
        };
        let mut driver = Driver::new(CoreConfig::default(), core_ports::ports(), setup);
        let steps = driver.tap_inputs();
        let shutdown = Shutdown::new();
        let stop = shutdown.clone();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let run = eileen_stdx::thread::spawn_named("core-run", move || {
            runtime.block_on(driver.run(components, stop))
        });
        Self { run: run.unwrap(), shutdown, steps, audio, marks }
    }

    /// Waits until the core has stepped `count` more inputs from a user, then hands it a mark and
    /// waits until it has stepped that too, and answers every input from a user it stepped before
    /// the mark, so a stray one sent before the mark shows. The driver steps one input at a time
    /// and routes a step's effects before it takes the next, so by then every effect of theirs
    /// has gone to its component's queue.
    fn settle(&mut self, count: usize) -> Vec<Input> {
        let mut users = Vec::new();
        loop {
            let step = self.steps.blocking_recv().unwrap();
            if step.input == mark() {
                return users;
            }
            if let Input::User(_) = step.input {
                users.push(step.input.clone());
                if users.len() == count {
                    self.marks.blocking_send(mark()).unwrap();
                }
            }
        }
    }

    /// The next `count` commands the audio stand-in passes on, waiting for each.
    fn heard(&mut self, count: usize) -> Vec<AudioCmd> {
        (0..count).map(|_| self.audio.blocking_recv().unwrap()).collect()
    }

    /// Triggers the run's shutdown, and answers how the run ended, how long after the trigger,
    /// and the commands the audio stand-in passed on that the test had not taken.
    fn end(self) -> (Result<(), RunError>, Duration, Vec<AudioCmd>) {
        let Self { run, shutdown, mut audio, .. } = self;
        let triggered = Instant::now();
        shutdown.trigger();
        let outcome = run.join().unwrap();
        let ending = triggered.elapsed();
        (outcome, ending, std::iter::from_fn(|| audio.try_recv().ok()).collect())
    }
}

/// The shell's tray item as a host reads it.
struct Tray {
    /// Its service.
    item: String,
    /// The unique name of the connection that registered it, the shell's bridge's.
    sender: String,
    /// Its `NewIcon` and `NewToolTip` signals, from its registration on.
    icons: Signals,
    tooltips: Signals,
}

impl Tray {
    /// The item `registrations` reports next, which shows the microphone on, as a fresh core has
    /// it.
    fn registered(rig: &Rig, registrations: &mut mpsc::Receiver<Registration>) -> Self {
        let Registration { service: item, sender, icon } = rig.registered(registrations);
        assert_eq!(icon, Some(TraySettings::default().icon), "the microphone on, at the start");
        let icons = rig.signals(&item, ITEM_PATH, ITEM, "NewIcon");
        let tooltips = rig.signals(&item, ITEM_PATH, ITEM, "NewToolTip");
        Self { item, sender, icons, tooltips }
    }

    /// Waits until the item has a new icon and a new tooltip, and answers what it shows then.
    fn redrawn(&mut self, rig: &Rig) -> (String, String) {
        rig.runtime.block_on(async { (self.icons.next().await, self.tooltips.next().await) });
        shown(rig, &self.item)
    }
}

/// Chooses the mute item, the only one, of the tray item `item`, as a host does.
fn choose_mute(rig: &Rig, item: &str) {
    let (_revision, root) = rig.layout(item, 0, -1);
    assert_eq!(root.labels(), ["Mute microphone"], "the mute item alone");
    rig.menu_event(item, root.children[0].id, "clicked").unwrap();
}

/// The icon and tooltip text the tray shows while muted.
fn muted_tray() -> (String, String) {
    (TraySettings::default().muted_icon, MUTED.to_owned())
}

/// Two presses mute the core and unmute it, each shown on the tray, and a third mutes it again.
/// Each press's time is an hour after the last's, by the portal's clock, so that a loaded machine
/// makes none late.
#[test]
fn the_mute_hotkey_mutes_the_real_core_and_the_tray_shows_it() {
    let mut rig = Rig::new();
    // The test's streams drop inside the runtime's context, a panicking test's included.
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&rig.bus, fake);
    let mut core = Driven::start(&rig.bus);
    let bind = bind_of(&mut reports, 1);
    let mut tray = Tray::registered(&rig, &mut registrations);
    let presses = |hour: u64| {
        for member in ["Activated", "Deactivated"] {
            let (caller, session) = (&bind.caller, &bind.session);
            let press = press_at(&portal, caller, member, session, HOTKEY, hour * 3_600_000);
            fakes.runtime.block_on(press);
        }
    };
    presses(1);
    assert_eq!(core.settle(1), [muted()], "the press reached the core as one mute");
    assert_eq!(core.heard(2), muting(), "the core muted audio: the earcon, then capture off");
    assert_eq!(tray.redrawn(&rig), muted_tray(), "the tray shows the core's mute");
    presses(2);
    assert_eq!(core.settle(1), [unmute(0, 1)], "the next press names the mute the tray shows");
    assert_eq!(core.heard(2), unmuting(), "the core unmuted audio: capture on, then the earcon");
    let on = (TraySettings::default().icon, String::new());
    assert_eq!(tray.redrawn(&rig), on, "the tray shows the microphone on");
    presses(3);
    assert_eq!(core.settle(1), [muted()], "the third, with the microphone on, is a mute");
    assert_eq!(core.heard(2), muting(), "which mutes audio as the first did");
    let (outcome, _ending, more) = core.end();
    assert_eq!(outcome, Ok(()), "the run ends well");
    assert_eq!(more, [], "and audio heard nothing more");
}

/// The core mutes anew while a toast holds the shell's thread: the component has the snapshot of
/// that mute, and the tray still shows the one before. The mute's second of doubt goes by a
/// `ManualClock`, since the shell cannot tell who asked for the new mute.
#[test]
fn a_press_after_a_mute_the_tray_has_not_drawn_leaves_the_real_core_muted() {
    let mut rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&rig.bus, fake);
    let (desktop, mut asked, release) = Desktop::new();
    fakes.serve(&rig.bus, NAME, PATH, desktop);
    let clock = Arc::new(ManualClock::default());
    let shell = component_with_clock(
        &following(&rig.bus, DEFAULT_DEADLINE),
        Arc::<ManualClock>::clone(&clock),
    );
    let (toasts, given) = mpsc::channel(1);
    let (taken, mut mutes) = mpsc::channel(16);
    let mut core = Driven::start_with(Box::new(Tapped { shell, toasts: given, taken }));
    let mut shell_took = |mute: MuteMark| {
        while mutes.blocking_recv().unwrap() != mute {}
    };
    let bind = bind_of(&mut reports, 1);
    let mut tray = Tray::registered(&rig, &mut registrations);
    let presses = |hour: u64| {
        for member in ["Activated", "Deactivated"] {
            let (caller, session) = (&bind.caller, &bind.session);
            let press = press_at(&portal, caller, member, session, HOTKEY, hour * 3_600_000);
            fakes.runtime.block_on(press);
        }
    };
    presses(1);
    assert_eq!(core.settle(1), [muted()], "the first press mutes");
    assert_eq!(core.heard(2), muting(), "and the core its audio");
    assert_eq!(tray.redrawn(&rig), muted_tray(), "the tray shows the first mute");
    clock.advance(Duration::from_secs(2));
    toasts.blocking_send(notify(HELD)).unwrap();
    assert_eq!(asked.blocking_recv().unwrap().summary, HELD, "the shell's thread is held");
    for on in [false, true] {
        core.marks.blocking_send(Input::User(UserInput::SetMute(on))).unwrap();
        assert_eq!(core.settle(1), [Input::User(UserInput::SetMute(on))], "from elsewhere");
    }
    assert_eq!(core.heard(4), [unmuting(), muting()].concat(), "the core muted anew");
    shell_took(MuteMark { epoch: 3, answers: None });
    presses(2);
    let pressed = core.settle(1);
    assert_eq!(core.audio.try_recv().ok(), None, "the core stays muted after {pressed:?}");
    assert_eq!(pressed, [unmute(0, 1)], "the press names the mute the tray shows");
    shell_took(MuteMark { epoch: 3, answers: Some(PressId(0)) });
    release.send(true).unwrap();
    // The thread draws the change before it takes the next toast.
    toasts.blocking_send(notify(SHOWN)).unwrap();
    assert_eq!(asked.blocking_recv().unwrap().summary, SHOWN, "the tray shows the new mute");
    clock.advance(Duration::from_secs(2));
    presses(3);
    assert_eq!(core.settle(1), [unmute(1, 3)], "the next press names the new mute");
    assert_eq!(core.heard(2), unmuting(), "and unmutes it");
    let (outcome, _ending, more) = core.end();
    assert_eq!(outcome, Ok(()), "the run ends well");
    assert_eq!(more, [], "and audio heard nothing more");
}

#[test]
fn the_trays_mute_item_mutes_the_real_core_once() {
    let mut rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut registrations = rig.watcher();
    let mut core = Driven::start(&rig.bus);
    let mut tray = Tray::registered(&rig, &mut registrations);
    choose_mute(&rig, &tray.item);
    assert_eq!(core.settle(1), [muted()], "the choice reached the core as one mute");
    assert_eq!(core.heard(2), muting(), "the core muted audio: the earcon, then capture off");
    assert_eq!(tray.redrawn(&rig), muted_tray(), "the tray shows the core's mute");
    choose_mute(&rig, &tray.item);
    assert_eq!(core.settle(1), [muted()], "the next choice reached the core as one mute too");
    let (outcome, _ending, more) = core.end();
    assert_eq!(outcome, Ok(()), "the run ends well");
    assert_eq!(more, [], "the core was muted already, so audio heard nothing more");
}

#[test]
fn a_shutdown_ends_the_run_and_takes_the_shells_connection_off_the_bus() {
    let mut rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut registrations = rig.watcher();
    let core = Driven::start(&rig.bus);
    let tray = Tray::registered(&rig, &mut registrations);
    let leaving = owner_changes(rig.host(), Names::Name(&tray.sender));
    let mut leaving = rig.runtime.block_on(leaving).unwrap();
    let (outcome, ending, heard) = core.end();
    assert_eq!(outcome, Ok(()), "a shutdown ends the run well");
    assert!(
        ending < COMPONENT_STOP_WAIT,
        "the shell component ended on its own, not past its wait for its thread: {ending:?}"
    );
    assert!(
        rig.runtime.block_on(left(&mut leaving)),
        "the bridge, whose last handle the component held, left the bus"
    );
    assert_eq!(heard, [], "with no input the core never stepped, so audio heard nothing");
}
