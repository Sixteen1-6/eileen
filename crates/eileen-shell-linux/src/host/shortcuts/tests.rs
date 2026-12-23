//! The holder's rules over a `Turn` or a `Wanted` the test builds: what follows an owner's
//! change, an ask, a shortcut's signals and a session's end.

use std::cell::RefCell;

use eileen_contracts::core_io::KeyEdge;
use eileen_contracts::ids::MonoTime;
use eileen_dbus_linux::OwnerChange;
use eileen_platform::{PlatformError, ShellInputEvent};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use zbus::message::Sequence;
use zbus::names::{OwnedBusName, OwnedUniqueName, UniqueName};

use super::{
    Ask, BACKENDS, DbusError, EDGES, LinuxShellEvent, Next, PORTAL, Rebind, Shortcut,
    ShortcutEvent, Turn, Wanted,
};

/// The bus's word that the portal's name went from `old` to `new`.
fn change(old: Option<&str>, new: Option<&str>) -> OwnerChange {
    change_of(PORTAL, old, new)
}

/// The bus's word that `name` went from `old` to `new`.
fn change_of(name: &str, old: Option<&str>, new: Option<&str>) -> OwnerChange {
    let owner = |name: &str| OwnedUniqueName::try_from(name).unwrap();
    OwnerChange {
        name: OwnedBusName::try_from(name).unwrap(),
        old: old.map(owner),
        new: new.map(owner),
        received: Sequence::default(),
    }
}

#[test]
fn a_backend_that_loses_its_owner_binds_the_set_again_once() {
    let mute =
        Shortcut { id: "hotkey-1".to_owned(), description: "Mute".to_owned(), trigger: None };
    let held = vec![mute];
    let turn = Turn { had_bind: true, held: Some(held.clone()), ..Turn::default() };
    for name in BACKENDS {
        // A restart: the name goes from its owner to none, then to the next; or straight on.
        let gone = turn.after_backend(&change_of(name, Some(":1.30"), None));
        assert!(
            matches!(&gone, Some(Next::Stale(Some(Rebind::These(list)))) if *list == held),
            "{name} with no owner ended a session as {gone:?}"
        );
        let next = turn.after_backend(&change_of(name, None, Some(":1.40")));
        assert!(next.is_none(), "{name}'s next owner ended a session as {next:?}");
        let replaced = turn.after_backend(&change_of(name, Some(":1.30"), Some(":1.40")));
        assert!(
            matches!(&replaced, Some(Next::Stale(Some(Rebind::These(list)))) if *list == held),
            "{name} replaced ended a session as {replaced:?}"
        );
    }
    let gtk = "org.freedesktop.impl.portal.desktop.gtk";
    let other = turn.after_backend(&change_of(gtk, Some(":1.30"), None));
    assert!(other.is_none(), "a backend with no GlobalShortcuts ended a session as {other:?}");
    let refused = Turn { had_bind: true, ..Turn::default() };
    let nothing = refused.after_backend(&change_of(BACKENDS[0], Some(":1.30"), None));
    assert!(matches!(nothing, Some(Next::Stale(None))), "with nothing bound, {nothing:?}");
}

#[test]
fn only_a_change_from_the_sessions_portal_moves_or_loses_it() {
    let portal = UniqueName::try_from(":1.30").unwrap();
    let turn = Turn { first: Some(Rebind::Whole), ..Turn::default() };
    // Changes queued from before the session opened on `:1.30`, as when the name went from
    // `:1.10` to `:1.20` to `:1.30` before the holder read the first change.
    for (old, new) in [
        (None, Some(":1.20")),
        (Some(":1.10"), Some(":1.20")),
        (Some(":1.20"), Some(":1.30")),
        (Some(":1.20"), None),
    ] {
        let next = turn.after(&portal, &change(old, new));
        assert!(
            next.is_none(),
            "a change from {old:?} to {new:?} ended a session on :1.30 as {next:?}"
        );
    }
    let moved = turn.after(&portal, &change(Some(":1.30"), Some(":1.40")));
    assert!(matches!(moved, Some(Next::Moved(Some(Rebind::Whole)))), "{moved:?}");
    let lost = turn.after(&portal, &change(Some(":1.30"), None));
    assert!(matches!(lost, Some(Next::Lost(Some(Rebind::Whole)))), "{lost:?}");
}

