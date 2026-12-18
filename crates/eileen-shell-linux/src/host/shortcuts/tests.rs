//! The holder's rules over a `Turn` or a `Wanted` the test builds: what follows an owner's
//! change, an ask and a session's end.

use eileen_dbus_linux::OwnerChange;
use eileen_platform::PlatformError;
use zbus::message::Sequence;
use zbus::names::{OwnedBusName, OwnedUniqueName, UniqueName};

use super::{BACKENDS, Next, PORTAL, Rebind, Shortcut, ShortcutEvent, Turn, Wanted};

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
            matches!(&gone, Some(Next::Again(Some(Rebind::These(list)))) if *list == held),
            "{name} with no owner ended a session as {gone:?}"
        );
        let next = turn.after_backend(&change_of(name, None, Some(":1.40")));
        assert!(next.is_none(), "{name}'s next owner ended a session as {next:?}");
        let replaced = turn.after_backend(&change_of(name, Some(":1.30"), Some(":1.40")));
        assert!(
            matches!(&replaced, Some(Next::Again(Some(Rebind::These(list)))) if *list == held),
            "{name} replaced ended a session as {replaced:?}"
        );
    }
    let gtk = "org.freedesktop.impl.portal.desktop.gtk";
    let other = turn.after_backend(&change_of(gtk, Some(":1.30"), None));
    assert!(other.is_none(), "a backend with no GlobalShortcuts ended a session as {other:?}");
    let refused = Turn { had_bind: true, ..Turn::default() };
    let nothing = refused.after_backend(&change_of(BACKENDS[0], Some(":1.30"), None));
    assert!(matches!(nothing, Some(Next::Again(None))), "with nothing bound, {nothing:?}");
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
        let ended = Wanted::default().hand_on(event.clone(), &|_event| {}).unwrap_err();
        let answered = super::super::unavailable("global hotkey")(ended);
        assert!(
            matches!(answered, PlatformError::Io { what: "GlobalShortcuts session", .. }),
            "{event:?} reached a waiting call as {answered:?}, not as Unavailable"
        );
    }
}
