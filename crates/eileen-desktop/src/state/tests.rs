//! Tests of the state cache: what it vouches for, the window order, and the fields it lists as
//! degraded.

use std::time::Duration;

use eileen_contracts::desktop::{
    DesktopChange, ElementInfo, Monitor, PresentationState, Rect, Reference, ReferenceKind,
    WindowInfo, WindowRef,
};
use eileen_contracts::ids::{Untrusted, WallTime};

use super::{Field, MAX_REFERENCES, MAX_WINDOWS, StateCache};
use crate::show::{ShowRefusal, decide};

mod histories;

/// A window that is not in front.
fn window(hwnd: i64, z_order: u32, title: &str) -> WindowInfo {
    WindowInfo {
        hwnd,
        pid: 100,
        process: "notepad.exe".to_owned(),
        exe_version: None,
        title: Untrusted::new(title.to_owned()),
        class: "Notepad".to_owned(),
        monitor_ordinal: Some(1),
        frame_rect: Rect { x: 0, y: 0, w: 800, h: 600 },
        z_order,
        is_minimized: false,
        is_cloaked: false,
        is_foreground: false,
        is_eileen: false,
        is_private: false,
        url_host: None,
    }
}

fn element(hwnd: i64, name: &str) -> ElementInfo {
    ElementInfo {
        control_type: "Edit".to_owned(),
        name: Untrusted::new(name.to_owned()),
        automation_id: None,
        rect: Rect::default(),
        patterns: vec!["Value".to_owned()],
        is_password: false,
        window: WindowRef { hwnd, pid: 100 },
    }
}

fn monitor() -> Monitor {
    let rect = Rect { x: 0, y: 0, w: 1920, h: 1200 };
    Monitor {
        ordinal: 1,
        device_path: "\\\\.\\DISPLAY1".to_owned(),
        friendly_name: "Built-in display".to_owned(),
        rect,
        work_rect: Rect { h: 1152, ..rect },
        dpi: 144,
        is_primary: true,
    }
}

fn reference(n: i64) -> Reference {
    Reference {
        kind: ReferenceKind::Window,
        label: Untrusted::new(format!("window {n}")),
        window: None,
        path: None,
        at: WallTime(n),
    }
}

fn degraded(cache: &StateCache) -> Vec<String> {
    cache.snapshot(WallTime(0)).degraded
}

fn titles(cache: &StateCache) -> Vec<String> {
    cache.windows().iter().map(|w| w.title.get().clone()).collect()
}

fn at(hwnd: i64) -> WindowRef {
    WindowRef { hwnd, pid: 100 }
}

/// The three windows of a filled cache, the first in front.
fn three() -> Vec<WindowInfo> {
    vec![
        WindowInfo { is_foreground: true, ..window(1, 0, "a") },
        window(2, 1, "b"),
        window(3, 2, "c"),
    ]
}

/// The same three with the second in front.
fn second() -> Vec<WindowInfo> {
    let mut windows = three();
    windows[0].is_foreground = false;
    windows[1].is_foreground = true;
    windows
}

/// A full read of the windows that nothing overtakes.
fn full_read(cache: &mut StateCache, windows: Vec<WindowInfo>) {
    let start = cache.begin_read(Field::Windows);
    assert!(cache.set_windows(start, windows), "nothing happened meanwhile");
}

/// A cache with every field read once: three windows, the top one in front with the focus.
fn filled() -> StateCache {
    let mut cache = StateCache::new();
    full_read(&mut cache, three());
    for change in [
        DesktopChange::Monitors(vec![monitor()]),
        DesktopChange::Foreground(Some(at(1))),
        DesktopChange::Focus(Some(element(1, "Text editor"))),
        DesktopChange::Selection(None),
        DesktopChange::Caret(None),
        DesktopChange::Presentation(PresentationState::Normal),
        DesktopChange::MicInUseElsewhere(false),
    ] {
        cache.apply(change);
    }
    assert_eq!(degraded(&cache), Vec::<String>::new());
    cache
}

