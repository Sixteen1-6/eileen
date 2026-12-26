//! What is pressed, what is not, and what comes of it.

use eileen_contracts::jobs::Tier;
use eileen_contracts::tools::desktop::{ClickElementOutput, TreeOutput};
use tokio::time::sleep;

use super::leave::{callers, company};
use super::*;
use crate::server::consent::{Control, Deed};
use crate::tiers::Reason;

/// Somebody other than the user, who may control both apps.
const SOMEBODY: CallOrigin = CallOrigin::Session;

/// A window with a text, two buttons and another text.
fn film(hwnd: i64, process: &str, reel: &str) -> (WindowInfo, [ElementInfo; 4]) {
    let film = window(hwnd, process, "Film");
    let inside = [("Text", reel), ("Button", "Play"), ("Button", "Send"), ("Text", "Two hours")];
    let inside = inside.map(|(kind, name)| element(&film, kind, name));
    (film, inside)
}

/// A text in front and a film wholly behind it, with the same buttons in both.
fn with_buttons() -> Desktop {
    let desktop = at_work();
    *lock(&desktop.screen.inside.verification) = Some(found("answered", Value::Null));
    for hwnd in [1, 2] {
        let (window, inside) = film(hwnd, "film.exe", "Reel 1");
        desktop.screen.fill(&window, &inside);
    }
    desktop
}

impl Desktop {
    /// Reads a window for this caller, and gives the call that presses what has this name there.
    async fn aim(&self, caller: &CallOrigin, hwnd: i64, name: &str) -> Value {
        let args = json!({ "hwnd": hwnd });
        let read = self.call_as(caller.clone(), "desktop_tree", args).await;
        let TreeOutput { snapshot_id, elements, .. } = output(read);
        let index = elements.iter().find(|it| it.info.name.get() == name).unwrap().index;
        self.screen.asked();
        json!({ "hwnd": hwnd, "element": { "snapshot_id": snapshot_id, "index": index } })
    }

    async fn press(&self, caller: &CallOrigin, args: &Value, yes: Option<Yes>) -> Answer {
        self.call_with(yes, caller.clone(), "desktop_click_element", args.clone()).await
    }

    /// Reads a window and presses something there at once.
    async fn press_in(&self, caller: &CallOrigin, hwnd: i64, name: &str) -> Answer {
        let args = self.aim(caller, hwnd, name).await;
        self.press(caller, &args, None).await
    }

    /// What was pressed since the last time, by its place in its window.
    fn pressed(&self) -> Vec<(i64, i32)> {
        let pressed = std::mem::take(&mut *lock(&self.screen.pressed));
        pressed.into_iter().map(|it| (it.hwnd, it.runtime_id[0])).collect()
    }
}

impl Screen {
    /// This happens whenever this is asked, with how often it was asked by then.
    fn upon(&self, question: &'static str, mut happens: impl FnMut(&Self, usize) + Send + 'static) {
        self.always(move |screen, _| {
            let asked = lock(&screen.asked).clone();
            if asked.last() == Some(&question) {
                happens(screen, asked.iter().filter(|asked| **asked == question).count());
            }
        });
    }
}

#[tokio::test(start_paused = true)]
async fn a_button_is_pressed_where_it_stands_and_the_answer_says_so() {
    let desktop = with_buttons();
    let answer = desktop.press_in(&SOMEBODY, 2, "Play").await;
    assert_eq!(text(&answer), "Pressed Button \"Play\" in hwnd 2.\n");
    assert_eq!((desktop.screen.changes(), desktop.pressed()), (vec!["press"], vec![(2, 2)]));
    assert_eq!(checked(&answer), Some(("answered", &Value::Null)));
    assert_eq!(
        (answer.result.rung, answer.observed),
        (Some(Rung::Uia), Some(ObservedSource::Tree))
    );
    let ClickElementOutput { selector, foreground_changed } = output(answer);
    assert_eq!(
        (selector.unwrap().name.unwrap().get().as_str(), foreground_changed),
        ("Play", false)
    );
}

#[tokio::test(start_paused = true)]
async fn the_answer_says_how_a_control_stands_since() {
    let (on, off, partly) = (json!(true), json!(false), Value::Null);
    for (control, kind, saw, told) in [
        ("CheckBox", "is_on", &on, " It is on now."),
        ("CheckBox", "is_on", &off, " It is off now."),
        ("CheckBox", "is_on", &partly, " It is partly on now."),
        ("RadioButton", "is_on", &on, " It is chosen now."),
        ("DataItem", "is_on", &off, " It is not chosen now."),
        ("Button", "gone", &Value::Null, " It is gone now."),
        ("Button", "begun", &Value::Null, " Its app is not done with that yet."),
        ("Button", "title_change", &json!("Reel 2"), ""),
    ] {
        let desktop = with_buttons();
        let film = window(2, "film.exe", "Film");
        let own = element(&film, control, "Loop");
        let own = ElementInfo { patterns: vec!["Invoke".to_owned()], ..own };
        desktop.screen.fill(&film, &[own]);
        *lock(&desktop.screen.inside.verification) = Some(found(kind, saw.clone()));
        let answer = desktop.press_in(&SOMEBODY, 2, "Loop").await;
        assert_eq!(text(&answer), format!("Pressed {control} \"Loop\" in hwnd 2.{told}\n"));
        assert_eq!(checked(&answer), Some((kind, saw)));
    }
}

