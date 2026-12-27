//! Tests of `desktop_wait_for`'s conditions, its ends and when it looks. Times are in milliseconds.

use eileen_contracts::desktop::{ElementInfo, Rect, Selector, WindowInfo, WindowRef};
use eileen_contracts::ids::{MonoTime, Untrusted};
use eileen_contracts::tools::desktop::{DesktopWaitFor, ElementQuery, WaitCondition, WaitMatch};
use eileen_platform::{ElementHandle, ElementNode, ElementTree};
use proptest::prelude::*;

use super::{Cannot, Check, Doubt, MAX_CONDITIONS, MAX_TIMEOUT_MS, Wait, WaitError, nanos};
use crate::guard::Refusal;

/// The window every element here is in.
const DIALOG: i64 = 1;

fn at(ms: u64) -> MonoTime {
    MonoTime(nanos(ms))
}

fn window(hwnd: i64, process: &str, title: &str) -> WindowInfo {
    WindowInfo {
        hwnd,
        pid: 7,
        process: process.to_owned(),
        exe_version: None,
        title: Untrusted::new(title.to_owned()),
        class: "Notepad".to_owned(),
        monitor_ordinal: Some(1),
        frame_rect: Rect { x: 0, y: 0, w: 800, h: 600 },
        z_order: u32::try_from(hwnd).unwrap(),
        is_minimized: false,
        is_cloaked: false,
        is_foreground: false,
        is_eileen: false,
        is_private: false,
        url_host: None,
    }
}

/// The dialog and an editor behind it. Neither is in front.
fn desktop() -> Vec<WindowInfo> {
    vec![window(DIALOG, "notepad.exe", "Save as"), window(2, "notepad.exe", "Untitled - Notepad")]
}

/// The desktop without the dialog.
fn without_dialog() -> Vec<WindowInfo> {
    desktop().split_off(1)
}

/// The desktop with another title of the dialog.
fn renamed(title: &str) -> Vec<WindowInfo> {
    [vec![window(DIALOG, "notepad.exe", title)], without_dialog()].concat()
}

/// The desktop with one of its windows in front.
fn with_front(hwnd: i64) -> Vec<WindowInfo> {
    let mut windows = desktop();
    for window in &mut windows {
        window.is_foreground = window.hwnd == hwnd;
    }
    windows
}

/// The dialog with these buttons in it.
fn dialog(buttons: &[&str]) -> ElementTree {
    let elements = [("Window", "Save as")].into_iter();
    let elements = elements.chain(buttons.iter().map(|name| ("Button", *name)));
    let node = |(id, (kind, name)): (i32, (&str, &str))| ElementNode {
        handle: ElementHandle { hwnd: DIALOG, runtime_id: vec![id] },
        parent: (id > 0).then_some(0),
        info: ElementInfo {
            control_type: kind.to_owned(),
            name: Untrusted::new(name.to_owned()),
            automation_id: None,
            rect: Rect::default(),
            patterns: Vec::new(),
            is_password: false,
            window: WindowRef { hwnd: DIALOG, pid: 7 },
        },
    };
    ElementTree { nodes: (0_i32..).zip(elements).map(node).collect(), truncated: false }
}

fn open(process: &str, title: Option<&str>) -> WaitCondition {
    let title_contains = title.map(str::to_owned);
    WaitCondition::WindowOpen { process: process.to_owned(), title_contains }
}

const fn closed(hwnd: i64) -> WaitCondition {
    WaitCondition::WindowClosed { hwnd }
}

const fn front(hwnd: i64) -> WaitCondition {
    WaitCondition::Foreground { hwnd }
}

fn text(hwnd: i64, query: &str) -> ElementQuery {
    ElementQuery { hwnd, query: Some(query.to_owned()), selector: None }
}

fn appears(query: &str) -> WaitCondition {
    WaitCondition::Element(text(DIALOG, query))
}

fn goes(query: &str) -> WaitCondition {
    WaitCondition::ElementGone(text(DIALOG, query))
}

fn button(name: &str) -> Selector {
    Selector {
        process: "Notepad.exe".to_owned(),
        window_class: None,
        automation_id: None,
        control_type: Some("Button".to_owned()),
        name: Some(Untrusted::new(name.to_owned())),
        ancestors: Vec::new(),
    }
}

