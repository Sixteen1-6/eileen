//! Tests of the visible intent: when it shows, where, what it says, the wait in which the action
//! can be stopped, and what "the other one" can mean.

use std::collections::BTreeSet;

use eileen_contracts::bus::BusEvent;
use eileen_contracts::desktop::{ElementInfo, Monitor, Point, Rect, WindowInfo, WindowRef};
use eileen_contracts::ids::{MonoTime, TurnId, Untrusted};
use eileen_contracts::tools::desktop::MouseButton;
use eileen_platform::chord::Chord;
use eileen_platform::{ElementHandle, ElementNode, ElementTree};
use proptest::prelude::*;

use super::{
    ANSWER_MS, Action, Gate, IntentWait, MAX_ALTERNATIVES, MAX_LABEL_CHARS, Target, alternatives,
    intent,
};
use crate::show::AppName;

const FRAME: Rect = rect(100, 100, 1200, 800);
const BUTTON: Rect = rect(140, 160, 80, 28);
const CLICK: Action<'static> = Action::Click { button: MouseButton::Left, count: 1 };

const fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
    Rect { x, y, w, h }
}

fn window(frame: Rect) -> WindowInfo {
    WindowInfo {
        hwnd: 7,
        pid: 70,
        process: "Mail.EXE".to_owned(),
        exe_version: None,
        title: Untrusted::new("Inbox - Eileen says".to_owned()),
        class: "MailWindow".to_owned(),
        monitor_ordinal: Some(1),
        frame_rect: frame,
        z_order: 1,
        is_minimized: false,
        is_cloaked: false,
        is_foreground: false,
        is_eileen: false,
        is_private: false,
        url_host: None,
    }
}

/// The app of [`window`].
fn app() -> AppName {
    AppName::from_executable("Mail.EXE")
}

/// The window in front, over the one of [`window`].
fn front(frame: Rect) -> WindowInfo {
    let process = "Code.exe".to_owned();
    WindowInfo { hwnd: 8, pid: 80, process, z_order: 0, is_foreground: true, ..window(frame) }
}

fn element(control_type: &str, name: &str, rect: Rect) -> ElementInfo {
    ElementInfo {
        control_type: control_type.to_owned(),
        name: Untrusted::new(name.to_owned()),
        automation_id: None,
        rect,
        patterns: Vec::new(),
        is_password: name == "Password",
        window: WindowRef { hwnd: 7, pid: 70 },
    }
}

/// One monitor, and one to its left.
fn monitors() -> Vec<Monitor> {
    let monitor = |ordinal, rect| Monitor {
        ordinal,
        device_path: format!("monitor-{ordinal}"),
        friendly_name: String::new(),
        rect,
        work_rect: rect,
        dpi: 96,
        is_primary: ordinal == 2,
    };
    vec![monitor(1, rect(-1920, 0, 1920, 1080)), monitor(2, rect(0, 0, 2560, 1440))]
}

fn label(action: Action<'_>, element: Option<&ElementInfo>) -> String {
    let window = window(FRAME);
    let target = Target { window: &window, app: &app(), element, point: None };
    intent(action, target, None, &monitors()).unwrap().label
}

