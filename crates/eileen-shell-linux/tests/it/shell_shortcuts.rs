//! `ShellHost`'s shortcut methods on Linux, `register_hotkey` and `watch_input`'s dictation key:
//! `LinuxShell` through a bridge on the private bus, against the `GlobalShortcuts` portal fake of
//! the client's own tests, with `shell_host`'s fakes, settings and shells. The test's thread calls
//! the shell as the core does, blocking, and a sink of the test's own takes the shell's events.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::{KeyEdge, UserInput};
use eileen_contracts::ids::Untrusted;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE, Names, owner_changes};
use eileen_platform::{PlatformError, ShellHost, ShellInputEvent, VirtualKey};
use eileen_shell_linux::{
    BoundHotkey, DbusError, LinuxShell, LinuxShellEvent, MUTE_HOTKEY, ShortcutId,
};
use eileen_stdx::clock::ManualClock;
use tokio::sync::mpsc;
use zbus::OwnedObjectPath;
use zbus::fdo::RequestNameFlags;

use crate::keep_awake::left;
use crate::shell_host::{DESKTOP_ENTRY, Fakes, settings, shell_on};
use crate::shortcuts::{
    Bind, FakeRegistry, FakeShortcuts, Mode, Modes, PORTAL as SHORTCUTS_PORTAL,
    PORTAL_PATH as SHORTCUTS_PATH, Report, change, end_session, listed, press, respond as answer,
    triggers,
};

/// A sink for the shell's events, and what it receives.
fn events_sink() -> (Arc<dyn Fn(LinuxShellEvent) + Send + Sync>, mpsc::Receiver<LinuxShellEvent>) {
    let (events, received) = mpsc::channel(64);
    let sink = move |event| {
        let _ignored = events.try_send(event);
    };
    (Arc::new(sink), received)
}

/// The next bind the fake reports that lists `count` shortcuts, passing over its other reports.
fn bind_of(reports: &mut mpsc::Receiver<Report>, count: usize) -> Bind {
    loop {
        if let Report::Bound(bind) = reports.blocking_recv().unwrap()
            && bind.shortcuts.len() == count
        {
            return bind;
        }
    }
}

/// The IDs a bind lists.
fn ids(bind: &Bind) -> Vec<&str> {
    bind.shortcuts.iter().map(|(id, _, _)| id.as_str()).collect()
}

#[test]
fn hotkeys_and_the_dictation_key_are_bound_together_and_report_presses() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let mut settings = settings(DEFAULT_DEADLINE, None);
    settings.shortcut_names.hotkeys = BTreeMap::from([(1, "Mute or unmute".to_owned())]);
    let (sink, mut events) = events_sink();
    let shell = LinuxShell::new(Bridge::on_private_bus(&bus).unwrap(), settings).with_events(sink);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    shell.register_hotkey("Ctrl+Alt+Shift+B", 2).unwrap();
    let (edges, mut input) = mpsc::channel(8);
    let edge = move |event| {
        let _ignored = edges.try_send(event);
    };
    let _watch = shell.watch_input(VirtualKey(0x14), Box::new(edge)).unwrap();
    let bind = bind_of(&mut reports, 3);
    let expected = listed(&[
        ("dictation", Some("Hold to dictate"), Some("Caps_Lock")),
        ("hotkey-1", Some("Mute or unmute"), Some("CTRL+ALT+m")),
        ("hotkey-2", Some("Eileen shortcut 2"), Some("CTRL+ALT+SHIFT+b")),
    ]);
    assert_eq!(bind.shortcuts, expected, "one bind of the whole set, described and triggered");
    let bound = loop {
        if let LinuxShellEvent::ShortcutsBound(bound) = events.blocking_recv().unwrap()
            && bound.len() == 3
        {
            break bound;
        }
    };
    let hotkey = BoundHotkey {
        id: ShortcutId::Hotkey(1),
        trigger: Untrusted::new("Press CTRL+ALT+m".to_owned()),
    };
    assert_eq!(bound.get(1), Some(&hotkey), "the desktop's answer reaches the sink");
    let pressed = |member: &str, id: &str| {
        fakes.runtime.block_on(press(&portal, &bind.caller, member, &bind.session, id));
    };
    pressed("Activated", "hotkey-1");
    assert_eq!(events.blocking_recv(), Some(LinuxShellEvent::Hotkey(1)), "the hotkey's press");
    pressed("Activated", "dictation");
    pressed("Deactivated", "dictation");
    let down = Some(ShellInputEvent::DictationKey(KeyEdge::Down));
    assert_eq!(input.blocking_recv(), down, "the dictation key's press");
    let up = Some(ShellInputEvent::DictationKey(KeyEdge::Up));
    assert_eq!(input.blocking_recv(), up, "and its release");
}

