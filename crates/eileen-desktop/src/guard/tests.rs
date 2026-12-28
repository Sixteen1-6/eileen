//! Tests of the checks before each input event: its window, the points, the foreground and the
//! tier.

use eileen_contracts::desktop::{Rect, WindowInfo, WindowRef};
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::Tier;
use proptest::prelude::*;

use super::{Delivery, Event, Guard, PointWindow, Refusal};
use crate::state::reference_to;

const FRAME: Rect = Rect { x: 0, y: 0, w: 800, h: 600 };

fn window(hwnd: i64, pid: u32, process: &str) -> WindowInfo {
    WindowInfo {
        hwnd,
        pid,
        process: process.to_owned(),
        exe_version: None,
        title: Untrusted::new("Claude - Eileen - private".to_owned()),
        class: "Window".to_owned(),
        monitor_ordinal: Some(1),
        frame_rect: FRAME,
        z_order: 0,
        is_minimized: false,
        is_cloaked: false,
        is_foreground: false,
        is_eileen: false,
        is_private: false,
        url_host: None,
    }
}

fn eileens() -> WindowInfo {
    WindowInfo { is_eileen: true, ..window(90, 900, "eileen-hud.exe") }
}

fn guard() -> Guard {
    let apps = ["KeePassXC.exe", "Signal"];
    Guard::new(&apps.map(str::to_owned))
}

/// A window at a point that no other one owns.
const fn alone(window: &WindowInfo) -> PointWindow<'_> {
    PointWindow { window, owners: &[] }
}

/// An event for a window that is in front, and as risky as when it was allowed.
fn event<'a>(window: &'a WindowInfo, delivery: Delivery<'a>) -> Event<'a> {
    let named = reference_to(window);
    Event {
        named,
        frame: Some(FRAME),
        window: Some(window),
        delivery,
        front: Some(named),
        allowed: Tier::Reversible,
        tier: Tier::Reversible,
    }
}

#[test]
fn some_windows_take_no_input() {
    let guard = guard();
    let private = |process| WindowInfo { is_private: true, ..window(1, 10, process) };
    for (window, expected) in [
        (eileens(), Some(Refusal::EileensWindow)),
        (WindowInfo { is_eileen: true, ..private("") }, Some(Refusal::EileensWindow)),
        (window(1, 10, "Claude.exe"), Some(Refusal::ClaudesWindow)),
        (window(1, 10, "claude"), Some(Refusal::ClaudesWindow)),
        (private("chrome.exe"), Some(Refusal::PrivateWindow)),
        (window(1, 10, "KEEPASSXC"), Some(Refusal::PrivateWindow)),
        (window(1, 10, "signal.exe"), Some(Refusal::PrivateWindow)),
        (window(1, 10, " "), Some(Refusal::UnknownApp)),
        (window(1, 10, ".exe"), Some(Refusal::UnknownApp)),
        (window(1, 10, "consent.exe"), Some(Refusal::PersonCheck)),
        (window(1, 10, "CredentialUIBroker.exe"), Some(Refusal::PersonCheck)),
        (window(1, 10, "LogonUI.exe"), Some(Refusal::PersonCheck)),
        (window(1, 10, "SecurityAgent"), Some(Refusal::PersonCheck)),
        (window(1, 10, "coreautha"), Some(Refusal::PersonCheck)),
        (window(1, 10, "loginwindow"), Some(Refusal::PersonCheck)),
        (private("SecurityAgent"), Some(Refusal::PersonCheck)),
        // Whatever its title says, and only by the whole name of the process.
        (window(1, 10, "notepad.exe"), None),
        (window(1, 10, "claudette.exe"), None),
        (window(1, 10, "WindowsTerminal.exe"), None),
    ] {
        assert_eq!(guard.protects(&window), expected, "{}", window.process);
        let by_uia = guard.check(&event(&window, Delivery::Background));
        assert_eq!(by_uia.err(), expected, "{}", window.process);
        // Over the window of another app, too.
        let editor = self::window(2, 20, "notepad.exe");
        let points = [Some(alone(&window))];
        let clicked = guard.check(&event(&editor, Delivery::AtPoints(&points))).err();
        let covered = Refusal::Covered(reference_to(&window));
        assert_eq!(clicked, Some(expected.unwrap_or(covered)));
    }
}

