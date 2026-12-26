//! What the user sees before something is pressed, and what they say to it.

use eileen_contracts::ids::TurnId;

use super::*;

/// What the core says of the user's words while a press is shown to them.
#[derive(Debug, Clone, Copy)]
enum Says {
    Begins(u8),
    WasNotMeant(u8),
    Stop,
}

/// What is said, each so many milliseconds after a press was asked for, what comes of it, when, and
/// for how long the press is shown each time.
type Heard<'a> = (&'a [(u64, Says)], &'a str, u64, &'a [u32]);

const STOPPED: &str = "the user said stop when they saw it, so nothing was done: ask them what \
                       they want";
const UNHEARD: &str = "somebody spoke just then, and nobody knew in time whether that was a no, \
                       so nothing was done: try again";
const DONE: &str = "Pressed Button \"Play\" in hwnd 1.\n";

fn turn(number: u8) -> TurnId {
    format!("turn_01K8000000000000000000000{number}").parse().unwrap()
}

/// The button of every test here, shown for so long.
fn play(for_ms: u32) -> (Rect, String, u32) {
    (PLACE, "Click \"Play\"".to_owned(), for_ms)
}

#[tokio::test(start_paused = true)]
async fn the_user_sees_what_is_about_to_be_pressed_and_can_stop_it() {
    use Says::{Begins, Stop, WasNotMeant};
    let cases: [Heard<'_>; 11] = [
        (&[], DONE, 400, &[400]),
        (&[(399, Stop)], STOPPED, 399, &[400]),
        (&[(100, Begins(1)), (200, WasNotMeant(1))], DONE, 400, &[400, 1_000]),
        (&[(399, Begins(1)), (700, WasNotMeant(1))], DONE, 700, &[400, 1_000]),
        (&[(100, Begins(1)), (600, Stop)], STOPPED, 600, &[400, 1_000]),
        (&[(399, Begins(1))], UNHEARD, 1_399, &[400, 1_000]),
        // It is over by then.
        (&[(450, Stop)], DONE, 400, &[400]),
        (&[(450, Begins(1))], DONE, 400, &[400]),
        // The same words, told once more.
        (&[(100, Begins(1)), (800, Begins(1))], UNHEARD, 1_100, &[400, 1_000]),
        // A television goes on where the user has stopped.
        (
            &[(50, Begins(1)), (100, Begins(2)), (300, WasNotMeant(1)), (600, WasNotMeant(2))],
            DONE,
            600,
            &[400, 1_000, 1_000],
        ),
        (
            &[(1, Begins(1)), (2, Begins(2)), (3, Begins(3)), (4, Begins(4)), (5, Begins(5))],
            UNHEARD,
            400,
            &[400, 1_000, 1_000, 1_000, 1_000, 1_000],
        ),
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
                    Begins(number) => desktop.server.hold(turn(*number)),
                    WasNotMeant(number) => desktop.server.release(turn(*number)),
                    Stop => assert_eq!(desktop.server.stop(), told == STOPPED, "{says:?}"),
                }
            }
        };
        let ((answer, after_ms), ()) = tokio::join!(press, speaks);
        assert_eq!((answer.as_str(), after_ms), (told, ends_ms.into()), "{says:?}");
        assert_eq!(desktop.pressed().len(), usize::from(told == DONE), "{says:?}");
        let shown: Vec<_> = shown_ms.iter().map(|for_ms| play(*for_ms)).collect();
        assert_eq!(*lock(&desktop.screen.shown), shown, "{says:?}");
    }
}

/// Once it has been shown for long enough, its app is asked what the button is by then.
#[tokio::test(start_paused = true)]
async fn what_is_said_counts_until_the_press_begins() {
    use Says::{Begins, Stop, WasNotMeant};
    let cases: [(Says, Option<Says>, &str, u64, usize); 5] = [
        (Stop, None, STOPPED, 400, 2),
        (Begins(1), None, UNHEARD, 1_400, 2),
        (Begins(1), Some(Stop), STOPPED, 700, 2),
        (Begins(1), Some(WasNotMeant(1)), DONE, 700, 3),
        // The next words are told while it is asked once more.
        (Begins(1), Some(Begins(2)), UNHEARD, 1_400, 2),
    ];
    for (says, then_says, told, ends_ms, looks) in cases {
        let desktop = with_buttons();
        let args = desktop.aim(&SOMEBODY, 1, "Play").await;
        let server = desktop.server.clone();
        let say = |server: &Server, says: Says| match says {
            Begins(number) => server.hold(turn(number)),
            WasNotMeant(number) => server.release(turn(number)),
            Stop => assert!(server.stop(), "it has not begun yet"),
        };
        desktop.screen.upon("a second look", move |_, nth| {
            if nth == 2 {
                say(&server, says);
            }
        });
        let began = Instant::now();
        let press = async {
            let answer = desktop.press(&SOMEBODY, &args, None).await;
            (text(&answer), began.elapsed().as_millis())
        };
        let speaks = async {
            sleep(Duration::from_millis(700)).await;
            if let Some(says) = then_says {
                say(&desktop.server, says);
            }
        };
        let ((answer, after_ms), ()) = tokio::join!(press, speaks);
        assert_eq!((answer.as_str(), after_ms), (told, ends_ms.into()), "{says:?} {then_says:?}");
        assert_eq!(desktop.pressed().len(), usize::from(told == DONE), "{says:?} {then_says:?}");
        let looked = desktop.screen.asked().iter().filter(|it| **it == "a second look").count();
        assert_eq!(looked, looks, "{says:?} {then_says:?}");
        assert!(!desktop.server.stop(), "it is over");
    }
}

