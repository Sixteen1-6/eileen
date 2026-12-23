//! `watch_input`'s physical activity on Linux: `LinuxShell` through a bridge on the private bus,
//! against fakes of GNOME's idle monitor, `org.gnome.Mutter.IdleMonitor`, and of the
//! `GlobalShortcuts` portal for the dictation key, with `shell_host`'s fakes, settings and shells.
//! A key press orders only what the follower has sent: activity comes on its own connection, edges
//! on the shortcuts holder's, and the fake reports a watch added before it replies. So a test first
//! waits for a firing's activity, or for the watch or refusals the follower sends after it, and
//! the next edge shows no other came. The fake's items are `pub(super)` for the `ShellHost` suite.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use eileen_contracts::core_io::KeyEdge;
use eileen_dbus_linux::DEFAULT_DEADLINE;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_platform::{ShellHost, ShellInputEvent, Subscription, VirtualKey};
use eileen_shell_linux::{ACTIVITY_PAUSE, LinuxShell};
use tokio::sync::mpsc;
use tokio::time::Instant;
use zbus::fdo::RequestNameFlags;
use zbus::message::Header;

use crate::shell_host::{Fakes, shell_on};
use crate::shortcuts::{Bind, FakeShortcuts, Modes, Report, press};

/// The idle monitor's name, which is also its interface's, and its core monitor's object.
pub(super) const MONITOR: &str = "org.gnome.Mutter.IdleMonitor";
pub(super) const MONITOR_PATH: &str = "/org/gnome/Mutter/IdleMonitor/Core";

/// The dictation key the tests watch: Caps Lock.
const DICTATION_KEY: VirtualKey = VirtualKey(0x14);

/// How GNOME Shell asks for the monitor's name, as the tests ask for it: another may take it
/// straight from it (`gnome-shell --replace`), and one that loses it is not queued for it again.
const SHELL_FLAGS: RequestNameFlags =
    RequestNameFlags::ALLOW_REPLACEMENT.union(RequestNameFlags::DO_NOT_QUEUE);
/// How a GNOME Shell that replaces another asks for it.
const REPLACING: RequestNameFlags = SHELL_FLAGS.union(RequestNameFlags::REPLACE_EXISTING);

/// What a [`FakeIdleMonitor`] saw, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Watch {
    /// `AddUserActiveWatch`: the ID it answered, and its caller, which the watch's `WatchFired`
    /// goes to.
    Added { id: u32, caller: String },
    /// `RemoveWatch`: the ID, and its caller.
    Removed { id: u32, caller: String },
    /// `AddUserActiveWatch` refused, as a stalled or failing GNOME Shell's: its caller, and when
    /// the call came.
    Refused { caller: String, at: Instant },
}

/// Mutter's idle monitor, as far as `LinuxShell` uses it, which reads no `GetIdletime`: it answers
/// each `AddUserActiveWatch` with the next ID, as Mutter numbers its watches, and reports each
/// watch added and removed. A test fires a watch with [`fire`], as Mutter does at the next input
/// event, and has it refuse the next calls with [`FakeIdleMonitor::refusals`].
#[derive(Debug, Clone)]
pub(super) struct FakeIdleMonitor {
    next: Arc<AtomicU32>,
    refusals: Arc<AtomicU32>,
    reports: mpsc::Sender<Watch>,
}

impl FakeIdleMonitor {
    /// A monitor whose first watch is `first`, and what it reports.
    pub(super) fn new(first: u32) -> (Self, mpsc::Receiver<Watch>) {
        let (reports, received) = mpsc::channel(64);
        let (next, refusals) = (Arc::new(AtomicU32::new(first)), Arc::new(AtomicU32::new(0)));
        (Self { next, refusals, reports }, received)
    }

    /// How many of the next `AddUserActiveWatch` calls the monitor refuses, which a test sets.
    fn refusals(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.refusals)
    }
}