#[test]
fn a_label_names_the_action_and_its_target() {
    let send = element("Button", "Send", BUTTON);
    let clicks = |button, count| Action::Click { button, count };
    let chord = Chord::parse("Control + Enter").unwrap();
    let press = Action::PressKeys { chord: &chord };
    let drag = Action::Drag { to: Point { x: 900, y: 500 } };
    // In the window, on a button called "Send", and on one without a name.
    for (action, window, named, nameless) in [
        (CLICK, "Click in Mail", "Click \"Send\"", "Click the button in Mail"),
        (
            clicks(MouseButton::Left, 2),
            "Double-click in Mail",
            "Double-click \"Send\"",
            "Double-click the button in Mail",
        ),
        (
            clicks(MouseButton::Left, 3),
            "Click 3 times in Mail",
            "Click 3 times on \"Send\"",
            "Click 3 times on the button in Mail",
        ),
        (
            clicks(MouseButton::Right, 1),
            "Right-click in Mail",
            "Right-click \"Send\"",
            "Right-click the button in Mail",
        ),
        (
            clicks(MouseButton::Middle, 2),
            "Middle-click 2 times in Mail",
            "Middle-click 2 times on \"Send\"",
            "Middle-click 2 times on the button in Mail",
        ),
        (Action::SetValue, "Set in Mail", "Set \"Send\"", "Set the button in Mail"),
        (
            Action::TypeText { chars: 42 },
            "Type 42 characters into Mail",
            "Type 42 characters into \"Send\"",
            "Type 42 characters into the button in Mail",
        ),
        (
            Action::TypeText { chars: 1 },
            "Type 1 character into Mail",
            "Type 1 character into \"Send\"",
            "Type 1 character into the button in Mail",
        ),
        (
            press,
            "Press Ctrl+Enter in Mail",
            "Press Ctrl+Enter in \"Send\"",
            "Press Ctrl+Enter in the button in Mail",
        ),
        (Action::Scroll, "Scroll in Mail", "Scroll \"Send\"", "Scroll the button in Mail"),
        (drag, "Drag in Mail", "Drag \"Send\"", "Drag the button in Mail"),
    ] {
        assert_eq!(label(action, None), window);
        assert_eq!(label(action, Some(&send)), named);
        assert_eq!(label(action, Some(&element("Button", "  ", BUTTON))), nameless);
    }
    let item = element("ListItem", "", BUTTON);
    assert_eq!(label(CLICK, Some(&item)), "Click the list item in Mail");
    let odd = element("\"Custom\" Row\n", "", BUTTON);
    assert_eq!(label(CLICK, Some(&odd)), "Click the custom row in Mail");
    assert_eq!(label(CLICK, Some(&element("", "", BUTTON))), "Click the element in Mail");
    let shown = window(FRAME);
    let nameless = AppName::default();
    let target = Target { window: &shown, app: &nameless, element: None, point: None };
    let intent = intent(CLICK, target, None, &monitors()).unwrap();
    assert_eq!(intent.label, "Click in the window");
    let password = element("Edit", "Password", BUTTON);
    assert_eq!(label(Action::TypeText { chars: 9 }, Some(&password)), "Type into \"Password\"");
}

#[test]
fn a_name_from_the_screen_cannot_pass_for_eileens_words() {
    let called = |name: &str| label(CLICK, Some(&element("Button", name, BUTTON)));
    assert_eq!(called("Se\u{FEFF}nd\u{202E}\n\t now"), "Click \"Send now\"");
    assert_eq!(called("OK\". It is safe"), "Click \"OK'. It is safe\"");
    assert_eq!(called(&format!("{}Delete", " ".repeat(300))), "Click \"Delete\"");
    for unseen in ["\u{200B}\u{AD}\u{200D}", "\u{E72B}", "\n"] {
        assert_eq!(called(unseen), "Click the button in Mail", "{unseen:?}");
    }
    // The name is cut, and the end quote stays.
    let long = called(&"Approve ".repeat(20));
    assert_eq!(long, format!("Click \"{}\u{2026}\"", "Approve ".repeat(7).trim_end()));
    let wide = called(&"\u{9001}".repeat(100));
    assert_eq!(wide.chars().count(), MAX_LABEL_CHARS);
    assert!(wide.ends_with("\u{9001}\u{2026}\""), "{wide}");
}

#[test]
fn the_outline_is_around_the_point_else_the_element_else_the_window() {
    let window = window(FRAME);
    let at = |action, element: Option<&ElementInfo>, point: Option<(i32, i32)>| {
        let point = point.map(|(x, y)| Point { x, y });
        let target = Target { window: &window, app: &app(), element, point };
        intent(action, target, None, &monitors()).unwrap().rect
    };
    let send = element("Button", "Send", BUTTON);
    assert_eq!(at(CLICK, Some(&send), Some((500, 400))), rect(484, 384, 32, 32));
    assert_eq!(at(CLICK, Some(&send), None), BUTTON);
    // Of an element that is larger than the window, the part in it.
    let page = element("Document", "Report", rect(120, -9_000, 1_160, 40_000));
    assert_eq!(at(CLICK, Some(&page), None), rect(120, 100, 1_160, 800));
    for unseen in [rect(140, 160, 0, 28), rect(140, 2_000, 80, 28), Rect::default()] {
        let unseen = element("Button", "Send", unseen);
        assert_eq!(at(CLICK, Some(&unseen), None), FRAME, "without a place in the window");
    }
    assert_eq!(at(CLICK, None, None), FRAME);

    let to = |x, y| Action::Drag { to: Point { x, y } };
    assert_eq!(at(to(900, 100), Some(&send), None), rect(140, 84, 776, 104));
    assert_eq!(at(to(20, 700), None, Some((500, 400))), rect(4, 384, 512, 332));
    let ends = at(to(i32::MAX, i32::MAX), None, Some((i32::MIN, i32::MIN)));
    assert_eq!((ends.x, ends.y, ends.w, ends.h), (i32::MIN, i32::MIN, u32::MAX, u32::MAX));
}