#[tokio::test(start_paused = true)]
async fn a_call_that_names_nothing_to_press_is_told_so() {
    let desktop = with_buttons();
    desktop.aim(&SOMEBODY, 2, "Play").await;
    let seen = |id: u32, index: u32| json!({ "snapshot_id": id, "index": index });
    let known = json!({ "process": "film.exe", "control_type": "Button", "name": "Play" });
    let recorded = "a recorded step cannot be done again here yet: read the window and give the \
                    element";
    let callers = callers().map(|(caller, _)| caller);
    let replay = callers.iter().find(|it| matches!(it, CallOrigin::Replay { .. })).unwrap();
    for (caller, args, why) in [
        (
            &SOMEBODY,
            json!({ "hwnd": 2 }),
            "say which element: the snapshot_id of a read, and its index there",
        ),
        (
            &SOMEBODY,
            json!({ "hwnd": 2, "element": seen(FIRST, 1) }),
            "that element cannot be pressed, at least not now: those with \"click\" can",
        ),
        (&SOMEBODY, json!({ "hwnd": 2, "element": seen(FIRST, 9) }), "that read has no element 9"),
        (&SOMEBODY, json!({ "hwnd": 1, "element": seen(FIRST, 2) }), "snapshot 40 is of window 2"),
        (&SOMEBODY, json!({ "hwnd": 2, "element": seen(7, 2) }), "snapshot 7 is not kept any more"),
        (replay, json!({ "hwnd": 2, "element": seen(FIRST, 2) }), "snapshot 40 is not kept any"),
        (replay, json!({ "hwnd": 2, "selector": known }), recorded),
        (&SOMEBODY, json!({ "hwnd": 2, "selector": known }), "only a recorded step has a selector"),
        (
            replay,
            json!({ "hwnd": 2, "selector": known, "element": seen(FIRST, 2) }),
            "give the element or a selector, not both",
        ),
    ] {
        let answer = desktop.press(caller, &args, None).await;
        assert!(answer.result.is_error && text(&answer).starts_with(why), "{}", text(&answer));
    }
    assert_eq!(desktop.pressed(), []);
}

/// What stands in the film by then, and why nothing is pressed then, if so.
type Later<'a> = ([(&'a str, &'a str); 4], Option<&'a str>);

/// The window goes on while its caller thinks, and while the user is shown what comes.
#[tokio::test(start_paused = true)]
async fn what_reads_differently_by_the_last_look_is_not_pressed() {
    let differs = "that element, or what stands around it, reads differently now";
    let (play, send, end) = (("Button", "Play"), ("Button", "Send"), ("Text", "Two hours"));
    let cases: [Later<'_>; 4] = [
        ([("Text", "Reel 1"), play, ("Button", "Sent"), end], None),
        ([("Text", "Reel 2"), play, send, end], Some(differs)),
        ([("Text", "Reel 1"), ("Button", "Erase"), send, end], Some(differs)),
        ([("Text", "Reel 1"), ("Text", "Play"), send, end], Some(differs)),
    ];
    for (now, why) in cases {
        for (is_shown, is_read_whole) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            let desktop = with_buttons();
            if is_read_whole {
                let refusal = PlatformError::Unavailable { what: "reading an element again" };
                desktop.screen.fail("a second look", refusal);
            }
            let args = desktop.aim(&SOMEBODY, 1, "Play").await;
            let goes_on = async {
                sleep(Duration::from_millis(if is_shown { 200 } else { 0 })).await;
                let film = window(1, "film.exe", "Film");
                desktop.screen.fill(&film, &now.map(|(kind, name)| element(&film, kind, name)));
            };
            let answer = if is_shown {
                tokio::join!(desktop.press(&SOMEBODY, &args, None), goes_on).0
            } else {
                goes_on.await;
                desktop.press(&SOMEBODY, &args, None).await
            };
            let case = format!("{now:?} {is_shown} {is_read_whole}: {}", text(&answer));
            let Some(why) = why else {
                assert_eq!(desktop.pressed(), [(1, 2)], "{case}");
                continue;
            };
            assert_eq!(desktop.pressed(), [], "{case}");
            let start = format!("{why}. This is there now:\nsnapshot_id 41\n0 Window \"Film\"");
            assert!(text(&answer).starts_with(&start), "{case}");
            assert_eq!(answer.observed, Some(ObservedSource::Tree), "{case}");
            // The next call needs no read of its own.
            let args = json!({ "hwnd": 1, "element": { "snapshot_id": 41, "index": 3 } });
            let answer = desktop.press(&CallOrigin::Session, &args, None).await;
            assert_eq!(answer.question.unwrap().reasons, [Reason::SendLikeControl], "{case}");
        }
    }
}

