//! Which presses of the mute hotkey the shell component turns into an unmute, on the private bus:
//! the component as `shell_component` runs it, against the `GlobalShortcuts` portal fake and the
//! tray watcher fake of `shortcuts` and `tray`, with the HUD's snapshots the test sends as the
//! core's word on the mute. A press the portal's times vouch for asks to unmute the very mute the
//! tray shows, by its number, and nothing else does: not a press before the snapshot, nor one
//! while no watcher has the tray's item, one the shell cannot tell the core's mute for, one from
//! another connection or session, a late or replayed one, a held key's repeat, a doubled one, one
//! within a second of a mute no press asked for, or the first of a new session, and nothing at all
//! comes of a session that has closed. The presses, the mutes and the portal's times go by a
//! `ManualClock` the test moves, so nothing waits in real time but two tests of a tray whose first
//! call left no item on the bus, which the component asks for again after a wait of milliseconds,
//! one of them past a deadline of a second. `host/mute.rs` and `host/shortcuts/times.rs` hold the
//! rules' own tests.

use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_contracts::core_io::{Effect, Input, UserInput};
use eileen_contracts::hud::{MicState, MuteMark, MuteSeen};
use eileen_contracts::ids::{Envelope, PressId, SessionId};
use eileen_contracts::ports::{ComponentCtx, ComponentError};
use eileen_dbus_linux::testing::{PrivateBus, round_trip};
use eileen_dbus_linux::{Buses, DEFAULT_DEADLINE, Names, Signals, owner_changes};
use eileen_shell_linux::{PRESS_GAP, ShellConfig, TraySettings, component_with_clock};
use eileen_stdx::clock::{Clock, ManualClock};
use tokio::sync::{mpsc, watch};
use zbus::OwnedObjectPath;
use zbus::fdo::RequestNameFlags;

use crate::shell_component::{
    BOUND, Effects, Inputs, MUTED, Shutdown, following, hud, muted, shown,
};
use crate::shell_shortcuts::bind_of;
use crate::shortcuts::{
    Bind, FakeShortcuts, Modes, PORTAL_PATH, Report, end_session, press_at, serve_portal_with,
};
use crate::tray::{HeldWatcher, ITEM, ITEM_PATH, Rig, WATCHER};

/// The portal's name, whose owner answers a round trip.
const PORTAL: &str = "org.freedesktop.portal.Desktop";
/// The mute hotkey's id as the portal knows it.
const HOTKEY: &str = "hotkey-1";
/// The base of the portal's times, which the shell is not told.
const BASE: u64 = 7_000_000;
/// A wait before a later try that a test lets pass, and one that none does.
const SOON: Duration = Duration::from_millis(20);
const NEVER: Duration = Duration::from_secs(3_600);
/// How long a test waits for a later try's item before it says that none came.
const NO_ITEM: Duration = Duration::from_secs(10);

/// What the shell's press `press` asks of the core when it may unmute the core's mute `epoch`.
pub(super) fn unmute(press: u64, epoch: u64) -> Input {
    let (press, seen) = (PressId(press), Some(MuteSeen { muted: true, epoch }));
    Input::User(UserInput::MutePress { press, seen })
}

/// The core's snapshot with the microphone `mic`, as its mute `mute`.
fn numbered(mic: MicState, mute: MuteMark) -> Envelope<Effect> {
    let mut snapshot = hud(mic);
    if let Effect::Hud(state) = &mut snapshot.body {
        state.mute = mute;
    }
    snapshot
}

/// A private bus whose address leads to a socket of the test's own, so that each new connection
/// waits there for the test, while those made before go on.
struct Detour {
    listener: UnixListener,
    socket: PathBuf,
    aside: PathBuf,
}

impl Detour {
    fn new(bus: &PrivateBus) -> Self {
        let path = bus.address().strip_prefix("unix:path=").unwrap();
        let socket = PathBuf::from(path.split(',').next().unwrap());
        let aside = socket.with_extension("aside");
        std::fs::rename(&socket, &aside).unwrap();
        Self { listener: UnixListener::bind(&socket).unwrap(), socket, aside }
    }