#[test]
fn the_programs_that_ask_for_a_password_on_linux_take_no_input_and_gnome_shell_does() {
    for process in [
        "polkit-gnome-authentication-agent-1",
        "polkit-kde-authentication-agent-1",
        "polkit-mate-authentication-agent-1",
        "polkit-ukui-authentication-agent-1",
        "budgie-polkit-dialog",
        "gnome-flashback-polkit",
        "hyprpolkitagent",
        "lxpolkit",
        "lxqt-policykit-agent",
        "xfce-polkit",
        "gcr-prompter",
        "pinentry-efl",
        "pinentry-fltk",
        "pinentry-gtk-2",
        "pinentry-qt",
        "pinentry-qt4",
        "pinentry-qt5",
        "pinentry-tqt",
        "pinentry-x2go",
        "gnome-ssh-askpass",
        "ksshaskpass",
        "lxqt-openssh-askpass",
        "ssh-askpass",
        "ssh-askpass-fullscreen",
        "cvsaskpass",
        "enlightenment_askpass",
        "kdesvnaskpass",
        "qtc-askpass",
        "kdesu",
        "lxqt-sudo",
        "kwalletd6",
        "ksecretd",
        "ksecretprompter",
        "kscreenlocker_greet",
        // As Linux names them, since they hide their executable.
        "kscreenlocker_g",
        "polkit-kde-auth",
    ] {
        let asks = guard().protects(&window(1, 10, process));
        assert_eq!(asks, Some(Refusal::PersonCheck), "{process}");
    }
    // Its window is always there, so as one of these it would keep every other from being pressed.
    for process in ["gnome-shell", "gnome-flashback", "seahorse", "pinentry-qt-editor"] {
        assert_eq!(guard().protects(&window(1, 10, process)), None, "{process}");
    }
}

#[test]
fn an_app_is_the_one_that_the_user_named_when_it_reads_the_same() {
    for (named, process) in [
        ("Signal", "\u{200e}Signal.exe"),
        ("\u{feff}Signal.exe ", "signal"),
        ("Signal", "Sig\u{2060}nal"),
        ("Signal\u{200b}", "Signal.exe"),
        ("Signal", "S\u{ad}ig\u{200c}n\u{200d}a\u{180e}l\u{3164}.exe"),
        ("Signal\u{fe0f}", "SIGNAL"),
        ("Mail\u{a0}App", "mail app.exe"),
        ("\u{fc}bersicht", "\u{dc}bersicht.exe"),
    ] {
        let guard = Guard::new(&[named.to_owned()]);
        let window = window(1, 10, process);
        assert!(guard.is_private(&window), "{named:?} {process:?}");
        assert_eq!(guard.protects(&window), Some(Refusal::PrivateWindow));
    }
}

#[test]
fn an_app_whose_name_cannot_be_read_may_be_one_that_the_user_named() {
    let unreadable = window(1, 10, "\u{200e}");
    assert!(guard().is_private(&unreadable));
    assert!(!Guard::new(&[]).is_private(&unreadable), "the user named none");
    let tab = WindowInfo { is_private: true, ..window(1, 10, "chrome.exe") };
    assert!(Guard::new(&[]).is_private(&tab));
}

#[test]
fn only_the_cores_stop_reaches_claude_or_a_private_app_and_never_eileen_or_a_password_window() {
    let guard = guard();
    let stop = |window: &WindowInfo| guard.check(&event(window, Delivery::Stop));
    assert_eq!(stop(&window(1, 10, "Claude.exe")), Ok(()));
    assert_eq!(stop(&window(1, 10, "signal.exe")), Ok(()));
    assert_eq!(stop(&window(1, 10, "codex.exe")), Ok(()));
    assert_eq!(stop(&eileens()), Err(Refusal::EileensWindow));
    assert_eq!(stop(&window(1, 10, "")), Err(Refusal::UnknownApp));
    assert_eq!(stop(&window(1, 10, "coreautha")), Err(Refusal::PersonCheck));
    let agent = window(1, 10, "Claude.exe");
    let behind = Event { front: None, ..event(&agent, Delivery::Stop) };
    assert_eq!(guard.check(&behind), Ok(()), "it takes no foreground");
}

#[test]
fn the_window_has_to_be_the_one_the_call_names() {
    let guard = guard();
    let editor = window(1, 10, "notepad.exe");
    let now = event(&editor, Delivery::Background);
    assert_eq!(guard.check(&now), Ok(()));
    assert_eq!(guard.check(&Event { window: None, ..now }), Err(Refusal::Closed));
    for other in [window(1, 99, "notepad.exe"), window(2, 10, "notepad.exe")] {
        let reused = Event { window: Some(&other), ..now };
        assert_eq!(guard.check(&reused), Err(Refusal::Closed));
    }
}

#[test]
fn a_point_counts_only_while_the_window_is_where_it_was() {
    let guard = guard();
    let editor = window(1, 10, "notepad.exe");
    let points = [Some(alone(&editor))];
    let click = event(&editor, Delivery::AtPoints(&points));
    assert_eq!(guard.check(&click), Ok(()));
    for frame in [Rect { x: 40, ..FRAME }, Rect { w: 900, ..FRAME }] {
        let since = Event { frame: Some(frame), ..click };
        assert_eq!(guard.check(&since), Err(Refusal::Moved));
        // Keys and UI Automation do not care where the window is.
        for delivery in [Delivery::Keys, Delivery::Background, Delivery::Stop] {
            assert_eq!(guard.check(&Event { delivery, ..since }), Ok(()), "{delivery:?}");
        }
    }
    assert_eq!(guard.check(&Event { frame: None, ..click }), Err(Refusal::NotSeen));
    let keys = Event { frame: None, ..event(&editor, Delivery::Keys) };
    assert_eq!(guard.check(&keys), Ok(()));
}