/// An app that builds its window anew gives the same button another handle.
#[tokio::test(start_paused = true)]
async fn a_button_that_its_app_has_built_anew_is_pressed_where_it_is_now() {
    let desktop = with_buttons();
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    for node in &mut lock(&desktop.screen.inside.trees).get_mut(&2).unwrap().nodes {
        node.handle.runtime_id = vec![node.handle.runtime_id[0] + 70];
    }
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    assert_eq!((text(&answer).as_str(), desktop.pressed()), (PLAYED, vec![(2, 72)]));
}

const PLAYED: &str = "Pressed Button \"Play\" in hwnd 2.\n";

#[tokio::test(start_paused = true)]
async fn what_may_send_and_the_first_press_in_an_app_need_the_users_yes() {
    let may_send = "that may send, delete, buy or allow something";
    let is_new = "the user has not allowed anybody to control that app yet";
    for (caller, is_the_user) in callers() {
        for (process, is_allowed) in [("film.exe", true), ("paint.exe", false)] {
            for (name, sends) in [("Play", false), ("Send", true)] {
                let desktop = with_buttons();
                desktop.screen.show(&[window(1, "a.exe", "A"), window(2, process, "Film")]);
                let args = desktop.aim(&caller, 2, name).await;
                let answer = desktop.press(&caller, &args, None).await;
                let case = format!("{caller:?} {process} {name}: {}", text(&answer));
                let asks = [
                    (sends, Reason::SendLikeControl, may_send),
                    (!is_allowed && !is_the_user, Reason::AppNotAllowed, is_new),
                ];
                let asks = asks.into_iter().filter(|(asks, ..)| *asks);
                let (reasons, why): (Vec<_>, Vec<_>) = asks.map(|(_, is, why)| (is, why)).unzip();
                let pressed = desktop.pressed().len();
                assert_eq!(pressed, usize::from(reasons.is_empty()), "{case}");
                let Some(question) = answer.question.clone() else {
                    assert!(reasons.is_empty(), "{case}");
                    continue;
                };
                assert_eq!(question.reasons, reasons, "{case}");
                assert_eq!(question.tier(), Tier::Consequential);
                let end = "the user has to say yes first, so nothing was done";
                assert_eq!(text(&answer), format!("{}: {end}", why.join(", and ")));
                for yes in [Yes::Now(question.clone()), Yes::Before(question)] {
                    desktop.press(&caller, &args, Some(yes)).await;
                    assert_eq!(desktop.pressed().len(), 1, "{case}");
                }
            }
        }
    }
}

/// A window with two files, and a button beside each that deletes it.
fn with_files(desktop: &Desktop) {
    let files = window(2, "film.exe", "Files");
    let row = |name| [("ListItem", name), ("Button", "Delete")];
    let inside = [row("a.txt"), row("thesis.txt")].concat();
    let inside: Vec<_> = inside.iter().map(|(kind, name)| element(&files, kind, name)).collect();
    desktop.screen.show(&[window(1, "a.exe", "A"), files.clone()]);
    desktop.screen.fill(&files, &inside);
    for (button, row) in [(2, 1), (4, 3)] {
        let trees = &mut *lock(&desktop.screen.inside.trees);
        trees.get_mut(&2).unwrap().nodes[button].parent = Some(row);
    }
}