#[zbus::interface(name = "org.gnome.Mutter.IdleMonitor")]
impl FakeIdleMonitor {
    async fn add_user_active_watch(
        &self,
        #[zbus(header)] header: Header<'_>,
    ) -> zbus::fdo::Result<u32> {
        let caller = header.sender().unwrap().to_string();
        let refuse = |left: u32| left.checked_sub(1);
        if self.refusals.try_update(Ordering::SeqCst, Ordering::SeqCst, refuse).is_ok() {
            let _ignored = self.reports.send(Watch::Refused { caller, at: Instant::now() }).await;
            return Err(zbus::fdo::Error::Failed("the shell is busy".to_owned()));
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let _ignored = self.reports.send(Watch::Added { id, caller }).await;
        Ok(id)
    }

    async fn remove_watch(&self, id: u32, #[zbus(header)] header: Header<'_>) {
        let caller = header.sender().unwrap().to_string();
        let _ignored = self.reports.send(Watch::Removed { id, caller }).await;
    }
}

/// Fires `caller`'s watch `id` from `monitor`, the monitor's connection, as Mutter does at an
/// input event: `WatchFired` to that caller alone.
pub(super) async fn fire(monitor: &zbus::Connection, caller: &str, id: u32) {
    monitor.emit_signal(Some(caller), MONITOR_PATH, MONITOR, "WatchFired", &(id,)).await.unwrap();
}

/// Serves `fake` as the idle monitor, asking for its name as `flag` says, until `fakes` drop, and
/// answers its connection.
fn monitor_on(
    fakes: &mut Fakes,
    bus: &PrivateBus,
    fake: FakeIdleMonitor,
    flag: RequestNameFlags,
) -> zbus::Connection {
    fakes.serve_with(bus, MONITOR, MONITOR_PATH, fake, flag)
}

/// A watch on the dictation key, and what its sink takes.
fn watching(shell: &LinuxShell) -> (Subscription, mpsc::Receiver<ShellInputEvent>) {
    let (sender, events) = mpsc::channel(16);
    let sink = move |event| {
        let _ignored = sender.try_send(event);
    };
    (shell.watch_input(DICTATION_KEY, Box::new(sink)).unwrap(), events)
}

/// The next watch the monitor reports added: its ID and its caller.
fn added(watches: &mut mpsc::Receiver<Watch>) -> (u32, String) {
    match watches.blocking_recv() {
        Some(Watch::Added { id, caller }) => (id, caller),
        other => panic!("the monitor reported {other:?}, where a watch was to be added"),
    }
}

/// The next bind the portal reports.
fn bind_of(reports: &mut mpsc::Receiver<Report>) -> Bind {
    loop {
        if let Report::Bound(bind) = reports.blocking_recv().unwrap() {
            return bind;
        }
    }
}

/// The user presses the dictation key (`Down`) or lets it go (`Up`): the portal's signal for its
/// shortcut in `bind`'s session, from `portal`.
fn key(fakes: &Fakes, portal: &zbus::Connection, bind: &Bind, edge: KeyEdge) {
    let member = if edge == KeyEdge::Down { "Activated" } else { "Deactivated" };
    fakes.runtime.block_on(press(portal, &bind.caller, member, &bind.session, "dictation"));
}

/// What `events` takes up to the dictation key's next edge, that edge included.
fn until_edge(events: &mut mpsc::Receiver<ShellInputEvent>) -> Vec<ShellInputEvent> {
    let mut taken = Vec::new();
    loop {
        let event = events.blocking_recv().unwrap();
        taken.push(event);
        if matches!(event, ShellInputEvent::DictationKey(_)) {
            return taken;
        }
    }
}

const ACTIVITY: ShellInputEvent = ShellInputEvent::PhysicalActivity;
const DOWN: ShellInputEvent = ShellInputEvent::DictationKey(KeyEdge::Down);
const UP: ShellInputEvent = ShellInputEvent::DictationKey(KeyEdge::Up);

#[test]
fn each_firing_sends_one_activity_and_the_next_watch_comes_a_pause_later() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (portal, mut binds) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, portal);
    let (monitor, mut watches) = FakeIdleMonitor::new(1);
    let monitor = monitor_on(&mut fakes, &bus, monitor, SHELL_FLAGS);
    let shell = shell_on(&bus, DEFAULT_DEADLINE);
    let (_watch, mut events) = watching(&shell);
    let bind = bind_of(&mut binds);
    let (first, caller) = added(&mut watches);
    let fired = Instant::now();
    fakes.runtime.block_on(fire(&monitor, &caller, first));
    let (second, again) = added(&mut watches);
    let waited = fired.elapsed();
    assert!(waited >= ACTIVITY_PAUSE, "the next watch came {waited:?} after the firing");
    assert_eq!((second, again.as_str()), (first + 1, caller.as_str()), "by the same follower");
    key(&fakes, &portal, &bind, KeyEdge::Down);
    assert_eq!(until_edge(&mut events), [ACTIVITY, DOWN], "one activity, before the key's press");
    fakes.runtime.block_on(fire(&monitor, &caller, second));
    let (third, _caller) = added(&mut watches);
    assert_eq!(third, second + 1, "and the next watch again");
    key(&fakes, &portal, &bind, KeyEdge::Up);
    assert_eq!(until_edge(&mut events), [ACTIVITY, UP], "one activity for the second watch too");
}

#[test]
fn a_refused_watch_is_asked_for_again_and_its_firing_is_heard() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (portal, mut binds) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, portal);
    let (monitor, mut watches) = FakeIdleMonitor::new(1);
    let refusals = monitor.refusals();
    let monitor = monitor_on(&mut fakes, &bus, monitor, SHELL_FLAGS);
    let shell = shell_on(&bus, DEFAULT_DEADLINE);
    let (_watch, mut events) = watching(&shell);
    let bind = bind_of(&mut binds);
    let (first, caller) = added(&mut watches);
    // A GNOME Shell that fails the next two watches after a firing, then serves again.
    refusals.store(2, Ordering::SeqCst);
    fakes.runtime.block_on(fire(&monitor, &caller, first));
    let mut refused = Vec::new();
    for _ in 0..2 {
        match watches.blocking_recv() {
            Some(Watch::Refused { caller: by, at }) if by == caller => refused.push(at),
            other => panic!("the monitor reported {other:?}, where a watch was to be refused"),
        }
    }
    key(&fakes, &portal, &bind, KeyEdge::Down);
    assert_eq!(until_edge(&mut events), [ACTIVITY, DOWN], "the firing before the refusals");
    let (second, again) = added(&mut watches);
    let waited = refused[1].elapsed();
    assert!(waited >= ACTIVITY_PAUSE * 2, "the third try came {waited:?} after the second");
    assert_eq!((second, again.as_str()), (first + 1, caller.as_str()), "by the same follower");
    fakes.runtime.block_on(fire(&monitor, &caller, second));
    assert_eq!(events.blocking_recv(), Some(ACTIVITY), "and the watch that came back is heard");
    key(&fakes, &portal, &bind, KeyEdge::Up);
    assert_eq!(until_edge(&mut events), [UP], "no second activity before the release");
}