/// It has begun by then.
#[tokio::test(start_paused = true)]
async fn no_word_stops_a_press_that_has_begun() {
    let desktop = with_buttons();
    let args = desktop.aim(&SOMEBODY, 1, "Play").await;
    let server = desktop.server.clone();
    desktop.screen.upon("press", move |_, _| assert!(!server.stop()));
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    assert_eq!((text(&answer).as_str(), desktop.pressed().len()), (DONE, 1));
}

/// A "no" to one press is hardly a yes to the next.
#[tokio::test(start_paused = true)]
async fn what_comes_up_while_somebody_speaks_waits_for_what_they_mean() {
    for (before_ms, released_ms, ends_ms, is_pressed) in [
        (300, Some(50), 400, true),
        (300, Some(600), 600, true),
        (300, None, 1_000, false),
        // Nobody has judged that one in all this time.
        (1_000, None, 400, true),
    ] {
        let desktop = with_buttons();
        let args = desktop.aim(&SOMEBODY, 1, "Play").await;
        desktop.server.hold(turn(1));
        sleep(Duration::from_millis(before_ms)).await;
        let began = Instant::now();
        let press = async {
            desktop.press(&SOMEBODY, &args, None).await;
            began.elapsed().as_millis()
        };
        let judged = async {
            if let Some(released_ms) = released_ms {
                sleep(Duration::from_millis(released_ms)).await;
                desktop.server.release(turn(1));
            }
        };
        let (after_ms, ()) = tokio::join!(press, judged);
        let case = format!("{before_ms} {released_ms:?}");
        assert_eq!(
            (after_ms, desktop.pressed().len()),
            (ends_ms, usize::from(is_pressed)),
            "{case}"
        );
        let for_ms = if before_ms < 1_000 { 1_000 } else { 400 };
        assert_eq!(*lock(&desktop.screen.shown), [play(for_ms)], "{case}");
    }
}

/// What the core has judged says nothing of the next press, and of many words the newest count.
#[tokio::test(start_paused = true)]
async fn what_was_said_before_a_press_holds_it_only_until_it_is_judged() {
    let cases: [(&[Says], &[u8], u64); 5] = [
        (&[Says::Begins(1), Says::WasNotMeant(1)], &[], 400),
        (&[Says::Begins(1), Says::Begins(2), Says::Stop], &[], 400),
        (&[Says::Begins(1), Says::Begins(2), Says::WasNotMeant(1)], &[2], 500),
        (&[Says::Begins(1), Says::Begins(2)], &[1, 2], 500),
        (&[1, 2, 3, 4, 5].map(Says::Begins), &[2, 3, 4, 5], 500),
    ];
    for (says, later, ends_ms) in cases {
        let desktop = with_buttons();
        let args = desktop.aim(&SOMEBODY, 1, "Play").await;
        for says in says {
            match says {
                Says::Begins(number) => desktop.server.hold(turn(*number)),
                Says::WasNotMeant(number) => desktop.server.release(turn(*number)),
                Says::Stop => assert!(!desktop.server.stop(), "nothing is shown yet"),
            }
        }
        let began = Instant::now();
        let press = async {
            let answer = desktop.press(&SOMEBODY, &args, None).await;
            (text(&answer), began.elapsed().as_millis())
        };
        let judged = async {
            sleep(Duration::from_millis(500)).await;
            for number in later {
                desktop.server.release(turn(*number));
            }
        };
        let ((answer, after_ms), ()) = tokio::join!(press, judged);
        assert_eq!((answer.as_str(), after_ms), (DONE, ends_ms.into()), "{says:?}");
    }
}