fn recorded(selector: Selector) -> WaitCondition {
    WaitCondition::Element(ElementQuery { hwnd: DIALOG, query: None, selector: Some(selector) })
}

fn start(conditions: Vec<WaitCondition>, timeout_ms: u32) -> Wait {
    Wait::start(DesktopWaitFor { conditions, timeout_ms }, at(0)).unwrap()
}

/// How a wait ended.
#[derive(Debug, PartialEq)]
struct End {
    check: Check,
    at: u64,
    /// When each read of the window began.
    reads: Vec<u64>,
    /// When the windows were listed.
    lists: Vec<u64>,
    doubts: Vec<(u8, Doubt)>,
}

impl End {
    /// Which condition held, and the index of the element or the window it found.
    fn found(&self) -> Option<(u8, i64)> {
        let Check::Matched { condition, found, .. } = &self.check else { return None };
        let found = match found {
            WaitMatch::Window(window) => window.hwnd,
            WaitMatch::Element(element) => i64::from(element.index),
            WaitMatch::ElementGone { hwnd, .. } | WaitMatch::WindowClosed { hwnd } => *hwnd,
        };
        Some((*condition, found))
    }
}

/// Runs a wait to its end, as the handler does. The desktop has the windows that `lists` gives for a
/// time. A read takes `took` and gives what `shows` gives for the time it began.
fn run(
    wait: Wait,
    lists: impl Fn(u64) -> Vec<WindowInfo>,
    took: u64,
    shows: impl Fn(u64) -> Option<ElementTree>,
) -> End {
    try_run(wait, |ms| Some(lists(ms)), took, |ms| Some((desktop().remove(0), shows(ms)?)))
}

/// The same for lists that can fail, and reads that can be of another window than the dialog.
fn try_run(
    mut wait: Wait,
    lists: impl Fn(u64) -> Option<Vec<WindowInfo>>,
    took: u64,
    shows: impl Fn(u64) -> Option<(WindowInfo, ElementTree)>,
) -> End {
    let search = wait.search();
    let mut end = End {
        check: Check::TimedOut,
        at: 0,
        reads: Vec::new(),
        lists: Vec::new(),
        doubts: Vec::new(),
    };
    let mut reading = None;
    loop {
        let now = end.at;
        let wake = match wait.check(at(now)) {
            Check::List => {
                end.lists.push(now);
                wait.list(at(now), at(now), lists(now).as_deref());
                continue;
            }
            Check::Read { hwnd } => {
                assert_eq!((hwnd, reading.replace(now)), (DIALOG, None), "one read at a time");
                end.reads.push(now);
                continue;
            }
            Check::Reading => reading.unwrap() + took,
            Check::Until(time) => {
                assert!(time > at(now), "a wait that is not over goes on");
                time.0 / nanos(1)
            }
            check @ (Check::Matched { .. } | Check::Cannot(_) | Check::TimedOut) => {
                return End { check, doubts: wait.doubts(), ..end };
            }
        };
        let read = reading.take_if(|began| *began + took <= wake);
        end.at = read.map_or(wake, |began| began + took);
        if let Some(began) = read {
            let sight = shows(began).map(|(window, tree)| search.look(&window, &tree));
            wait.read(at(began), at(end.at), sight);
        }
    }
}

/// Runs a wait on a desktop where nothing changes but what the dialog shows.
fn watch(
    conditions: Vec<WaitCondition>,
    timeout_ms: u32,
    shows: impl Fn(u64) -> Option<ElementTree>,
) -> End {
    run(start(conditions, timeout_ms), |_| desktop(), 0, shows)
}

/// Runs a wait that reads no window.
fn list(condition: WaitCondition, timeout_ms: u32, lists: impl Fn(u64) -> Vec<WindowInfo>) -> End {
    run(start(vec![condition], timeout_ms), lists, 0, |_| panic!("nobody asks for a read"))
}

