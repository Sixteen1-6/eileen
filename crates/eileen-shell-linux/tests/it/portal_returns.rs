//! The mute hotkey when its portal crashes, restarts or starts late: the shortcuts holder behind
//! `LinuxShell`, and the shell component as `eileen run` starts it, against the `GlobalShortcuts`
//! portal fakes of `shortcuts`, which leave the bus in the middle of a call as a portal that
//! crashes does. Each time the set must be bound on the next portal with no call from the caller:
//! after a session left without a reply or without its `Response`, after a portal that came and
//! went in `Register` or in the bind, after one the bus starts for the holder's own call, after one
//! that comes once every wait has passed, and, for the component, after a first call that failed or
//! that the portal answered too late. The guards: a portal that dies at every session, or after
//! every bind, is opened once more than there are waits, and so is one whose backend goes after
//! every bind, unless a session lasted; one that refuses a session is not asked again; and a stop
//! during a wait ends the component at once.
//!
//! The waits are real time, since the holder runs on the bridge's thread and beside a real bus
//! daemon: milliseconds where the test lets one pass, and an hour where it must not.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::time::Duration;

use eileen_dbus_linux::testing::{PrivateBus, round_trip};
use eileen_dbus_linux::{
    Bridge, Buses, DEFAULT_DEADLINE, Names, OwnerChanges, name_owner, owner_changes,
};
use eileen_platform::{Deadline, ShellHost};
use eileen_shell_linux::{
    COMPONENT_STOP_WAIT, DbusError, LinuxShell, LinuxShellEvent, LinuxShellSettings, ShellConfig,
};
use rustix::fs::{CWD, Mode as Permissions, mkfifoat};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use zbus::fdo::RequestNameFlags;

use crate::autostart::Scratch;
use crate::keep_awake::left;
use crate::shell_component::{BOUND, Running, config_on, desktop_on, muted};
use crate::shell_host::{Fakes, settings};
use crate::shell_shortcuts::{GNOME_BACKEND, answer_of, bind_of, events_sink, ids, key};
use crate::shortcuts::{Bind, FakeShortcuts, Leaves, Mode, Modes, PORTAL, PORTAL_PATH, Report};

/// A wait the test lets pass.
const SOON: Duration = Duration::from_millis(10);
/// A wait the test lets pass and measures.
const WHILE: Duration = Duration::from_millis(300);
/// A wait no test reaches.
const NEVER: Duration = Duration::from_secs(3_600);
/// The deadline of a session whose `Response` never comes, which passes in real time: the calls
/// before it, which are answered in milliseconds, have it too, on a loaded machine as well.
const UNANSWERED: Deadline = Deadline::after(Duration::from_secs(2));

/// A portal that dies in the `CreateSession` after `answered` others.
const fn dies_after(answered: usize) -> Modes {
    Modes { leaves: Leaves::AtCreate(answered), ..Modes::GRANT }
}

/// A shell whose mute hotkey a first portal has bound, and the bus it all runs on. The fields
/// drop in order, the bus last.
struct Rig {
    shell: LinuxShell,
    bridge: Bridge,
    events: mpsc::Receiver<LinuxShellEvent>,
    first: zbus::Connection,
    /// What the first portal reports after its first bind.
    reports: mpsc::Receiver<Report>,
    /// The first portal's first bind.
    bind: Bind,
    observer: zbus::Connection,
    fakes: Fakes,
    bus: PrivateBus,
}

