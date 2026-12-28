use std::collections::BTreeMap;

use eileen_contracts::desktop::{Rect, WindowInfo};

use super::{
    App, DIALOG, FLOATING, ORDINARY, Place, asks_for_the_person, main_window, owners, places, rect,
    unnamed,
};
use crate::browsers::Browser;
use crate::ffi::{Described, Frame, Marks, Said, SaidWindow, Silence};
use crate::seen::Seen;

const FRAME: Frame = Frame { x: 100.0, y: 50.0, w: 800.0, h: 600.0 };

fn window(number: u32, pid: u32, level: i64) -> Described {
    let (owner, frame) = (format!("App {pid}"), FRAME);
    Described { number, pid, owner, level, alpha: 1.0, frame, is_on_screen: true }
}

fn away(number: u32, pid: u32) -> Described {
    Described { is_on_screen: false, ..window(number, pid, ORDINARY) }
}

/// A window by its app's account.
fn said(number: u32, title: &str) -> SaidWindow {
    let (title, kind) = (title.to_owned(), "AXStandardWindow".to_owned());
    SaidWindow { number, title, kind, closes: true, ..SaidWindow::default() }
}

/// An app that has answered.
fn app(name: &str, focused: Option<u32>, windows: &[SaidWindow]) -> App {
    let says = Some(Said { focused, main: None, windows: windows.to_vec() });
    App { name: name.to_owned(), says, ..App::default() }
}

/// The windows of a first look.
fn windows(
    everywhere: &[Described],
    on_screen: &[Described],
    front: Option<u32>,
    apps: &BTreeMap<u32, App>,
) -> Vec<WindowInfo> {
    super::windows(everywhere, on_screen, front, apps, &Seen::new(), &BTreeMap::new())
}

/// The windows while no app says anything.
fn seen(all: &[Described], front: Option<u32>) -> Vec<WindowInfo> {
    windows(all, all, front, &BTreeMap::new())
}

/// The windows of an app after an earlier look. `ask` is what a window says that its app does not name.
fn look(
    seen: &mut Seen,
    all: &[Described],
    app: &App,
    ask: impl Fn(u32) -> Result<Option<SaidWindow>, Silence>,
) -> Vec<WindowInfo> {
    let mut apps = BTreeMap::from([(10, app.clone())]);
    seen.complete(&mut apps, |_, window| ask(window.number));
    let on_screen: Vec<_> = all.iter().filter(|window| window.is_on_screen).cloned().collect();
    let listed = super::windows(all, &on_screen, Some(10), &apps, seen, &BTreeMap::new());
    seen.keep(&listed, &apps);
    listed
}

/// Which of the listed windows are minimized, and which of them hidden.
fn states(windows: &[WindowInfo]) -> Vec<(i64, bool, bool)> {
    windows.iter().map(|window| (window.hwnd, window.is_minimized, window.is_cloaked)).collect()
}

/// The numbers of the listed windows, and of those that are in front.
fn numbers(windows: &[WindowInfo]) -> (Vec<i64>, Vec<i64>) {
    let front = windows.iter().filter(|window| window.is_foreground);
    let front = front.map(|window| window.hwnd).collect();
    assert!(windows.iter().zip(0..).all(|(window, nth)| window.z_order == nth));
    (windows.iter().map(|window| window.hwnd).collect(), front)
}

fn titles(windows: &[WindowInfo]) -> Vec<(i64, &str)> {
    windows.iter().map(|window| (window.hwnd, window.title.get().as_str())).collect()
}

#[test]
fn helpers_menus_and_the_system_s_own_bars_are_no_windows() {
    let small = Frame { w: 66.0, h: 20.0, ..FRAME };
    let all = [
        window(1, 10, 24),
        window(2, 10, 20),
        window(3, 10, 101),
        window(4, 10, -1),
        Described { alpha: 0.0, ..window(5, 10, ORDINARY) },
        Described { frame: small, ..window(6, 10, ORDINARY) },
        Described { frame: Frame { w: 39.0, ..FRAME }, ..window(7, 10, DIALOG) },
        window(8, 10, DIALOG),
        window(9, 10, FLOATING),
        window(10, 10, ORDINARY),
        Described { alpha: 0.1, ..window(11, 10, ORDINARY) },
        Described { frame: Frame { w: 40.0, h: 40.0, ..FRAME }, ..window(12, 10, ORDINARY) },
    ];
    assert_eq!(numbers(&seen(&all, None)).0, [8, 9, 10, 11, 12]);
}

