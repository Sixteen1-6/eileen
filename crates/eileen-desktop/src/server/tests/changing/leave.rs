//! When something may change: what is not in the user's way, and who still waits for it.

use eileen_contracts::jobs::{Route, TurnAuthority};
use eileen_contracts::learn::SkillRef;

use super::*;

/// Everybody who can call, and whether it is the user who has just asked for something.
pub(super) fn callers() -> [(CallOrigin, bool); 7] {
    let job = "job_01K80000000000000000000001".parse().unwrap();
    let session = "ws_01K80000000000000000000001".parse().unwrap();
    let turn = "turn_01K80000000000000000000001".parse().unwrap();
    let skill = SkillRef { id: "tidy-up".parse().unwrap(), version: 1 };
    [
        (CallOrigin::Brain { turn, authority: TurnAuthority::Addressed }, true),
        (CallOrigin::Brain { turn, authority: TurnAuthority::Ambient }, false),
        (CallOrigin::FastPath { turn }, true),
        (CallOrigin::Core, true),
        (CallOrigin::Worker { job, session, route: Route::CLAUDE }, false),
        (CallOrigin::Replay { job, skill }, false),
        (CallOrigin::Session, false),
    ]
}

/// Both windows are of an app that holds no documents, so either closes without a yes.
fn hold_nothing(screen: &Screen) {
    let calculator = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".to_owned();
    lock(&screen.fake.app_ids).extend([(1, calculator.clone()), (2, calculator)]);
}

/// What it is about, how the windows stand, one of them, what is to be done to it, and whether that
/// would be in the way of a user who is at it.
type Way<'a> = (&'a str, &'a dyn Fn(&Screen), i64, Value, bool);