/// The next `count` hotkey presses `events` reports, passing over the desktop's answers.
fn presses(events: &mut mpsc::Receiver<LinuxShellEvent>, count: usize) -> Vec<LinuxShellEvent> {
    let mut presses = Vec::new();
    while presses.len() < count {
        let event = events.blocking_recv().unwrap();
        if let LinuxShellEvent::Hotkey(_) = event {
            presses.push(event);
        }
    }
    presses
}

#[test]
fn the_holder_first_registers_the_desktop_entry_as_the_apps_id() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let _portal = fakes.shortcuts(&bus, fake);
    let mut settings = settings(DEFAULT_DEADLINE, None);
    settings.notifier.desktop_entry = format!("{DESKTOP_ENTRY}.desktop");
    let shell = LinuxShell::new(Bridge::on_private_bus(&bus).unwrap(), settings);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let registered =
        Report::Registered { app_id: DESKTOP_ENTRY.to_owned(), options: vec![], first: true };
    assert_eq!(
        reports.blocking_recv(),
        Some(registered),
        "the desktop file's ID, without .desktop, in the first portal call of the connection"
    );
}

#[test]
fn a_held_key_is_one_press_and_one_release_though_the_desktop_repeats_it() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    // A clock that stays still, so that each repeat comes within the gap however slow the run.
    let still = Arc::new(ManualClock::default());
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink).with_clock(still);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let (edges, mut input) = mpsc::channel(8);
    let edge = move |event| {
        let _ignored = edges.try_send(event);
    };
    let _watch = shell.watch_input(VirtualKey(0x14), Box::new(edge)).unwrap();
    let bind = bind_of(&mut reports, 3);
    let send = |member: &str, id: &str| {
        fakes.runtime.block_on(press(&portal, &bind.caller, member, &bind.session, id));
    };
    // GNOME sends `Activated` again for each repeat of a held key, then `Deactivated` once.
    for member in ["Activated", "Activated", "Activated", "Deactivated", "Activated", "Deactivated"]
    {
        send(member, "dictation");
    }
    let down = ShellInputEvent::DictationKey(KeyEdge::Down);
    let up = ShellInputEvent::DictationKey(KeyEdge::Up);
    let edges: Vec<_> = (0..4).map(|_| input.blocking_recv().unwrap()).collect();
    assert_eq!(edges, [down, up, down, up], "a press and a release for each of two holds");
    let held = [("Activated", "hotkey-1"), ("Activated", "hotkey-1"), ("Activated", "hotkey-1")];
    let then =
        [("Activated", "hotkey-2"), ("Deactivated", "hotkey-2"), ("Deactivated", "hotkey-1")];
    for (member, id) in held.into_iter().chain(then).chain([("Activated", "hotkey-1")]) {
        send(member, id);
    }
    assert_eq!(
        presses(&mut events, 3),
        [LinuxShellEvent::Hotkey(1), LinuxShellEvent::Hotkey(2), LinuxShellEvent::Hotkey(1)],
        "one press for a hotkey held down, none for a release, and one for the next press"
    );
}

/// A sink for the shell's inputs, and what it receives.
fn inputs_sink() -> (Arc<dyn Fn(UserInput) + Send + Sync>, mpsc::Receiver<UserInput>) {
    let (inputs, received) = mpsc::channel(64);
    let sink = move |input| {
        let _ignored = inputs.try_send(input);
    };
    (Arc::new(sink), received)
}

/// The inputs `inputs` holds now. Each event reaches the inputs sink before the events sink, so
/// once a test has an event, it has every input made before it.
fn inputs_now(inputs: &mut mpsc::Receiver<UserInput>) -> Vec<UserInput> {
    std::iter::from_fn(|| inputs.try_recv().ok()).collect()
}

#[test]
fn the_mute_hotkey_mutes_once_for_each_press_and_no_other_hotkey_asks_anything() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let (on_input, mut inputs) = inputs_sink();
    let still = Arc::new(ManualClock::default());
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink).with_inputs(on_input);
    let shell = shell.with_clock(still);
    shell.register_hotkey("ctrl+alt+m", MUTE_HOTKEY).unwrap();
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let bind = bind_of(&mut reports, 2);
    let send = |member: &str, id: &str| {
        fakes.runtime.block_on(press(&portal, &bind.caller, member, &bind.session, id));
    };
    // A press held through three repeats, the other hotkey's press, both let go, the mute
    // hotkey's second press with a repeat, and the other's second press.
    let held = [("Activated", "hotkey-1"); 4];
    let other =
        [("Activated", "hotkey-2"), ("Deactivated", "hotkey-2"), ("Deactivated", "hotkey-1")];
    let again = [("Activated", "hotkey-1"), ("Activated", "hotkey-1"), ("Activated", "hotkey-2")];
    for (member, id) in held.into_iter().chain(other).chain(again) {
        send(member, id);
    }
    let (mute, other) = (LinuxShellEvent::Hotkey(MUTE_HOTKEY), LinuxShellEvent::Hotkey(2));
    assert_eq!(
        presses(&mut events, 4),
        [mute.clone(), other.clone(), mute, other],
        "one press for each hold of either hotkey"
    );
    let muted = UserInput::SetMute(true);
    assert_eq!(
        inputs_now(&mut inputs),
        [muted.clone(), muted],
        "a mute for each press of the mute hotkey, none for its repeats or the other hotkey"
    );
}