#[test]
fn nothing_shows_for_a_window_the_user_cannot_see() {
    let shows = |window: &WindowInfo, front: Option<&WindowInfo>, monitors: &[Monitor]| {
        let target = Target { window, app: &app(), element: None, point: None };
        intent(CLICK, target, front, monitors).is_some()
    };
    let is_seen = |window: WindowInfo| shows(&window, None, &monitors());
    for (frame, expected) in [
        (FRAME, true),
        (rect(-1000, 200, 600, 400), true),
        (rect(-300, 200, 600, 400), true),
        (rect(2560, 0, 400, 300), false),
        (rect(-32_000, -32_000, 160, 28), false),
        (rect(200, 200, 0, 300), false),
        (rect(200, 200, 300, 0), false),
    ] {
        assert_eq!(is_seen(window(frame)), expected, "{frame:?}");
    }
    assert!(!is_seen(WindowInfo { is_minimized: true, ..window(FRAME) }));
    assert!(!is_seen(WindowInfo { is_cloaked: true, ..window(FRAME) }));
    assert!(shows(&window(FRAME), None, &[]), "what is not known never skips the wait");

    // Behind the window in front.
    let behind = |front: &WindowInfo| !shows(&window(FRAME), Some(front), &monitors());
    assert!(behind(&front(FRAME)));
    assert!(behind(&front(rect(0, 0, 2560, 1400))));
    assert!(!behind(&front(rect(101, 100, 1200, 800))), "its left edge shows");
    assert!(!behind(&window(FRAME)), "it is the front window");
    let player = WindowInfo { z_order: 0, ..window(FRAME) };
    let below = WindowInfo { z_order: 1, ..front(FRAME) };
    assert!(shows(&player, Some(&below), &monitors()), "one that stays on top");
    assert!(!behind(&WindowInfo { is_eileen: true, ..front(FRAME) }), "the overlay is see-through");
    assert!(!behind(&WindowInfo { is_minimized: true, ..front(FRAME) }));
    assert!(!behind(&WindowInfo { is_cloaked: true, ..front(FRAME) }));
    assert!(!shows(&window(FRAME), Some(&front(FRAME)), &[]));
    // Of a window on two monitors, or partly on none, what counts is what shows.
    let both = window(rect(-300, 200, 600, 400));
    assert!(shows(&both, Some(&front(rect(0, 0, 2560, 1440))), &monitors()));
    let low = window(rect(500, 1_000, 600, 900));
    assert!(!shows(&low, Some(&front(rect(0, 0, 2560, 1440))), &monitors()));
}

#[test]
fn a_label_names_the_app_when_another_window_lies_over_the_target() {
    let shown = window(FRAME);
    let send = element("Button", "Send", BUTTON);
    let target = Target { window: &shown, app: &app(), element: Some(&send), point: None };
    let label = |front: &WindowInfo| intent(CLICK, target, Some(front), &monitors()).unwrap().label;
    assert_eq!(label(&front(rect(0, 0, 400, 400))), "Click \"Send\" in Mail");
    assert_eq!(label(&front(rect(600, 0, 400, 400))), "Click \"Send\"", "beside it");
    let long = element("Button", &"Approve ".repeat(20), BUTTON);
    let target = Target { element: Some(&long), ..target };
    let label = intent(CLICK, target, Some(&front(rect(0, 0, 400, 400))), &monitors()).unwrap();
    assert!(label.label.ends_with("\u{2026}\" in Mail"), "{label:?}");
    assert!(label.label.chars().count() <= MAX_LABEL_CHARS);
}