#[test]
fn a_point_has_to_be_on_the_window_or_on_one_it_owns() {
    let guard = guard();
    let explorer = window(1, 10, "explorer.exe");
    let taskbar = window(2, 10, "explorer.exe");
    let other = window(3, 20, "notepad.exe");
    let check = |points: &[Option<PointWindow<'_>>]| {
        guard.check(&event(&explorer, Delivery::AtPoints(points)))
    };
    let owned = |window| Some(PointWindow { window, owners: &[1] });
    let covered = |window| Err(Refusal::Covered(reference_to(window)));
    assert_eq!(check(&[Some(alone(&explorer))]), Ok(()));
    assert_eq!(check(&[owned(&taskbar)]), Ok(()), "a menu, a list or a dialog of its own");
    assert_eq!(
        check(&[Some(alone(&taskbar))]),
        covered(&taskbar),
        "the same process is not enough"
    );
    assert_eq!(check(&[owned(&other)]), covered(&other), "nor is an owner in another process");
    assert_eq!(check(&[None]), Err(Refusal::UnknownAtPoint));
    assert_eq!(check(&[]), Err(Refusal::UnknownAtPoint));
    // A dialog of a window, and a list that belongs to the dialog.
    let dialog = window(4, 10, "explorer.exe");
    let list = window(5, 10, "explorer.exe");
    let in_dialog = |window, owners| {
        let points = [Some(PointWindow { window, owners })];
        guard.check(&event(&dialog, Delivery::AtPoints(&points)))
    };
    assert_eq!(in_dialog(&dialog, &[1]), Ok(()));
    assert_eq!(in_dialog(&list, &[4, 1]), Ok(()));
    assert_eq!(in_dialog(&explorer, &[]), covered(&explorer), "the window it belongs to");
    let list = Some(PointWindow { window: &list, owners: &[4, 1] });
    assert_eq!(check(&[list]), Ok(()), "the list is the window's as well");
    // A drag, by both its ends.
    assert_eq!(check(&[Some(alone(&explorer)), owned(&taskbar)]), Ok(()));
    assert_eq!(check(&[Some(alone(&explorer)), Some(alone(&taskbar))]), covered(&taskbar));
    assert_eq!(check(&[Some(alone(&explorer)), None]), Err(Refusal::UnknownAtPoint));
}

#[test]
fn keys_and_the_mouse_need_the_window_in_front() {
    let guard = guard();
    let editor = window(1, 10, "notepad.exe");
    let dialog = WindowRef { hwnd: 5, pid: 10 };
    let points = [Some(alone(&editor))];
    for front in [Some(dialog), None] {
        for delivery in [Delivery::Keys, Delivery::AtPoints(&points)] {
            let behind = Event { front, ..event(&editor, delivery) };
            assert_eq!(guard.check(&behind), Err(Refusal::NotInFront(front)), "{delivery:?}");
        }
        let behind = Event { front, ..event(&editor, Delivery::Background) };
        assert_eq!(guard.check(&behind), Ok(()));
    }
}

#[test]
fn a_dialog_that_a_click_opened_takes_the_next_click_but_no_keys() {
    let guard = guard();
    let editor = window(1, 10, "notepad.exe");
    let dialog = window(5, 10, "notepad.exe");
    let on_dialog = Some(PointWindow { window: &dialog, owners: &[1] });
    let on_editor = Some(alone(&editor));
    let front = Some(reference_to(&dialog));
    for (points, expected) in [
        (&[on_dialog][..], Ok(())),
        (&[on_editor, on_dialog], Ok(())),
        (&[on_editor], Err(Refusal::NotInFront(front))),
    ] {
        let click = Event { front, ..event(&editor, Delivery::AtPoints(points)) };
        assert_eq!(guard.check(&click), expected, "{points:?}");
    }
    let keys = Event { front, ..event(&editor, Delivery::Keys) };
    assert_eq!(guard.check(&keys), Err(Refusal::NotInFront(front)));
}