#[test]
fn a_call_that_cannot_be_judged_is_refused() {
    let refusal = |conditions: Vec<WaitCondition>, timeout_ms| {
        Wait::start(DesktopWaitFor { conditions, timeout_ms }, at(0)).err()
    };
    let long = MAX_TIMEOUT_MS + 1;
    assert_eq!(refusal(vec![closed(1)], long), Some(WaitError::TooLong(long)));
    assert_eq!(refusal(Vec::new(), 1), Some(WaitError::Conditions(0)));
    let many = vec![closed(1); MAX_CONDITIONS + 1];
    assert_eq!(refusal(many, 1), Some(WaitError::Conditions(MAX_CONDITIONS + 1)));
    assert_eq!(refusal(vec![goes("  ")], 1), Some(WaitError::NoElement));
    let other = WaitCondition::Element(text(2, "ok"));
    assert_eq!(refusal(vec![goes("ok"), closed(3), other], 1), Some(WaitError::TwoWindows));

    let most = vec![closed(2), appears("ok"), goes("ok"), front(3)];
    assert_eq!((most.len(), refusal(most, MAX_TIMEOUT_MS)), (MAX_CONDITIONS, None));
}

#[test]
fn a_window_is_open_once_it_shows() {
    for (process, title, found) in [
        ("Notepad", None, Some(1)),
        ("NOTEPAD.EXE", Some("untitled"), Some(2)),
        ("notepad.exe", Some("  "), Some(1)),
        ("notepad.exe", Some("report.txt"), None),
        ("note", None, None),
    ] {
        let end = list(open(process, title), 10, |_| desktop());
        assert_eq!(end.found(), found.map(|hwnd| (0, hwnd)), "{process} {title:?}");
        assert_eq!(end.at, if found.is_some() { 0 } else { 10 });
    }
    // One that was started ahead of time is cloaked until it shows.
    let calculator = |is_cloaked| {
        let window = window(3, "CalculatorApp.exe", "Calculator");
        [desktop(), vec![WindowInfo { is_cloaked, ..window }]].concat()
    };
    let opens = || open("CalculatorApp", Some("calculator"));
    let end = list(opens(), 5_000, |ms| calculator(ms < 300));
    assert_eq!((end.found(), end.at), (Some((0, 3)), 350));
    // On another virtual desktop it is cloaked too, so the answer has it when the time is up.
    let end = list(opens(), 1_000, |_| calculator(true));
    assert_eq!((end.found(), end.at), (Some((0, 3)), 1_000));
    // One that shows comes first then, wherever it is.
    let last = window(4, "CalculatorApp.exe", "Calculator");
    let end = list(opens(), 1_000, |ms| {
        let shows = (ms == 1_000).then(|| last.clone());
        calculator(true).into_iter().chain(shows).collect()
    });
    assert_eq!((end.found(), end.at), (Some((0, 4)), 1_000));
}

#[test]
fn nobody_waits_for_a_window_of_eileen_s() {
    let own = |ms| {
        let console = window(5, "eileen.exe", "What only the user should read");
        let console = WindowInfo { is_eileen: true, is_foreground: true, ..console };
        [vec![console], if ms < 100 { without_dialog() } else { desktop() }].concat()
    };
    let end = list(open("eileen", None), 1_000, own);
    assert_eq!((end.check, end.at), (Check::TimedOut, 1_000), "it is not told");
    for condition in [front(5), closed(5), WaitCondition::ElementGone(text(5, "read"))] {
        let wait = start(vec![open("calc", None), condition], 1_000);
        let end = run(wait, own, 0, |_| panic!("nobody reads it"));
        let refused = Check::Cannot(Cannot::Refused(Refusal::EileensWindow));
        assert_eq!((end.check, end.at), (refused, 0));
    }
    // It takes no other window's place.
    let end = list(open("notepad", Some("save")), 1_000, own);
    assert_eq!((end.found(), end.at), (Some((0, DIALOG)), 150));
}