#[test]
fn a_mute_press_whose_release_never_came_leaves_the_next_press_muting() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let (on_input, mut inputs) = inputs_sink();
    let clock = Arc::new(ManualClock::default());
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink).with_inputs(on_input);
    let shell = shell.with_clock(Arc::<ManualClock>::clone(&clock));
    shell.register_hotkey("ctrl+alt+m", MUTE_HOTKEY).unwrap();
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let bind = bind_of(&mut reports, 2);
    let send = |member: &str, id: &str| {
        fakes.runtime.block_on(press(&portal, &bind.caller, member, &bind.session, id));
    };
    // The mute hotkey's `Activated`, `after` past the one before, then the other hotkey's press
    // and release: the sink hears that press once the holder has taken the mute hotkey's signal,
    // so the clock moves only between the holder's readings. Answers the presses before it.
    let mut activated = |after: Duration| {
        clock.advance(after);
        for (member, id) in [("Activated", "hotkey-1"), ("Activated", "hotkey-2")] {
            send(member, id);
        }
        send("Deactivated", "hotkey-2");
        let mut heard = Vec::new();
        loop {
            match events.blocking_recv().unwrap() {
                LinuxShellEvent::Hotkey(2) => return heard,
                LinuxShellEvent::Hotkey(id) => heard.push(id),
                LinuxShellEvent::ShortcutsBound(_)
                | LinuxShellEvent::ShortcutsRefused(_)
                | LinuxShellEvent::TrayChoice(_) => {}
            }
        }
    };
    assert_eq!(activated(Duration::ZERO), [MUTE_HOTKEY], "the first press");
    // GNOME's repeats while the key is held: 500 ms after the press, then every 30 ms.
    let waits = std::iter::once(500).chain([30; 10]).map(Duration::from_millis);
    let repeats: Vec<_> = waits.flat_map(&mut activated).collect();
    assert_eq!(repeats, Vec::<u32>::new(), "the repeats are no press");
    // The user let Ctrl go before M, so GNOME sent no `Deactivated`, and pressed again later.
    assert_eq!(activated(Duration::from_secs(1)), [MUTE_HOTKEY], "the second press");
    let muted = UserInput::SetMute(true);
    assert_eq!(inputs_now(&mut inputs), [muted.clone(), muted], "and a mute for each");
}

#[test]
fn a_dictation_key_held_as_its_session_ends_is_released() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let shell = shell_on(&bus, DEFAULT_DEADLINE);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let (edges, mut input) = mpsc::channel(8);
    let edge = move |event| {
        let _ignored = edges.try_send(event);
    };
    let _watch = shell.watch_input(VirtualKey(0x14), Box::new(edge)).unwrap();
    let first = bind_of(&mut reports, 2);
    let send = |bind: &Bind, member: &str| {
        fakes.runtime.block_on(press(&portal, &bind.caller, member, &bind.session, "dictation"));
    };
    send(&first, "Activated");
    let down = Some(ShellInputEvent::DictationKey(KeyEdge::Down));
    assert_eq!(input.blocking_recv(), down, "the key went down");
    // A changed set: the first session closes, and its Deactivated can no longer come.
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let up = Some(ShellInputEvent::DictationKey(KeyEdge::Up));
    assert_eq!(input.blocking_recv(), up, "released as its session ended");
    let second = bind_of(&mut reports, 3);
    send(&second, "Activated");
    assert_eq!(input.blocking_recv(), down, "and down again, a new press in the new session");
}

#[test]
fn a_hotkey_added_while_a_bind_waits_rebinds_everything_in_a_new_session() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes { bind: Mode::Later, ..Modes::GRANT });
    let portal = fakes.shortcuts(&bus, fake);
    let shell = shell_on(&bus, DEFAULT_DEADLINE);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let first = bind_of(&mut reports, 1);
    // Answered at once, since the holder has a session, while the first bind's dialog waits.
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let granted = HashMap::from([("shortcuts", triggers(&first.shortcuts))]);
    fakes.runtime.block_on(answer(&portal, &first.caller, &first.request, 0, granted));
    let mut closed = false;
    let second = loop {
        match reports.blocking_recv().unwrap() {
            Report::SessionClosed(session) => closed |= session == first.session,
            Report::Bound(bind) => break bind,
            Report::Registered { .. } | Report::Created(_) | Report::RequestClosed(_) => {}
        }
    };
    assert!(closed, "the first session is closed before the next bind");
    assert_ne!(second.session, first.session, "which is in a new session");
    assert_eq!(ids(&second), ["hotkey-1", "hotkey-2"], "and binds the whole set");
}