/// Their windows have levels far above every app's. A helper that shows nothing would otherwise keep
/// Eileen from ever moving a window.
#[test]
fn a_question_for_the_person_is_listed_on_any_level() {
    let apps = BTreeMap::from([
        (1, App::new("/System/Library/CoreServices/loginwindow.app/Contents/MacOS/loginwindow")),
        (2, App::new("/System/X/SecurityAgent.bundle/Contents/MacOS/SecurityAgent")),
        (3, App::new("/System/Y/coreautha.bundle/Contents/MacOS/coreautha")),
        (4, App::new("/System/Library/CoreServices/Dock.app/Contents/MacOS/Dock")),
    ]);
    let all = [
        window(1, 1, 2_000),
        window(2, 2, 1_000),
        window(3, 3, 101),
        window(4, 4, 101),
        Described { alpha: 0.0, ..window(5, 1, 2_000) },
    ];
    let listed = windows(&all, &all, Some(2), &apps);
    let listed: Vec<_> = listed.iter().map(|w| (w.process.as_str(), w.is_foreground)).collect();
    assert_eq!(listed, [("loginwindow", false), ("SecurityAgent", true), ("coreautha", false)]);
    let asked: Vec<_> = apps.values().map(App::is_asked).collect();
    assert_eq!(asked, [false, false, false, true]);
}

/// Each window that is put aside has one there, and its app's icon another.
#[test]
fn the_pictures_in_the_strip_of_stage_manager_are_no_windows() {
    let apps = BTreeMap::from([
        (
            1,
            App::new("/System/Library/CoreServices/WindowManager.app/Contents/MacOS/WindowManager"),
        ),
        (2, App::new("/Applications/WindowManager.app/Contents/MacOS/WindowManager")),
        (10, app("Pages", None, &[said(3, "Budget")])),
    ]);
    // A window that is put aside has the place and the size of its picture.
    let strip = Frame { x: 16.0, y: 411.0, w: 79.0, h: 100.0 };
    let aside = |number, pid| Described { frame: strip, ..window(number, pid, ORDINARY) };
    let icon = Frame { x: -6.0, y: 468.0, w: 64.0, h: 64.0 };
    let icon = Described { frame: icon, ..window(1, 1, ORDINARY) };
    let all = [icon, aside(2, 1), aside(3, 10), window(4, 2, ORDINARY)];
    let listed = windows(&all, &all, None, &apps);
    let listed: Vec<_> = listed.iter().map(|w| (w.hwnd, w.process.as_str())).collect();
    assert_eq!(listed, [(3, "Pages"), (4, "WindowManager")]);
    assert_eq!(apps.values().map(App::is_asked).collect::<Vec<_>>(), [false, true, true]);
}

#[test]
fn a_question_for_the_person_is_seen_without_a_list_of_the_windows() {
    let program = |pid| {
        let programs = ["/usr/libexec/loginwindow", "/System/Y/coreautha", "/Applications/A/A"];
        programs.get(usize::try_from(pid).unwrap()).map(|&program| program.to_owned())
    };
    let is_asked = |windows: &[Described]| asks_for_the_person(windows, program);
    let [login, finger, app, gone] = [0, 1, 2, 3].map(|pid| window(pid, pid, 1_000));
    for asks in [&login, &finger] {
        assert!(is_asked(&[app.clone(), asks.clone()]), "{asks:?}");
        // A helper that shows nothing.
        assert!(!is_asked(&[Described { alpha: 0.0, ..asks.clone() }]), "{asks:?}");
    }
    assert!(!is_asked(&[app, gone]) && !is_asked(&[]));
}

#[test]
fn the_first_window_of_the_app_in_front_is_in_front_and_not_its_palette() {
    let [palette, other, document, second] = [
        window(1, 10, FLOATING),
        window(2, 20, ORDINARY),
        window(3, 10, ORDINARY),
        window(4, 10, ORDINARY),
    ];
    let front = |all: &[Described], pid| numbers(&seen(all, pid)).1;
    let all = [palette.clone(), other.clone(), document.clone(), second];
    assert_eq!(front(&all, Some(10)), [3]);
    assert_eq!(front(&all, Some(20)), [2]);
    assert_eq!(front(&[window(5, 10, DIALOG), palette.clone(), document], Some(10)), [5]);
    // An app with nothing but a palette, one with no window, and the moment when an app has ended.
    assert_eq!(front(&[other, palette], Some(10)), [1]);
    assert_eq!(front(&all, Some(30)), [0_i64; 0]);
    assert_eq!(front(&all, None), [0_i64; 0]);
}