#[test]
fn what_the_first_look_finds_can_be_old_and_is_told_as_such() {
    let found = |condition: WaitCondition, lists: fn(u64) -> Option<Vec<WindowInfo>>| {
        let shows =
            |ms| Some((desktop().remove(0), dialog(if ms < 100 { &["Old"] } else { &["New"] })));
        let end = try_run(start(vec![condition], 5_000), lists, 0, shows);
        let Check::Matched { at_first, .. } = end.check else { panic!("{end:?}") };
        (end.at, at_first)
    };
    let always = |_| Some(with_front(2));
    let later = |ms| Some(if ms < 50 { without_dialog() } else { with_front(DIALOG) });
    assert_eq!(found(open("notepad", None), always), (0, true));
    assert_eq!(found(open("notepad", Some("save")), later), (50, false));
    assert_eq!(found(front(2), always), (0, true));
    assert_eq!(found(closed(9), always), (0, true), "nobody saw it open");
    assert_eq!(
        found(closed(DIALOG), |ms| (ms != 50).then(|| if ms < 50 {
            desktop()
        } else {
            without_dialog()
        })),
        (150, false)
    );
    assert_eq!(found(appears("old"), always), (0, true));
    assert_eq!(found(appears("new"), always), (100, false));
    assert_eq!(found(goes("never"), always), (700, false), "it had time to appear");
    // The first look is the one that was made when the wait began, or none.
    let fails_first = |ms| (ms > 0).then(desktop);
    assert_eq!(found(open("notepad", None), fails_first), (50, false));
}

#[test]
fn a_list_that_fails_is_made_again() {
    let run = |condition, timeout_ms, lists: fn(u64) -> Option<Vec<WindowInfo>>| {
        try_run(start(vec![condition], timeout_ms), lists, 0, |_| None)
    };
    let opens = || open("notepad", Some("save"));
    let end = run(opens(), 5_000, |ms| (ms >= 300).then(desktop));
    assert_eq!((end.found(), end.at), (Some((0, DIALOG)), 350));
    assert_eq!(end.lists, [0, 50, 150, 350], "as often as when it does not fail");
    let end = run(opens(), 600, |_| None);
    assert_eq!((end.check, end.at, end.lists), (Check::TimedOut, 600, vec![0, 50, 150, 350, 600]));
    // What a list does not show because it failed has not closed.
    let end = run(closed(DIALOG), 600, |ms| (ms != 50).then(desktop));
    assert_eq!(end.check, Check::TimedOut);
}

#[test]
fn a_window_has_closed_when_the_list_lacks_it() {
    let still = |ms: u64| if ms < 100 { desktop() } else { without_dialog() };
    let end = list(closed(DIALOG), 5_000, still);
    assert_eq!((end.found(), end.at), (Some((0, DIALOG)), 150));
    let end = list(closed(9), 5_000, still);
    assert_eq!((end.found(), end.at), (Some((0, 9)), 0), "it was closed before the call");
    let end = list(closed(2), 1_000, still);
    assert_eq!((end.check, end.at), (Check::TimedOut, 1_000), "another one closed");
    // Another process has its handle by now.
    let others = || vec![WindowInfo { pid: 8, ..window(DIALOG, "other.exe", "Other") }];
    let end = list(closed(DIALOG), 5_000, |ms| if ms < 100 { desktop() } else { others() });
    assert_eq!((end.found(), end.at), (Some((0, DIALOG)), 150));
}

#[test]
fn a_window_is_in_front_when_the_list_says_so() {
    let comes = |ms| if ms < 100 { with_front(1) } else { with_front(2) };
    let end = list(front(2), 5_000, comes);
    assert_eq!((end.found(), end.at), (Some((0, 2)), 150));
    let end = list(front(2), 1_000, |_| with_front(1));
    assert_eq!((end.check, end.at), (Check::TimedOut, 1_000));

    // Another process has its handle by now, and that window is in front.
    let taken = |ms: u64| {
        let mut windows = with_front(2);
        windows[1].pid = if ms < 100 { 7 } else { 8 };
        windows[1].is_foreground = ms >= 100;
        windows
    };
    let end = list(front(2), 5_000, taken);
    assert_eq!((end.check, end.at), (Check::Cannot(Cannot::WindowClosed), 150));
}