/// The focus facts, as `degraded` lists them.
const FOCUS: [&str; 3] = ["focused_element", "selection", "caret"];

#[test]
fn every_field_is_degraded_until_its_first_value() {
    let mut cache = StateCache::new();
    let all: Vec<_> = Field::ALL.iter().map(|field| field.name().to_owned()).collect();
    assert_eq!(degraded(&cache), all, "a new cache vouches for nothing");
    assert_eq!(cache.presentation(), None);
    assert_eq!(cache.mic_in_use_elsewhere(), None);
    assert_eq!(cache.foreground(), None);
    assert!(cache.apply(DesktopChange::Presentation(PresentationState::Normal)), "now known");
    assert_eq!(cache.presentation(), Some(PresentationState::Normal));
    assert!(!cache.apply(DesktopChange::Presentation(PresentationState::Normal)), "the same");
    cache.apply(DesktopChange::WindowOpened(window(1, 0, "a")));
    assert!(!cache.is_known(Field::Windows), "one opened window is not the whole list");
    let state = filled().snapshot(WallTime(1_000));
    assert_eq!(state.captured_at, WallTime(1_000));
    assert_eq!(state.now_playing, None, "the core merges what is playing");
}

#[test]
fn windows_keep_their_z_order_without_gaps_and_one_foreground() {
    let mut cache = filled();
    assert_eq!(titles(&cache), ["a", "b", "c"]);
    assert!(cache.apply(DesktopChange::WindowOpened(window(4, 1, "d"))));
    assert_eq!(titles(&cache), ["a", "d", "b", "c"], "opened where its z-order says");
    assert!(cache.apply(DesktopChange::WindowChanged(window(3, 0, "c renamed"))));
    assert_eq!(titles(&cache), ["c renamed", "a", "d", "b"], "moved and renamed");
    assert!(cache.apply(DesktopChange::WindowOpened(window(5, 4, "e"))));
    assert_eq!(titles(&cache), ["c renamed", "a", "d", "b", "e"], "opened at the bottom");
    assert!(cache.apply(DesktopChange::WindowClosed { hwnd: 4 }));
    assert!(!cache.apply(DesktopChange::WindowClosed { hwnd: 4 }), "already gone");
    let same = cache.windows()[1].clone();
    assert!(!cache.apply(DesktopChange::WindowOpened(same)), "opened as it is listed already");
    let orders: Vec<_> = cache.windows().iter().map(|w| w.z_order).collect();
    assert_eq!(orders, [0, 1, 2, 3]);
    let front = |cache: &StateCache| -> Vec<_> {
        cache.windows().iter().filter(|w| w.is_foreground).map(|w| w.hwnd).collect()
    };
    assert_eq!(front(&cache), [1], "the foreground window alone");
    cache.apply(DesktopChange::Foreground(Some(at(5))));
    assert_eq!(front(&cache), [5], "follows the foreground");
    assert!(cache.is_known(Field::Windows), "nothing was missed");
}

#[test]
fn a_closed_window_takes_the_foreground_and_its_focus_with_it() {
    let mut cache = filled();
    assert!(cache.apply(DesktopChange::WindowClosed { hwnd: 2 }));
    assert_eq!(degraded(&cache), Vec::<String>::new(), "another window");
    assert!(cache.apply(DesktopChange::WindowClosed { hwnd: 1 }));
    assert_eq!(cache.foreground(), None, "where the foreground went is not known yet");
    assert_eq!(degraded(&cache), ["foreground", "focused_element", "selection", "caret"]);
    let state = cache.snapshot(WallTime(0));
    assert!(state.windows.iter().all(|w| !w.is_foreground), "no window is vouched for");
    let kept = state.focused_element.map(|e| e.window.hwnd);
    assert_eq!(kept, Some(1), "the last value stays, listed as degraded");

    let mut cache = filled();
    let other = WindowInfo { pid: 200, ..window(1, 0, "reused") };
    assert!(cache.apply(DesktopChange::WindowOpened(other)));
    assert_eq!(titles(&cache), ["reused", "b", "c"]);
    let lost = ["windows", "foreground", "focused_element", "selection", "caret"];
    assert_eq!(degraded(&cache), lost, "a handle in another process shows a close it missed");
}