    /// The next connection made. It waits for its handshake until it is dropped, which fails it.
    fn next(&self) -> UnixStream {
        self.listener.accept().unwrap().0
    }

    /// Has each connection from here on reach the bus.
    fn end(self) {
        std::fs::rename(&self.aside, &self.socket).unwrap();
    }
}

/// A running component and the desktop around it.
struct Desk {
    rig: Rig,
    /// The portal's connection, what it reports, and the bind it was last asked for.
    portal: zbus::Connection,
    reports: mpsc::Receiver<Report>,
    bind: Bind,
    /// The tray's item, and its `NewIcon` signals.
    item: String,
    icons: Signals,
    /// What times the presses and the mutes, and the portal's signals with [`BASE`] added.
    clock: Arc<ManualClock>,
    run: JoinHandle<Result<(), ComponentError>>,
    effects: mpsc::Sender<Envelope<Effect>>,
    shutdown: watch::Sender<bool>,
    inputs: Inputs,
    /// What the core's queue took.
    taken: mpsc::Receiver<Input>,
    /// The core's mute, as its last snapshot numbered it.
    mute: MuteMark,
}

impl Desk {
    /// The component on `rig`'s bus, following the HUD's snapshots or not, once it has bound the
    /// mute hotkey and shown the tray, which a watcher takes.
    fn start(mut rig: Rig, follow_hud: bool) -> Self {
        let mut registrations = rig.watcher();
        Self::start_on(rig, follow_hud, |rig| rig.registered(&mut registrations).service)
    }

    /// As [`Self::start`], following the snapshots, on a desktop with no tray watcher: the item is
    /// on the bus under its name, which nothing is told.
    fn start_with_no_watcher(rig: Rig) -> Self {
        let named = owner_changes(rig.host(), Names::Namespace("org.kde"));
        let mut named = rig.runtime.block_on(named).unwrap();
        Self::start_on(rig, true, |rig| {
            let item = rig.runtime.block_on(named.next()).unwrap().name.to_string();
            assert!(item.starts_with(ITEM), "the tray's item, and no watcher: {item}");
            item
        })
    }

    /// The component on `rig`'s bus once it has bound the mute hotkey and `item` has found the
    /// tray's item.
    fn start_on(rig: Rig, follow_hud: bool, item: impl FnOnce(&Rig) -> String) -> Self {
        let portal = replaceable_portal(&rig, RequestNameFlags::empty());
        let config = ShellConfig { follow_hud, ..following(&rig.bus, DEFAULT_DEADLINE) };
        Self::start_with(rig, portal, config, |_effects| {}, item)
    }

    /// The component of `config`, muted from its first snapshot, whose first tray call fails
    /// before the item is on the bus: `held` holds its connection past the config's deadline, and
    /// otherwise the test closes it. The item a later try brings shows the mute, and a watcher
    /// has taken it, which holds it while it lives. The hotkey's first call fails too, and its next
    /// binds it.
    fn start_without_its_first_tray(
        rig: Rig,
        config: ShellConfig,
        held: bool,
    ) -> (Self, HeldWatcher) {
        let portal = replaceable_portal(&rig, RequestNameFlags::empty());
        let mut watcher = rig.held_watcher();
        let named = owner_changes(rig.host(), Names::Namespace("org.kde"));
        let mut named = rig.runtime.block_on(named).unwrap();
        // The session bus is there, as the thread's first call finds it.
        let connect = |buses: Buses| async move {
            let _session = buses.session().await?;
            Ok(())
        };
        config.bridge.as_ref().unwrap().call("session bus", DEFAULT_DEADLINE, connect).unwrap();
        let detour = Detour::new(&rig.bus);
        let (mut kept, mute) = (None, MuteMark { epoch: 1, answers: None });
        let meanwhile = |effects: &mpsc::Sender<Envelope<Effect>>| {
            let hotkeys = detour.next();
            // The effects channel holds one, so the third is sent once the component has taken
            // the second, after it handled the first.
            for _ in 0..3 {
                effects.blocking_send(numbered(MicState::Muted, mute)).unwrap();
            }
            drop(hotkeys);
            let trays = detour.next();
            detour.end();
            kept = held.then_some(trays);
        };
        let mut desk = Self::start_with(rig, portal, config, meanwhile, |rig| {
            let named = async { tokio::time::timeout(NO_ITEM, named.next()).await };
            let item = rig.runtime.block_on(named).expect("no later try brought the item");
            item.unwrap().name.to_string()
        });
        desk.mute = mute;
        let call = watcher.call(&desk.rig);
        let icon = TraySettings::default().muted_icon;
        assert_eq!(shown(&desk.rig, &desk.item), (icon, MUTED.to_owned()), "the mute as it is now");
        let (_revision, root) = desk.rig.layout(&desk.item, 0, -1);
        watcher.answer_then_click(&desk.rig, &call, &desk.item, root.children[0].id);
        assert_eq!(desk.asked(), muted(), "a choice sent after the watcher's answer");
        (desk, watcher)
    }