#[test]
fn a_refused_rebind_binds_what_the_desktop_had_again_and_the_next_call_asks_again() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes { bind: Mode::Later, ..Modes::GRANT });
    let portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink);
    let reply = |bind: &Bind, code: u32| {
        let granted = HashMap::from([("shortcuts", triggers(&bind.shortcuts))]);
        let results = if code == 0 { granted } else { HashMap::new() };
        fakes.runtime.block_on(answer(&portal, &bind.caller, &bind.request, code, results));
    };
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let first = bind_of(&mut reports, 1);
    reply(&first, 0);
    let bound = |events: &mut mpsc::Receiver<LinuxShellEvent>| match events.blocking_recv() {
        Some(LinuxShellEvent::ShortcutsBound(bound)) => bound.into_iter().map(|hotkey| hotkey.id),
        other => panic!("not a bind's answer: {other:?}"),
    };
    assert_eq!(bound(&mut events).collect::<Vec<_>>(), [ShortcutId::Hotkey(1)], "mute is bound");
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let changed = bind_of(&mut reports, 2);
    // 2, as GNOME answers a dialog the user dismissed: the first session is closed by now.
    reply(&changed, 2);
    let refused =
        DbusError::Refused { what: "GlobalShortcuts binding", reason: "refused or cancelled" };
    let refusal = Some(LinuxShellEvent::ShortcutsRefused(refused));
    assert_eq!(events.blocking_recv(), refusal, "the changed set is refused");
    let again = bind_of(&mut reports, 1);
    assert_eq!(ids(&again), ["hotkey-1"], "what the desktop had is bound again, the new one not");
    assert_ne!(again.session, changed.session, "in a session of its own");
    reply(&again, 0);
    assert_eq!(bound(&mut events).collect::<Vec<_>>(), [ShortcutId::Hotkey(1)], "and bound");
    fakes.runtime.block_on(press(&portal, &again.caller, "Activated", &again.session, "hotkey-1"));
    assert_eq!(events.blocking_recv(), Some(LinuxShellEvent::Hotkey(1)), "so mute works again");
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let asked = bind_of(&mut reports, 2);
    assert_ne!(asked.session, again.session, "the next call asks for the new one again");
}

#[test]
fn a_call_while_a_changed_set_waits_is_bound_with_the_whole_set_once_the_desktop_refuses_it() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes { bind: Mode::Later, ..Modes::GRANT });
    let portal = fakes.shortcuts(&bus, fake);
    let shell = shell_on(&bus, DEFAULT_DEADLINE);
    let reply = |bind: &Bind, code: u32| {
        let granted = HashMap::from([("shortcuts", triggers(&bind.shortcuts))]);
        let results = if code == 0 { granted } else { HashMap::new() };
        fakes.runtime.block_on(answer(&portal, &bind.caller, &bind.request, code, results));
    };
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    reply(&bind_of(&mut reports, 1), 0);
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let changed = bind_of(&mut reports, 2);
    // Answered at once: the session whose dialog waits takes it, and owes a bind with it.
    shell.register_hotkey("ctrl+alt+shift+c", 3).unwrap();
    reply(&changed, 2);
    let next = loop {
        if let Report::Bound(bind) = reports.blocking_recv().unwrap() {
            break bind;
        }
    };
    let whole = ["hotkey-1", "hotkey-2", "hotkey-3"];
    assert_eq!(ids(&next), whole, "the refusal's next bind lists the call's shortcut");
    assert_ne!(next.session, changed.session, "in a session of its own");
}

#[test]
fn a_session_the_portal_closes_ends_the_holder_and_the_next_call_starts_another() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let shell = shell_on(&bus, DEFAULT_DEADLINE);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let (edges, mut input) = mpsc::channel(8);
    let edge = move |event| {
        let _ignored = edges.try_send(event);
    };
    let _watch = shell.watch_input(VirtualKey(0x14), Box::new(edge)).unwrap();
    let bind = bind_of(&mut reports, 2);
    fakes.runtime.block_on(press(&portal, &bind.caller, "Activated", &bind.session, "dictation"));
    let down = Some(ShellInputEvent::DictationKey(KeyEdge::Down));
    assert_eq!(input.blocking_recv(), down, "the dictation key is held");
    let left_the_bus = fakes.runtime.block_on(async {
        let observer = bus.connect().await;
        let mut leaving = owner_changes(&observer, Names::Name(&bind.caller)).await.unwrap();
        end_session(&portal, &bind.caller, &bind.session).await;
        // The barrier: a call made before the holder has ended would race it.
        left(&mut leaving).await
    });
    assert!(left_the_bus, "the holder ended, and its connection left the bus");
    let up = Some(ShellInputEvent::DictationKey(KeyEdge::Up));
    assert_eq!(input.blocking_recv(), up, "the held key is released as the session ends");
    assert_eq!(input.blocking_recv(), None, "and the watch ends with the holder");
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let next = bind_of(&mut reports, 1);
    assert_ne!(next.caller, bind.caller, "the next call starts a holder on a new connection");
    assert_eq!(ids(&next), ["hotkey-2"], "which binds that call's shortcut alone");
}