#[test]
fn the_focus_lapses_when_the_foreground_moves() {
    let mut cache = filled();
    assert!(cache.apply(DesktopChange::Foreground(Some(at(2)))));
    assert_eq!(degraded(&cache), FOCUS, "a browser in front may send no focus event");
    cache.apply(DesktopChange::Focus(Some(element(2, "Address bar"))));
    assert_eq!(degraded(&cache), ["selection", "caret"], "read or reported since");
    cache.apply(DesktopChange::Caret(Some(Rect { x: 5, y: 5, w: 1, h: 16 })));
    cache.apply(DesktopChange::Selection(None));
    assert!(!cache.apply(DesktopChange::Focus(Some(element(2, "Address bar")))), "the same");
    assert!(!cache.apply(DesktopChange::Foreground(Some(at(2)))), "the same");
    assert_eq!(degraded(&cache), Vec::<String>::new(), "nothing moved");
    cache.apply(DesktopChange::Focus(Some(element(2, "Search"))));
    assert_eq!(degraded(&cache), ["selection", "caret"], "the focus moved within the window");

    let mut cache = filled();
    cache.apply(DesktopChange::Focus(None));
    cache.apply(DesktopChange::Foreground(Some(at(2))));
    assert_eq!(degraded(&cache), FOCUS, "nothing had it, but in the last window");
    full_read(&mut cache, second());
    assert_eq!(degraded(&cache), FOCUS);
    cache.apply(DesktopChange::Focus(None));
    full_read(&mut cache, second());
    assert!(cache.is_known(Field::FocusedElement), "the same window is in front as before");
    cache.lose(Field::Foreground);
    cache.apply(DesktopChange::Focus(None));
    cache.apply(DesktopChange::Foreground(Some(at(2))));
    assert_eq!(degraded(&cache), FOCUS, "it may have moved away and back unseen");
    let mut cache = filled();
    cache.apply(DesktopChange::Foreground(None));
    assert_eq!(degraded(&cache), FOCUS, "no window is in front");
}

#[test]
fn the_older_of_the_foreground_and_the_focus_lapses() {
    let mut cache = filled();
    let start = cache.begin_read(Field::FocusedElement);
    cache.apply(DesktopChange::Foreground(Some(at(1))));
    cache.read(start, DesktopChange::Focus(Some(element(2, "Search"))));
    assert_eq!(cache.foreground(), Some(at(1)), "reported again since that read began");
    assert_eq!(degraded(&cache), FOCUS);
    let mut cache = filled();
    cache.apply(DesktopChange::Foreground(Some(at(2))));
    let start = cache.begin_read(Field::FocusedElement);
    cache.apply(DesktopChange::Foreground(Some(at(1))));
    assert!(!cache.read(start, DesktopChange::Focus(None)), "read in the window before");
    let mut cache = filled();
    let front = cache.begin_read(Field::Foreground);
    let focus = cache.begin_read(Field::FocusedElement);
    cache.read(focus, DesktopChange::Focus(None));
    cache.read(front, DesktopChange::Foreground(Some(at(2))));
    assert_eq!(degraded(&cache), ["selection", "caret"], "one round of reads, in any order");
    let mut cache = filled();
    cache.apply(DesktopChange::Focus(Some(element(2, "Search"))));
    assert_eq!(degraded(&cache), ["foreground", "selection", "caret"], "the focus is newer");
    cache.apply(DesktopChange::Foreground(Some(at(2))));
    assert_eq!(degraded(&cache), ["selection", "caret"], "and it was in the new window");

    let mut cache = filled();
    cache.apply(DesktopChange::Foreground(Some(at(2))));
    cache.apply(DesktopChange::Focus(Some(element(1, "a late event"))));
    assert!(!cache.is_known(Field::Foreground), "one of them is out of date");
    let start = cache.begin_read(Field::Foreground);
    cache.read(start, DesktopChange::Foreground(Some(at(2))));
    assert_eq!(cache.foreground(), Some(at(2)));
    assert_eq!(degraded(&cache), FOCUS, "a new read settles which");

    let mut cache = filled();
    let start = cache.begin_read(Field::FocusedElement);
    cache.lose(Field::FocusedElement);
    let later = cache.begin_read(Field::FocusedElement);
    let front = cache.begin_read(Field::Foreground);
    assert!(!cache.read(start, DesktopChange::Focus(Some(element(2, "Search")))), "lost since");
    cache.read(front, DesktopChange::Foreground(Some(at(3))));
    cache.read(later, DesktopChange::Focus(Some(element(2, "Search"))));
    assert_eq!(cache.foreground(), Some(at(3)), "read later than the focus");
    assert_eq!(degraded(&cache), FOCUS);

    let mut cache = filled();
    let renamed = WindowInfo { is_foreground: true, ..window(2, 1, "renamed") };
    cache.apply(DesktopChange::WindowChanged(renamed));
    assert!(!cache.is_known(Field::Foreground), "a change says that another window is in front");
}