#[test]
fn an_event_that_now_needs_more_than_was_allowed_is_not_sent() {
    let guard = guard();
    let chat = window(1, 10, "slack.exe");
    let points = [Some(alone(&chat))];
    for delivery in [Delivery::Background, Delivery::Keys, Delivery::AtPoints(&points)] {
        let judged =
            |allowed, tier| guard.check(&Event { allowed, tier, ..event(&chat, delivery) });
        for tier in [Tier::Consequential, Tier::Blocked] {
            assert_eq!(judged(Tier::Reversible, tier), Err(Refusal::Riskier(tier)));
        }
        assert_eq!(
            judged(Tier::Consequential, Tier::Blocked),
            Err(Refusal::Riskier(Tier::Blocked))
        );
        assert_eq!(judged(Tier::Consequential, Tier::Consequential), Ok(()), "the user said yes");
        assert_eq!(judged(Tier::Consequential, Tier::Reversible), Ok(()));
    }
}

#[test]
fn the_first_thing_wrong_is_the_one_that_is_said() {
    let guard = guard();
    let editor = window(1, 10, "notepad.exe");
    let other = window(2, 20, "slack.exe");
    let points = [Some(alone(&other))];
    let wrong = Event {
        frame: Some(Rect::default()),
        front: None,
        tier: Tier::Blocked,
        ..event(&editor, Delivery::AtPoints(&points))
    };
    assert_eq!(guard.check(&wrong), Err(Refusal::Moved));
    let wrong = Event { frame: Some(FRAME), ..wrong };
    assert_eq!(guard.check(&wrong), Err(Refusal::Covered(reference_to(&other))));
    let points = [Some(alone(&editor))];
    let wrong = Event { delivery: Delivery::AtPoints(&points), ..wrong };
    assert_eq!(guard.check(&wrong), Err(Refusal::NotInFront(None)));
    let front = wrong.window.map(reference_to);
    assert_eq!(guard.check(&Event { front, ..wrong }), Err(Refusal::Riskier(Tier::Blocked)));
}

fn any_window() -> impl Strategy<Value = WindowInfo> {
    let apps = vec!["notepad.exe", "Claude.exe", "keepassxc", "SecurityAgent", ""];
    let process = proptest::sample::select(apps);
    let flags = (proptest::bool::weighted(0.1), proptest::bool::weighted(0.1));
    (1_i64..4, 1_u32..3, process, flags).prop_map(|(hwnd, pid, process, flags)| WindowInfo {
        is_eileen: flags.0,
        is_private: flags.1,
        ..window(hwnd, pid, process)
    })
}

fn any_tier() -> impl Strategy<Value = Tier> {
    proptest::sample::select(vec![Tier::Reversible, Tier::Consequential, Tier::Blocked])
}

proptest! {
    /// Whatever the desktop looks like, an event that is sent meets every rule, and one that
    /// meets every rule is sent.
    #[test]
    fn an_event_is_sent_only_when_every_rule_holds(
        window in proptest::option::weighted(0.9, any_window()),
        named in (1_i64..4, 1_u32..3),
        frame in proptest::option::of(proptest::sample::select(vec![FRAME, Rect::default()])),
        points in proptest::collection::vec(
            proptest::option::weighted(
                0.9,
                (any_window(), proptest::collection::vec(1_i64..4, 0..3)),
            ),
            0..3,
        ),
        front in proptest::option::weighted(0.9, (1_i64..4, 1_u32..3)),
        kind in 0_u8..4,
        (allowed, tier) in (any_tier(), any_tier()),
    ) {
        let guard = guard();
        let points: Vec<_> = points
            .iter()
            .map(|point| {
                let (window, owners) = point.as_ref()?;
                Some(PointWindow { window, owners })
            })
            .collect();
        let delivery = match kind {
            0 => Delivery::Background,
            1 => Delivery::Keys,
            2 => Delivery::Stop,
            _ => Delivery::AtPoints(&points),
        };
        let named = WindowRef { hwnd: named.0, pid: named.1 };
        let front = front.map(|(hwnd, pid)| WindowRef { hwnd, pid });
        let window = window.as_ref();
        let event = Event { named, frame, window, delivery, front, allowed, tier };

        let takes_input = window.is_some_and(|window| match guard.protects(window) {
            None => true,
            Some(Refusal::ClaudesWindow | Refusal::PrivateWindow) => kind == 2,
            Some(_) => false,
        });
        let is_clear = points.iter().all(|point| {
            point.is_some_and(|point| {
                guard.protects(point.window).is_none()
                    && point.window.pid == named.pid
                    && (point.window.hwnd == named.hwnd || point.owners.contains(&named.hwnd))
            })
        });
        let is_under =
            points.iter().flatten().any(|point| front == Some(reference_to(point.window)));
        let is_by_input = kind == 1 || kind == 3;
        let expected = takes_input
            && window.map(reference_to) == Some(named)
            && (kind != 3 || (is_clear && !points.is_empty() && frame == Some(FRAME)))
            && (!is_by_input || front == Some(named) || (kind == 3 && is_under))
            && tier <= allowed;
        prop_assert_eq!(guard.check(&event).is_ok(), expected);
    }
}
