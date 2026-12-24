//! Tests of `desktop_wait_for`'s conditions, its ends and when it reads a window. Times are in
//! milliseconds.

use std::collections::VecDeque;

use eileen_contracts::desktop::{
    DesktopChange, ElementInfo, Rect, Selector, WindowInfo, WindowRef,
};
use eileen_contracts::ids::{MonoTime, Untrusted};
use eileen_contracts::tools::desktop::{DesktopWaitFor, ElementQuery, WaitCondition, WaitMatch};
use eileen_platform::{ElementHandle, ElementNode, ElementTree};
use proptest::prelude::*;

use super::{Cannot, Check, MAX_CONDITIONS, MAX_TIMEOUT_MS, Wait, WaitError, nanos};
use crate::refind::TreeWindow;
use crate::state::{Field, StateCache};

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

fn relist(cache: &mut StateCache, windows: Vec<WindowInfo>) {
    let start = cache.begin_read(Field::Windows);
    assert!(cache.set_windows(start, windows));
}

/// A cache that knows of the dialog and an editor behind it.
fn desktop() -> StateCache {
    let mut cache = StateCache::new();
    let windows = vec![
        window(DIALOG, "notepad.exe", "Save as"),
        window(2, "notepad.exe", "Untitled - Notepad"),
    ];
    relist(&mut cache, windows);
    cache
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

/// Shows a change to the wait and the cache, as the handler does.
fn report(wait: &mut Wait, cache: &mut StateCache, change: DesktopChange) {
    wait.observe(&change);
    cache.apply(change);
}

fn renamed(title: &str) -> DesktopChange {
    DesktopChange::WindowChanged(window(DIALOG, "notepad.exe", title))
}

/// How a wait ended.
#[derive(Debug, PartialEq)]
struct End {
    check: Check,
    at: u64,
    /// When each read of the window began.
    reads: Vec<u64>,
}

impl End {
    /// Which condition held, and the index of the element or the window it found.
    fn found(&self) -> Option<(u8, i64)> {
        let Check::Matched { condition, found } = &self.check else { return None };
        let found = match found {
            WaitMatch::Window(window) => window.hwnd,
            WaitMatch::Element(element) => i64::from(element.index),
            WaitMatch::ElementGone { hwnd, .. } | WaitMatch::WindowClosed { hwnd } => *hwnd,
        };
        Some((*condition, found))
    }
}

/// Runs a wait on the [`desktop`] to its end, as the handler does. A read takes `took` and gives
/// what `shows` gives for the time it began.
fn run(
    mut wait: Wait,
    changes: Vec<(u64, DesktopChange)>,
    took: u64,
    shows: impl Fn(u64) -> Option<ElementTree>,
) -> End {
    let window = TreeWindow { process: "notepad.exe", class: "Notepad" };
    let (mut cache, mut changes) = (desktop(), VecDeque::from(changes));
    let (mut now, mut reads, mut reading) = (0, Vec::new(), None);
    loop {
        let wake = match wait.check(at(now), &cache) {
            Check::Read { hwnd } => {
                assert_eq!((hwnd, reading.replace(now)), (DIALOG, None), "one read at a time");
                reads.push(now);
                continue;
            }
            Check::Reading => reading.unwrap() + took,
            Check::Until(time) => {
                assert!(time > at(now), "a wait that is not over goes on");
                time.0 / nanos(1)
            }
            check @ (Check::Matched { .. } | Check::Cannot(_) | Check::TimedOut) => {
                return End { check, at: now, reads };
            }
        };
        match changes.front() {
            Some((time, _)) if *time <= wake => {
                let (time, change) = changes.pop_front().unwrap();
                now = time;
                report(&mut wait, &mut cache, change);
            }
            _ => {
                now = wake;
                if let Some(began) = reading.take() {
                    let tree = shows(began);
                    let tree = tree.as_ref().map(|tree| (tree, window));
                    wait.read(at(began), at(now), tree);
                }
            }
        }
    }
}

/// Runs a wait on a desktop where nothing changes but what the dialog shows.
fn watch(
    conditions: Vec<WaitCondition>,
    timeout_ms: u32,
    shows: impl Fn(u64) -> Option<ElementTree>,
) -> End {
    run(start(conditions, timeout_ms), Vec::new(), 0, shows)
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
    let mut cache = desktop();
    let found = |wait: &mut Wait, cache: &StateCache| {
        let check = wait.check(at(0), cache);
        if let Check::Matched { found: WaitMatch::Window(window), .. } = &check {
            return Some(window.hwnd);
        }
        assert_eq!(check, Check::Until(at(10)));
        None
    };
    for (process, title, hwnd) in [
        ("Notepad", None, Some(1)),
        ("NOTEPAD.EXE", Some("untitled"), Some(2)),
        ("notepad.exe", Some("  "), Some(1)),
        ("notepad.exe", Some("report.txt"), None),
        ("note", None, None),
    ] {
        let mut wait = start(vec![open(process, title)], 10);
        assert_eq!(found(&mut wait, &cache), hwnd, "{process} {title:?}");
    }
    let mut wait = start(vec![open("CalculatorApp", Some("calculator"))], 10);
    let shown = WindowInfo { z_order: 0, ..window(3, "CalculatorApp.exe", "Calculator") };
    let cloaked = WindowInfo { is_cloaked: true, ..shown.clone() };
    report(&mut wait, &mut cache, DesktopChange::WindowOpened(cloaked));
    assert_eq!(found(&mut wait, &cache), None, "started ahead of time");
    report(&mut wait, &mut cache, DesktopChange::WindowChanged(shown.clone()));
    cache.lose(Field::Windows);
    assert_eq!(found(&mut wait, &cache), None, "its close may have been missed");
    relist(&mut cache, vec![shown.clone()]);
    assert_eq!(found(&mut wait, &cache), Some(3));

    // On another virtual desktop it is cloaked too, so the answer has it when the time is up.
    relist(&mut cache, vec![WindowInfo { is_cloaked: true, ..shown }]);
    assert_eq!(found(&mut wait, &cache), None);
    let end = wait.check(at(10), &cache);
    let Check::Matched { condition: 0, found: WaitMatch::Window(window) } = end else {
        panic!("{end:?}");
    };
    assert!(window.is_cloaked);
}

#[test]
fn a_window_has_closed_when_a_change_or_a_whole_list_says_so() {
    let gone = |hwnd| Check::Matched { condition: 0, found: WaitMatch::WindowClosed { hwnd } };
    let left = || vec![window(2, "notepad.exe", "Untitled - Notepad")];
    let still = Check::Until(at(10));
    let mut cache = desktop();
    let mut wait = start(vec![closed(1)], 10);
    assert_eq!(wait.check(at(0), &cache), still);
    report(&mut wait, &mut cache, DesktopChange::WindowClosed { hwnd: 2 });
    assert_eq!(wait.check(at(0), &cache), still, "another window");
    report(&mut wait, &mut cache, DesktopChange::WindowClosed { hwnd: 1 });
    let again = DesktopChange::WindowOpened(window(1, "other.exe", "Another window"));
    report(&mut wait, &mut cache, again);
    assert_eq!(wait.check(at(0), &cache), gone(1), "the handle came back");

    let mut cache = desktop();
    let mut wait = start(vec![closed(1)], 10);
    assert_eq!(wait.check(at(0), &cache), still);
    relist(&mut cache, left());
    cache.lose(Field::Windows);
    assert_eq!(wait.check(at(0), &cache), still, "a degraded list can lack windows");
    relist(&mut cache, left());
    assert_eq!(wait.check(at(0), &cache), gone(1), "its close was missed");

    let mut cache = desktop();
    let mut wait = start(vec![closed(1)], 10);
    assert_eq!(wait.check(at(0), &cache), still);
    relist(&mut cache, vec![WindowInfo { pid: 8, ..window(1, "other.exe", "Another window") }]);
    assert_eq!(wait.check(at(0), &cache), gone(1), "its close was missed, and it is another's");

    let mut wait = start(vec![closed(9)], 10);
    assert_eq!(wait.check(at(0), &cache), still, "it may be too new for the list");
    wait.observe(&DesktopChange::WindowClosed { hwnd: 9 });
    assert_eq!(wait.check(at(0), &cache), gone(9), "the handler looked for it");
}

#[test]
fn a_window_is_in_front_when_the_cache_vouches_for_it() {
    let comes = |hwnd| DesktopChange::Foreground(Some(WindowRef { hwnd, pid: 7 }));
    let mut cache = desktop();
    let mut wait = start(vec![front(2)], 10);
    let still = Check::Until(at(10));
    assert_eq!(wait.check(at(0), &cache), still, "nobody said which one is");
    report(&mut wait, &mut cache, comes(1));
    assert_eq!(wait.check(at(0), &cache), still);
    report(&mut wait, &mut cache, comes(2));
    let mut late = wait.clone();
    let Check::Matched { condition: 0, found: WaitMatch::Window(found) } =
        wait.check(at(0), &cache)
    else {
        panic!("it came forward");
    };
    assert_eq!((found.hwnd, found.is_foreground), (2, true));

    late.observe(&DesktopChange::WindowClosed { hwnd: 2 });
    let over = Check::Cannot(Cannot::WindowClosed);
    assert_eq!(late.check(at(0), &cache), over, "another window has its handle");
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
fn an_element_is_gone_when_it_stays_away() {
    let gone = |was_there| Check::Matched {
        condition: 0,
        found: WaitMatch::ElementGone { hwnd: DIALOG, was_there },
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

    let closes = vec![(250, DesktopChange::WindowClosed { hwnd: DIALOG })];
    let end = run(start(vec![goes("rendering")], 1_000), closes, 0, rendering);
    let found = WaitMatch::WindowClosed { hwnd: DIALOG };
    assert_eq!((end.check, end.at), (Check::Matched { condition: 0, found }, 250));
}

#[test]
fn one_more_read_confirms_what_the_last_look_finds_gone() {
    let gone = |was_there| Check::Matched {
        condition: 0,
        found: WaitMatch::ElementGone { hwnd: DIALOG, was_there },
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

    // The window of an error counts at once, also while a slow read is under way.
    let error = WindowInfo { z_order: 0, ..window(3, "notepad.exe", "Error") };
    let error = DesktopChange::WindowOpened(error);
    let end = run(start(any(), 5_000), vec![(400, error)], 900, shows);
    assert_eq!((end.found(), end.at, end.reads), (Some((2, 3)), 400, vec![0]));
}

#[test]
fn a_wait_ends_when_the_windows_it_needs_have_closed() {
    let shows = |_| Some(dialog(&[]));
    let closes = || vec![(500, DesktopChange::WindowClosed { hwnd: DIALOG })];
    let needs = vec![appears("done"), front(DIALOG)];
    let end = run(start(needs, 5_000), closes(), 0, shows);
    assert_eq!((end.check, end.at), (Check::Cannot(Cannot::WindowClosed), 500));
    // A window that closes takes nothing from the conditions about others.
    let shows_later = |ms| Some(dialog(if ms < 1_000 { &[] } else { &["Done"] }));
    let closes_other = vec![(500, DesktopChange::WindowClosed { hwnd: 2 })];
    let end = run(start(vec![front(2), appears("done")], 5_000), closes_other, 0, shows_later);
    assert_eq!((end.found(), end.at), (Some((1, 1)), 1_500));
    let other = vec![appears("done"), open("calc", None)];
    let end = run(start(other, 5_000), closes(), 0, shows);
    assert_eq!((end.check, end.at, end.reads), (Check::TimedOut, 5_000, vec![0, 100, 300]));
}

#[test]
fn reads_come_further_and_further_apart_and_once_more_at_the_end() {
    let waits = |timeout_ms, took, shows: fn(u64) -> Option<ElementTree>| {
        let end = run(start(vec![appears("done")], timeout_ms), Vec::new(), took, shows);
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
    let end = run(start(vec![appears("done")], 3_700), Vec::new(), 300, shows);
    assert_eq!((end.found(), end.at), (Some((0, 1)), 4_200));
    assert_eq!(end.reads, [0, 1_200, 2_400, 3_600, 3_900]);
}

#[test]
fn a_change_to_the_window_brings_the_next_read_forward() {
    let reads = |changes: Vec<(u64, DesktopChange)>, took| {
        let shows = |_| Some(dialog(&[]));
        run(start(vec![appears("done")], 3_000), changes, took, shows).reads
    };
    let focus = |hwnd| {
        let window = WindowRef { hwnd, pid: 7 };
        DesktopChange::Focus(Some(ElementInfo {
            window,
            ..dialog(&["Done"]).nodes[1].info.clone()
        }))
    };
    let comes = |hwnd| DesktopChange::Foreground(Some(WindowRef { hwnd, pid: 7 }));
    for change in [renamed("Rendering 40%"), comes(DIALOG), focus(DIALOG)] {
        let early = vec![0, 100, 300, 700, 900, 1_900, 2_900, 3_000];
        assert_eq!(reads(vec![(900, change.clone())], 0), early, "{change:?}");
    }
    let usual = vec![0, 100, 300, 700, 1_500, 2_500, 3_000];
    for change in [comes(2), focus(2), DesktopChange::Caret(None)] {
        assert_eq!(reads(vec![(900, change.clone())], 0), usual, "{change:?}");
    }
    // Not before the window has had its rest, and also when it changed during the read.
    let soon = vec![0, 100, 300, 700, 800, 1_800, 2_800, 3_000];
    assert_eq!(reads(vec![(710, renamed("a"))], 0), soon);
    let rested = vec![0, 200, 450, 900, 1_100, 2_150, 3_000];
    assert_eq!(reads(vec![(910, renamed("a"))], 50), rested);
}

proptest! {
    /// Whatever the window shows and however slowly it answers, the wait leaves it three quarters
    /// of the time, finds what is there when the time is up, and ends.
    #[test]
    fn a_wait_leaves_the_window_time_and_misses_nothing(
        timeout_ms in 0_u64..6_000,
        took in 0_u64..1_500,
        turns in 0_u64..8_000,
        changes in proptest::collection::vec(0_u64..6_000, 0..12),
        is_to_go in any::<bool>(),
    ) {
        let mut changes = changes;
        changes.sort_unstable();
        let changes = changes.into_iter().map(|ms| (ms, renamed(&ms.to_string()))).collect();
        let condition = if is_to_go { goes("wait") } else { appears("done") };
        let shows = |ms| Some(dialog(if ms < turns { &["Wait"] } else { &["Done"] }));
        let wait = start(vec![condition], u32::try_from(timeout_ms).unwrap());
        let end = run(wait, changes, took, shows);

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