/// The user can type into a window that others of its app cover, and into a palette.
#[test]
fn an_app_says_which_of_its_windows_gets_the_typing() {
    let all = [window(1, 10, FLOATING), window(2, 10, ORDINARY), window(3, 10, ORDINARY)];
    let words = [said(1, "Colors"), said(2, "Plan"), said(3, "Notes")];
    let front = |focused, front| {
        let apps =
            BTreeMap::from([(10, app("Draw", focused, &words)), (20, app("Else", None, &[]))]);
        numbers(&windows(&all, &all, front, &apps)).1
    };
    assert_eq!(front(Some(3), Some(10)), [3]);
    assert_eq!(front(Some(1), Some(10)), [1]);
    // It names none, or one that is not on the screen.
    assert_eq!(front(None, Some(10)), [2]);
    assert_eq!(front(Some(9), Some(10)), [2]);
    // Another app is in front.
    assert_eq!(front(Some(3), Some(20)), [0_i64; 0]);
}

/// A sheet gets the typing, and is no window of its own. Its window need not be the first one.
#[test]
fn the_window_with_the_part_that_gets_the_typing_is_in_front() {
    let all = [1, 2, 3].map(|number| window(number, 10, ORDINARY));
    let words = [said(1, "Plan"), said(2, "Notes")];
    let front = |focused, main| {
        let mut app = app("Draw", focused, &words);
        app.says.as_mut().unwrap().main = main;
        numbers(&windows(&all, &all, Some(10), &BTreeMap::from([(10, app)]))).1
    };
    assert_eq!(front(Some(3), Some(2)), [2]);
    assert_eq!(front(None, Some(2)), [2]);
    assert_eq!(front(Some(1), Some(2)), [1]);
    assert_eq!(front(Some(3), Some(9)), [1]);
}

#[test]
fn a_window_has_the_title_that_its_app_gives_it() {
    let all = [window(1, 10, ORDINARY), window(2, 10, ORDINARY), window(3, 20, ORDINARY)];
    let hidden = "Bud\u{202E}get\u{200B}\u{200B}";
    let apps = BTreeMap::from([
        (10, app("Pages", None, &[said(2, "Letter"), said(1, hidden)])),
        // An app that did not answer in time.
        (20, App { name: "Hangs".to_owned(), ..App::default() }),
    ]);
    let listed = windows(&all, &all, None, &apps);
    assert_eq!(titles(&listed), [(1, "Budget"), (2, "Letter"), (3, "")]);
    let names: Vec<_> = listed.iter().map(|window| window.process.as_str()).collect();
    assert_eq!(names, ["Pages", "Pages", "Hangs"]);
    let long = BTreeMap::from([(10, app("Pages", None, &[said(1, &"x".repeat(9_000))]))]);
    let listed = windows(&all, &all[..1], None, &long);
    assert_eq!(listed[0].title.get().len(), 500);
}

/// A sheet, the list under an address bar and what shows when the pointer rests on a tab each have a
/// window of the window server's.
#[test]
fn what_belongs_to_another_window_is_none_of_its_own() {
    let popup = SaidWindow { kind: "AXUnknown".to_owned(), closes: false, ..said(2, "") };
    let all = [window(1, 10, ORDINARY), window(2, 10, ORDINARY), window(3, 10, ORDINARY)];
    let listed = |words: &[SaidWindow], focused| {
        let apps = BTreeMap::from([(10, app("Browser", focused, words))]);
        numbers(&windows(&all, &all, Some(10), &apps))
    };
    // The app does not name the first one at all.
    assert_eq!(listed(&[popup.clone(), said(3, "Page")], Some(3)), (vec![3], vec![3]));
    // One without a frame is a window when it has a title or a button to close it, or gets the typing.
    for window in [
        SaidWindow { title: "Player".to_owned(), ..popup.clone() },
        SaidWindow { closes: true, ..popup.clone() },
        SaidWindow { kind: "AXDialog".to_owned(), ..popup.clone() },
    ] {
        assert_eq!(listed(&[window, said(3, "Page")], Some(3)).0, [2, 3]);
    }
    assert_eq!(listed(&[popup, said(3, "Page")], Some(2)), (vec![2, 3], vec![2]));
    // An app that knows of no window, though it has some, does not say that it has none.
    assert_eq!(listed(&[], None).0, [1, 2, 3]);
}