#[test]
fn an_element_is_there_when_the_selector_fits_and_the_query_finds() {
    let shows = |_| Some(dialog(&["Cancel", "Save\u{2026}", "Save all", "Save\u{2026}"]));
    let index = |condition| watch(vec![condition], 0, shows).found().map(|(_, index)| index);
    assert_eq!(index(appears("SAVE A")), Some(0), "the dialog's own title comes first");
    assert_eq!(index(appears("save all")), Some(3));
    assert_eq!(index(appears("open")), None);
    assert_eq!(index(recorded(button("Save\u{2026}"))), Some(2), "the first of several");
    assert_eq!(index(recorded(button("Save"))), None, "one that only looks like it");
    let both = |query: &str| {
        let query = Some(query.to_owned());
        let selector = Some(Selector { name: None, ..button("") });
        WaitCondition::Element(ElementQuery { hwnd: DIALOG, query, selector })
    };
    assert_eq!(index(both("save a")), Some(3), "a button");
    assert_eq!(index(both("as")), None, "the title is not one");

    let cut = |_| Some(ElementTree { truncated: true, ..dialog(&["Save"]) });
    let end = watch(vec![recorded(button("Save"))], 0, cut);
    let Check::Matched { found: WaitMatch::Element(found), .. } = end.check else {
        panic!("a cut read shows what it holds");
    };
    assert_eq!((found.index, found.parent, found.value), (1, None, None));
    assert_eq!(found.info, dialog(&["Save"]).nodes[1].info);
}

#[test]
fn a_selector_for_another_window_ends_the_wait() {
    let shows = |_| Some(dialog(&["Save"]));
    let process = Selector { process: "explorer.exe".to_owned(), ..button("Save") };
    let class = Selector { window_class: Some("#32770".to_owned()), ..button("Save") };
    for selector in [process, class] {
        let end = watch(vec![recorded(selector), closed(2)], 5_000, shows);
        assert_eq!((end.check, end.at), (Check::Cannot(Cannot::OtherWindow), 0));
    }
}

#[test]
fn a_read_of_another_window_with_the_same_handle_does_not_count() {
    let other = || WindowInfo { pid: 8, ..window(DIALOG, "notepad.exe", "Report") };
    let conditions = || vec![appears("done"), open("calc", None)];
    // The lists have not seen it yet. Those of other apps have nothing to do with it.
    let paint = || WindowInfo { pid: 9, ..window(3, "paint.exe", "Cat") };
    let lists = |_| Some([desktop(), vec![paint()]].concat());
    let shows = |ms| {
        let window = if ms < 300 { other() } else { desktop().remove(0) };
        Some((window, dialog(&["Done"])))
    };
    let end = try_run(start(vec![front(3), appears("done")], 5_000), lists, 0, shows);
    assert_eq!((end.found(), end.at), (Some((1, 1)), 300));
    // A read that comes before any list says whose window it is.
    let lists = |ms| match ms {
        0 => None,
        _ => Some(vec![other()]),
    };
    let shows = |ms| Some((desktop().remove(0), dialog(if ms == 0 { &[] } else { &["Done"] })));
    let end = try_run(start(conditions(), 1_000), lists, 0, shows);
    assert_eq!((end.check, end.reads), (Check::TimedOut, vec![0]));
    assert_eq!(end.doubts, [(0, Doubt::NoWindow(DIALOG))]);
}

#[test]
fn a_wait_whose_time_is_up_says_what_nobody_could_tell() {
    let part = |ms| Some(ElementTree { truncated: ms != 700, ..dialog(&["Saving"]) });
    let doubts = |conditions: Vec<WaitCondition>, timeout_ms| {
        let end = watch(conditions, timeout_ms, part);
        assert_eq!(end.check, Check::TimedOut);
        end.doubts
    };
    let any = || vec![open("calc", None), appears("saved"), goes("saving"), goes("saved")];
    // Of what is there, nobody has to look any further.
    assert_eq!(doubts(any(), 500), [(1, Doubt::Unread), (3, Doubt::Unread)]);
    assert_eq!(doubts(any()[..3].to_vec(), 700), [], "the last read took all of it");

    let closes = |ms| if ms < 100 { desktop() } else { without_dialog() };
    let conditions = vec![front(2), front(DIALOG), front(9), appears("saved")];
    let end = run(start(conditions, 1_000), closes, 0, part);
    let missing = |at, hwnd| (at, Doubt::NoWindow(hwnd));
    assert_eq!(end.doubts, [missing(1, DIALOG), missing(2, 9), missing(3, DIALOG)]);
}