impl Rig {
    /// The hotkey bound on `bus` by a portal of `modes`, for a holder that waits `waits` before
    /// each session it opens by itself.
    fn new(bus: PrivateBus, modes: Modes, deadline: Deadline, waits: &[Duration]) -> Self {
        let mut fakes = Fakes::new();
        let (fake, mut reports) = FakeShortcuts::new(modes);
        // Replaced, it does not wait to have the name back, as a portal that exits does not.
        let flags = RequestNameFlags::ALLOW_REPLACEMENT | RequestNameFlags::DO_NOT_QUEUE;
        let first = fakes.shortcuts_with(&bus, fake, flags);
        let (sink, mut events) = events_sink();
        let settings =
            LinuxShellSettings { portal_retry_after: waits.to_vec(), ..settings(deadline, None) };
        let bridge = Bridge::on_private_bus(&bus).unwrap();
        let shell = LinuxShell::new(bridge.clone(), settings).with_events(sink);
        shell.register_hotkey("ctrl+alt+m", 1).unwrap();
        let bind = bind_of(&mut reports, 1);
        assert!(matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)), "bound");
        let observer = fakes.runtime.block_on(bus.connect());
        Self { shell, bridge, events, first, reports, bind, observer, fakes, bus }
    }

    /// The next portal on the bus, answering as `modes` say, and what it reports.
    fn portal(&mut self, modes: Modes) -> (zbus::Connection, mpsc::Receiver<Report>) {
        let (fake, reports) = FakeShortcuts::new(modes);
        (self.fakes.shortcuts(&self.bus, fake), reports)
    }

    /// GNOME's backend comes and goes, so the holder closes its session and asks the first
    /// portal, which is still there, for another.
    fn restart_backend(&mut self) {
        let backend = self.fakes.owner(&self.bus, GNOME_BACKEND, RequestNameFlags::empty());
        let released = self.fakes.runtime.block_on(backend.release_name(GNOME_BACKEND)).unwrap();
        assert!(released, "the backend has left the bus");
    }

    /// The first portal crashes, as [`Self::crash`] has one do.
    fn crash_first(&mut self) {
        self.crash(self.first.clone());
    }

    /// `portal` crashes, and the sink hears that the shortcuts are off.
    fn crash(&mut self, portal: zbus::Connection) {
        self.fakes.runtime.block_on(portal.close()).unwrap();
        self.assert_off();
    }

    /// The sink hears next that the shortcuts are off, for a portal that is not there.
    fn assert_off(&mut self) {
        assert_eq!(self.refusal(), DbusError::Unavailable { what: "GlobalShortcuts session" });
    }

    /// Nothing asks the portal that reports to `reports` for a session, the holder having taken
    /// all the bus had sent it.
    fn assert_not_asked(&self, reports: &mut mpsc::Receiver<Report>) {
        self.settle();
        self.fakes.runtime.block_on(round_trip(&self.observer, Some(PORTAL)));
        assert_eq!(
            reports.try_recv(),
            Err(mpsc::error::TryRecvError::Empty),
            "the holder has given up"
        );
    }

    /// Why the sink hears next that the shortcuts are off.
    fn refusal(&mut self) -> DbusError {
        let answer = answer_of(&mut self.events);
        let LinuxShellEvent::ShortcutsRefused(error) = answer else {
            panic!("not a refusal: {answer:?}")
        };
        error
    }

    /// The owner changes of `name` from now on.
    fn owners(&self, name: &str) -> OwnerChanges {
        self.fakes.runtime.block_on(owner_changes(&self.observer, Names::Name(name))).unwrap()
    }

    /// Lets the holder take what the bus has sent it, and what comes of that, and checks that it
    /// has not ended: a job on the bridge's thread, the holder's own, asks the bus several times
    /// who owns the holder's connection.
    fn settle(&self) {
        let holder = self.bind.caller.clone();
        let ask = |buses: Buses| async move {
            let session = buses.session().await?;
            let mut owner = None;
            for _ in 0..20 {
                owner = name_owner(&session, &holder).await?;
            }
            Ok(owner)
        };
        let owner = self.bridge.call("the holder's owner", DEFAULT_DEADLINE, ask).unwrap();
        assert!(owner.is_some(), "the holder has ended, and with it every shortcut");
    }

    /// The set is bound on `portal`, which reports to `reports`: the same shortcuts, asked for by
    /// the same holder, whose press reaches the sink.
    fn assert_bound_on(&mut self, portal: &zbus::Connection, reports: &mut mpsc::Receiver<Report>) {
        let again = bind_of(reports, 1);
        assert_eq!(again.shortcuts, self.bind.shortcuts, "the same set, with no call for it");
        assert_eq!(again.caller, self.bind.caller, "by the same holder");
        let answer = answer_of(&mut self.events);
        assert!(matches!(answer, LinuxShellEvent::ShortcutsBound(_)), "bound again: {answer:?}");
        key(&self.fakes, portal, &again, "Activated", "hotkey-1");
        let press = self.events.blocking_recv();
        let first = LinuxShellEvent::Hotkey { id: 1, made: None };
        assert_eq!(press, Some(first), "and it works, its first press not one that may unmute");
    }
}