#[test]
fn the_holder_closes_its_session_once_the_shell_drops() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let _portal = fakes.shortcuts(&bus, fake);
    // A handle of the test's own keeps the bridge, and so the holder, past the shell's drop.
    let bridge = Bridge::on_private_bus(&bus).unwrap();
    let shell = LinuxShell::new(bridge.clone(), settings(DEFAULT_DEADLINE, None));
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let bind = bind_of(&mut reports, 1);
    drop(shell);
    let closed = loop {
        if let Report::SessionClosed(session) = reports.blocking_recv().unwrap() {
            break session;
        }
    };
    assert_eq!(closed, bind.session, "the holder ends with the shell, and closes its session");
    drop(bridge);
}

/// The next answer `events` reports, passing over presses: the shortcuts the desktop bound, or
/// its refusal.
fn answer_of(events: &mut mpsc::Receiver<LinuxShellEvent>) -> LinuxShellEvent {
    loop {
        let event = events.blocking_recv().unwrap();
        if matches!(
            event,
            LinuxShellEvent::ShortcutsBound(_) | LinuxShellEvent::ShortcutsRefused(_)
        ) {
            return event;
        }
    }
}

/// The refusal the sink hears once no portal owns the portal's name.
fn portal_gone() -> LinuxShellEvent {
    LinuxShellEvent::ShortcutsRefused(DbusError::Unavailable { what: "GlobalShortcuts session" })
}

#[test]
fn a_portal_that_restarts_gets_the_set_bound_again_and_its_keys_reach_the_sink() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let first_portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let (edges, mut input) = mpsc::channel(8);
    let edge = move |event| {
        let _ignored = edges.try_send(event);
    };
    let _watch = shell.watch_input(VirtualKey(0x14), Box::new(edge)).unwrap();
    let first = bind_of(&mut reports, 2);
    assert!(matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    let send = |fakes: &Fakes, portal: &zbus::Connection, bind: &Bind, member: &str, id: &str| {
        fakes.runtime.block_on(press(portal, &bind.caller, member, &bind.session, id));
    };
    send(&fakes, &first_portal, &first, "Activated", "dictation");
    let down = Some(ShellInputEvent::DictationKey(KeyEdge::Down));
    assert_eq!(input.blocking_recv(), down, "the dictation key is held");
    // The portal restarts: the first leaves the bus, without closing the session, and a new
    // process takes the name.
    let released = fakes.runtime.block_on(first_portal.release_name(SHORTCUTS_PORTAL)).unwrap();
    assert!(released, "the first portal has left the name");
    let up = Some(ShellInputEvent::DictationKey(KeyEdge::Up));
    assert_eq!(input.blocking_recv(), up, "the held key is released as its portal goes");
    assert_eq!(answer_of(&mut events), portal_gone(), "and the sink hears the shortcuts are off");
    let (fake, mut new_reports) = FakeShortcuts::new(Modes::GRANT);
    let second_portal = fakes.shortcuts(&bus, fake);
    let again = bind_of(&mut new_reports, 2);
    assert_eq!(again.shortcuts, first.shortcuts, "the new portal is asked for the same set");
    assert_eq!(again.caller, first.caller, "by the same holder");
    assert!(matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)), "bound again");
    send(&fakes, &second_portal, &again, "Activated", "hotkey-1");
    assert_eq!(
        events.blocking_recv(),
        Some(LinuxShellEvent::Hotkey(1)),
        "a press from the new one"
    );
    send(&fakes, &second_portal, &again, "Activated", "dictation");
    assert_eq!(input.blocking_recv(), down, "and the dictation key, to the same watch");
}