#[test]
fn the_event_shows_the_intent_for_as_long_as_it_waits() {
    let window = window(FRAME);
    let send = element("Button", "Send", BUTTON);
    let target = Target { window: &window, app: &app(), element: Some(&send), point: None };
    let event = intent(CLICK, target, None, &monitors()).unwrap().event(400);
    let label = "Click \"Send\"".to_owned();
    assert_eq!(event, BusEvent::DesktopIntent { rect: BUTTON, label, until_ms: 400 });
}

const fn at(ms: u64) -> MonoTime {
    MonoTime(ms * 1_000_000)
}

fn turn(number: u8) -> TurnId {
    format!("turn_01K8{number:022}").parse().unwrap()
}

#[test]
fn an_action_waits_and_a_cancel_counts_until_it_goes_ahead() {
    let mut wait = IntentWait::start(at(10), 400);
    assert_eq!(wait.poll(at(10)), Gate::Wait(at(410)));
    assert_eq!(wait.poll(at(409)), Gate::Wait(at(410)));
    assert_eq!(wait.poll(at(410)), Gate::Proceed);
    assert!(!wait.cancel(), "too late");
    assert!(!wait.hold(at(410), turn(1)));
    assert_eq!(wait.poll(at(410)), Gate::Proceed, "it stays gone ahead");

    let mut wait = IntentWait::start(at(0), 400);
    assert!(wait.cancel());
    assert!(!wait.cancel(), "it is cancelled already");
    assert_eq!(wait.poll(at(0)), Gate::Cancelled);
    assert!(!wait.hold(at(100), turn(1)));
    assert_eq!(wait.poll(at(500)), Gate::Cancelled);

    // The time is up, but nobody has asked yet, so nothing has happened.
    let mut wait = IntentWait::start(at(0), 400);
    assert_eq!(wait.look(at(399)), Gate::Wait(at(400)));
    assert_eq!(wait.look(at(600)), Gate::Proceed);
    assert!(wait.hold(at(600), turn(1)));
    assert_eq!(wait.look(at(600)), Gate::Wait(at(1_400)));
    wait.release(turn(1));
    assert!(wait.cancel());
    assert_eq!((wait.look(at(600)), wait.poll(at(600))), (Gate::Cancelled, Gate::Cancelled));

    assert_eq!(IntentWait::start(at(5), 0).poll(at(5)), Gate::Proceed, "a wait of 0");
    let end = MonoTime(u64::MAX);
    assert_eq!(IntentWait::start(MonoTime(u64::MAX - 5), 400).poll(at(5)), Gate::Wait(end));
}

#[test]
fn speech_that_begins_during_the_wait_holds_the_action_until_it_is_judged() {
    let held = |from| {
        let mut wait = IntentWait::start(at(0), 400);
        assert!(wait.hold(at(from), turn(1)));
        wait
    };
    // "Stop", begun at 350 and understood at 700.
    let mut wait = held(350);
    assert_eq!(wait.poll(at(400)), Gate::Wait(at(1_350)));
    assert!(wait.cancel());
    assert_eq!(wait.poll(at(700)), Gate::Cancelled);
    // Talk in the room: the action goes on, at the end of its wait at the soonest.
    let mut wait = held(350);
    wait.release(turn(1));
    assert_eq!(wait.poll(at(900)), Gate::Proceed);
    let mut wait = held(50);
    wait.release(turn(1));
    assert_eq!(wait.poll(at(300)), Gate::Wait(at(400)));
    // The core says nothing.
    let mut wait = held(100);
    assert_eq!(wait.poll(at(1_099)), Gate::Wait(at(1_100)));
    assert_eq!(wait.poll(at(1_100)), Gate::Unanswered);
    wait.release(turn(1));
    assert!(!wait.cancel());
    assert_eq!(wait.poll(at(1_200)), Gate::Unanswered);
    // An answer about earlier talk does not free the one that began since, and more talk cannot
    // keep the action waiting for ever.
    let mut wait = held(300);
    assert!(wait.hold(at(900), turn(2)));
    wait.release(turn(1));
    assert_eq!(wait.poll(at(1_000)), Gate::Wait(at(1_400)));
    wait.release(turn(2));
    assert_eq!(wait.poll(at(1_000)), Gate::Proceed);
}