#[test]
fn a_session_that_ends_reaches_a_waiting_call_as_no_missing_portal() {
    for event in [Some(ShortcutEvent::Closed), None] {
        let ended =
            Wanted::default().hand_on(event.clone(), MonoTime(0), &|_event| {}).unwrap_err();
        let answered = super::super::unavailable("global hotkey")(ended);
        assert!(
            matches!(answered, PlatformError::Io { what: "GlobalShortcuts session", .. }),
            "{event:?} reached a waiting call as {answered:?}, not as Unavailable"
        );
    }
}

/// What the holder reports of a turn's answer, for a test that does not look.
fn unheard(_event: LinuxShellEvent) {}

#[test]
fn a_set_the_portal_left_unanswered_is_bound_by_the_next_session_and_a_refused_one_is_not() {
    let refused = DbusError::Refused { what: "GlobalShortcuts binding", reason: "cancelled" };
    let unanswered = DbusError::DeadlineExceeded { call: "GlobalShortcuts binding" };
    for (error, bound_again) in [(unanswered, true), (refused, false)] {
        let mut wanted = Wanted::default();
        wanted.shortcuts.insert("hotkey-1".to_owned(), hotkey(1));
        let mut turn = Turn::default();
        let list = turn.start(&wanted);
        let next = turn.answered(&mut wanted, list, Err(error.clone()), &unheard);
        assert!(next.is_none(), "{error:?} had the holder ask at once again: {next:?}");
        let rebind = turn.rebind();
        assert_eq!(
            matches!(&rebind, Some(Rebind::These(list)) if *list == [hotkey(1)]),
            bound_again,
            "after {error:?} the session after a restart binds {rebind:?}"
        );
        // A call for the same shortcut asks for it again, as after a refusal.
        let (answer, _answered) = oneshot::channel();
        assert!(turn.take(&mut wanted, Ask { shortcut: hotkey(1), edges: None, answer }));
        assert!(turn.bind_at.is_some(), "a call after {error:?} is bound");
        assert!(matches!(turn.rebind(), Some(Rebind::Whole)), "with the whole set");
    }
}

/// The hotkey `n`, as the portal knows it.
fn hotkey(n: u32) -> Shortcut {
    Shortcut { id: format!("hotkey-{n}"), description: format!("Shortcut {n}"), trigger: None }
}

#[test]
fn a_call_before_a_reopened_sessions_bind_is_bound_with_the_whole_set() {
    let mut wanted = Wanted::default();
    wanted.shortcuts.insert("hotkey-1".to_owned(), hotkey(1));
    // A session opened to bind what the desktop had again, as `serve` starts it, takes an ask
    // that came while it opened, before its bind starts, as `serve`'s ask arm takes it.
    let first = Some(Rebind::These(vec![hotkey(1)]));
    let mut turn = Turn { first, bind_at: Some(Instant::now()), ..Turn::default() };
    let (answer, mut answered) = oneshot::channel();
    turn.take(&mut wanted, Ask { shortcut: hotkey(2), edges: None, answer });
    assert_eq!(answered.try_recv().ok(), Some(Ok(())), "the call is answered");
    let next = turn.rebind();
    assert!(matches!(next, Some(Rebind::Whole)), "a session after this one binds {next:?}");
    assert_eq!(turn.start(&wanted), [hotkey(1), hotkey(2)], "its bind lists the ask's shortcut");
}

#[test]
fn the_sender_of_a_watch_that_ended_is_let_go_at_the_next_ask() {
    let dictation = Shortcut {
        id: "dictation".to_owned(),
        description: "Hold to dictate".to_owned(),
        trigger: None,
    };
    let mut wanted = Wanted::default();
    let mut callers = Vec::new();
    let mut ask = |shortcut: Shortcut, edges| {
        let (answer, answered) = oneshot::channel();
        callers.push(answered);
        Ask { shortcut, edges, answer }
    };
    let (edges, mut subscribed) = mpsc::channel(EDGES);
    assert!(wanted.take(ask(dictation.clone(), Some(edges))));
    for _ in 0..3 {
        let (edges, events) = mpsc::channel(EDGES);
        assert!(wanted.take(ask(dictation.clone(), Some(edges))));
        // The watch's `Subscription` drops, and its end of the channel with it.
        drop(events);
    }
    assert!(wanted.take(ask(hotkey(1), None)));
    assert_eq!(wanted.listeners.len(), 1, "the watch still subscribed alone is kept");
    wanted.send(KeyEdge::Down);
    let down = ShellInputEvent::DictationKey(KeyEdge::Down);
    assert_eq!(subscribed.try_recv().ok(), Some(down), "and it hears the key");
}