#[test]
fn a_portal_replaced_in_place_gets_the_set_bound_again_without_the_shortcuts_going_off() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let first_portal = fakes.shortcuts_with(&bus, fake, RequestNameFlags::ALLOW_REPLACEMENT);
    let (sink, mut events) = events_sink();
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let (edges, mut input) = mpsc::channel(8);
    let edge = move |event| {
        let _ignored = edges.try_send(event);
    };
    let _watch = shell.watch_input(VirtualKey(0x14), Box::new(edge)).unwrap();
    let first = bind_of(&mut reports, 2);
    assert!(matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    fakes.runtime.block_on(press(
        &first_portal,
        &first.caller,
        "Activated",
        &first.session,
        "dictation",
    ));
    let down = Some(ShellInputEvent::DictationKey(KeyEdge::Down));
    assert_eq!(input.blocking_recv(), down, "the dictation key is held");
    // `xdg-desktop-portal --replace`: the name goes straight from the first portal to the second,
    // in one owner change, and never has no owner.
    let (fake, mut new_reports) = FakeShortcuts::new(Modes::GRANT);
    let second_portal = fakes.shortcuts_with(&bus, fake, RequestNameFlags::REPLACE_EXISTING);
    let up = Some(ShellInputEvent::DictationKey(KeyEdge::Up));
    assert_eq!(input.blocking_recv(), up, "the held key is released as its portal goes");
    let again = bind_of(&mut new_reports, 2);
    assert_eq!(again.shortcuts, first.shortcuts, "the new portal is asked for the same set");
    assert_eq!(again.caller, first.caller, "by the same holder");
    assert!(
        matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)),
        "bound again, with no refusal before it: the shortcuts were never off"
    );
    let send = |member: &str, id: &str| {
        fakes.runtime.block_on(press(&second_portal, &again.caller, member, &again.session, id));
    };
    send("Activated", "hotkey-1");
    assert_eq!(
        events.blocking_recv(),
        Some(LinuxShellEvent::Hotkey(1)),
        "a press from the new one"
    );
    send("Activated", "dictation");
    assert_eq!(input.blocking_recv(), down, "and the dictation key, to the same watch");
}

#[test]
fn a_call_while_no_portal_owns_the_name_is_unavailable_and_the_next_owner_binds_the_set_before() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let _first = bind_of(&mut reports, 1);
    assert!(matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    let released = fakes.runtime.block_on(portal.release_name(SHORTCUTS_PORTAL)).unwrap();
    assert!(released, "the portal has left the bus");
    // The barrier: the holder has seen the name go.
    assert_eq!(answer_of(&mut events), portal_gone(), "the sink hears the shortcuts are off");
    assert_eq!(
        shell.register_hotkey("ctrl+alt+shift+b", 2),
        Err(PlatformError::Unavailable { what: "global hotkey" }),
        "a call finds no portal, and nothing on this bus can start one"
    );
    let (fake, mut new_reports) = FakeShortcuts::new(Modes::GRANT);
    let _second = fakes.shortcuts(&bus, fake);
    let again = bind_of(&mut new_reports, 1);
    assert_eq!(ids(&again), ["hotkey-1"], "the next owner binds the set before, without hotkey 2");
}

#[test]
fn a_rebind_whose_session_cannot_open_reaches_the_sink_as_a_refusal() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let _first = bind_of(&mut reports, 1);
    assert!(matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    let released = fakes.runtime.block_on(portal.release_name(SHORTCUTS_PORTAL)).unwrap();
    assert!(released, "the portal has left the bus");
    assert_eq!(answer_of(&mut events), portal_gone(), "the shortcuts are off");
    // The name's next owner refuses a session.
    let (fake, _new_reports) = FakeShortcuts::new(Modes { create: Mode::Code(2), ..Modes::GRANT });
    let _second = fakes.shortcuts(&bus, fake);
    let refused =
        DbusError::Refused { what: "GlobalShortcuts session", reason: "refused or cancelled" };
    assert_eq!(
        answer_of(&mut events),
        LinuxShellEvent::ShortcutsRefused(refused),
        "the set is bound nowhere, and the sink hears why"
    );
}

/// The names the desktops' portal backends that serve `GlobalShortcuts` own.
const GNOME_BACKEND: &str = "org.freedesktop.impl.portal.desktop.gnome";
const KDE_BACKEND: &str = "org.freedesktop.impl.portal.desktop.kde";

/// The next bind the fake reports, and whether it closed `session` before it.
fn closed_then_bound(
    reports: &mut mpsc::Receiver<Report>,
    session: &OwnedObjectPath,
) -> (bool, Bind) {
    let mut closed = false;
    loop {
        match reports.blocking_recv().unwrap() {
            Report::SessionClosed(path) => closed |= path == *session,
            Report::Bound(bind) => return (closed, bind),
            Report::Registered { .. } | Report::Created(_) | Report::RequestClosed(_) => {}
        }
    }
}

/// Sends `member` for the shortcut `id` of `bind`'s session from `portal`, as the desktop does.
fn key(fakes: &Fakes, portal: &zbus::Connection, bind: &Bind, member: &str, id: &str) {
    fakes.runtime.block_on(press(portal, &bind.caller, member, &bind.session, id));
}

