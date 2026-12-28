//! What is pressed, and what is not.

use eileen_contracts::jobs::Tier;
use eileen_contracts::tools::desktop::{ClickElementOutput, TreeOutput};
use tokio::time::sleep;

use super::leave::{callers, company};
use super::*;
use crate::tiers::Reason;

mod judged;
mod shown;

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
    buttons_on(at_work())
}

fn buttons_on(desktop: Desktop) -> Desktop {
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
    assert_eq!(selector.unwrap().name.unwrap().get(), "Play");
    assert!(!foreground_changed);

    // One that brings another window to the front says that much.
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"));
    desktop.screen.always(move |screen, _| {
        if lock(&screen.asked).last() == Some(&"press") {
            screen.show(&[window(3, "film.exe", "Save as"), notes.clone(), film.clone()]);
        }
    });
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    assert!(output::<ClickElementOutput>(answer).foreground_changed);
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
        ("CheckBox", "begun", &off, " Its app is not done with that yet. It is off now."),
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
    let asks = window(3, "SecurityAgent", "Password");
    for unseen in
        [WindowInfo { is_minimized: true, ..asks.clone() }, WindowInfo { is_cloaked: true, ..asks }]
    {
        let desktop = with_buttons();
        let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"));
        desktop.screen.show(&[notes, film, unseen]);
        assert_eq!(text(&desktop.press_in(&SOMEBODY, 2, "Play").await), PLAYED);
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

/// Its number can belong to a window of another app by then, whose content is nobody's answer.
#[tokio::test(start_paused = true)]
async fn of_a_window_that_has_closed_no_other_is_shown() {
    let desktop = with_buttons();
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    closes(&desktop.screen);
    let other = WindowInfo { pid: 9, ..window(2, "film.exe", "Film") };
    desktop.screen.fill(&other, &[element(&other, "Button", "Play")]);
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    assert_eq!(text(&answer), "that window has closed: list the windows again");
    assert_eq!(desktop.pressed(), []);
}

/// An app that says nothing of one element would say nothing of all the others either.
#[tokio::test(start_paused = true)]
async fn an_app_that_hangs_at_the_last_look_is_not_read_again() {
    let desktop = with_buttons();
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    desktop.screen.fail("a second look", PlatformError::DeadlineExceeded { call: "the app" });
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    assert_eq!(
        text(&answer),
        "the app did not answer in time: try again, or ask the user to look at it"
    );
    assert!(!desktop.screen.asked().contains(&"tree"));
    assert_eq!(desktop.pressed(), []);
}

/// The app keeps a call for so long that nobody waits for it any more, and then goes on.
#[tokio::test(start_paused = true)]
async fn no_press_begins_once_nobody_waits_and_one_that_has_begun_is_told() {
    let slow = "the desktop took too long to answer: try again";
    let unsure = "no answer came in time, so nobody knows what came of the change: look before \
                  you retry";
    let quick = with_buttons();
    quick.press_in(&SOMEBODY, 2, "Play").await;
    let looks = quick.screen.asked().iter().filter(|asked| **asked == "a second look").count();
    for (question, nth, pressed, told) in
        [("a second look", looks, 0, slow), ("press", 1, 1, unsure)]
    {
        for is_stopped in [false, true] {
            let desktop = with_buttons();
            let args = desktop.aim(&SOMEBODY, 2, "Play").await;
            let (gate, (hangs, has_hung)) = (Arc::new(Barrier::new(2)), oneshot::channel());
            let (held, mut hangs) = (Arc::clone(&gate), Some(hangs));
            desktop.screen.upon(question, move |_, count| {
                if count == nth {
                    hangs.take().unwrap().send(()).unwrap();
                    held.wait();
                }
            });
            let call = desktop.press(&SOMEBODY, &args, None);
            if is_stopped {
                tokio::select! {
                    biased;
                    hung = has_hung => hung.unwrap(),
                    answer = call => panic!("it hangs: {}", text(&answer)),
                }
            } else {
                let meanwhile = async {
                    has_hung.await.unwrap();
                    tokio::time::advance(LONGEST + Duration::from_millis(1)).await;
                };
                let (answer, ()) = tokio::join!(call, meanwhile);
                assert_eq!(text(&answer), told);
            }
            gate.wait();
            while Arc::strong_count(&desktop.server.0) > 1 {
                sleep(Duration::from_millis(1)).await;
            }
            assert_eq!(desktop.pressed().len(), pressed, "{question} {is_stopped}");
        }
    }
}

/// A mistake of the platform's in the middle of a press ends it, and nobody knows how far it got.
#[tokio::test(start_paused = true)]
async fn a_press_that_broke_off_was_made_or_not() {
    let desktop = with_buttons();
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    desktop.screen.upon("press", |_, _| panic!("a mistake"));
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    let unsure = "so nobody knows what came of the change: look before you retry";
    assert!(text(&answer).ends_with(unsure), "{}", text(&answer));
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
                let lasts = is_slow.then_some(("a second look", slow));
                lock(&desktop.screen.lasts).extend(lasts);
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

/// Its app takes a while to say what the button is, and by then it can have become another one.
/// So it is asked again when a look at the windows has taken long in between.
#[tokio::test(start_paused = true)]
async fn what_an_app_does_while_the_windows_are_looked_at_is_seen_too() {
    let slow = Duration::from_millis(60);
    let deletes = |screen: &Screen| {
        let (film, [reel, play, send, long]) = film(2, "film.exe", "Reel 1");
        let play = ElementInfo { name: Untrusted::new("Delete".to_owned()), ..play };
        screen.fill(&film, &[reel, play, send, long]);
    };
    for (questions, is_pressed) in
        [(vec!["a second look"], true), (vec!["a second look", "windows"], false)]
    {
        let with_buttons = || {
            let desktop = with_buttons();
            lock(&desktop.screen.lasts).extend(questions.iter().map(|question| (*question, slow)));
            desktop
        };
        let desktop = with_buttons();
        desktop.press_in(&SOMEBODY, 2, "Play").await;
        let usual = desktop.screen.asked();
        let press = usual.iter().position(|asked| *asked == "press").unwrap();
        let last = usual[..press].iter().rposition(|asked| *asked == "windows").unwrap();
        let desktop = with_buttons();
        let args = desktop.aim(&SOMEBODY, 2, "Play").await;
        desktop.screen.after(last + 1, deletes);
        let answer = desktop.press(&SOMEBODY, &args, None).await;
        assert_eq!(desktop.pressed().len(), usize::from(is_pressed), "{}", text(&answer));
        assert_eq!(answer.result.is_error, !is_pressed, "{}", text(&answer));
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