#[test]
fn an_element_is_gone_when_it_stays_away() {
    let gone = |was_there| Check::Matched {
        condition: 0,
        found: WaitMatch::ElementGone { hwnd: DIALOG, was_there },
        at_first: false,
    };
    let rendering = |_| Some(dialog(&["Rendering"]));
    let empty = Some(dialog(&["Done"]));
    // It is there until 500. The read at 700 lacks it, and the next one comes soon.
    let ends = |ms| if ms < 500 { rendering(ms) } else { empty.clone() };
    let end = watch(vec![goes("rendering")], 5_000, ends);
    assert_eq!((end.check, end.reads), (gone(true), vec![0, 100, 300, 700, 800]));
    // One that no read shows gets time to appear.
    let end = watch(vec![goes("rendering")], 5_000, |_| empty.clone());
    assert_eq!((end.check, end.reads), (gone(false), vec![0, 100, 300, 700]));

    // For a moment the window is empty.
    let blinks = |ms| if ms == 100 { empty.clone() } else { rendering(ms) };
    let end = watch(vec![goes("rendering")], 1_000, blinks);
    assert_eq!((end.check, end.reads), (Check::TimedOut, vec![0, 100, 200, 600, 1_000]));
    let cut = |_| Some(ElementTree { truncated: true, ..dialog(&["Done"]) });
    let end = watch(vec![goes("rendering")], 1_000, cut);
    assert_eq!((end.check, end.reads), (Check::TimedOut, vec![0, 100, 300, 700, 1_000]));

    let closes = |ms| if ms < 100 { desktop() } else { without_dialog() };
    let end = run(start(vec![goes("rendering")], 1_000), closes, 0, rendering);
    let found = WaitMatch::WindowClosed { hwnd: DIALOG };
    assert_eq!((end.check, end.at), (Check::Matched { condition: 0, found, at_first: false }, 150));
}

#[test]
fn one_more_read_confirms_what_the_last_look_finds_gone() {
    let gone = |was_there| Check::Matched {
        condition: 0,
        found: WaitMatch::ElementGone { hwnd: DIALOG, was_there },
        at_first: false,
    };
    let shows = |is_there| Some(dialog(if is_there { &["Rendering"] } else { &["Done"] }));
    let wait = |timeout_ms, is_there: fn(u64) -> bool| {
        watch(vec![goes("rendering")], timeout_ms, |ms| shows(is_there(ms)))
    };
    let end = wait(1_000, |ms| ms < 1_000);
    assert_eq!((end.check, end.at), (gone(true), 1_100));
    let end = wait(1_000, |ms| ms != 1_000);
    assert_eq!((end.check, end.at), (Check::TimedOut, 1_100), "drawn anew just then");
    let end = wait(0, |_| false);
    assert_eq!((end.check, end.at), (gone(false), 100), "no time to appear");
    // Two that take turns do not keep the wait going.
    let takes_turns =
        |ms: u64| Some(dialog(if ms.is_multiple_of(200) { &["a1"] } else { &["b1"] }));
    let end = watch(vec![goes("a1"), goes("b1")], 1_000, takes_turns);
    assert_eq!((end.check, end.at), (Check::TimedOut, 1_100));
}

#[test]
fn the_first_condition_that_holds_ends_the_wait() {
    let shows = |ms| Some(dialog(if ms < 2_000 { &["Cancel"] } else { &["Done", "Close"] }));
    let any = || vec![appears("done"), appears("failed"), open("notepad", Some("error"))];
    let end = watch(any(), 5_000, shows);
    assert_eq!((end.found(), end.at), (Some((0, 1)), 2_500));
    // Of two that hold in the same look, the first of the call.
    let end = watch(vec![appears("close"), appears("done")], 5_000, shows);
    assert_eq!((end.found(), end.at), (Some((0, 2)), 2_500));

    // The window of an error counts at once, also while a slow read is under way.
    let error = |ms| {
        let error = (ms >= 300).then(|| window(3, "notepad.exe", "Error"));
        desktop().into_iter().chain(error).collect()
    };
    let end = run(start(any(), 5_000), error, 900, shows);
    assert_eq!((end.found(), end.at, end.reads), (Some((2, 3)), 350, vec![0]));
}