/// The program an activating bus starts for the portal's name: it says so, and ends well, which
/// leaves the call that started it waiting for whoever takes the name next.
pub(super) struct Starts {
    said: BufReader<File>,
    _folder: Scratch,
}

impl Starts {
    /// The program, and a bus that starts it; `test` names its folder.
    fn new(test: &str) -> (Self, PrivateBus) {
        Self::exiting(test, 0)
    }

    /// The program ending with `code`: with one other than 0 the bus answers the call that no
    /// portal could be started.
    pub(super) fn exiting(test: &str, code: u8) -> (Self, PrivateBus) {
        let folder = Scratch::new(test);
        let path = folder.autostart();
        mkfifoat(CWD, &path, Permissions::RUSR | Permissions::WUSR).unwrap();
        // Open for writing too, so that the program never waits for a reader, nor the test's
        // reads see an end.
        let said = File::options().read(true).write(true).open(&path).unwrap();
        let command = format!("/bin/sh -c \"echo started > '{}'; exit {code}\"", path.display());
        let bus = PrivateBus::start_activating(PORTAL, &command);
        (Self { said: BufReader::new(said), _folder: folder }, bus)
    }

    /// Waits until the bus has started the program once more.
    pub(super) fn next(&mut self) {
        let mut line = String::new();
        self.said.read_line(&mut line).unwrap();
        assert_eq!(line, "started\n");
    }
}

#[test]
fn a_portal_that_dies_before_it_replies_to_the_next_session_leaves_the_set_to_its_successor() {
    let mut rig = Rig::new(PrivateBus::start(), dies_after(1), DEFAULT_DEADLINE, &[NEVER]);
    rig.restart_backend();
    let unanswered = DbusError::DeadlineExceeded { call: "GlobalShortcuts session" };
    assert_eq!(rig.refusal(), unanswered, "the bus's NoReply: the shortcuts are off");
    rig.settle();
    let (portal, mut reports) = rig.portal(Modes::GRANT);
    rig.assert_bound_on(&portal, &mut reports);
}

#[test]
fn a_portal_that_dies_without_the_sessions_response_leaves_the_set_to_its_successor() {
    let modes = Modes { leaves: Leaves::AfterCreate(1), ..Modes::GRANT };
    let mut rig = Rig::new(PrivateBus::start(), modes, UNANSWERED, &[NEVER]);
    let mut owners = rig.owners(PORTAL);
    rig.restart_backend();
    assert!(rig.fakes.runtime.block_on(left(&mut owners)), "the portal has left the bus");
    // It comes while the holder still waits for the first one's `Response`.
    let (portal, mut reports) = rig.portal(Modes::GRANT);
    let unanswered = DbusError::DeadlineExceeded { call: "portal response" };
    assert_eq!(rig.refusal(), unanswered, "the shortcuts are off once the wait has passed");
    rig.settle();
    rig.assert_bound_on(&portal, &mut reports);
}

#[test]
fn a_portal_that_comes_and_dies_as_the_app_registers_leaves_the_set_to_the_next() {
    let mut rig = Rig::new(PrivateBus::start(), Modes::GRANT, DEFAULT_DEADLINE, &[NEVER]);
    rig.crash_first();
    let mut owners = rig.owners(PORTAL);
    let (_second, _reports) = rig.portal(Modes { leaves: Leaves::AtRegister, ..Modes::GRANT });
    let gone = rig.fakes.runtime.block_on(async {
        // It comes, and then it goes.
        owners.next().await.is_some_and(|change| change.new.is_some()) && left(&mut owners).await
    });
    assert!(gone, "the second portal left as the holder registered the app");
    rig.settle();
    let (portal, mut reports) = rig.portal(Modes::GRANT);
    rig.assert_bound_on(&portal, &mut reports);
}