#[test]
fn a_read_is_as_old_as_its_beginning() {
    let busy = || DesktopChange::Presentation(PresentationState::Busy);
    let normal = || DesktopChange::Presentation(PresentationState::Normal);
    let mut cache = filled();
    let start = cache.begin_read(Field::Presentation);
    cache.apply(busy());
    assert!(!cache.read(start, normal()), "a change came meanwhile");
    let early = cache.begin_read(Field::Presentation);
    let late = cache.begin_read(Field::Presentation);
    assert!(cache.read(early, normal()));
    assert!(cache.read(late, busy()), "the later read of two, whichever ends first");
    let early = cache.begin_read(Field::Presentation);
    let late = cache.begin_read(Field::Presentation);
    assert!(cache.read(late, normal()));
    assert!(!cache.read(early, busy()));
    assert_eq!(cache.presentation(), Some(PresentationState::Normal));
    let start = cache.begin_read(Field::Presentation);
    cache.lose(Field::Presentation);
    assert!(!cache.read(start, normal()), "its hook stopped after the read began");

    let front = cache.begin_read(Field::Foreground);
    cache.apply(DesktopChange::WindowClosed { hwnd: 2 });
    cache.read(front, DesktopChange::Foreground(Some(at(2))));
    assert!(!cache.is_known(Field::Foreground), "read before the window closed");
    assert!(cache.is_known(Field::Windows));
    let mut cache = StateCache::new();
    let front = cache.begin_read(Field::Foreground);
    full_read(&mut cache, vec![window(1, 0, "a")]);
    cache.read(front, DesktopChange::Foreground(Some(at(2))));
    assert!(!cache.is_known(Field::Foreground), "read before the list that lacks it");
    assert!(cache.is_known(Field::Windows));

    let mut cache = filled();
    let focus = cache.begin_read(Field::FocusedElement);
    cache.apply(DesktopChange::Selection(None));
    cache.read(focus, DesktopChange::Focus(Some(element(1, "Search"))));
    assert_eq!(degraded(&cache), ["caret"], "the selection is newer than this focus");
    let selection = cache.begin_read(Field::Selection);
    cache.apply(DesktopChange::Focus(Some(element(1, "Replace"))));
    cache.read(selection, DesktopChange::Selection(None));
    assert!(!cache.is_known(Field::Selection), "what was selected before the focus moved");
}