#[tokio::test(start_paused = true)]
async fn the_user_is_asked_about_one_button_with_what_it_stands_beside() {
    let desktop = with_buttons();
    with_files(&desktop);
    let args = desktop.aim(&SOMEBODY, 2, "thesis.txt").await;
    let id = args["element"]["snapshot_id"].clone();
    let by = |id: &Value, index: u32| json!({ "hwnd": 2, "element": { "snapshot_id": id, "index": index } });
    let answer = desktop.press(&SOMEBODY, &by(&id, 4), None).await;
    let question = answer.question.unwrap();
    let shown = |text: &str| Untrusted::new(text.to_owned());
    let Deed::Press(control) = question.deed.clone() else { panic!("{question:?}") };
    assert_eq!((&control.kind, &control.name), (&shown("Button"), &shown("Delete")));
    assert_eq!(control.row, Some(shown("thesis.txt")));
    assert_eq!((&question.process, &question.title), (&shown("film.exe"), &shown("Files")));

    // The yes is for no other button, for no other read of the window, and for no other text.
    let newer = desktop.aim(&SOMEBODY, 2, "thesis.txt").await["element"]["snapshot_id"].clone();
    let other = Deed::Press(Control { row: Some(shown("a.txt")), ..control });
    let other = Question { deed: other, ..question.clone() };
    let close = Question { deed: Deed::Close, ..question.clone() };
    for (args, yes) in [
        (by(&id, 2), question.clone()),
        (by(&newer, 4), question.clone()),
        (by(&id, 4), other),
        (by(&id, 4), close),
    ] {
        let answer = desktop.press(&SOMEBODY, &args, Some(Yes::Now(yes))).await;
        let why = "what the user said yes to has changed: they have to be asked again, so nothing \
                   was done";
        assert_eq!((text(&answer).as_str(), answer.question.is_some()), (why, true));
    }
    assert_eq!(desktop.pressed(), []);
    desktop.press(&SOMEBODY, &by(&id, 4), Some(Yes::Now(question))).await;
    assert_eq!(desktop.pressed(), [(2, 4)]);
}

/// What the user says while a press is shown to them.
#[derive(Debug, Clone, Copy)]
enum Says {
    Begins,
    WasNotMeant,
    Stop,
}

/// What is said, each so many milliseconds after a press was asked for, what comes of it, when, and
/// for how long the press is shown each time.
type Heard<'a> = (&'a [(u64, Says)], &'a str, u64, &'a [u32]);

#[tokio::test(start_paused = true)]
async fn the_user_sees_what_is_about_to_be_pressed_and_can_stop_it() {
    use Says::{Begins, Stop, WasNotMeant};
    let turn = "turn_01K80000000000000000000001".parse().unwrap();
    let pressed = "Pressed Button \"Play\" in hwnd 1.\n";
    let stopped = "the user said stop when they saw it, so nothing was done: ask them what they \
                   want";
    let unheard = "somebody spoke just then, and nobody knew in time whether that was a no, so \
                   nothing was done: try again";
    let cases: [Heard<'_>; 8] = [
        (&[], pressed, 400, &[400]),
        (&[(399, Stop)], stopped, 399, &[400]),
        (&[(100, Begins), (200, WasNotMeant)], pressed, 400, &[400, 1_000]),
        (&[(399, Begins), (700, WasNotMeant)], pressed, 700, &[400, 1_000]),
        (&[(100, Begins), (600, Stop)], stopped, 600, &[400, 1_000]),
        (&[(399, Begins)], unheard, 1_399, &[400, 1_000]),
        // It is over by then.
        (&[(450, Stop)], pressed, 400, &[400]),
        (&[(450, Begins)], pressed, 400, &[400]),
    ];
    for (says, told, ends_ms, shown_ms) in cases {
        let desktop = with_buttons();
        let args = desktop.aim(&SOMEBODY, 1, "Play").await;
        let began = Instant::now();
        let press = async {
            let answer = desktop.press(&SOMEBODY, &args, None).await;
            (text(&answer), began.elapsed().as_millis())
        };
        let speaks = async {
            for (at_ms, says) in says {
                tokio::time::sleep_until(began + Duration::from_millis(*at_ms)).await;
                match says {
                    Begins => desktop.server.hold(turn),
                    WasNotMeant => desktop.server.release(turn),
                    Stop => assert_eq!(desktop.server.stop(), *at_ms < 700 && told == stopped),
                }
            }
        };
        let ((answer, after_ms), ()) = tokio::join!(press, speaks);
        assert_eq!((answer.as_str(), after_ms), (told, ends_ms.into()), "{says:?}");
        assert_eq!(desktop.pressed().len(), usize::from(told == pressed), "{says:?}");
        let shown: Vec<_> = shown_ms.iter().map(|ms| ("Click \"Play\"".to_owned(), *ms)).collect();
        assert_eq!(*lock(&desktop.screen.shown), shown, "{says:?}");
    }
}