    /// The component of `config` with the hotkey's `portal`, once `meanwhile` has met its start,
    /// it has bound the mute hotkey and `item` has found the tray's item.
    fn start_with(
        rig: Rig,
        (portal, mut reports): (zbus::Connection, mpsc::Receiver<Report>),
        config: ShellConfig,
        meanwhile: impl FnOnce(&mpsc::Sender<Envelope<Effect>>),
        item: impl FnOnce(&Rig) -> String,
    ) -> Self {
        let clock = Arc::new(ManualClock::default());
        let shell = component_with_clock(&config, Arc::<ManualClock>::clone(&clock));
        // The component holds the bridge's last handle.
        drop(config);
        let (inputs, taken) = Inputs::refusing(0);
        let (effects, source) = mpsc::channel(1);
        let (shutdown, signal) = watch::channel(false);
        let run = shell.start(ComponentCtx {
            inputs: Box::new(inputs.clone()),
            effects: Box::new(Effects(source)),
            data_dir: PathBuf::from("data"),
            session: SessionId::from_parts(1, 1),
            shutdown: Box::new(Shutdown(signal)),
        });
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let run = eileen_stdx::thread::spawn_named("component-run", move || runtime.block_on(run));
        meanwhile(&effects);
        let bind = bind_of(&mut reports, 1);
        let item = item(&rig);
        let icons = rig.signals(&item, ITEM_PATH, ITEM, "NewIcon");
        let run = run.unwrap();
        Self {
            rig,
            portal,
            reports,
            bind,
            item,
            icons,
            clock,
            run,
            effects,
            shutdown,
            inputs,
            taken,
            mute: MuteMark::default(),
        }
    }

    /// The portal's time now.
    fn time(&self) -> u64 {
        BASE + self.clock.mono().0 / 1_000_000
    }

    /// Moves the clock by `ms`. The component must have taken every signal sent before.
    fn passes(&self, ms: u64) {
        self.clock.advance(Duration::from_millis(ms));
    }

    /// Sends the hotkey's `member` with the signal's own `time` in `session` from `sender`.
    fn sends(&self, sender: &zbus::Connection, session: &OwnedObjectPath, member: &str, time: u64) {
        let caller = &self.bind.caller;
        self.rig.runtime.block_on(press_at(sender, caller, member, session, HOTKEY, time));
    }

    /// Waits until the bus has passed on everything `sender` sent, so that what the portal sends
    /// from here on reaches the shell after it.
    fn reached(&self, sender: &zbus::Connection) {
        self.rig.runtime.block_on(round_trip(sender, Some(PORTAL)));
    }

    /// Presses the hotkey, held from here, its signal saying `time`, and answers what it asked.
    fn holds(&mut self, time: u64) -> Input {
        self.sends(&self.portal, &self.bind.session, "Activated", time);
        self.asked()
    }

    /// Lets the hotkey go.
    fn lets_go(&self) {
        self.sends(&self.portal, &self.bind.session, "Deactivated", self.time());
    }

    /// Presses the hotkey a millisecond on and lets it go, and answers what it asked of the core.
    fn presses(&mut self) -> Input {
        self.passes(1);
        let asked = self.holds(self.time());
        self.lets_go();
        asked
    }