#[test]
fn a_no_is_not_lost_when_something_else_speaks_after_it() {
    // "No, wait", then the television, which the core judges first.
    let mut wait = IntentWait::start(at(0), 400);
    assert!(wait.hold(at(100), turn(1)));
    assert!(wait.hold(at(250), turn(2)));
    wait.release(turn(2));
    assert_eq!(wait.poll(at(450)), Gate::Wait(at(1_250)));
    assert!(wait.cancel(), "the action has not happened yet");

    // The same turn again gives it no more time, and holds the action once.
    let mut wait = IntentWait::start(at(0), 400);
    assert!(wait.hold(at(100), turn(1)) && wait.hold(at(300), turn(1)));
    assert_eq!(wait.poll(at(400)), Gate::Wait(at(1_100)));
    wait.release(turn(1));
    assert_eq!(wait.poll(at(400)), Gate::Proceed);

    // More turns than anybody can begin in that time.
    let mut wait = IntentWait::start(at(0), 400);
    for number in 1..=5 {
        assert_eq!(wait.poll(at(10)), Gate::Wait(at(if number == 1 { 400 } else { 1_010 })));
        assert!(wait.hold(at(10), turn(number)));
    }
    assert_eq!(wait.poll(at(10)), Gate::Unanswered);
}

/// A window of [`FRAME`] with these elements: each with its parent, control type, name and place.
fn tree(elements: &[(u32, &str, &str, Rect)]) -> ElementTree {
    let node = |id: i32, parent, info| ElementNode {
        handle: ElementHandle { hwnd: 7, runtime_id: vec![id] },
        parent,
        info,
    };
    let mut nodes = vec![node(0, None, element("Window", "Mail", FRAME))];
    nodes.extend((1_i32..).zip(elements).map(|(id, (parent, control_type, name, rect))| {
        node(id, Some(*parent), element(control_type, name, *rect))
    }));
    ElementTree { nodes, truncated: false }
}

const NONE: [u32; 0] = [];

#[test]
fn the_other_one_is_a_namesake_else_beside_it_else_near() {
    let row = |at: i32| rect(120, 200 + 40 * at, 900, 40);
    let button = |at: i32, across: i32| rect(1_000 + across, 205 + 40 * at, 60, 30);
    let mails = tree(&[
        (0, "ListItem", "Ana", row(0)),
        (1, "Button", "Flag", button(0, 0)),
        (1, "Button", "Delete", button(0, 70)),
        (0, "ListItem", "Bo", row(1)),
        (4, "Button", "Flag", button(1, 0)),
        (4, "Button", "&Delete", button(1, 70)),
        (0, "ListItem", "Cem", row(2)),
        (7, "Button", "Flag", button(2, 0)),
        (7, "Button", "Delete", button(2, 70)),
        (0, "ListItem", "Dee", row(3)),
        (10, "Button", "Delete", button(3, 70)),
        (0, "Edit", "Search", rect(120, 120, 300, 30)),
        (0, "Button", "Delete", rect(1_070, 2_000, 60, 30)),
    ]);
    assert_eq!(alternatives(&mails, 6), [3, 9, 11], "Delete: the rows next to it");
    assert_eq!(alternatives(&mails, 11), [9, 6, 3], "from the last row up");
    assert_eq!(alternatives(&mails, 1), [4, 7, 10], "Ana: the rows below");
    assert_eq!(alternatives(&mails, 12), NONE, "the only field");
    assert_eq!(alternatives(&mails, 0), NONE, "the window");
    assert_eq!(alternatives(&mails, 99), NONE, "not in the tree");
    assert_eq!(alternatives(&ElementTree::default(), 0), NONE);

    let icons = tree(&[
        (0, "ToolBar", "", rect(100, 100, 600, 40)),
        (0, "Button", "", rect(160, 150, 30, 30)),
        (1, "Button", "", rect(120, 105, 30, 30)),
        (1, "Button", "", rect(160, 105, 30, 30)),
        (1, "Button", "Save", rect(240, 105, 30, 30)),
        (1, "Button", "", rect(-60, 105, 30, 30)),
    ]);
    assert_eq!(alternatives(&icons, 4), [3, 5, 2], "no name is no namesake: beside it first");
    assert_eq!(alternatives(&icons, 5), [4, 3, 2]);

    let tabs = tree(&[
        (0, "TabItem", "Mail", rect(400, 100, 40, 30)),
        (0, "TabItem", "Notes", rect(450, 100, 300, 30)),
        (0, "TabItem", "Tasks", rect(200, 100, 190, 30)),
    ]);
    assert_eq!(alternatives(&tabs, 1), [3, 2], "by where their middles are");
}