#[test]
fn a_failed_read_takes_nothing_newer_with_it() {
    let mut cache = filled();
    let start = cache.begin_read(Field::Presentation);
    assert!(cache.read_failed(start));
    assert_eq!(degraded(&cache), ["presentation"]);
    let start = cache.begin_read(Field::Presentation);
    cache.apply(DesktopChange::Presentation(PresentationState::Busy));
    assert!(!cache.read_failed(start), "a change came meanwhile");
    assert_eq!(cache.presentation(), Some(PresentationState::Busy));
    let early = cache.begin_read(Field::Windows);
    let late = cache.begin_read(Field::Windows);
    assert!(!cache.read_failed(early), "a later read is under way");
    assert!(cache.set_windows(late, three()));
    let start = cache.begin_read(Field::Windows);
    assert!(cache.read_failed(start));
    assert!(!cache.set_windows(start, three()), "given up");
    assert_eq!(degraded(&cache), ["windows"]);
}

#[test]
fn a_full_read_keeps_the_newer_details_of_a_window() {
    let shuffled = || {
        let mut windows = three();
        windows.rotate_left(2);
        windows
    };
    let mut cache = StateCache::new();
    let start = cache.begin_read(Field::Windows);
    cache.apply(DesktopChange::WindowChanged(window(3, 2, "renamed")));
    cache.apply(DesktopChange::WindowOpened(window(2, 1, "opened")));
    assert!(cache.set_windows(start, shuffled()), "each stands where the read found it");
    assert_eq!(titles(&cache), ["a", "opened", "renamed"]);
    assert!(cache.is_known(Field::Windows));
    let start = cache.begin_read(Field::Windows);
    let twice = [three(), vec![window(2, 1, "again")]].concat();
    assert!(cache.set_windows(start, twice));
    assert_eq!(titles(&cache), ["a", "b", "c"], "one entry a handle");
}

#[test]
fn a_full_read_that_something_overtook_is_refused() {
    let cases: [(&str, Vec<DesktopChange>); 7] = [
        ("opened", vec![DesktopChange::WindowOpened(window(4, 0, "d"))]),
        ("closed", vec![DesktopChange::WindowClosed { hwnd: 2 }]),
        ("moved", vec![DesktopChange::WindowChanged(window(3, 0, "c"))]),
        ("another process", {
            vec![DesktopChange::WindowChanged(WindowInfo { pid: 200, ..window(2, 1, "b") })]
        }),
        ("renamed, and gone", vec![DesktopChange::WindowChanged(window(9, 2, "crashed"))]),
        ("in front, and not listed", {
            vec![DesktopChange::Foreground(Some(at(9))), DesktopChange::Foreground(Some(at(1)))]
        }),
        ("the focus, and not listed", vec![DesktopChange::Focus(Some(element(9, "Search")))]),
    ];
    for (case, changes) in cases {
        let mut cache = filled();
        cache.lose(Field::Windows);
        let start = cache.begin_read(Field::Windows);
        for change in changes {
            cache.apply(change);
        }
        assert!(!cache.set_windows(start, three()), "{case}");
        assert!(!cache.is_known(Field::Windows), "{case}");
        full_read(&mut cache, three());
        assert_eq!(titles(&cache), ["a", "b", "c"], "{case}");
        assert!(cache.is_known(Field::Windows), "{case}");
    }
    let mut cache = filled();
    let start = cache.begin_read(Field::Windows);
    let many = || (0..).map(|hwnd| window(hwnd, 0, "w"));
    for window in many().take(2 * MAX_WINDOWS) {
        cache.apply(DesktopChange::WindowChanged(window));
    }
    let noted = cache.windows_read.as_ref().unwrap().named.len();
    assert_eq!(noted, MAX_WINDOWS + 1, "no more are noted than a list holds");
    assert!(!cache.set_windows(start, many().take(MAX_WINDOWS + 1).collect()), "too many");
    let start = cache.begin_read(Field::Windows);
    cache.lose(Field::Windows);
    assert!(!cache.set_windows(start, three()), "the hook stopped meanwhile");
    let start = cache.begin_read(Field::Foreground);
    assert!(!cache.set_windows(start, three()), "not a read of the windows");
}