    /// Presses the hotkey as [`Self::presses`] does, once the gap that a doubled press falls in is
    /// past.
    fn presses_anew(&mut self) -> Input {
        self.clock.advance(PRESS_GAP);
        self.presses()
    }

    /// Chooses the tray's mute item, and answers what it asked of the core.
    fn chooses_mute(&mut self) -> Input {
        let (_revision, root) = self.rig.layout(&self.item, 0, -1);
        self.rig.menu_event(&self.item, root.children[0].id, "clicked").unwrap();
        self.asked()
    }

    /// The next input the core's queue takes.
    fn asked(&mut self) -> Input {
        self.taken.blocking_recv().unwrap()
    }

    /// Has the core say its microphone is now `mic`, whose mute differs and so has the next
    /// number, and waits until the tray shows it.
    fn core_is(&mut self, mic: MicState) {
        self.mute.epoch += 1;
        self.effects.blocking_send(numbered(mic, self.mute)).unwrap();
        self.rig.runtime.block_on(self.icons.next()).unwrap();
    }

    /// Takes the tray's watcher off the bus, and returns once the shell has heard of it: the bus
    /// sent it the change before a choice of the mute item made after, which mutes.
    fn loses_the_watcher(&mut self) {
        let watchers = owner_changes(self.rig.host(), Names::Name(WATCHER));
        let mut watchers = self.rig.runtime.block_on(watchers).unwrap();
        self.rig.stop_watchers();
        let change = self.rig.runtime.block_on(watchers.next()).unwrap();
        assert_eq!(change.new, None, "the watcher's name has no owner");
        assert_eq!(self.chooses_mute(), muted(), "a choice made after the shell heard of it");
    }

    /// Shuts the component down: how it ended, how many inputs it offered, and those the queue
    /// took that the test did not ask for.
    fn end(mut self) -> (Result<(), ComponentError>, usize, Vec<Input>) {
        self.shutdown.send(true).unwrap();
        let outcome = self.run.join().unwrap();
        let more = std::iter::from_fn(|| self.taken.try_recv().ok()).collect();
        (outcome, self.inputs.count(), more)
    }
}

/// A portal that takes its name with `flag` too, and lets another take it: its connection and what
/// it reports.
fn replaceable_portal(
    rig: &Rig,
    flag: RequestNameFlags,
) -> (zbus::Connection, mpsc::Receiver<Report>) {
    let (fake, reports) = FakeShortcuts::new(Modes::GRANT);
    let flags = RequestNameFlags::ALLOW_REPLACEMENT.union(flag);
    (rig.runtime.block_on(serve_portal_with(&rig.bus, fake, flags)), reports)
}

#[test]
fn a_press_unmutes_a_core_shown_muted_and_a_forged_one_does_nothing() {
    let rig = Rig::new();
    // The test's streams drop inside the runtime's context, a panicking test's included.
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut desk = Desk::start(rig, true);
    assert_eq!(desk.presses(), muted(), "the microphone is on");
    desk.passes(100);
    assert_eq!(desk.presses(), muted(), "the core's mute is not shown yet");
    desk.core_is(MicState::Muted);
    desk.passes(100);
    // Any program on the session bus can send the shell signals that say what the portal's do,
    // and the portal serves other sessions. Taken for the hotkey's, either would ask to unmute.
    let theirs = OwnedObjectPath::try_from(format!("{PORTAL_PATH}/session/1_999/other")).unwrap();
    for member in ["Activated", "Deactivated"] {
        desk.sends(desk.rig.host(), &desk.bind.session, member, desk.time());
        desk.sends(&desk.portal, &theirs, member, desk.time());
    }
    desk.reached(desk.rig.host());
    assert_eq!(desk.chooses_mute(), muted(), "the next input is the tray's, so they asked nothing");
    desk.passes(1_000);
    assert_eq!(desk.presses(), unmute(0, 1), "the portal's press unmutes");
    desk.core_is(MicState::Listening);
    assert_eq!(desk.presses(), muted(), "the microphone is on, so the next press mutes again");
    let (outcome, offered, more) = desk.end();
    assert_eq!(outcome, Ok(()), "the component ends well");
    assert_eq!((offered, more), (5, vec![]), "nothing for the forged press or the other session's");
}