#[test]
fn a_minimized_window_and_a_hidden_one_come_after_those_on_the_screen() {
    let minimized = SaidWindow { is_minimized: true, ..said(1, "Budget") };
    let everywhere = [
        away(1, 10),
        away(2, 10),
        away(3, 10),
        window(4, 10, ORDINARY),
        away(5, 20),
        Described { frame: Frame { w: 10.0, ..FRAME }, ..away(6, 10) },
        away(7, 10),
    ];
    let popup = SaidWindow { kind: "AXUnknown".to_owned(), closes: false, ..said(7, "") };
    let words = [minimized, said(2, "Plan"), said(4, "Notes"), said(6, "Helper"), popup];
    // The third is a window of the app's that it does not name, and the other app does not answer.
    let apps = BTreeMap::from([(10, app("Pages", Some(4), &words)), (20, App::default())]);
    let on_screen = [window(4, 10, ORDINARY)];
    let listed = windows(&everywhere, &on_screen, Some(10), &apps);
    assert_eq!(titles(&listed), [(4, "Notes"), (1, "Budget"), (2, "Plan")]);
    let states: Vec<_> = listed.iter().map(|w| (w.is_minimized, w.is_cloaked)).collect();
    assert_eq!(states, [(false, false), (true, false), (false, true)]);
    assert_eq!(numbers(&listed).1, [4]);
}

/// The two lists of the window server are read before the apps are asked, and after.
#[test]
fn a_window_that_comes_meanwhile_is_not_taken_for_a_hidden_one() {
    let words = [said(1, "Stays"), said(3, "New"), said(4, "Shown again")];
    let apps = BTreeMap::from([(10, app("Pages", None, &words))]);
    let before = [window(1, 10, ORDINARY), away(4, 10)];
    let after = [window(3, 10, ORDINARY), window(4, 10, ORDINARY), window(1, 10, ORDINARY)];
    let listed = windows(&before, &after, None, &apps);
    assert_eq!(titles(&listed), [(3, "New"), (4, "Shown again"), (1, "Stays")]);
    assert!(listed.iter().all(|window| !window.is_cloaked && !window.is_minimized));
}

/// An app does not answer while its window is on the way to the Dock, and by then the window is off the
/// screen. The second one was hidden after its app had answered.
#[test]
fn a_window_that_goes_meanwhile_is_still_listed() {
    let minimized = SaidWindow { is_minimized: true, ..said(1, "Budget") };
    let words = [minimized, said(2, "Plan"), said(3, "Notes")];
    let apps = BTreeMap::from([(10, app("Pages", Some(3), &words))]);
    let before = [1, 2, 3].map(|number| window(number, 10, ORDINARY));
    let listed = windows(&before, &before[2..], Some(10), &apps);
    assert_eq!(titles(&listed), [(3, "Notes"), (1, "Budget"), (2, "Plan")]);
    let states: Vec<_> = listed.iter().map(|w| (w.is_minimized, w.is_cloaked)).collect();
    assert_eq!(states, [(false, false), (true, false), (false, true)]);
}

/// It names none, and one that is not listed has closed, to whoever waits for that.
#[test]
fn an_app_that_hangs_keeps_the_windows_that_it_had() {
    let minimized = SaidWindow { is_minimized: true, ..said(1, "Budget") };
    let answers = app("Pages", Some(4), &[minimized, said(2, "Plan"), said(4, "Notes")]);
    let hangs = App { says: None, ..answers.clone() };
    let nobody = |number| -> Result<_, _> { panic!("{number} is asked, and its app hangs") };
    let mut all = vec![away(1, 10), away(2, 10), window(3, 10, ORDINARY), window(4, 10, ORDINARY)];
    let mut seen = Seen::new();
    // Nobody has heard of the first two.
    assert_eq!(numbers(&look(&mut seen, &all, &hangs, nobody)).0, [3, 4]);
    let before = look(&mut seen, &all, &answers, nobody);
    assert_eq!(titles(&before), [(4, "Notes"), (1, "Budget"), (2, "Plan")]);
    // Two have come since. What the last one is, nobody knows.
    all.extend([window(5, 10, ORDINARY), away(6, 10)]);
    for _ in 0..2 {
        let listed = look(&mut seen, &all, &hangs, nobody);
        assert_eq!(titles(&listed), [3, 4, 5, 1, 2].map(|number| (number, "")));
        assert_eq!(states(&listed)[3..], [(1, true, false), (2, false, true)]);
    }
    // One has closed, and the app answers again.
    all.retain(|window| window.number != 2);
    assert_eq!(numbers(&look(&mut seen, &all, &hangs, nobody)).0, [3, 4, 5, 1]);
    let gone = |number| if number == 2 { Err(Silence::Late) } else { Ok(None) };
    let listed = look(&mut seen, &all, &answers, gone);
    assert_eq!(titles(&listed), [(4, "Notes"), (1, "Budget")]);
}