#[test]
fn a_full_read_says_which_window_is_in_front() {
    let mut cache = filled();
    full_read(&mut cache, three());
    assert_eq!(degraded(&cache), Vec::<String>::new(), "as it was known");
    full_read(&mut cache, second());
    assert_eq!(cache.foreground(), Some(at(2)), "a missed event made good");
    assert_eq!(degraded(&cache), FOCUS);
    let start = cache.begin_read(Field::Windows);
    cache.apply(DesktopChange::Foreground(Some(at(3))));
    assert!(cache.set_windows(start, second()));
    assert_eq!(cache.foreground(), Some(at(3)), "newer than the read");
    full_read(&mut cache, vec![window(1, 0, "a"), window(3, 1, "c")]);
    assert!(!cache.is_known(Field::Foreground), "listed, and not in front");
    cache.apply(DesktopChange::Foreground(None));
    full_read(&mut cache, vec![window(1, 0, "a")]);
    assert!(cache.is_known(Field::Foreground), "no window is in front");

    let mut cache = filled();
    let windows = cache.begin_read(Field::Windows);
    let front = cache.begin_read(Field::Foreground);
    assert!(cache.set_windows(windows, vec![window(2, 0, "b"), window(3, 1, "c")]));
    assert_eq!(degraded(&cache), ["foreground", "focused_element", "selection", "caret"]);
    assert!(cache.read(front, DesktopChange::Foreground(Some(at(2)))), "begun with that read");
    assert_eq!(cache.foreground(), Some(at(2)));
}

#[test]
fn a_change_that_shows_the_list_wrong_degrades_it_until_a_full_read() {
    let late = || Some(at(9));
    let cases: [(&str, DesktopChange); 5] = [
        ("in front", DesktopChange::Foreground(late())),
        ("the focus", DesktopChange::Focus(Some(element(9, "Search")))),
        ("changed", DesktopChange::WindowChanged(window(9, 0, "late"))),
        ("under five others", DesktopChange::WindowChanged(window(3, 5, "c"))),
        ("under four others", DesktopChange::WindowOpened(window(9, 4, "late"))),
    ];
    for (case, change) in cases {
        let mut cache = filled();
        assert!(cache.apply(change), "{case}");
        assert!(!cache.is_known(Field::Windows), "{case}");
        cache.apply(DesktopChange::WindowOpened(window(9, 0, "late")));
        assert!(!cache.is_known(Field::Windows), "{case}: what else was missed is not known");
        full_read(&mut cache, [three(), vec![window(9, 3, "late")]].concat());
        assert!(cache.is_known(Field::Windows), "{case}");
    }
}

#[test]
fn the_window_list_is_capped() {
    let mut cache = filled();
    let mut many: Vec<_> =
        (0..=MAX_WINDOWS).map(|n| window(i64::try_from(n).unwrap() + 100, 0, "w")).collect();
    many.push(window(100, 0, "a duplicate handle"));
    full_read(&mut cache, many);
    let state = cache.snapshot(WallTime(0));
    assert_eq!(state.windows.len(), MAX_WINDOWS, "capped");
    assert!(!cache.is_known(Field::Windows), "a read over the cap is not whole");
    let full = || -> Vec<_> {
        (0..MAX_WINDOWS)
            .map(|n| window(i64::try_from(n).unwrap(), u32::try_from(n).unwrap(), "w"))
            .collect()
    };
    full_read(&mut cache, full());
    assert!(cache.is_known(Field::Windows));
    assert!(cache.apply(DesktopChange::WindowChanged(window(5_000, 600, "under"))));
    assert_eq!(cache.snapshot(WallTime(0)).windows.len(), MAX_WINDOWS);
    assert!(!cache.is_known(Field::Windows), "a window below the cap is left out");
    full_read(&mut cache, full());
    assert!(cache.apply(DesktopChange::WindowOpened(window(-1, 0, "one more"))));
    assert_eq!(cache.snapshot(WallTime(0)).windows.len(), MAX_WINDOWS);
    assert!(!cache.is_known(Field::Windows), "one more drops the bottom window");
}