#[test]
fn a_hotkey_whose_release_never_came_is_pressed_again_once_its_signals_pause() {
    let reported = RefCell::new(Vec::new());
    let report = |event| reported.borrow_mut().push(event);
    let (edges, mut heard) = mpsc::channel(EDGES);
    let mut wanted = Wanted { listeners: vec![edges], ..Wanted::default() };
    let at = |ms: u64| MonoTime(ms * 1_000_000);
    let mut send = |event: ShortcutEvent, ms: u64| wanted.hand_on(Some(event), at(ms), &report);
    let activated = |id: &str, ms| ShortcutEvent::Activated(id.to_owned(), ms);
    // No `Deactivated` between: a press, repeats each less than the gap after the one before,
    // and an `Activated` the whole gap after the last.
    for ms in [0, 500, 1_099, 1_699] {
        send(activated("hotkey-1", ms), ms).unwrap();
        send(activated("dictation", ms), ms).unwrap();
    }
    let press = LinuxShellEvent::Hotkey { id: 1, made: None };
    assert_eq!(*reported.borrow(), [press.clone(), press], "at 0 and 1699 ms alone");
    assert_eq!(heard.try_recv().ok(), Some(ShellInputEvent::DictationKey(KeyEdge::Down)));
    assert!(heard.try_recv().is_err(), "the dictation key went down once, its edges as before");
    send(ShortcutEvent::Deactivated("hotkey-1".to_owned()), 1_700).unwrap();
    send(activated("hotkey-1", 1_701), 1_701).unwrap();
    assert_eq!(reported.borrow().len(), 3, "a release makes the next Activated a press at once");
}

#[test]
fn a_press_is_vouched_for_once_its_session_has_heard_another_and_the_key_was_let_go() {
    let reported = RefCell::new(Vec::new());
    let report = |event| reported.borrow_mut().push(event);
    let mut wanted = Wanted::default();
    let send = |wanted: &mut Wanted, down: bool, ms: u64| {
        let id = "hotkey-1".to_owned();
        let event =
            if down { ShortcutEvent::Activated(id, ms) } else { ShortcutEvent::Deactivated(id) };
        wanted.hand_on(Some(event), MonoTime(ms * 1_000_000), &report).unwrap();
        // What the event was reported as, if at all.
        reported.borrow_mut().pop()
    };
    let press = |made: Option<u64>| {
        let made = made.map(|ms| MonoTime(ms * 1_000_000));
        Some(LinuxShellEvent::Hotkey { id: 1, made })
    };
    assert_eq!(send(&mut wanted, true, 0), press(None), "the session's first");
    // GNOME's longest delay before a held key's first repeat, which is past the press's gap.
    assert_eq!(send(&mut wanted, true, 2_000), press(None), "a repeat, or a press");
    assert_eq!(send(&mut wanted, true, 2_030), None, "and the next repeat");
    assert_eq!(send(&mut wanted, false, 2_040), None, "let go");
    assert_eq!(send(&mut wanted, true, 2_631), press(Some(2_631)), "a new press, for certain");
    wanted.session_ended();
    assert_eq!(send(&mut wanted, true, 9_000), press(None), "the next session's first");
    assert_eq!(send(&mut wanted, false, 9_001), None, "let go");
    assert_eq!(send(&mut wanted, true, 9_601), press(Some(9_601)), "and its second");
}

#[test]
fn a_held_keys_repeat_the_holder_reads_after_a_stall_is_not_vouched_for() {
    let reported = RefCell::new(Vec::new());
    let report = |event| reported.borrow_mut().push(event);
    let mut wanted = Wanted::default();
    // `None` for the time is a release.
    let mut send = |time: Option<u64>, read: u64| {
        let id = "hotkey-1".to_owned();
        let event = match time {
            Some(time) => ShortcutEvent::Activated(id, time),
            None => ShortcutEvent::Deactivated(id),
        };
        wanted.hand_on(Some(event), MonoTime(read * 1_000_000), &report).unwrap();
    };
    send(Some(0), 0);
    send(None, 100);
    // Held from 3 s for longer than any delay before a first repeat, its repeats 30 ms apart.
    send(Some(3_000), 3_000);
    for time in (3_500..=6_500).step_by(30) {
        send(Some(time), time);
    }
    assert_eq!(reported.borrow().len(), 2, "the repeats are no press");
    // The next, which the holder reads 700 ms late: past the gap by its own reading.
    send(Some(6_530), 7_230);
    let last = LinuxShellEvent::Hotkey { id: 1, made: None };
    assert_eq!(reported.borrow().len(), 3, "taken for a press");
    assert_eq!(reported.borrow().last(), Some(&last), "which its time does not vouch for");
}