/// Its app names the windows of the desktop that the user is on, and keeps one that has closed.
/// It shrinks to 36 points there, and mostly its app answers nobody until it has arrived.
#[test]
fn a_window_on_its_way_to_the_dock_is_listed_at_any_size() {
    let answers = app("App", None, &[said(1, "one"), said(2, "two")]);
    let silent = App { says: None, ..answers.clone() };
    let nobody = |number| panic!("asked {number}");
    let there = [window(1, 10, ORDINARY), window(2, 10, ORDINARY)];
    let small = Frame { x: 912.0, y: 718.0, w: 36.0, h: 36.0 };
    let goes = [Described { frame: small, ..there[0].clone() }, there[1].clone()];
    for app in [&answers, &silent] {
        let mut seen = Seen::new();
        look(&mut seen, &there, &answers, nobody);
        assert_eq!(owners(&goes[..1], &seen).collect::<Vec<_>>(), [(10, true)]);
        assert_eq!(numbers(&look(&mut seen, &goes, app, nobody)).0, [1, 2]);
        // An app that was still asked while the window was on the screen says nothing of the Dock.
        let gone = [Described { is_on_screen: false, ..goes[0].clone() }, goes[1].clone()];
        for all in [gone, [away(1, 10), goes[1].clone()]] {
            let listed = look(&mut seen, &all, &silent, nobody);
            assert_eq!(states(&listed), [(2, false, false), (1, false, true)]);
        }
    }
    assert_eq!(numbers(&look(&mut Seen::new(), &goes, &answers, nobody)).0, [2], "a helper");
    let mut seen = Seen::new();
    look(&mut seen, &there, &answers, nobody);
    let faded = [Described { alpha: 0.0, ..there[0].clone() }, there[1].clone()];
    assert_eq!(numbers(&look(&mut seen, &faded, &answers, nobody)).0, [2], "nothing to see");
}

#[test]
fn a_window_on_another_desktop_is_listed_until_it_has_closed() {
    let here = app("Pages", None, &[said(1, "Budget"), said(2, "Plan"), said(3, "Notes")]);
    let mut seen = Seen::new();
    let all = [1, 2, 3].map(|number| window(number, 10, ORDINARY));
    look(&mut seen, &all, &here, |_| Ok(None));
    let elsewhere = App { says: Some(Said::default()), ..here };
    let all = [1, 2, 3].map(|number| away(number, 10));
    let minimized = SaidWindow { is_minimized: true, ..said(3, "Notes") };
    let listed = look(&mut seen, &all, &elsewhere, |number| match number {
        1 => Ok(Some(said(1, "Budget of May"))),
        3 => Ok(Some(minimized.clone())),
        _ => Ok(None),
    });
    assert_eq!(titles(&listed), [(1, "Budget of May"), (3, "Notes")]);
    assert_eq!(states(&listed), [(1, false, true), (3, true, false)]);
    // The one that has closed is asked no more. The others hang now, and are what they were.
    let hang = |number| if number == 2 { Ok(Some(said(2, "Plan"))) } else { Err(Silence::Late) };
    let silent = look(&mut seen, &all, &elsewhere, hang);
    assert_eq!((titles(&silent), states(&silent)), (vec![(1, ""), (3, "")], states(&listed)));
}