#[test]
fn a_press_never_unmutes_while_the_shell_cannot_tell_the_core_is_muted() {
    let rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    // No snapshot reaches the component: a HUD claims them.
    let mut desk = Desk::start(rig, false);
    for press in ["first", "second", "third"] {
        assert_eq!(desk.presses(), muted(), "the {press} press");
        desk.passes(3_000);
    }
    let (outcome, offered, more) = desk.end();
    assert_eq!((outcome, offered, more), (Ok(()), 3, vec![]), "and nothing else");
}

#[test]
fn a_press_within_a_second_of_a_mute_no_press_asked_for_only_mutes_and_the_next_unmutes() {
    let rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut desk = Desk::start(rig, true);
    assert_eq!(desk.presses(), muted(), "the session's first press");
    desk.core_is(MicState::Muted);
    assert_eq!(desk.presses_anew(), unmute(0, 1), "the user's own mute leaves no doubt");
    desk.core_is(MicState::Listening);
    // Any program on the session bus can choose the item.
    assert_eq!(desk.chooses_mute(), muted(), "the tray's item mutes");
    desk.core_is(MicState::Muted);
    desk.passes(999);
    assert_eq!(desk.presses(), muted(), "a second after: the user may have meant to mute too");
    assert_eq!(desk.presses_anew(), unmute(1, 3), "again, so they mean it");
    desk.core_is(MicState::Listening);
    // The core mutes with no press and no choice, as when the user says so.
    desk.passes(3_000);
    desk.core_is(MicState::Muted);
    desk.passes(999);
    assert_eq!(desk.presses(), muted(), "a second after the spoken mute");
    assert_eq!(desk.presses_anew(), unmute(2, 5), "again");
    desk.core_is(MicState::Listening);
    assert_eq!(desk.chooses_mute(), muted(), "the item mutes again");
    desk.core_is(MicState::Muted);
    desk.passes(1_000);
    assert_eq!(desk.presses(), unmute(3, 7), "over a second after");
    let (outcome, offered, more) = desk.end();
    assert_eq!((outcome, offered, more), (Ok(()), 9, vec![]), "and nothing else");
}

#[test]
fn a_doubled_press_only_mutes_though_the_tray_shows_the_first_ones_mute() {
    let rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut desk = Desk::start(rig, true);
    assert_eq!(desk.presses(), muted(), "the session's first press");
    desk.core_is(MicState::Muted);
    assert_eq!(desk.presses_anew(), unmute(0, 1), "the user unmutes");
    desk.core_is(MicState::Listening);
    desk.passes(3_000);
    assert_eq!(desk.presses(), muted(), "the user mutes");
    desk.core_is(MicState::Muted);
    desk.passes(19);
    assert_eq!(desk.presses(), muted(), "20 ms after, as a key that bounces");
    desk.passes(599);
    assert_eq!(desk.presses(), muted(), "600 ms after that, as a hand that slips");
    assert_eq!(desk.presses_anew(), unmute(1, 3), "past the gap: a press of its own");
    let (outcome, offered, more) = desk.end();
    assert_eq!((outcome, offered, more), (Ok(()), 6, vec![]), "and nothing else");
}

#[test]
fn a_replayed_late_or_repeated_press_only_mutes() {
    let rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut desk = Desk::start(rig, true);
    let first = desk.time();
    assert_eq!(desk.holds(first), muted(), "the user mutes, and keeps the key down");
    desk.core_is(MicState::Muted);
    // GNOME's first repeat, after the longest delay its Settings offer.
    desk.passes(2_000);
    let repeat = desk.time();
    assert_eq!(desk.holds(repeat), muted(), "a repeat, as far as the shell knows");
    desk.lets_go();
    desk.passes(5_000);
    assert_eq!(desk.holds(first), muted(), "a signal heard before");
    desk.lets_go();
    assert_eq!(desk.holds(repeat), muted(), "and the one that came after it");
    desk.lets_go();
    assert_eq!(desk.holds(desk.time() - 1_001), muted(), "read over a second after it was made");
    desk.lets_go();
    assert_eq!(desk.presses(), unmute(0, 1), "a new press, made just now");
    let (outcome, offered, more) = desk.end();
    assert_eq!((outcome, offered, more), (Ok(()), 6, vec![]), "and nothing else");
}