#[test]
fn a_portal_replaced_by_one_that_dies_as_the_app_registers_leaves_the_set_to_the_next() {
    let mut rig = Rig::new(PrivateBus::start(), Modes::GRANT, DEFAULT_DEADLINE, &[NEVER]);
    let (fake, _reports) = FakeShortcuts::new(Modes { leaves: Leaves::AtRegister, ..Modes::GRANT });
    let _second = rig.fakes.shortcuts_with(&rig.bus, fake, RequestNameFlags::REPLACE_EXISTING);
    let gone = DbusError::Unavailable { what: "GlobalShortcuts session" };
    assert_eq!(rig.refusal(), gone, "neither is there: the shortcuts are off");
    rig.settle();
    let (portal, mut reports) = rig.portal(Modes::GRANT);
    rig.assert_bound_on(&portal, &mut reports);
}

#[test]
fn a_portal_that_crashes_is_started_again_by_the_holders_own_call() {
    let (mut starts, bus) = Starts::new("portal-crash");
    let mut rig = Rig::new(bus, Modes::GRANT, DEFAULT_DEADLINE, &[SOON]);
    rig.crash_first();
    // Nothing but the holder calls the portal's name.
    starts.next();
    let (portal, mut reports) = rig.portal(Modes::GRANT);
    rig.assert_bound_on(&portal, &mut reports);
}