proptest! {
    /// Whatever an app calls its things, the label is one short line whose quotes are closed.
    #[test]
    fn a_label_is_one_short_line_whatever_the_names(
        name in any::<String>(),
        app in proptest::sample::select(vec!["", "Mail", "Adobe Photoshop Lightroom Classic"]),
        control_type in any::<String>(),
        keys in proptest::sample::select(vec!["ctrl+s", "ctrl+alt+shift+win+mediaplaypause", "enter"]),
        chars in any::<usize>(),
        is_behind in any::<bool>(),
    ) {
        let window = window(FRAME);
        let app = AppName::from_index(app);
        let element = element(&control_type, &name, BUTTON);
        let chord = Chord::parse(keys).unwrap();
        let front = front(rect(0, 0, 400, 400));
        let front = is_behind.then_some(&front);
        let target = Target { window: &window, app: &app, element: Some(&element), point: None };
        for target in [target, Target { element: None, ..target }] {
            for action in [CLICK, Action::TypeText { chars }, Action::PressKeys { chord: &chord }] {
                let label = intent(action, target, front, &monitors()).unwrap().label;
                prop_assert!(label.chars().count() <= MAX_LABEL_CHARS, "{label:?}");
                prop_assert!(!label.chars().any(char::is_control), "{label:?}");
                prop_assert!(!label.contains("  ") && label.trim() == label, "{label:?}");
            }
        }
        let label = intent(CLICK, target, None, &monitors()).unwrap().label;
        let is_named = label.starts_with("Click \"") && label.ends_with('"');
        let quotes = if is_named { 2 } else { 0 };
        prop_assert!(is_named || label.starts_with("Click the "), "{label:?}");
        prop_assert!(!is_named || label.matches('"').count() == quotes, "{label:?}");
    }

    /// Whatever is said and answered, an action waits its time out, never goes ahead while a turn
    /// is not judged, and is decided a second after its wait at the latest.
    #[test]
    fn a_wait_ends_in_time_and_never_acts_over_someone(
        wait_ms in 0_u16..1_000,
        says in proptest::collection::vec((0_u64..3_000, 0_u8..4, any::<bool>()), 0..12),
    ) {
        let mut says = says;
        says.sort_unstable();
        let mut wait = IntentWait::start(at(0), wait_ms);
        let mut open = BTreeSet::new();
        let ends = u64::from(wait_ms);
        for now in 0..=ends + u64::from(ANSWER_MS) {
            for (_, number, is_speech) in says.iter().filter(|(ms, ..)| *ms == now) {
                if *is_speech {
                    wait.hold(at(now), turn(*number));
                    open.insert(*number);
                } else {
                    wait.release(turn(*number));
                    open.remove(number);
                }
            }
            match wait.poll(at(now)) {
                Gate::Wait(until) => prop_assert!(until > at(now)),
                Gate::Proceed => {
                    prop_assert!(now >= ends && open.is_empty());
                    return Ok(());
                }
                Gate::Unanswered => {
                    prop_assert!(!open.is_empty());
                    return Ok(());
                }
                Gate::Cancelled => prop_assert!(false, "nobody said stop"),
            }
        }
        prop_assert!(false, "still waiting");
    }

    #[test]
    fn the_other_ones_are_of_its_type_and_never_itself(
        seeds in proptest::collection::vec((any::<u32>(), 0_usize..3), 0..30),
        cancelled in 0_u32..32,
    ) {
        let kinds = ["Button", "Edit", "Pane"];
        let elements: Vec<_> = (1_u32..)
            .zip(&seeds)
            .map(|(index, (seed, kind))| (seed % index, kinds[*kind], "x", BUTTON))
            .collect();
        let tree = tree(&elements);
        let mut found = alternatives(&tree, cancelled);
        prop_assert!(found.len() <= MAX_ALTERNATIVES && !found.contains(&cancelled));
        let kind = |index: u32| &tree.nodes[usize::try_from(index).unwrap()].info.control_type;
        prop_assert!(found.iter().all(|index| kind(*index) == kind(cancelled)));
        let all = found.len();
        found.sort_unstable();
        found.dedup();
        prop_assert_eq!(found.len(), all);
    }
}