#[test]
fn dropping_a_watch_removes_its_idle_watch_and_leaves_the_others() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (portal, _binds) = FakeShortcuts::new(Modes::GRANT);
    let _portal = fakes.shortcuts(&bus, portal);
    let (monitor, mut watches) = FakeIdleMonitor::new(1);
    let monitor = monitor_on(&mut fakes, &bus, monitor, SHELL_FLAGS);
    let shell = shell_on(&bus, DEFAULT_DEADLINE);
    let (dropped, _gone) = watching(&shell);
    let (first, first_caller) = added(&mut watches);
    let (_kept, mut events) = watching(&shell);
    let (kept, kept_caller) = added(&mut watches);
    assert_ne!(kept_caller, first_caller, "each watch follows on a connection of its own");
    drop(dropped);
    let removed = Watch::Removed { id: first, caller: first_caller };
    assert_eq!(watches.blocking_recv(), Some(removed), "the dropped watch's alone is removed");
    fakes.runtime.block_on(fire(&monitor, &kept_caller, kept));
    assert_eq!(events.blocking_recv(), Some(ACTIVITY), "and the kept watch still takes activity");
}

#[test]
fn without_an_idle_monitor_the_key_works_alone_and_a_monitor_that_comes_gets_a_watch() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (portal, mut binds) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, portal);
    let shell = shell_on(&bus, DEFAULT_DEADLINE);
    // As on KDE Plasma or weston: nothing owns the monitor's name.
    let (_watch, mut events) = watching(&shell);
    let bind = bind_of(&mut binds);
    key(&fakes, &portal, &bind, KeyEdge::Down);
    assert_eq!(until_edge(&mut events), [DOWN], "the key's press, and no activity");
    let (monitor, mut watches) = FakeIdleMonitor::new(1);
    let monitor = monitor_on(&mut fakes, &bus, monitor, SHELL_FLAGS);
    let (id, caller) = added(&mut watches);
    fakes.runtime.block_on(fire(&monitor, &caller, id));
    assert_eq!(events.blocking_recv(), Some(ACTIVITY), "the monitor that came is followed");
    key(&fakes, &portal, &bind, KeyEdge::Up);
    assert_eq!(until_edge(&mut events), [UP], "no second activity before the release");
}

#[test]
fn a_restarted_idle_monitor_gets_a_new_watch() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (portal, mut binds) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, portal);
    let (first, mut first_watches) = FakeIdleMonitor::new(1);
    let _first = monitor_on(&mut fakes, &bus, first, SHELL_FLAGS);
    let shell = shell_on(&bus, DEFAULT_DEADLINE);
    let (_watch, mut events) = watching(&shell);
    let bind = bind_of(&mut binds);
    let (_id, caller) = added(&mut first_watches);
    // `gnome-shell --replace`: the name goes straight to the next GNOME Shell.
    let (second, mut second_watches) = FakeIdleMonitor::new(100);
    let second = monitor_on(&mut fakes, &bus, second, REPLACING);
    let (id, again) = added(&mut second_watches);
    assert_eq!(again, caller, "the same follower adds one with the new owner");
    fakes.runtime.block_on(fire(&second, &caller, id));
    assert_eq!(events.blocking_recv(), Some(ACTIVITY), "whose firing is heard");
    key(&fakes, &portal, &bind, KeyEdge::Down);
    assert_eq!(until_edge(&mut events), [DOWN], "no second activity before the press");
    // A GNOME Shell that leaves the bus, and the one that starts after it.
    let released = fakes.runtime.block_on(second.release_name(MONITOR)).unwrap();
    assert!(released, "the second has left the name");
    let (third, mut third_watches) = FakeIdleMonitor::new(200);
    let third = monitor_on(&mut fakes, &bus, third, SHELL_FLAGS);
    let (id, again) = added(&mut third_watches);
    assert_eq!(again, caller, "the next owner gets one too");
    fakes.runtime.block_on(fire(&third, &caller, id));
    assert_eq!(events.blocking_recv(), Some(ACTIVITY), "and its firing is heard");
    key(&fakes, &portal, &bind, KeyEdge::Up);
    assert_eq!(until_edge(&mut events), [UP], "no second activity before the release");
}