#[test]
fn a_new_sessions_first_press_only_mutes_and_a_closed_sessions_asks_nothing() {
    let rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut desk = Desk::start(rig, true);
    assert_eq!(desk.presses(), muted(), "the first session's first press");
    desk.core_is(MicState::Muted);
    desk.passes(3_000);
    // `xdg-desktop-portal --replace`: the holder binds the hotkey in a session of the next one's.
    let (next, reports) = replaceable_portal(&desk.rig, RequestNameFlags::REPLACE_EXISTING);
    desk.reports = reports;
    let bind = bind_of(&mut desk.reports, 1);
    let old = (std::mem::replace(&mut desk.portal, next), std::mem::replace(&mut desk.bind, bind));
    let (old_portal, old_bind) = &old;
    for member in ["Activated", "Deactivated"] {
        desk.sends(old_portal, &old_bind.session, member, desk.time());
        desk.sends(old_portal, &desk.bind.session, member, desk.time());
    }
    desk.reached(old_portal);
    assert_eq!(desk.presses(), muted(), "the key may be held since before the session");
    assert_eq!(desk.presses_anew(), unmute(0, 1), "the new session's second press");
    desk.core_is(MicState::Listening);
    assert_eq!(desk.presses(), muted(), "muted again");
    desk.core_is(MicState::Muted);
    desk.passes(3_000);
    let end = end_session(&desk.portal, &desk.bind.caller, &desk.bind.session);
    desk.rig.runtime.block_on(end);
    desk.sends(&desk.portal, &desk.bind.session, "Activated", desk.time());
    assert_eq!(desk.chooses_mute(), muted(), "the tray's choice alone: the session has closed");
    let (outcome, offered, more) = desk.end();
    assert_eq!((outcome, offered, more), (Ok(()), 5, vec![]), "and nothing else");
}

/// The core keeps the last number it took, so a press of a new session's that used it again would
/// pass for one answered already.
#[test]
fn a_press_number_is_never_used_again_after_the_portal_restarts() {
    let rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut desk = Desk::start(rig, true);
    assert_eq!(desk.presses(), muted(), "the first session's first press");
    desk.core_is(MicState::Muted);
    assert_eq!(desk.presses_anew(), unmute(0, 1), "its second, the first with a number");
    desk.core_is(MicState::Listening);
    let (next, reports) = replaceable_portal(&desk.rig, RequestNameFlags::REPLACE_EXISTING);
    desk.reports = reports;
    desk.bind = bind_of(&mut desk.reports, 1);
    let _old = std::mem::replace(&mut desk.portal, next);
    assert_eq!(desk.presses(), muted(), "the new session's first press");
    desk.core_is(MicState::Muted);
    assert_eq!(desk.presses_anew(), unmute(1, 3), "its second goes on from the old session's");
    // As when another shell had made presses before this one started.
    desk.mute.answers = Some(PressId(40));
    desk.core_is(MicState::Listening);
    assert_eq!(desk.presses_anew(), muted(), "the user mutes");
    desk.core_is(MicState::Muted);
    assert_eq!(desk.presses_anew(), unmute(41, 5), "above every press the core answered");
    let (outcome, offered, more) = desk.end();
    assert_eq!((outcome, offered, more), (Ok(()), 6, vec![]), "and nothing else");
}

#[test]
fn with_no_watcher_to_show_the_tray_a_press_only_mutes() {
    let rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut desk = Desk::start_with_no_watcher(rig);
    assert_eq!(desk.presses(), muted(), "the session's first press");
    for mute in ["the press's own", "a spoken one"] {
        desk.core_is(MicState::Muted);
        desk.passes(3_000);
        assert_eq!(desk.presses(), muted(), "3 s after {mute}, which no tray shows");
        desk.core_is(MicState::Listening);
    }
    let (outcome, offered, more) = desk.end();
    assert_eq!((outcome, offered, more), (Ok(()), 3, vec![]), "and nothing else");
}