/// Its app says nothing of it, and nobody has listed it before.
#[test]
fn a_window_that_was_on_another_desktop_from_the_start_is_listed_too() {
    let minimized = SaidWindow { is_minimized: true, ..said(2, "Plan") };
    let here = App {
        unnamed: vec![said(3, "Seen before")],
        ..app("Pages", None, &[said(1, "Budget"), minimized])
    };
    let browser = App { browser: Some(Browser::Other), ..app("Firefox", None, &[]) };
    let apps = BTreeMap::from([(10, here), (20, browser)]);
    let small = Frame { w: 39.0, ..FRAME };
    let all = [
        window(1, 10, ORDINARY),
        away(2, 10),
        away(3, 10),
        // Two of which one is there, and the other kept by its app for later.
        away(4, 10),
        away(5, 10),
        away(6, 20),
        // Of a helper, which nobody asks.
        away(7, 30),
        Described { level: 101, ..away(8, 10) },
        Described { frame: small, ..away(9, 10) },
        Described { alpha: 0.0, ..away(10, 10) },
        window(11, 30, 25),
    ];
    let (on_screen, seen) = ([all[0].clone(), all[10].clone()], Seen::new());
    let unnamed: Vec<_> = unnamed(&all, &on_screen, &apps, &seen).collect();
    assert_eq!(unnamed, [4, 5, 6, 7]);
    let places = BTreeMap::from([(4, Place::Elsewhere), (6, Place::Elsewhere)]);
    let listed = super::windows(&all, &on_screen, Some(10), &apps, &seen, &places);
    let expected = [(1, "Budget"), (2, "Plan"), (3, "Seen before"), (4, ""), (6, "")];
    assert_eq!(titles(&listed), expected);
    let states: Vec<_> = listed.iter().map(|w| (w.is_minimized, w.is_cloaked)).collect();
    assert_eq!(
        states,
        [(false, false), (true, false), (false, true), (false, true), (false, true)]
    );
    let is_private = |window: &WindowInfo| window.is_private;
    assert_eq!(listed.iter().filter(|window| is_private(window)).count(), 1);
    assert!(is_private(&listed[4]), "a browser that says nothing of a window");
}

/// Whoever has an app opened that is busy would take a window of the user's for a new one, and close it
/// again.
#[test]
fn what_the_user_has_put_away_is_listed_also_when_its_app_says_nothing() {
    let all = [window(1, 10, ORDINARY), away(2, 10), away(3, 10), away(4, 10), away(5, 10)];
    let places = BTreeMap::from([(2, Place::Minimized), (3, Place::Hidden), (4, Place::Elsewhere)]);
    let states = |app: &App| {
        let (apps, seen) = (BTreeMap::from([(10, app.clone())]), Seen::new());
        states(&super::windows(&all, &all[..1], Some(10), &apps, &seen, &places))
    };
    let answers = app("Pages", None, &[said(1, "Budget")]);
    let put_away = [(1, false, false), (2, true, false), (3, false, true), (4, false, true)];
    for silent in [App { says: None, ..answers.clone() }, app("Pages", None, &[])] {
        assert_eq!(states(&silent), put_away);
    }
    // One that answers would name both.
    assert_eq!(states(&answers), [(1, false, false), (4, false, true)]);
    // Its own word counts more than a mark.
    let other = App { says: None, unnamed: vec![said(2, "Plan")], ..answers };
    assert_eq!(states(&other)[1], (2, false, true));
}

/// The marks are those that macOS 15, 26 and 27 gave.
#[test]
fn a_window_that_the_user_can_get_back_is_told_from_what_an_app_has_put_away() {
    let marks = |number, parent, attributes, tags| Marks { number, parent, attributes, tags };
    let there = [
        ("an ordinary window", marks(1, 0, 3, 0x0300_0001_0048_2001)),
        ("one that a sheet stands in", marks(2, 0, 3, 0x0200_0001_0048_2001)),
        (
            "one without a frame, as many an app shows while it starts",
            marks(3, 0, 3, 0x0001_0008_2001),
        ),
        ("one in full-screen mode", marks(4, 0, 3, 0x0300_0401_0008_2401)),
        ("a dialog that its app waits for", marks(5, 0, 3, 0x0001_804c_2002)),
    ];
    let put_away = [
        ("one in the Dock", marks(6, 0, 1, 0x1300_0001_0048_0001), Place::Minimized),
        ("one with other marks", marks(7, 0, 1, 0x1000_0001_0048_0001), Place::Minimized),
        ("one that is hidden with its app", marks(8, 0, 1, 0x0081_0048_0001), Place::Hidden),
    ];
    let not_there = [
        ("one that its app has put away", marks(11, 0, 1, 0x0300_0001_0048_0001)),
        ("a sheet", marks(13, 65, 3, 0x0001_000c_2082)),
        ("a window that belongs to another one", marks(14, 66, 3, 0x0001_400c_2081)),
        ("a popover", marks(15, 61, 3, 0x0001_400c_2481)),
        ("the bar over an app in full-screen mode", marks(16, 0, 3, 0x0804_0401_400c_2080)),
        ("what Stage Manager shows of a window", marks(17, 0, 3, 0x0484_2041_0001_1400)),
        ("the mark beside the cursor in a field", marks(18, 0, 1, 0x2041_0008_0420)),
        ("a palette", marks(19, 0, 3, 0x2001_004d_2002)),
    ];
    let there = there.map(|(what, marks)| (what, marks, Place::Elsewhere));
    for (what, marks, place) in there.into_iter().chain(put_away) {
        assert_eq!(places(&[marks]), BTreeMap::from([(marks.number, place)]), "{what}");
    }
    for (what, marks) in not_there {
        assert_eq!(places(&[marks]), BTreeMap::new(), "{what}");
    }
}