#[test]
fn a_wait_ends_when_the_windows_it_needs_have_closed() {
    let shows = |_| Some(dialog(&[]));
    let closes = |ms| if ms < 400 { desktop() } else { without_dialog() };
    let needs = vec![appears("done"), front(DIALOG)];
    let end = run(start(needs, 5_000), closes, 0, shows);
    assert_eq!((end.check, end.at), (Check::Cannot(Cannot::WindowClosed), 600));
    // Nobody has seen one with this handle.
    let end = list(front(9), 5_000, closes);
    assert_eq!((end.check, end.at), (Check::Cannot(Cannot::NoWindow(9)), 0));
    let end = run(start(vec![front(9), front(DIALOG)], 5_000), closes, 0, shows);
    assert_eq!((end.check, end.at), (Check::Cannot(Cannot::WindowClosed), 600));
    // A window that closes takes nothing from the conditions about others.
    let shows_later = |ms| Some(dialog(if ms < 1_000 { &[] } else { &["Done"] }));
    let closes_other = |ms| if ms < 400 { desktop() } else { desktop()[..1].to_vec() };
    let end = run(start(vec![front(2), appears("done")], 5_000), closes_other, 0, shows_later);
    assert_eq!((end.found(), end.at), (Some((1, 1)), 1_500));
    // A handle that comes back is another window's.
    let comes_back = |ms| if ms < 700 { closes_other(ms) } else { with_front(2) };
    let end = run(start(vec![front(2), appears("done")], 5_000), comes_back, 0, shows_later);
    assert_eq!((end.found(), end.at), (Some((1, 1)), 1_500));
    let other = vec![appears("done"), open("calc", None)];
    let end = run(start(other, 5_000), closes, 0, shows);
    assert_eq!((end.check, end.at, end.reads), (Check::TimedOut, 5_000, vec![0, 100, 300]));
    // Also when it closes while a read of it is under way, which never ends.
    let other = vec![appears("done"), open("calc", None)];
    let end = run(start(other, 1_000), closes, 90_000, shows);
    assert_eq!((end.check, end.at, end.reads), (Check::TimedOut, 1_000, vec![0]));
}

#[test]
fn the_windows_are_listed_soon_then_steadily_and_once_more_at_the_end() {
    let lists = |timeout_ms| list(open("calc", None), timeout_ms, |_| desktop()).lists;
    assert_eq!(lists(1_000), [0, 50, 150, 350, 600, 850, 1_000]);
    assert_eq!(lists(0), [0], "one look");
    assert_eq!(lists(MAX_TIMEOUT_MS).len(), 123);
    // Also while a read is under way, but not longer than the wait.
    let nothing = |_| Some(dialog(&[]));
    let end = run(start(vec![appears("done")], 500), |_| desktop(), 700, nothing);
    assert_eq!((end.lists, end.reads), (vec![0, 50, 150, 350, 500], vec![0, 700]));
    // A slow list leaves three times as long to everybody else.
    let mut wait = start(vec![open("calc", None)], 2_000);
    for (began, ended, next) in [(0, 200, 800), (800, 1_300, 2_000), (2_000, 2_500, 0)] {
        assert_eq!(wait.check(at(began)), Check::List);
        wait.list(at(began), at(ended), Some(&desktop()));
        let expected = if next > 0 { Check::Until(at(next)) } else { Check::TimedOut };
        assert_eq!(wait.check(at(ended)), expected);
    }
    // One that was under way when the time was up may lack what came during it.
    let mut wait = start(vec![open("calc", None)], 1_000);
    assert_eq!(wait.check(at(0)), Check::List);
    wait.list(at(0), at(1_500), Some(&desktop()));
    assert_eq!(wait.check(at(1_500)), Check::List);
}

#[test]
fn reads_come_further_and_further_apart_and_once_more_at_the_end() {
    let waits = |timeout_ms, took, shows: fn(u64) -> Option<ElementTree>| {
        let end = run(start(vec![appears("done")], timeout_ms), |_| desktop(), took, shows);
        assert_eq!(end.check, Check::TimedOut);
        (end.reads, end.at)
    };
    let nothing: fn(u64) -> Option<ElementTree> = |_| Some(dialog(&[]));
    let expected = vec![0, 100, 300, 700, 1_500, 2_500, 3_500, 4_000];
    assert_eq!(waits(4_000, 0, nothing), (expected.clone(), 4_000));
    assert_eq!(waits(4_000, 0, |_| None), (expected, 4_000), "failed reads");
    assert_eq!(waits(0, 0, nothing), (vec![0], 0), "one look");
    assert_eq!(waits(MAX_TIMEOUT_MS, 0, nothing).0.len(), 34);
    // A slow window has three times as long to itself.
    assert_eq!(waits(4_000, 300, nothing), (vec![0, 1_200, 2_400, 3_600, 4_000], 4_300));
    // A read that was under way when the time was up shows what came before it.
    assert_eq!(waits(1_000, 1_500, nothing), (vec![0, 1_500], 3_000));
    assert_eq!(waits(1_000, 1_500, |_| None), (vec![0], 1_500), "no answer, no last look");
}