#[test]
fn from_the_watchers_going_until_another_has_the_tray_a_press_only_mutes() {
    let rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut desk = Desk::start(rig, true);
    assert_eq!(desk.presses(), muted(), "the session's first press");
    desk.core_is(MicState::Muted);
    desk.loses_the_watcher();
    desk.passes(3_000);
    assert_eq!(desk.presses(), muted(), "no tray shows the mute any more");
    // One comes back during the same mute, which no new snapshot repeats.
    let mut watcher = desk.rig.held_watcher();
    let call = watcher.call(&desk.rig);
    desk.passes(3_000);
    assert_eq!(desk.presses(), muted(), "it is asked, and has not taken the item yet");
    let (_revision, root) = desk.rig.layout(&desk.item, 0, -1);
    watcher.answer_then_click(&desk.rig, &call, &desk.item, root.children[0].id);
    assert_eq!(desk.asked(), muted(), "a choice sent after the watcher's answer");
    desk.passes(1_000);
    assert_eq!(desk.presses(), unmute(0, 1), "over a second after the tray shows the mute again");
    let (outcome, offered, more) = desk.end();
    assert_eq!((outcome, offered, more), (Ok(()), 6, vec![]), "and nothing else");
}

#[test]
fn a_watcher_that_takes_the_item_after_an_unmute_shows_no_mute() {
    let rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut desk = Desk::start(rig, true);
    assert_eq!(desk.presses(), muted(), "the session's first press");
    desk.core_is(MicState::Muted);
    assert_eq!(desk.presses_anew(), unmute(0, 1), "the user unmutes");
    desk.core_is(MicState::Listening);
    desk.loses_the_watcher();
    let mut watcher = desk.rig.held_watcher();
    let call = watcher.call(&desk.rig);
    let (_revision, root) = desk.rig.layout(&desk.item, 0, -1);
    watcher.answer_then_click(&desk.rig, &call, &desk.item, root.children[0].id);
    assert_eq!(desk.asked(), muted(), "a choice sent after the watcher's answer");
    desk.passes(3_000);
    assert_eq!(desk.presses(), muted(), "the tray shows the microphone on");
    let (outcome, offered, more) = desk.end();
    assert_eq!((outcome, offered, more), (Ok(()), 5, vec![]), "and nothing else");
}

/// As at a loaded sign-in, with `eileen run --muted`: no snapshot changes the mute, so nothing but
/// the wait has the tray asked for again.
#[test]
fn a_tray_whose_first_call_failed_is_shown_after_the_first_wait_and_a_press_then_unmutes() {
    let rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let config = ShellConfig {
        hotkey_retry_after: vec![SOON],
        tray_retry_after: vec![SOON, NEVER],
        ..following(&rig.bus, DEFAULT_DEADLINE)
    };
    let (mut desk, _watcher) = Desk::start_without_its_first_tray(rig, config, false);
    assert_eq!(desk.presses(), muted(), "the session's first press");
    assert_eq!(desk.presses_anew(), unmute(0, 1), "over 600 ms after, and the tray shows the mute");
    let (outcome, offered, more) = desk.end();
    assert_eq!((outcome, offered, more), (Ok(()), 3, vec![]), "and nothing else");
}

/// The call's job may still be held in its connect when its caller gives up at the deadline.
#[test]
fn a_tray_whose_first_call_passed_its_deadline_is_shown_after_a_wait() {
    let rig = Rig::new();
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    // As many waits as a loaded machine needs to answer within the deadline.
    let waits = vec![SOON; 1_000];
    let config = ShellConfig {
        hotkey_retry_after: waits.clone(),
        tray_retry_after: waits,
        ..following(&rig.bus, BOUND)
    };
    let (desk, _watcher) = Desk::start_without_its_first_tray(rig, config, true);
    let (outcome, offered, more) = desk.end();
    assert_eq!((outcome, offered, more), (Ok(()), 1, vec![]), "the choice's mute alone");
}