/// Two callers press at nearly the same time. A "no" does not say to which.
#[tokio::test(start_paused = true)]
async fn what_is_shown_together_ends_together_on_a_no_and_else_by_itself() {
    for (stop_ms, told, ends_ms) in [
        (700, [DONE, DONE], [400, 600]),
        (500, [DONE, STOPPED], [400, 500]),
        (300, [STOPPED, STOPPED], [300, 300]),
        (100, [STOPPED, DONE], [100, 600]),
    ] {
        let desktop = with_buttons();
        let began = Instant::now();
        let press = |caller: CallOrigin, at_ms: u64| {
            let desktop = &desktop;
            async move {
                let args = desktop.aim(&caller, 1, "Play").await;
                tokio::time::sleep_until(began + Duration::from_millis(at_ms)).await;
                let answer = desktop.press(&caller, &args, None).await;
                (text(&answer), began.elapsed().as_millis())
            }
        };
        let stop = async {
            sleep(Duration::from_millis(stop_ms)).await;
            (desktop.server.stop(), desktop.server.stop())
        };
        let (first, second, stops) =
            tokio::join!(press(SOMEBODY, 0), press(CallOrigin::Core, 200), stop);
        assert_eq!([first.0.as_str(), &second.0], told, "{stop_ms}");
        assert_eq!([first.1, second.1], ends_ms, "{stop_ms}");
        assert_eq!(stops, (told.contains(&STOPPED), false), "{stop_ms}");
    }
}

#[tokio::test(start_paused = true)]
async fn how_long_it_is_shown_is_up_to_the_user_within_limits() {
    for (set_ms, ends_ms) in [(0, 0), (1, 1), (5_000, 5_000), (60_000, 5_000)] {
        let desktop = buttons_on(at_work_on(Desktop::set_up(&[], set_ms)));
        let args = desktop.aim(&SOMEBODY, 1, "Play").await;
        let began = Instant::now();
        let answer = desktop.press(&SOMEBODY, &args, None).await;
        assert_eq!((text(&answer).as_str(), began.elapsed().as_millis()), (DONE, ends_ms.into()));
        let shown: Vec<_> = (ends_ms > 0).then(|| play(ends_ms)).into_iter().collect();
        assert_eq!(*lock(&desktop.screen.shown), shown);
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
    let place = Rect { x: 1_010, ..PLACE };
    let button = ElementInfo { rect: place, ..element(&beside, "Button", "Play") };
    desktop.screen.fill(&beside, &[button]);
    desktop.screen.show(&[window(1, "a.exe", "A"), beside]);
    desktop.press_in(&SOMEBODY, 2, "Play").await;
    assert_eq!((began.elapsed().as_millis(), desktop.pressed()), (1_000, vec![(2, 1)]));
    assert_eq!(*lock(&desktop.screen.shown), [(place, "Click \"Play\"".to_owned(), 400)]);
}

/// What is about to be refused is no sight for the user.
#[tokio::test(start_paused = true)]
async fn what_is_refused_anyway_is_not_shown() {
    type Before = fn(&Screen);
    let is_at_it: Before = |screen| screen.idle_ms.store(0, Ordering::SeqCst);
    let goes_on: Before = |screen| {
        let film = window(1, "film.exe", "Film");
        screen.fill(&film, &[element(&film, "Button", "Pause")]);
    };
    let changes_app: Before = |screen| screen.show(&[window(1, "paint.exe", "Film")]);
    let cases = [
        ("Text", is_at_it, "that element cannot be pressed"),
        ("Play", is_at_it, "the user is at the keyboard or the mouse"),
        ("Play", goes_on, "that element is gone"),
        ("Play", changes_app, "the user has not allowed anybody to control that app yet"),
        ("Send", |_| {}, "that may send, delete, buy or allow something"),
        ("Play", asks_for_the_password, "the system is asking the user"),
    ];
    for (name, happens, why) in cases {
        let desktop = with_buttons();
        let name = if name == "Text" { "Two hours" } else { name };
        let args = desktop.aim(&SOMEBODY, 1, name).await;
        happens(&desktop.screen);
        let began = Instant::now();
        let answer = desktop.press(&SOMEBODY, &args, None).await;
        assert!(text(&answer).starts_with(why), "{why}: {}", text(&answer));
        assert_eq!((began.elapsed(), desktop.pressed()), (Duration::ZERO, vec![]), "{why}");
        assert_eq!(*lock(&desktop.screen.shown), [], "{why}");
    }
}

/// The button has moved since its caller read the window, and the texts in it are its name.
#[tokio::test(start_paused = true)]
async fn what_is_shown_is_where_it_stands_by_now_under_the_name_that_it_shows() {
    let desktop = with_buttons();
    let film = window(1, "film.exe", "Film");
    let stands_at = |place: Rect| {
        let button = ElementInfo { rect: place, ..element(&film, "Button", "") };
        desktop.screen.fill(&film, &[button, element(&film, "Text", "Play")]);
        lock(&desktop.screen.inside.trees).get_mut(&1).unwrap().nodes[2].parent = Some(1);
    };
    stands_at(PLACE);
    let read = desktop.aim(&SOMEBODY, 1, "Play").await["element"]["snapshot_id"].clone();
    let below = Rect { y: PLACE.y + 200, ..PLACE };
    stands_at(below);
    let args = json!({ "hwnd": 1, "element": { "snapshot_id": read, "index": 1 } });
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    assert_eq!((text(&answer).as_str(), desktop.pressed()), (DONE, vec![(1, 1)]));
    assert_eq!(*lock(&desktop.screen.shown), [(below, "Click \"Play\"".to_owned(), 400)]);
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