#[test]
fn what_comes_in_the_last_moment_is_found() {
    let shows = |ms| Some(dialog(if ms >= 2_950 { &["Done"] } else { &[] }));
    let end = watch(vec![appears("done")], 3_000, shows);
    assert_eq!((end.found(), end.at), (Some((0, 1)), 3_000));
    // Also when a read is under way then.
    let shows = |ms| Some(dialog(if ms >= 3_650 { &["Done"] } else { &[] }));
    let end = run(start(vec![appears("done")], 3_700), |_| desktop(), 300, shows);
    assert_eq!((end.found(), end.at), (Some((0, 1)), 4_200));
    assert_eq!(end.reads, [0, 1_200, 2_400, 3_600, 3_900]);
}

#[test]
fn a_change_to_the_window_brings_the_next_read_forward() {
    let reads = |changes_at: u64, to: Vec<WindowInfo>, took| {
        let lists = |ms| if ms < changes_at { with_front(2) } else { to.clone() };
        run(start(vec![appears("done")], 3_000), lists, took, |_| Some(dialog(&[]))).reads
    };
    // The windows are listed at 850 and at 1,100.
    let named = |title: &str| {
        let mut windows = with_front(2);
        windows[0].title = Untrusted::new(title.to_owned());
        windows
    };
    for to in [named("Rendering 40%"), with_front(DIALOG)] {
        let early = [0, 100, 300, 700, 1_100, 2_100, 3_000];
        assert_eq!(reads(900, to, 0), early);
    }
    let mut other = with_front(2);
    other[1].title = Untrusted::new("Another note".to_owned());
    let usual = [0, 100, 300, 700, 1_500, 2_500, 3_000];
    assert_eq!(reads(900, other, 0), usual);
    // Not before the window has had its rest, and also when it changed during the read.
    assert_eq!(reads(200, named("a"), 0), [0, 100, 300, 400, 1_200, 2_200, 3_000]);
    assert_eq!(reads(1_350, named("a"), 100), [0, 400, 800, 1_300, 1_700, 2_800, 3_000]);
    assert_eq!(reads(9_000, named("a"), 100), [0, 400, 800, 1_300, 2_200, 3_000]);
}

proptest! {
    /// Whatever the window shows and however slowly it answers, the wait leaves it three quarters
    /// of the time, finds what is there when the time is up, and ends.
    #[test]
    fn a_wait_leaves_the_window_time_and_misses_nothing(
        timeout_ms in 0_u64..6_000,
        took in 0_u64..1_500,
        turns in 0_u64..8_000,
        changes in 1_u64..2_000,
        is_to_go in any::<bool>(),
    ) {
        let lists = |ms: u64| renamed(&(ms / changes).to_string());
        let condition = if is_to_go { goes("wait") } else { appears("done") };
        let shows = |ms| Some(dialog(if ms < turns { &["Wait"] } else { &["Done"] }));
        let wait = start(vec![condition], u32::try_from(timeout_ms).unwrap());
        let end = run(wait, lists, took, shows);

        for pair in end.reads.windows(2) {
            let rest = pair[1] - pair[0] - took;
            let least = if pair[1] > timeout_ms { 0 } else { (3 * took).max(100) };
            prop_assert!(rest >= least || pair[1] == timeout_ms, "{:?}", end.reads);
        }
        let has_matched = matches!(end.check, Check::Matched { .. });
        prop_assert!(has_matched || (end.check == Check::TimedOut && end.at >= timeout_ms));
        prop_assert!(has_matched || turns > timeout_ms, "missed it: {:?}", end);
        prop_assert!(!has_matched || turns <= end.at, "too soon: {:?}", end);
        prop_assert!(end.at <= timeout_ms + 3 * took + 100, "too long: {:?}", end);
    }
}