/// So it is for half a second while one leaves full-screen mode.
#[test]
fn a_window_that_its_app_leaves_out_stays_on_the_screen() {
    let all = [window(1, 10, ORDINARY), window(2, 10, ORDINARY)];
    let both = app("Pages", Some(1), &[said(1, "Budget"), said(2, "Plan")]);
    let one = app("Pages", None, &[said(2, "Plan")]);
    let mut seen = Seen::new();
    let itself = |number| Ok((number == 1).then(|| said(1, "Budget")));
    assert_eq!(numbers(&look(&mut seen, &all, &one, itself)).0, [2]);
    look(&mut seen, &all, &both, itself);
    let listed = look(&mut seen, &all, &one, itself);
    assert_eq!(titles(&listed), [(1, "Budget"), (2, "Plan")]);
    assert_eq!(states(&listed), [(1, false, false), (2, false, false)]);
}

/// The page can be another one by the time that the window is heard of again.
#[test]
fn a_window_of_a_browser_that_says_nothing_counts_as_private() {
    let title = "News - Google Chrome";
    let all = [away(1, 10)];
    let page = SaidWindow { identifier: "SafariWindow?UUID=1".to_owned(), ..said(1, title) };
    let marks = crate::browsers::marks(&["%@ (Private)".to_owned()]);
    for browser in [Browser::Named("Chrome"), Browser::Marked(marks)] {
        let answers =
            App { browser: Some(browser), ..app("Browser", None, std::slice::from_ref(&page)) };
        let mut seen = Seen::new();
        let listed = look(&mut seen, &all, &answers, |_| Ok(None));
        assert_eq!((titles(&listed), listed[0].is_private), (vec![(1, title)], false));
        let hangs = App { says: None, ..answers.clone() };
        let listed = look(&mut seen, &all, &hangs, |_| Ok(None));
        assert_eq!((titles(&listed), listed[0].is_private), (vec![(1, "")], true));
        let elsewhere = App { says: Some(Said::default()), ..answers };
        let listed = look(&mut seen, &all, &elsewhere, |_| Ok(Some(page.clone())));
        assert_eq!((titles(&listed), listed[0].is_private), (vec![(1, title)], false));
    }
}

#[test]
fn a_private_window_of_a_browser_keeps_its_title_to_itself() {
    let all = [window(1, 10, ORDINARY), window(2, 10, ORDINARY), away(3, 10), away(4, 10)];
    let words = [
        said(1, "Bank - Google Chrome (Incognito)"),
        said(2, "News - Google Chrome"),
        said(3, "Shop - Google Chrome (Incognito)"),
        said(4, "Mail - Google Chrome - Robin"),
    ];
    let chrome = App { browser: Some(Browser::Named("Chrome")), ..app("Chrome", None, &words) };
    let listed = |app: &App| {
        let listed = windows(&all, &all[..2], None, &BTreeMap::from([(10, app.clone())]));
        listed.iter().map(|w| (w.title.get().clone(), w.is_private)).collect::<Vec<_>>()
    };
    let private = (String::new(), true);
    let title = |title: &str| (title.to_owned(), false);
    let expected = [
        private.clone(),
        title("News - Google Chrome"),
        private.clone(),
        title("Mail - Google Chrome - Robin"),
    ];
    assert_eq!(listed(&chrome), expected);
    // Any of them may be private in a browser that nobody knows, and in one that did not answer.
    let unknown = App { browser: Some(Browser::Other), ..chrome.clone() };
    assert_eq!(listed(&unknown), vec![private.clone(); 4]);
    assert_eq!(listed(&App { says: None, ..chrome }), vec![private; 2]);
}