/// A "no" to one press is hardly a yes to the next.
#[tokio::test(start_paused = true)]
async fn what_comes_up_while_somebody_speaks_waits_for_what_they_mean() {
    let turn = "turn_01K80000000000000000000001".parse().unwrap();
    for (before_ms, released_ms, ends_ms, is_pressed) in [
        (300, Some(50), 400, true),
        (300, Some(600), 600, true),
        (300, None, 1_000, false),
        // Nobody has judged that one in all this time.
        (1_000, None, 400, true),
    ] {
        let desktop = with_buttons();
        let args = desktop.aim(&SOMEBODY, 1, "Play").await;
        desktop.server.hold(turn);
        sleep(Duration::from_millis(before_ms)).await;
        let began = Instant::now();
        let press = async {
            desktop.press(&SOMEBODY, &args, None).await;
            began.elapsed().as_millis()
        };
        let judged = async {
            if let Some(released_ms) = released_ms {
                sleep(Duration::from_millis(released_ms)).await;
                desktop.server.release(turn);
            }
        };
        let (after_ms, ()) = tokio::join!(press, judged);
        assert_eq!(after_ms, ends_ms, "{before_ms} {released_ms:?}");
        assert_eq!(desktop.pressed().len(), usize::from(is_pressed), "{before_ms} {released_ms:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_is_shown_of_a_window_that_the_user_cannot_see() {
    let desktop = with_buttons();
    let began = Instant::now();
    desktop.press_in(&SOMEBODY, 2, "Play").await;
    // That is how long it looks for what comes to the front.
    assert_eq!((began.elapsed().as_millis(), desktop.pressed()), (300, vec![(2, 2)]));
    assert_eq!(*lock(&desktop.screen.shown), []);
    // Beside the one in front they can.
    let beside =
        WindowInfo { frame_rect: frame(1_000, 50, 800, 600), ..window(2, "film.exe", "Film") };
    desktop.screen.show(&[window(1, "a.exe", "A"), beside]);
    desktop.press_in(&SOMEBODY, 2, "Play").await;
    assert_eq!((began.elapsed().as_millis(), desktop.pressed()), (1_000, vec![(2, 2)]));
}

/// The film of the two windows at work, the one that a press in it opens, and a page.
fn opens(screen: &Screen) {
    let dialog = WindowInfo { pid: 1_002, ..window(3, "film.exe", "Save as") };
    let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"));
    screen.show(&[dialog, notes, film]);
}

#[tokio::test(start_paused = true)]
async fn a_user_whose_window_a_press_covers_gets_it_back() {
    // After so many looks at the front once it was pressed, 50 ms apart.
    for (looks, is_seen) in [(0, true), (1, true), (6, true), (7, false)] {
        let desktop = with_buttons();
        let args = desktop.aim(&SOMEBODY, 2, "Play").await;
        let mut since = 0;
        desktop.screen.always(move |screen, _| {
            let is_pressed = !lock(&screen.pressed).is_empty();
            let is_look = lock(&screen.asked).last() == Some(&"windows");
            if since == looks && is_pressed {
                opens(screen);
            }
            since += usize::from(is_pressed && is_look);
        });
        let answer = desktop.press(&SOMEBODY, &args, None).await;
        let end = " That put hwnd 3 in front. The user's window is back there.\n";
        let told = if is_seen { PLAYED.trim_end().to_owned() + end } else { PLAYED.to_owned() };
        assert_eq!(text(&answer), told, "{looks}");
        let changes: &[&str] = if is_seen { &["press", "bring forward"] } else { &["press"] };
        assert_eq!(desktop.screen.changes(), changes, "{looks}");
        assert_eq!(*lock(&desktop.screen.control.front), is_seen.then_some(1), "{looks}");
        assert_eq!(output::<ClickElementOutput>(answer).foreground_changed, is_seen, "{looks}");
    }
}

/// A button that has brought a window forward is known to do so.
#[tokio::test(start_paused = true)]
async fn what_has_covered_the_users_window_once_waits_for_a_pause_of_theirs() {
    let desktop = with_buttons();
    desktop.screen.upon("press", |screen, _| opens(screen));
    let show = |desktop: &Desktop| {
        desktop.screen.show(&[window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film")]);
    };
    desktop.press_in(&SOMEBODY, 2, "Play").await;
    show(&desktop);
    desktop.screen.idle_ms.store(0, Ordering::SeqCst);
    let answer = desktop.press_in(&SOMEBODY, 2, "Play").await;
    assert!(text(&answer).starts_with("the user is at the keyboard or the mouse"));
    desktop.screen.idle_ms.store(2_000, Ordering::SeqCst);
    assert!(!desktop.press_in(&SOMEBODY, 2, "Play").await.result.is_error);
    // The user waits for nobody.
    show(&desktop);
    desktop.screen.idle_ms.store(0, Ordering::SeqCst);
    assert!(!desktop.press_in(&CallOrigin::Core, 2, "Play").await.result.is_error);
    assert_eq!(desktop.pressed().len(), 3);
    // Another button of that window is not known for it.
    desktop.screen.always(|_, _| {});
    show(&desktop);
    let send = desktop.aim(&SOMEBODY, 2, "Send").await;
    let yes = desktop.press(&SOMEBODY, &send, None).await.question.map(Yes::Before);
    assert!(!desktop.press(&SOMEBODY, &send, yes).await.result.is_error);
}

/// What is in front after a press: who pressed something in which window, how the windows are then,
/// what is said of that, and whether the user's window is brought back.
struct Comes<'a> {
    by: CallOrigin,
    hwnd: i64,
    then: &'a dyn Fn(&Screen),
    told: &'a str,
    is_back: bool,
}

#[tokio::test(start_paused = true)]
async fn the_front_is_left_alone_when_the_user_has_turned_to_it_or_wanted_it() {
    let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"));
    let page = window(5, "chrome.exe", "A page");
    let shows = |windows: [&WindowInfo; 3], idle_ms: u32| {
        let windows = windows.map(Clone::clone);
        move |screen: &Screen| {
            screen.show(&windows);
            screen.idle_ms.store(idle_ms, Ordering::SeqCst);
        }
    };
    let dialog = WindowInfo { pid: 1_001, ..window(3, "notepad.exe", "Save as") };
    let asks = window(4, "CredentialUIBroker.exe", "Your password");
    let away = WindowInfo { is_minimized: true, ..notes.clone() };
    let page_comes = shows([&page, &notes, &film], 60_000);
    let turned_to = shows([&page, &notes, &film], 0);
    let (dialog, asks) =
        (shows([&dialog, &notes, &film], 60_000), shows([&asks, &notes, &film], 60_000));
    let away = shows([&film, &page, &away], 60_000);
    let is_there = " In front now: hwnd 5.";
    let asked = " In front now: hwnd 4. The system asks the user for their finger or password now.";
    let back = " That put hwnd 5 in front. The user's window is back there.";
    let (user, some) = (CallOrigin::Core, SOMEBODY);
    let cases = [
        // In the app that the user is at.
        Comes {
            by: some.clone(),
            hwnd: 1,
            then: &dialog,
            told: " In front now: hwnd 3.",
            is_back: false,
        },
        Comes { by: user.clone(), hwnd: 1, then: &page_comes, told: is_there, is_back: false },
        Comes { by: some.clone(), hwnd: 1, then: &page_comes, told: back, is_back: true },
        // In one behind it.
        Comes { by: user.clone(), hwnd: 2, then: &page_comes, told: back, is_back: true },
        Comes { by: some.clone(), hwnd: 2, then: &turned_to, told: is_there, is_back: false },
        Comes { by: some.clone(), hwnd: 2, then: &asks, told: asked, is_back: false },
        Comes {
            by: some.clone(),
            hwnd: 2,
            then: &away,
            told: " In front now: hwnd 2.",
            is_back: false,
        },
        Comes {
            by: some,
            hwnd: 2,
            then: &Screen::leave,
            told: " That put no window in front. The user's window is back there.",
            is_back: true,
        },
    ];
    for Comes { by, hwnd, then, told, is_back } in cases {
        let desktop = with_buttons();
        desktop.screen.show(&[notes.clone(), film.clone(), page.clone()]);
        let args = desktop.aim(&by, hwnd, "Play").await;
        let other = with_buttons().screen;
        then(&other);
        let windows = lock(&other.fake.windows).clone();
        let idle_ms = other.idle_ms.load(Ordering::SeqCst);
        desktop.screen.upon("press", move |screen, _| {
            *lock(&screen.fake.windows) = windows.clone();
            screen.idle_ms.store(idle_ms, Ordering::SeqCst);
        });
        let answer = desktop.press(&by, &args, None).await;
        let told = format!("Pressed Button \"Play\" in hwnd {hwnd}.{told}\n");
        assert_eq!(text(&answer), told, "{by:?}");
        let changes: &[&str] = if is_back { &["press", "bring forward"] } else { &["press"] };
        assert_eq!(desktop.screen.changes(), changes, "{told}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_press_that_closes_its_window_or_keeps_the_front_says_so() {
    let desktop = with_buttons();
    let args = desktop.aim(&CallOrigin::Core, 1, "Play").await;
    desktop.screen.upon("press", |screen, _| screen.show(&[window(2, "film.exe", "Film")]));
    let answer = desktop.press(&CallOrigin::Core, &args, None).await;
    let told =
        "Pressed Button \"Play\" in hwnd 1. That window is closed now. In front now: hwnd 2.\n";
    assert_eq!(text(&answer), told);

    let desktop = with_buttons();
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    desktop.screen.upon("press", |screen, _| opens(screen));
    desktop.screen.control.refuse_focus.store(true, Ordering::SeqCst);
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    let told = "Pressed Button \"Play\" in hwnd 2. That put hwnd 3 in front. The user's window did \
                not come back.\n";
    assert_eq!(text(&answer), told);

    // It was pressed, whatever nobody can say after that.
    let desktop = with_buttons();
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    desktop.screen.upon("press", |screen, _| {
        screen.fail("windows", PlatformError::Unavailable { what: "the windows" });
    });
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    let told = "Pressed Button \"Play\" in hwnd 2. What is in front now is not known.\n";
    assert_eq!(text(&answer), told);
}

/// Whoever types their password may not notice what else happens, and it can be about that.
#[tokio::test(start_paused = true)]
async fn nothing_is_pressed_while_the_system_asks_for_the_users_password() {
    let why = "the system is asking the user for their finger or password";
    for process in ["CredentialUIBroker.exe", "SecurityAgent"] {
        for (caller, _) in callers() {
            for is_in_front in [false, true] {
                let desktop = with_buttons();
                let (film, asks) = (window(2, "film.exe", "Film"), window(3, process, "Password"));
                let args = desktop.aim(&caller, 2, "Play").await;
                desktop.screen.show(&if is_in_front { [asks, film] } else { [film, asks] });
                let answer = desktop.press(&caller, &args, None).await;
                assert!(text(&answer).starts_with(why), "{caller:?} {}", text(&answer));
                assert_eq!(desktop.pressed(), []);
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn nobody_but_the_user_presses_what_they_are_at_or_anything_in_a_call() {
    for (caller, is_the_user) in callers() {
        for (hwnd, idle_ms) in [(1, 0), (1, 1_000), (1, 2_000), (2, 0)] {
            let desktop = with_buttons();
            desktop.screen.idle_ms.store(idle_ms, Ordering::SeqCst);
            let answer = desktop.press_in(&caller, hwnd, "Play").await;
            let is_refused = hwnd == 1 && !is_the_user && idle_ms < 2_000;
            assert_eq!(answer.result.is_error, is_refused, "{caller:?} {}", text(&answer));
            let why = "the user is at the keyboard or the mouse";
            assert_eq!(text(&answer).starts_with(why), is_refused, "{caller:?} {idle_ms}");
        }
    }
    for (case, why, happens) in company() {
        for (caller, is_the_user) in callers() {
            let desktop = with_buttons();
            happens(&desktop.screen);
            let answer = desktop.press_in(&caller, 2, "Play").await;
            // Behind the others it makes no difference whether they are at the keyboard.
            let why = why.filter(|_| !is_the_user && case != "idle");
            assert_eq!(answer.result.is_error, why.is_some(), "{case}: {}", text(&answer));
            assert!(why.is_none_or(|why| text(&answer).starts_with(why)), "{case}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_press_without_an_answer_may_have_been_made_and_is_told_so() {
    let end = "so nobody knows what came of the change: look before you retry";
    for (error, told) in [
        (
            PlatformError::DeadlineExceeded { call: "the app" },
            format!("no answer came in time, {end}"),
        ),
        (
            PlatformError::Os { call: "AXPress", code: -25_205 },
            format!("AXPress failed with OS error -25205, {end}"),
        ),
        (
            PlatformError::Refused { what: "the element", reason: "it is greyed out" },
            "the element was refused: it is greyed out".to_owned(),
        ),
    ] {
        let desktop = with_buttons();
        desktop.screen.fail("press", error);
        assert_eq!(text(&desktop.press_in(&SOMEBODY, 2, "Play").await), told);
    }
}

/// The user turns to the window and types into it.
fn is_typed_into(screen: &Screen) {
    screen.show(&[window(2, "film.exe", "Film"), window(1, "notepad.exe", "Notes")]);
    screen.idle_ms.store(0, Ordering::SeqCst);
}

/// The window closes, and its handle goes to one of another app.
fn closes(screen: &Screen) {
    let other = WindowInfo { pid: 9, ..window(2, "film.exe", "Film") };
    screen.show(&[window(1, "notepad.exe", "Notes"), other]);
}

fn asks_for_the_password(screen: &Screen) {
    let asks = window(3, "SecurityAgent", "Your password");
    screen.show(&[window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"), asks]);
}

/// What happens while a press is under way, and why nothing is pressed then.
type Seen = (fn(&Screen), &'static str);

/// Something happens after any question before the press, and nothing is pressed when a look at
/// the windows came after it. No look at them is older than a moment then.
#[tokio::test(start_paused = true)]
async fn what_happens_while_a_press_is_under_way_is_seen_by_the_last_look() {
    let slow = Duration::from_millis(60);
    let some: [Seen; 3] = [
        (closes, "that window has closed"),
        (is_typed_into, "the user is at the keyboard or the mouse"),
        (asks_for_the_password, "the system is asking the user"),
    ];
    for (happens, why) in some {
        for is_slow in [false, true] {
            let with_buttons = || {
                let desktop = with_buttons();
                *lock(&desktop.screen.lasts) = is_slow.then_some(("a second look", slow));
                desktop
            };
            let desktop = with_buttons();
            desktop.press_in(&SOMEBODY, 2, "Play").await;
            let usual = desktop.screen.asked();
            let press = usual.iter().position(|asked| *asked == "press").unwrap();
            let last = usual[..press].iter().rposition(|asked| *asked == "windows").unwrap();
            let after = if is_slow { vec!["idle"] } else { vec!["idle", "a second look"] };
            assert_eq!(usual[last + 1..press], after, "{usual:?}");
            for at in 1..=last {
                let desktop = with_buttons();
                let args = desktop.aim(&SOMEBODY, 2, "Play").await;
                desktop.screen.after(at, happens);
                let answer = desktop.press(&SOMEBODY, &args, None).await;
                assert!(text(&answer).starts_with(why), "{is_slow} {at}: {}", text(&answer));
                assert_eq!(desktop.pressed(), [], "{is_slow} {at}");
            }
        }
    }
}

/// The platform keeps a call for so long that its caller has gone, or that its time is up.
#[tokio::test(start_paused = true)]
async fn nothing_is_pressed_once_nobody_waits() {
    for is_stopped in [false, true] {
        let desktop = with_buttons();
        let args = desktop.aim(&SOMEBODY, 2, "Play").await;
        let (gate, (hangs, has_hung)) = (Arc::new(Barrier::new(2)), oneshot::channel());
        let (held, mut hangs) = (Arc::clone(&gate), Some(hangs));
        desktop.screen.always(move |screen, _| {
            if lock(&screen.asked).last() == Some(&"a second look") {
                hangs.take().unwrap().send(()).unwrap();
                held.wait();
            }
        });
        let call = desktop.press(&SOMEBODY, &args, None);
        if is_stopped {
            tokio::select! {
                answer = call => panic!("it hangs: {}", text(&answer)),
                hung = has_hung => hung.unwrap(),
            }
        } else {
            let meanwhile = async {
                has_hung.await.unwrap();
                tokio::time::advance(LONGEST + Duration::from_millis(1)).await;
            };
            let (answer, ()) = tokio::join!(call, meanwhile);
            assert_eq!(text(&answer), "the desktop took too long to answer: try again");
        }
        gate.wait();
        while Arc::strong_count(&desktop.server.0) > 1 {
            std::thread::yield_now();
        }
        assert_eq!(desktop.pressed(), []);
    }
}

/// What the caller asked for is given up by the time that the user could have seen it.
#[tokio::test(start_paused = true)]
async fn a_caller_who_leaves_while_it_is_shown_has_nothing_pressed() {
    let desktop = with_buttons();
    let args = desktop.aim(&SOMEBODY, 1, "Play").await;
    let call =
        tokio::time::timeout(Duration::from_millis(399), desktop.press(&SOMEBODY, &args, None));
    assert!(call.await.is_err(), "it is shown for longer");
    sleep(Duration::from_secs(5)).await;
    assert_eq!((desktop.pressed(), desktop.server.stop()), (vec![], false));
}

/// The caller leaves as the button is pressed, and the user still gets their window back.
#[tokio::test(start_paused = true)]
async fn what_was_pressed_is_seen_through_though_nobody_waits() {
    let desktop = with_buttons();
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    let (tells, is_pressed) = oneshot::channel();
    let mut tells = Some(tells);
    desktop.screen.upon("press", move |screen, _| {
        opens(screen);
        tells.take().unwrap().send(()).unwrap();
    });
    tokio::select! {
        // On a busy computer the answer can be there by the time that this is looked at.
        biased;
        pressed = is_pressed => pressed.unwrap(),
        answer = desktop.press(&SOMEBODY, &args, None) => panic!("{}", text(&answer)),
    }
    while Arc::strong_count(&desktop.server.0) > 1 {
        tokio::task::yield_now().await;
    }
    assert_eq!(desktop.screen.changes(), ["press", "bring forward"]);
}

/// Somebody else's change can be what came to the front, and what goes back there is a change too.
#[tokio::test(start_paused = true)]
async fn two_that_change_the_front_at_once_do_not_fight_over_it() {
    let desktop = with_buttons();
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    let focus = json!({ "hwnd": 5, "action": "focus" });
    let page = window(5, "chrome.exe", "A page");
    let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"));
    desktop.screen.show(&[notes.clone(), film.clone(), page.clone()]);
    desktop.screen.upon("bring forward", move |screen, _| {
        screen.show(&[page.clone(), notes.clone(), film.clone()]);
    });
    let user = async {
        sleep(Duration::from_millis(120)).await;
        desktop.call_as(CallOrigin::Core, "desktop_window", focus).await
    };
    let (pressed, focused) = tokio::join!(desktop.press(&SOMEBODY, &args, None), user);
    assert_eq!(text(&focused), "hwnd 5 is in front.\n");
    assert_eq!(text(&pressed), "Pressed Button \"Play\" in hwnd 2. In front now: hwnd 5.\n");
    assert_eq!(desktop.screen.changes(), ["press", "bring forward"], "once, by the user");
}