/// The bus starts a portal for each of the holder's calls, and each dies at `CreateSession`, as
/// one with a fault there would: without a limit the holder would crash it for ever, and with it
/// every other app's use of the portal. Each comes and goes while the holder's open waits, which
/// must not count as a new portal to open on before the next wait has passed.
#[test]
fn a_portal_that_dies_at_every_session_is_opened_once_more_than_there_are_waits() {
    let (mut starts, bus) = Starts::new("portal-crash-loop");
    let mut rig = Rig::new(bus, Modes::GRANT, DEFAULT_DEADLINE, &[SOON, WHILE]);
    rig.crash_first();
    let mut started = Vec::new();
    for _ in 0..3 {
        let mut owners = rig.owners(PORTAL);
        starts.next();
        started.push(Instant::now());
        let (_dying, _reports) = rig.portal(dies_after(0));
        rig.fakes.runtime.block_on(async { while !left(&mut owners).await {} });
    }
    let waited = started[2] - started[1];
    assert!(waited >= WHILE, "the third open came {waited:?} after the second, not {WHILE:?}");
    // Some other app's call has the portal started, a sound one now.
    let (portal, mut reports) = rig.portal(Modes::GRANT);
    rig.assert_not_asked(&mut reports);
    rig.shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let bind = bind_of(&mut reports, 2);
    assert_eq!(ids(&bind), ["hotkey-1", "hotkey-2"], "a call opens one, and binds the whole set");
    // The call starts the waits over.
    assert!(matches!(answer_of(&mut rig.events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    rig.fakes.runtime.block_on(portal.close()).unwrap();
    starts.next();
}

/// The bus tells the holder both that the portal has gone and that the bind has no answer, and
/// the holder may take either first, so the case comes often enough to meet both orders.
#[test]
fn a_portal_that_dies_as_it_binds_leaves_the_set_to_its_successor() {
    let mut rig = Rig::new(PrivateBus::start(), Modes::GRANT, DEFAULT_DEADLINE, &[NEVER; 40]);
    rig.crash_first();
    for _ in 0..40 {
        let (_dying, mut reports) = rig.portal(Modes { leaves: Leaves::AtBind, ..Modes::GRANT });
        let bind = bind_of(&mut reports, 1);
        assert_eq!(bind.shortcuts, rig.bind.shortcuts, "each successor is asked for the set");
        rig.assert_off();
    }
    let (portal, mut reports) = rig.portal(Modes::GRANT);
    rig.assert_bound_on(&portal, &mut reports);
}

/// A portal that dies just after each bind it answers, as one with a fault in what a bind leaves
/// behind would. The first two opens are the holder's own, and the third is on a portal another
/// app's call had started.
#[test]
fn a_portal_that_dies_after_every_bind_is_opened_once_more_than_there_are_waits() {
    let (mut starts, bus) = Starts::new("portal-bind-loop");
    let mut rig = Rig::new(bus, Modes::GRANT, DEFAULT_DEADLINE, &[SOON, NEVER]);
    rig.crash_first();
    for own in [true, true, false] {
        if own {
            starts.next();
        }
        let (dying, mut reports) = rig.portal(Modes::GRANT);
        rig.assert_bound_on(&dying, &mut reports);
        rig.crash(dying);
    }
    let (_portal, mut reports) = rig.portal(Modes::GRANT);
    rig.assert_not_asked(&mut reports);
}

/// Each portal is replaced in place just after its bind. With one wait two of them are opened on,
/// and a call for a shortcut starts the count over.
#[test]
fn a_portal_replaced_after_every_bind_is_opened_on_no_more_than_one_that_dies() {
    let mut rig = Rig::new(PrivateBus::start(), Modes::GRANT, DEFAULT_DEADLINE, &[NEVER]);
    let replaced = |rig: &mut Rig| {
        let (fake, reports) = FakeShortcuts::new(Modes::GRANT);
        let flags = RequestNameFlags::ALLOW_REPLACEMENT
            | RequestNameFlags::REPLACE_EXISTING
            | RequestNameFlags::DO_NOT_QUEUE;
        (rig.fakes.shortcuts_with(&rig.bus, fake, flags), reports)
    };
    let (_second, mut reports) = replaced(&mut rig);
    bind_of(&mut reports, 1);
    assert!(matches!(answer_of(&mut rig.events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    let (_third, mut reports) = replaced(&mut rig);
    bind_of(&mut reports, 1);
    assert!(matches!(answer_of(&mut rig.events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    rig.shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    bind_of(&mut reports, 2);
    assert!(matches!(answer_of(&mut rig.events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    let (_fourth, mut reports) = replaced(&mut rig);
    bind_of(&mut reports, 2);
    assert!(matches!(answer_of(&mut rig.events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    let (_fifth, mut reports) = replaced(&mut rig);
    rig.assert_off();
    rig.assert_not_asked(&mut reports);
}

#[test]
fn a_portal_whose_sessions_last_is_opened_on_however_often_it_restarts() {
    let mut rig = Rig::new(PrivateBus::start(), Modes::GRANT, DEFAULT_DEADLINE, &[SOON]);
    rig.crash_first();
    for _ in 0..4 {
        let (portal, mut reports) = rig.portal(Modes::GRANT);
        rig.assert_bound_on(&portal, &mut reports);
        let bound = Instant::now();
        while bound.elapsed() < SOON {
            rig.fakes.runtime.block_on(round_trip(&rig.observer, None));
        }
        rig.crash(portal);
    }
}

/// The portal stays, and its backend goes after each bind: the first time the holder binds again
/// at once, the second after the first wait, and the third only when a call asks.
#[test]
fn a_backend_that_goes_after_every_bind_has_its_next_sessions_wait() {
    let mut rig = Rig::new(PrivateBus::start(), Modes::GRANT, DEFAULT_DEADLINE, &[SOON, NEVER]);
    for at_once in [true, false] {
        rig.restart_backend();
        if !at_once {
            rig.assert_off();
        }
        let again = bind_of(&mut rig.reports, 1);
        assert_eq!(again.shortcuts, rig.bind.shortcuts, "the same set");
        let answer = answer_of(&mut rig.events);
        assert!(matches!(answer, LinuxShellEvent::ShortcutsBound(_)), "bound again: {answer:?}");
    }
    rig.restart_backend();
    rig.assert_off();
    rig.settle();
    rig.fakes.runtime.block_on(round_trip(&rig.observer, Some(PORTAL)));
    let asked = std::iter::from_fn(|| rig.reports.try_recv().ok());
    let sessions = asked.filter(|report| matches!(report, Report::Created(_))).count();
    assert_eq!(sessions, 0, "no session before the next wait has passed");
    rig.shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let bind = bind_of(&mut rig.reports, 2);
    assert_eq!(ids(&bind), ["hotkey-1", "hotkey-2"], "a call opens one, and binds the whole set");
}

/// No portal can be started while the waits pass, so none of the holder's opens meets one, which
/// must not count against a portal that comes in the end.
#[test]
fn a_portal_that_comes_after_the_last_wait_still_gets_the_set() {
    let (mut starts, bus) = Starts::exiting("portal-late", 1);
    let mut rig = Rig::new(bus, Modes::GRANT, DEFAULT_DEADLINE, &[SOON, SOON]);
    rig.crash_first();
    // Each of the three opens makes two calls, `Register` and `CreateSession`.
    for _ in 0..6 {
        starts.next();
    }
    // Answered once the program the last call started has ended, so after the holder is.
    let last = rig.observer.call_method(Some(PORTAL), PORTAL_PATH, None::<&str>, "Ask", &());
    assert!(rig.fakes.runtime.block_on(last).is_err(), "no portal can be started");
    rig.settle();
    let (portal, mut reports) = rig.portal(Modes::GRANT);
    rig.assert_bound_on(&portal, &mut reports);
}

#[test]
fn a_portal_that_refuses_the_session_is_not_asked_again() {
    let mut rig = Rig::new(PrivateBus::start(), Modes::GRANT, DEFAULT_DEADLINE, &[NEVER]);
    let mut holder = rig.owners(&rig.bind.caller);
    rig.crash_first();
    let (_portal, mut reports) = rig.portal(Modes { create: Mode::Code(2), ..Modes::GRANT });
    let refused =
        DbusError::Refused { what: "GlobalShortcuts session", reason: "refused or cancelled" };
    assert_eq!(rig.refusal(), refused, "the next portal says no");
    let ended = rig.fakes.runtime.block_on(left(&mut holder));
    assert!(ended, "so the holder ends, and its connection leaves the bus");
    let asked = std::iter::from_fn(|| reports.try_recv().ok());
    let sessions = asked.filter(|report| matches!(report, Report::Created(_))).count();
    assert_eq!(sessions, 1, "having asked it once");
}

/// A component's config on `bus`, whose hotkey is tried again after each of `waits`.
pub(super) fn retrying(bus: &PrivateBus, deadline: Deadline, waits: Vec<Duration>) -> ShellConfig {
    ShellConfig { hotkey_retry_after: waits, ..config_on(bus, deadline) }
}

/// The mute hotkey is bound on `portal`, and its press mutes.
fn assert_mutes(
    fakes: &Fakes,
    portal: &zbus::Connection,
    reports: &mut mpsc::Receiver<Report>,
    running: &mut Running,
) {
    let bind = bind_of(reports, 1);
    assert_eq!(ids(&bind), ["hotkey-1"], "the mute hotkey, asked for again");
    key(fakes, portal, &bind, "Activated", "hotkey-1");
    assert_eq!(running.taken.blocking_recv(), Some(muted()), "and its press mutes");
}

#[test]
fn a_session_answered_after_the_components_deadline_still_has_the_mute_hotkey_bound() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let (ready, open) = watch::channel(false);
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake.held_until(open));
    let mut running = Running::start(retrying(&bus, BOUND, vec![SOON; 1_000]), 0);
    // Shown once the thread is free again: the first call has passed its deadline.
    running.toast(&mut asked);
    ready.send(true).unwrap();
    assert_mutes(&fakes, &portal, &mut reports, &mut running);
    assert_eq!(running.end().0, Ok(()), "a late portal fails nothing");
}

#[test]
fn a_portal_that_starts_after_the_components_first_call_still_has_the_mute_hotkey_bound() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let mut running = Running::start(retrying(&bus, DEFAULT_DEADLINE, vec![SOON; 1_000]), 0);
    // Shown once the thread is free again: the first call has found no portal.
    running.toast(&mut asked);
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    assert_mutes(&fakes, &portal, &mut reports, &mut running);
    assert_eq!(running.end().0, Ok(()), "a late portal fails nothing");
}

#[test]
fn a_stop_while_the_mute_hotkey_waits_for_its_next_try_ends_the_component_at_once() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let running = Running::start(retrying(&bus, DEFAULT_DEADLINE, vec![NEVER]), 0);
    running.toast(&mut asked);
    let shut_down = Instant::now();
    let (outcome, ..) = running.end();
    let ending = shut_down.elapsed();
    assert_eq!(outcome, Ok(()), "a hotkey never bound fails nothing");
    assert!(ending < COMPONENT_STOP_WAIT, "the thread was free to end: {ending:?}");
}