/// Chrome asks whether to translate a page in such a window, and what to call a bookmark.
#[test]
fn a_question_about_a_page_is_a_part_of_the_window_with_the_page() {
    let question =
        SaidWindow { kind: "AXUnknown".to_owned(), closes: false, ..said(1, "Bookmark this tab") };
    let words = [question, said(2, "News - Google Chrome"), said(3, "Mail - Google Chrome")];
    let says = Some(Said { focused: Some(1), main: Some(3), windows: words.to_vec() });
    let chrome = App { browser: Some(Browser::Named("Chrome")), says, ..App::default() };
    let listed = |level, app: &App| {
        let all = [window(1, 10, level), window(2, 10, ORDINARY), window(3, 10, ORDINARY)];
        numbers(&windows(&all, &all, Some(10), &BTreeMap::from([(10, app.clone())])))
    };
    assert_eq!(listed(ORDINARY, &chrome), (vec![2, 3], vec![3]));
    // A film in a small window of its own stays above the windows of every app.
    assert_eq!(listed(FLOATING, &chrome).0, [1, 2, 3]);
    let another = App { browser: None, ..chrome };
    assert_eq!(listed(ORDINARY, &another), (vec![1, 2, 3], vec![1]));
}

#[test]
fn a_window_goes_by_its_program_or_by_what_the_window_server_calls_it() {
    let apps = BTreeMap::from([(10, App::new("/a/Eileen.app/Contents/MacOS/eileen"))]);
    let all = [window(1, 10, ORDINARY), window(2, 20, ORDINARY)];
    let listed = windows(&all, &all, None, &apps);
    let names: Vec<_> = listed.iter().map(|w| (w.process.as_str(), w.is_eileen)).collect();
    assert_eq!(names, [("Eileen", true), ("App 20", false)]);
    // Nobody asks a program of hers.
    assert!(!apps[&10].is_asked());
}

#[test]
fn an_app_with_a_window_anywhere_is_asked_about_it() {
    let small = Described { frame: Frame { h: 20.0, ..FRAME }, ..window(3, 30, ORDINARY) };
    let all = [away(1, 20), window(2, 10, ORDINARY), away(4, 10), small, window(5, 40, 25)];
    assert_eq!(owners(&all, &Seen::new()).collect::<Vec<_>>(), [(10, true), (20, false)]);
}

#[test]
fn windows_that_touch_still_do_in_whole_points() {
    let place = |x, w| rect(Frame { x, y: 0.0, w, h: 100.0 });
    let (left, right) = (place(0.0, 640.5), place(640.5, 640.5));
    assert_eq!((left.x, left.w, right.x, right.w), (0, 641, 641, 640));
    let below = rect(Frame { x: 0.0, y: 640.5, w: 100.0, h: 640.5 });
    assert_eq!((below.y, below.h), (641, 640));
    assert_eq!(place(-1_440.0, 1_440.0), Rect { x: -1_440, y: 0, w: 1_440, h: 100 });
    assert_eq!(place(1e300, 10.0).w, 0);
}

/// Many a large app shows one while it starts. A window without a kind that can be closed is a window.
#[test]
fn the_picture_that_an_app_starts_with_is_not_its_main_window() {
    let picture = |number| SaidWindow {
        kind: "AXUnknown".to_owned(),
        closes: false,
        ..said(number, "Studio")
    };
    let main = |main, focused, windows: &[SaidWindow]| {
        main_window(&Said { focused, main, windows: windows.to_vec() })
    };
    assert_eq!(main(None, None, &[]), None);
    assert_eq!(main(Some(1), Some(1), &[picture(1)]), None);
    let all = [picture(1), said(2, "Tools"), said(3, "Film"), said(4, "Save it?")];
    assert_eq!(main(Some(3), Some(4), &all), Some(3));
    assert_eq!(main(Some(1), Some(4), &all), Some(4));
    assert_eq!(main(None, None, &all), Some(2));
    // One of its windows is on its way, and the app has not said yet what it is.
    assert_eq!(main(Some(9), None, &all), Some(2));
    let own = SaidWindow { closes: true, ..picture(5) };
    assert_eq!(main(Some(5), None, &[said(6, ""), own]), Some(5));
}