#[test]
fn a_lost_field_keeps_its_value_but_vouches_for_nothing() {
    let mut cache = filled();
    cache.apply(DesktopChange::Presentation(PresentationState::Recording));
    cache.apply(DesktopChange::MicInUseElsewhere(true));
    assert!(cache.lose(Field::Presentation));
    assert!(!cache.lose(Field::Presentation), "already lost");
    cache.lose(Field::MicInUseElsewhere);
    let state = cache.snapshot(WallTime(0));
    assert_eq!(state.presentation, PresentationState::Recording, "kept for context");
    assert_eq!(state.degraded, ["presentation", "mic_in_use_elsewhere"]);
    let idle = Some(Duration::from_secs(10));
    assert_eq!(decide(&cache.show_conditions(idle)), Err(ShowRefusal::CallUnknown));
    assert!(cache.apply(DesktopChange::MicInUseElsewhere(false)), "known again");
    assert_eq!(
        decide(&cache.show_conditions(idle)),
        Err(ShowRefusal::PresentationUnknown),
        "a lost presentation state keeps a window back on its own"
    );
    cache.apply(DesktopChange::MicInUseElsewhere(true));
    cache.apply(DesktopChange::Presentation(PresentationState::Normal));
    assert_eq!(decide(&cache.show_conditions(idle)), Err(ShowRefusal::Call));
    cache.apply(DesktopChange::MicInUseElsewhere(false));
    assert_eq!(decide(&cache.show_conditions(idle)), Ok(()));
    assert!(cache.lose(Field::Foreground));
    let state = cache.snapshot(WallTime(0));
    assert!(state.windows.iter().all(|w| !w.is_foreground), "a lost foreground marks none");
    assert_eq!(state.degraded, ["foreground", "focused_element", "selection", "caret"]);
    let mut cache = filled();
    cache.lose(Field::FocusedElement);
    assert_eq!(degraded(&cache), FOCUS);
    let mut cache = filled();
    cache.lose(Field::Selection);
    assert_eq!(degraded(&cache), ["selection"], "nothing depends on it");
    let mut cache = filled();
    cache.lose(Field::Windows);
    cache.apply(DesktopChange::Caret(None));
    assert_eq!(degraded(&cache), ["windows"], "the windows it names are still listed");
}

#[test]
fn references_are_newest_first_and_at_most_eight() {
    let mut cache = filled();
    for n in 0..20 {
        assert!(cache.apply(DesktopChange::Reference(reference(n))));
    }
    let state = cache.snapshot(WallTime(0));
    let ages: Vec<_> = state.recent_references.iter().map(|r| r.at.0).collect();
    assert_eq!(ages, [19, 18, 17, 16, 15, 14, 13, 12]);
    assert_eq!(ages.len(), MAX_REFERENCES);
    assert!(!cache.apply(DesktopChange::Reference(reference(19))), "the same reference");
    let again = Reference { at: WallTime(99), ..reference(15) };
    assert!(cache.apply(DesktopChange::Reference(again)));
    let state = cache.snapshot(WallTime(0));
    let ages: Vec<_> = state.recent_references.iter().map(|r| r.at.0).collect();
    assert_eq!(ages, [99, 19, 18, 17, 16, 14, 13, 12], "one entry a thing, moved to the front");
    let named = |at: i64| Reference { label: Untrusted::new("a".to_owned()), ..reference(at) };
    let path = Some(eileen_contracts::ids::Personal::new("C:\\a".to_owned()));
    for another in [
        Reference { kind: ReferenceKind::File, ..named(101) },
        Reference { window: Some(at(1)), ..named(102) },
        Reference { path, ..named(103) },
        named(104),
    ] {
        cache.apply(DesktopChange::Reference(another));
    }
    let state = cache.snapshot(WallTime(0));
    let ages: Vec<_> = state.recent_references.iter().map(|r| r.at.0).take(4).collect();
    assert_eq!(ages, [104, 103, 102, 101], "one name, four things");
}