#[test]
fn a_backend_replaced_in_place_gets_its_dead_session_closed_and_the_set_bound_again() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    // As xdg-desktop-portal-gnome asks for its name.
    let _backend = fakes.owner(&bus, GNOME_BACKEND, RequestNameFlags::ALLOW_REPLACEMENT);
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let (edges, mut input) = mpsc::channel(8);
    let edge = move |event| {
        let _ignored = edges.try_send(event);
    };
    let _watch = shell.watch_input(VirtualKey(0x14), Box::new(edge)).unwrap();
    let first = bind_of(&mut reports, 2);
    assert!(matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    key(&fakes, &portal, &first, "Activated", "dictation");
    let down = Some(ShellInputEvent::DictationKey(KeyEdge::Down));
    assert_eq!(input.blocking_recv(), down, "the dictation key is held");
    // `xdg-desktop-portal-gnome --replace`: the backend's name goes straight to a new process,
    // and the portal keeps its own name and the session, though no backend serves it now.
    let _replacement = fakes.owner(&bus, GNOME_BACKEND, RequestNameFlags::REPLACE_EXISTING);
    let up = Some(ShellInputEvent::DictationKey(KeyEdge::Up));
    assert_eq!(input.blocking_recv(), up, "the held key is released as its backend goes");
    let (closed, again) = closed_then_bound(&mut reports, &first.session);
    assert!(closed, "the portal's dead session is closed before the next bind");
    assert_ne!(again.session, first.session, "which is in a new session");
    assert_eq!(again.shortcuts, first.shortcuts, "of the same set");
    assert_eq!(again.caller, first.caller, "by the same holder");
    assert!(
        matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)),
        "bound again, with no refusal before it"
    );
    key(&fakes, &portal, &again, "Activated", "hotkey-1");
    assert_eq!(events.blocking_recv(), Some(LinuxShellEvent::Hotkey(1)), "a press in the new one");
    key(&fakes, &portal, &again, "Activated", "dictation");
    assert_eq!(input.blocking_recv(), down, "and the dictation key, to the same watch");
}

#[test]
fn a_backend_that_exits_gets_its_dead_session_closed_and_the_set_bound_again() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let backend = fakes.owner(&bus, KDE_BACKEND, RequestNameFlags::empty());
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let first = bind_of(&mut reports, 1);
    assert!(matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    // The backend exits without closing its sessions, as GNOME's and KDE's do.
    let released = fakes.runtime.block_on(backend.release_name(KDE_BACKEND)).unwrap();
    assert!(released, "the backend has left the bus");
    let (closed, again) = closed_then_bound(&mut reports, &first.session);
    assert!(closed, "the portal's dead session is closed before the next bind");
    assert_ne!(again.session, first.session, "which is in a new session");
    assert_eq!(again.shortcuts, first.shortcuts, "of the same set");
    assert!(
        matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)),
        "bound again, with no refusal before it"
    );
    // The rest of the restart: the name's next owner, which the bus starts for the new session
    // on a desktop, and a fake here.
    let _next = fakes.owner(&bus, KDE_BACKEND, RequestNameFlags::empty());
    key(&fakes, &portal, &again, "Activated", "hotkey-1");
    assert_eq!(events.blocking_recv(), Some(LinuxShellEvent::Hotkey(1)), "a press in the new one");
}

#[test]
fn a_backend_that_goes_with_its_portal_leaves_the_holder_waiting_for_the_next_portal() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let backend = fakes.owner(&bus, GNOME_BACKEND, RequestNameFlags::empty());
    // The portal goes as the dead session's `Close` comes in, after the holder has heard the
    // backend go and before it opens the next session: the order of the two changes that a
    // `systemctl --user stop` of both leaves to chance.
    let (fake, mut reports) = FakeShortcuts::new(Modes { leaves: true, ..Modes::GRANT });
    let _portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let first = bind_of(&mut reports, 1);
    assert!(matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)), "bound");
    let released = fakes.runtime.block_on(backend.release_name(GNOME_BACKEND)).unwrap();
    assert!(released, "the backend has left the bus");
    assert_eq!(answer_of(&mut events), portal_gone(), "the shortcuts are off");
    let (fake, mut new_reports) = FakeShortcuts::new(Modes::GRANT);
    let _second = fakes.shortcuts(&bus, fake);
    let again = bind_of(&mut new_reports, 1);
    assert_eq!(again.shortcuts, first.shortcuts, "the next portal binds the set, with no call");
    assert!(matches!(answer_of(&mut events), LinuxShellEvent::ShortcutsBound(_)), "bound again");
}