/// The user has just asked for something themselves, or somebody else has an idea.
#[tokio::test(start_paused = true)]
async fn nobody_but_the_user_changes_what_they_are_at() {
    let why = "the user is at the keyboard or the mouse, so nothing gets in their way now: try \
               again later";
    let nothing = |_: &Screen| {};
    let dialog = |screen: &Screen| {
        let dialog = WindowInfo { pid: 1_001, ..window(3, "notepad.exe", "Save as") };
        let film = window(2, "film.exe", "Film");
        screen.show(&[dialog, window(1, "notepad.exe", "Notes"), film]);
    };
    let stands = |state, frame| {
        move |screen: &Screen| {
            screen.alter(2, |film| {
                film.placement = WindowPlacement { state, frame, ..film.placement };
            });
        }
    };
    let another = |screen: &Screen| {
        let away = WindowInfo { is_minimized: true, ..window(3, "c.exe", "C") };
        screen.show(&[window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"), away]);
    };
    let minimized = stands(WindowState::Minimized, frame(100, 50, 800, 600));
    let maximized = stands(WindowState::Maximized, frame(0, 0, 1_920, 1_080));
    let cases: [Way<'_>; 17] = [
        ("the window in front", &nothing, 1, "minimize".into(), true),
        ("the window in front", &nothing, 1, snap("left"), true),
        ("the app has a dialog in front", &dialog, 1, "minimize".into(), true),
        ("nobody knows what is in front", &Screen::leave, 1, "minimize".into(), true),
        ("it comes forward", &nothing, 2, "focus".into(), true),
        ("it can come forward on the way", &nothing, 2, "maximize".into(), true),
        ("it can come forward on the way", &maximized, 2, "restore".into(), true),
        ("it comes back over the others", &minimized, 2, "restore".into(), true),
        ("it comes back over the others", &minimized, 2, "maximize".into(), true),
        ("it comes back over the others", &minimized, 2, snap("left"), true),
        ("it stays behind", &nothing, 2, snap("left"), false),
        ("it stays behind", &nothing, 2, move_to(frame(0, 0, 640, 480)), false),
        ("it stays behind", &maximized, 2, snap("left"), false),
        ("it goes away behind", &nothing, 2, "minimize".into(), false),
        ("another one is minimized", &another, 2, snap("left"), false),
        ("the window in front needs no yes", &hold_nothing, 1, "close".into(), true),
        ("its app can ask something in front", &hold_nothing, 2, "close".into(), true),
    ];
    for (caller, is_the_user) in callers() {
        for (case, stands, hwnd, action, is_in_the_way) in &cases {
            for idle_ms in [0, 1_999, 2_000] {
                let desktop = at_work();
                stands(&desktop.screen);
                desktop.screen.idle_ms.store(idle_ms, Ordering::SeqCst);
                let answer = desktop.change_as(caller.clone(), *hwnd, action.clone()).await;
                let is_refused = *is_in_the_way && !is_the_user && idle_ms < 2_000;
                let case = format!("{case}, {idle_ms} ms: {caller:?} {action}, {}", text(&answer));
                assert_eq!(answer.result.is_error, is_refused, "{case}");
                assert_eq!(text(&answer) == why, is_refused, "{case}");
                assert_eq!(desktop.screen.changes().len(), usize::from(!is_refused), "{case}");
            }
        }
    }
}

/// What it is about, why nothing changes then, and how it comes about.
pub(super) type Case = (&'static str, Option<&'static str>, Box<dyn Fn(&Screen)>);

/// What the user can be at, or what nobody knows of it.
pub(super) fn company() -> [Case; 9] {
    let presents = |state| move |screen: &Screen| *lock(&screen.fake.presentation) = state;
    let fails = |question| {
        move |screen: &Screen| screen.fail(question, PlatformError::Unavailable { what: "it" })
    };
    let busy = "the user is presenting or recording, or an app fills the whole screen";
    [
        ("nothing", None, Box::new(|_| {})),
        ("quiet hours", None, Box::new(presents(PresentationState::QuietHours))),
        ("slides", Some(busy), Box::new(presents(PresentationState::Presentation))),
        ("a full screen", Some(busy), Box::new(presents(PresentationState::FullScreen))),
        (
            "a recording",
            Some(busy),
            Box::new(|screen| {
                let notes = window(1, "notepad.exe", "Notes");
                let film = window(2, "film.exe", "Film");
                screen.show(&[notes, film, window(3, "OBS64.exe", "OBS")]);
            }),
        ),
        (
            "a call",
            Some("the user is in a call"),
            Box::new(|screen| screen.fake.mic_elsewhere.store(true, Ordering::SeqCst)),
        ),
        (
            "idle",
            Some("nothing says whether the user is at the keyboard or the mouse"),
            Box::new(fails("idle")),
        ),
        ("call", Some("nothing says whether the user is in a call"), Box::new(fails("microphone"))),
        (
            "show",
            Some("nothing says whether the user is presenting"),
            Box::new(fails("presentation")),
        ),
    ]
}

/// The window behind the user's can be the slides on the other screen, or the call itself.
#[tokio::test(start_paused = true)]
async fn nothing_changes_in_a_call_or_a_presentation_or_when_nobody_knows() {
    for (case, why, happens) in company() {
        let desktop = at_work();
        happens(&desktop.screen);
        // Not even the user is shown something then. They can still have it brought forward.
        let show = json!({ "show": { "reason": "result" } });
        let shown = desktop.change_as(CallOrigin::Core, 2, show).await;
        let worker = desktop.change(2, "focus").await;
        for answer in [&shown, &worker] {
            assert_eq!(answer.result.is_error, why.is_some(), "{case}");
            assert!(
                why.is_none_or(|why| text(answer).starts_with(why)),
                "{case}: {}",
                text(answer)
            );
        }
        assert_eq!(shown.says.is_none(), why.is_some(), "{case}");
        let asked = desktop.change_as(CallOrigin::Core, 2, "focus".into()).await;
        assert!(!asked.result.is_error, "{case}: {}", text(&asked));

        // Behind the others it makes no difference whether they are at the keyboard.
        for action in ["minimize".into(), snap("left")] {
            let desktop = at_work();
            happens(&desktop.screen);
            let is_refused = why.is_some() && case != "idle";
            let answer = desktop.change(2, action).await;
            assert_eq!(answer.result.is_error, is_refused, "{case}: {}", text(&answer));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_is_shown_over_a_user_who_has_begun_to_type_by_the_last_look() {
    let desktop = at_work();
    desktop.screen.after(4, |screen| screen.idle_ms.store(0, Ordering::SeqCst));
    let show = json!({ "show": { "reason": "result" } });
    let answer = desktop.change_as(CallOrigin::Core, 2, show).await;
    assert!(text(&answer).starts_with("the user is at the keyboard"), "{}", text(&answer));
    assert_eq!(desktop.screen.changes(), [""; 0]);
}

/// What the user types into it would go into the window that comes forward.
#[tokio::test(start_paused = true)]
async fn nothing_comes_in_front_of_a_question_for_the_users_password() {
    let why = "the system is asking the user for their finger or password, so nothing comes in \
               front of that and nothing is pressed: try again when they have answered";
    for process in ["CredentialUIBroker.exe", "SecurityAgent"] {
        for (caller, _) in callers() {
            for action in actions().into_iter().filter(|action| action != "close") {
                let desktop = at_work();
                let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "a.exe", "A"));
                let asks = window(3, process, "Your password");
                desktop.screen.show(&[asks, notes, film]);
                let answer = desktop.change_as(caller.clone(), 2, action.clone()).await;
                let comes_forward =
                    action == "focus" || action == "maximize" || action.get("show").is_some();
                let case = format!("{caller:?} {action}: {}", text(&answer));
                assert_eq!(answer.result.is_error, comes_forward, "{case}");
                assert_eq!(text(&answer) == why, comes_forward, "{case}");
            }
        }
    }
    let desktop = at_work();
    let chat = window(3, "Signal.exe", "Ann");
    desktop.screen.show(&[chat, window(2, "film.exe", "Film")]);
    assert_eq!(text(&desktop.change(2, "focus").await), "hwnd 2 is in front.\n", "of any other");
}

/// While nothing says what is in front, the question may be. One that nobody sees is in no way, and
/// neither is one that the user has turned away from.
#[tokio::test(start_paused = true)]
async fn a_question_for_the_users_password_counts_while_they_can_have_it_before_them() {
    let asks = || window(3, "CredentialUIBroker.exe", "Your password");
    let film = || window(2, "film.exe", "Film");
    let nowhere = |windows: &[WindowInfo]| {
        let desktop = at_work();
        desktop.screen.show(windows);
        desktop.screen.leave();
        desktop
    };
    let turned_away = at_work();
    turned_away.screen.show(&[window(1, "notepad.exe", "Notes"), asks(), film()]);
    for (case, desktop, counts) in [
        ("nobody knows", nowhere(&[asks(), film()]), true),
        ("minimized", nowhere(&[WindowInfo { is_minimized: true, ..asks() }, film()]), false),
        ("hidden", nowhere(&[WindowInfo { is_cloaked: true, ..asks() }, film()]), false),
        ("another is in front", turned_away, false),
    ] {
        let answer = desktop.change_as(CallOrigin::Core, 2, "focus".into()).await;
        assert_eq!(answer.result.is_error, counts, "{case}: {}", text(&answer));
    }
}

/// The question belongs to the app that it is about, and goes away with that app's window. Nobody
/// knows which app that is.
#[tokio::test(start_paused = true)]
async fn no_window_changes_while_the_user_types_their_password() {
    for (caller, is_the_user) in callers() {
        for action in ["minimize".into(), snap("left")] {
            let desktop = at_work();
            let asks = window(3, "CredentialUIBroker.exe", "Your password");
            desktop.screen.show(&[asks, window(2, "film.exe", "Film")]);
            desktop.screen.idle_ms.store(0, Ordering::SeqCst);
            let answer = desktop.change_as(caller.clone(), 2, action.clone()).await;
            let told = text(&answer);
            assert_eq!(told.starts_with("the user is at the"), !is_the_user, "{action}: {told}");
        }
    }
}

/// Windows in which the system asks for the user's password over a text and a film.
fn asks_for_the_password(screen: &Screen) {
    let asks = window(3, "CredentialUIBroker.exe", "Your password");
    screen.show(&[asks, window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film")]);
}

/// The window closes, and its handle goes to one of another app.
fn closes(screen: &Screen) {
    let other = WindowInfo { pid: 9, ..window(2, "film.exe", "Film") };
    screen.show(&[window(1, "notepad.exe", "Notes"), other]);
}

/// The user minimizes the window and goes on typing in another one.
fn is_put_away(screen: &Screen) {
    screen.minimize_by_hand(2);
    screen.idle_ms.store(0, Ordering::SeqCst);
}

fn is_put_away_for_a_password(screen: &Screen) {
    is_put_away(screen);
    asks_for_the_password(screen);
}

/// The user turns to the window and types into it.
fn is_typed_into(screen: &Screen) {
    screen.show(&[window(2, "film.exe", "Film"), window(1, "notepad.exe", "Notes")]);
    screen.idle_ms.store(0, Ordering::SeqCst);
}

/// Something happens after any of the questions up to the last look at the windows, and nothing is
/// changed. After that look only the time since the user touched something is asked for.
async fn is_seen(happens: fn(&Screen), caller: CallOrigin, action: &Value, why: &str) {
    let at_work = || {
        let desktop = at_work();
        if action == "restore" {
            desktop.screen.minimize_by_hand(2);
        } else if action == "close" {
            hold_nothing(&desktop.screen);
        }
        desktop
    };
    let desktop = at_work();
    desktop.change_as(caller.clone(), 2, action.clone()).await;
    let usual = desktop.screen.asked();
    let change = usual.iter().position(|asked| CHANGES.contains(asked)).unwrap();
    let last = usual[..change].iter().rposition(|asked| *asked == "windows").unwrap();
    assert!(usual[last + 1..change].iter().all(|asked| *asked == "idle"), "{usual:?}");
    for at in 1..=last {
        let desktop = at_work();
        desktop.screen.after(at, happens);
        let answer = desktop.change_as(caller.clone(), 2, action.clone()).await;
        let case = format!("{caller:?} {action} after {at}: {}", text(&answer));
        assert!(text(&answer).starts_with(why), "{case}");
        assert_eq!(desktop.screen.changes(), [""; 0], "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn what_happens_while_a_call_is_under_way_is_seen_by_the_last_look() {
    let closed = "that window has closed: list the windows again";
    let password = "the system is asking the user for their finger or password";
    let types = "the user is at the keyboard or the mouse";
    let (user, somebody) = (CallOrigin::Core, CallOrigin::Session);
    for action in &actions() {
        is_seen(closes, user.clone(), action, closed).await;
        is_seen(closes, somebody.clone(), action, closed).await;
        is_seen(is_typed_into, somebody.clone(), action, types).await;
    }
    let show = json!({ "show": { "reason": "result" } });
    for action in &["focus".into(), "maximize".into(), show, "close".into()] {
        is_seen(asks_for_the_password, user.clone(), action, password).await;
        is_seen(asks_for_the_password, somebody.clone(), action, password).await;
    }
    for action in &[snap("left"), move_to(frame(0, 0, 640, 480))] {
        is_seen(is_put_away, somebody.clone(), action, types).await;
        is_seen(is_put_away_for_a_password, user.clone(), action, password).await;
    }
}

/// Nobody is told how a window of another app stands.
#[tokio::test(start_paused = true)]
async fn what_was_so_before_is_said_of_the_window_that_was_named_alone() {
    for at in [1, 2] {
        let desktop = at_work();
        desktop.screen.after(at, closes);
        let answer = desktop.change_as(CallOrigin::Core, 2, "restore".into()).await;
        assert_eq!(text(&answer), "that window has closed: list the windows again");
    }
}

/// The platform keeps a call for so long that nobody waits for it any more, and then goes on.
#[tokio::test(start_paused = true)]
async fn no_change_begins_once_nobody_waits_and_one_that_has_begun_is_told() {
    let slow = "the desktop took too long to answer: try again";
    let unsure = "no answer came in time, so nobody knows what came of the change: look before \
                  you retry";
    for action in
        ["minimize".into(), "maximize".into(), "focus".into(), snap("right"), "close".into()]
    {
        let asks = |desktop: &Desktop| {
            hold_nothing(&desktop.screen);
            let args = Untrusted::new(json!({ "hwnd": 2, "action": action }));
            let (tool, server) = ("desktop_window".parse().unwrap(), desktop.server.clone());
            async move { server.call(Call { caller: CallOrigin::Session, tool, args, yes: None }).await }
        };
        // Half a screen is too narrow for it, so it would go on to a second place.
        let at_work = || {
            let desktop = at_work();
            desktop.screen.alter(2, |film| film.smallest = (1_200, 300));
            desktop
        };
        let desktop = at_work();
        asks(&desktop).await;
        let usual = desktop.screen.asked();
        let change = usual.iter().position(|asked| CHANGES.contains(asked)).unwrap();
        // It hangs in the question before the change, or in the change.
        for (at, begun) in [(change, 0), (change + 1, 1)] {
            for is_stopped in [false, true] {
                let desktop = at_work();
                let (gate, (hangs, has_hung)) = (Arc::new(Barrier::new(2)), oneshot::channel());
                let held = Arc::clone(&gate);
                desktop.screen.after(at, move |_| {
                    hangs.send(()).unwrap();
                    held.wait();
                });
                let call = asks(&desktop);
                if is_stopped {
                    // The user says stop.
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
                    assert_eq!(text(&answer), if begun == 0 { slow } else { unsure }, "{action}");
                }
                gate.wait();
                while Arc::strong_count(&desktop.server.0) > 1 {
                    std::thread::yield_now();
                }
                assert_eq!(desktop.screen.changes().len(), begun, "{action} at {at}");
            }
        }
    }
}