#[test]
fn a_trigger_the_user_changes_reaches_the_sink_and_another_sessions_change_is_passed_over() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes { bind: Mode::Later, ..Modes::GRANT });
    let portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let bind = bind_of(&mut reports, 2);
    let (caller, session) = (bind.caller.as_str(), &bind.session);
    let rebound = listed(&[
        ("hotkey-1", Some("Eileen shortcut 1"), Some("Ctrl+Alt+K")),
        ("hotkey-2", Some("Eileen shortcut 2"), Some("CTRL+ALT+SHIFT+b")),
    ]);
    // GNOME sends one just before its answer, which the answer says again.
    fakes.runtime.block_on(change(&portal, caller, session, &rebound));
    let granted = HashMap::from([("shortcuts", triggers(&bind.shortcuts))]);
    fakes.runtime.block_on(answer(&portal, caller, &bind.request, 0, granted));
    let trigger = |id: u32, words: &str| BoundHotkey {
        id: ShortcutId::Hotkey(id),
        trigger: Untrusted::new(words.to_owned()),
    };
    let answered = vec![trigger(1, "Press CTRL+ALT+m"), trigger(2, "Press CTRL+ALT+SHIFT+b")];
    let bound = Some(LinuxShellEvent::ShortcutsBound(answered));
    assert_eq!(events.blocking_recv(), bound, "a change before the answer is passed over");
    let theirs =
        OwnedObjectPath::try_from(format!("{SHORTCUTS_PATH}/session/1_999/other")).unwrap();
    let other = listed(&[("hotkey-1", None, Some("Ctrl+Q"))]);
    fakes.runtime.block_on(async {
        change(&portal, caller, &theirs, &other).await;
        change(&portal, caller, session, &rebound).await;
        // The same again, as GNOME would send for a change to another app's shortcut.
        change(&portal, caller, session, &rebound).await;
        press(&portal, caller, "Activated", session, "hotkey-1").await;
    });
    let changed = vec![trigger(1, "Press Ctrl+Alt+K"), trigger(2, "Press CTRL+ALT+SHIFT+b")];
    assert_eq!(
        events.blocking_recv(),
        Some(LinuxShellEvent::ShortcutsBound(changed)),
        "another session's change is passed over, and this one's reaches the sink, whole"
    );
    assert_eq!(
        events.blocking_recv(),
        Some(LinuxShellEvent::Hotkey(1)),
        "a change that says what the sink heard already is not reported again"
    );
}

#[test]
fn without_the_portal_hotkeys_and_input_are_unavailable() {
    let bus = PrivateBus::start();
    let shell = shell_on(&bus, DEFAULT_DEADLINE);
    let hotkey = PlatformError::Unavailable { what: "global hotkey" };
    assert_eq!(shell.register_hotkey("ctrl+alt+m", 1), Err(hotkey.clone()), "no portal");
    let watch = shell.watch_input(VirtualKey(0x14), Box::new(|_event| {}));
    assert_eq!(
        watch.unwrap_err(),
        PlatformError::Unavailable { what: "input watch" },
        "nor for the dictation key"
    );
    let mut fakes = Fakes::new();
    let (fake, _reports) = FakeShortcuts::new(Modes::GRANT);
    fakes.serve(&bus, SHORTCUTS_PORTAL, SHORTCUTS_PATH, FakeRegistry(fake));
    assert_eq!(
        shell.register_hotkey("ctrl+alt+m", 1),
        Err(hotkey),
        "a portal without GlobalShortcuts, which a new holder asks; 24.04's lacks the registry too"
    );
}

#[test]
fn a_chord_the_portal_cannot_name_is_invalid() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let _portal = fakes.shortcuts(&bus, fake);
    let shell = shell_on(&bus, DEFAULT_DEADLINE);
    let detail = "a key no trigger can name".to_owned();
    assert_eq!(
        shell.register_hotkey("ctrl+hyper+m", 1),
        Err(PlatformError::Invalid { what: "hotkey chord", detail }),
        "no keysym is called hyper"
    );
    shell.register_hotkey("ctrl+alt+m", 2).unwrap();
    assert_eq!(
        ids(&bind_of(&mut reports, 1)),
        ["hotkey-2"],
        "the first bind holds the valid chord alone: the other never reached the holder"
    );
}

#[test]
fn a_cancelled_dialog_reaches_the_sink_as_a_refusal() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    // 2, as GNOME answers a dialog the user dismissed.
    let (fake, mut reports) = FakeShortcuts::new(Modes { bind: Mode::Code(2), ..Modes::GRANT });
    let _portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let refused =
        DbusError::Refused { what: "GlobalShortcuts binding", reason: "refused or cancelled" };
    let refusal = Some(LinuxShellEvent::ShortcutsRefused(refused));
    assert_eq!(events.blocking_recv(), refusal, "the user closed the dialog");
    let first = bind_of(&mut reports, 1);
    shell.register_hotkey("ctrl+alt+m", 1).unwrap();
    let again = bind_of(&mut reports, 1);
    assert_ne!(again.session, first.session, "the same call again shows the dialog again");
    assert_eq!(events.blocking_recv(), refusal, "which the user closed again");
}
