//! What comes to the front when something is pressed, and what goes back there.

use super::*;
use crate::specs::LONGEST;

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
}

/// Whoever is at that app, or at no window, sees for themselves what a press brings.
#[tokio::test(start_paused = true)]
async fn only_behind_the_users_window_is_anything_waited_for() {
    for (hwnd, is_at_a_window, waits_ms) in [(1, true, 0), (2, true, 300), (2, false, 0)] {
        // Nothing is shown before it, so all that is waited for comes after it.
        let desktop = buttons_on(at_work_on(Desktop::set_up(&[], 0)));
        if !is_at_a_window {
            desktop.screen.leave();
        }
        let args = desktop.aim(&SOMEBODY, hwnd, "Play").await;
        let began = Instant::now();
        let answer = desktop.press(&SOMEBODY, &args, None).await;
        assert_eq!(began.elapsed().as_millis(), waits_ms, "{hwnd}: {}", text(&answer));
        assert_eq!(desktop.pressed().len(), 1, "{hwnd}");
    }
}

/// What a press leads to: who presses something in which window, how the windows are then and since
/// when the user has touched nothing, if anybody knows, and what is said of that.
type Leads<'a> = (&'a CallOrigin, i64, &'a [&'a WindowInfo], Option<u32>, &'a str);

const BACK: &str = " That put hwnd 5 in front. The user's window is back there.";

#[tokio::test(start_paused = true)]
async fn the_front_is_left_alone_when_the_user_has_turned_to_it_or_wanted_it() {
    let (notes, film) = (&window(1, "notepad.exe", "Notes"), &window(2, "film.exe", "Film"));
    let page = &window(5, "chrome.exe", "A page");
    let new = &window(6, "chrome.exe", "Another page");
    let asks = &window(4, "CredentialUIBroker.exe", "Your password");
    let dialog = &WindowInfo { pid: notes.pid, ..window(3, "notepad.exe", "Save as") };
    let small = &WindowInfo { is_minimized: true, ..notes.clone() };
    let elsewhere = &WindowInfo { is_cloaked: true, ..notes.clone() };
    let (user, some) = (&CallOrigin::Core, &SOMEBODY);
    let (away, just_now) = (Some(60_000), Some(0));
    let asked = " In front now: hwnd 4. The system asks the user for their finger or password now.";
    let is_asked =
        " In front now: hwnd 5. The system asks the user for their finger or password now.";
    let new_back = " That put hwnd 6 in front. The user's window is back there.";
    let film_back = " That put hwnd 2 in front. The user's window is back there.";
    let own_back = " That put hwnd 3 in front. The user's window is back there.";
    let cases: [Leads<'_>; 19] = [
        // In the app that the user is at.
        (some, 1, &[dialog, notes, film, page], away, " In front now: hwnd 3."),
        (user, 1, &[page, notes, film], away, " In front now: hwnd 5."),
        (some, 1, &[page, notes, film], away, BACK),
        // In one behind it, though they have asked for the press themselves.
        (user, 2, &[page, notes, film], away, BACK),
        // They can have turned to what was there before. What is new has come by itself, and the
        // window of the press comes by it too.
        (some, 2, &[page, notes, film], just_now, " In front now: hwnd 5."),
        (some, 2, &[page, notes, film], None, " In front now: hwnd 5."),
        (some, 2, &[new, notes, film, page], just_now, new_back),
        (some, 2, &[film, notes, page], just_now, film_back),
        // In the app that they are at they can have opened a new one.
        (some, 2, &[dialog, notes, film, page], just_now, " In front now: hwnd 3."),
        (some, 2, &[dialog, notes, film, page], away, own_back),
        // A click right before the last look can show only after it.
        (some, 2, &[page, notes, film], Some(100), " In front now: hwnd 5."),
        (some, 2, &[page, notes, film], Some(101), BACK),
        // Their window is no more, or not here.
        (some, 2, &[film, page], away, " In front now: hwnd 2."),
        (some, 2, &[film, page, small], away, " In front now: hwnd 2."),
        (some, 2, &[film, page, elsewhere], away, " In front now: hwnd 2."),
        // Nothing comes in front of a question for their password.
        (some, 2, &[asks, notes, film, page], away, asked),
        (some, 2, &[page, asks, notes, film], away, is_asked),
        // They have gone to the desktop, or the press has led there.
        (some, 2, &[], just_now, " In front now: no window."),
        (some, 2, &[], away, " That put no window in front. The user's window is back there."),
    ];
    // An app that takes its time before the press changes nothing about what comes after it.
    let slow = Duration::from_millis(60);
    let cases = cases.iter().flat_map(|case| [(case, None), (case, Some(("a second look", slow)))]);
    for (&(by, hwnd, then, idle_ms, told), lasts) in cases {
        let desktop = with_buttons();
        lock(&desktop.screen.lasts).extend(lasts);
        desktop.screen.show(&[notes.clone(), film.clone(), page.clone()]);
        let args = desktop.aim(by, hwnd, "Play").await;
        let then: Vec<_> = then.iter().map(|window| (*window).clone()).collect();
        desktop.screen.upon("press", move |screen, _| {
            if then.is_empty() {
                screen.leave();
            } else {
                screen.show(&then);
            }
            match idle_ms {
                Some(idle_ms) => screen.idle_ms.store(idle_ms, Ordering::SeqCst),
                None => screen.fail("idle", PlatformError::Unavailable { what: "the idle time" }),
            }
        });
        let answer = desktop.press(by, &args, None).await;
        let told = format!("Pressed Button \"Play\" in hwnd {hwnd}.{told}\n");
        assert_eq!(text(&answer), told, "{by:?}");
        let is_back = told.contains("is back there");
        let changes: &[&str] = if is_back { &["press", "bring forward"] } else { &["press"] };
        assert_eq!(desktop.screen.changes(), changes, "{told}");
        assert_eq!(*lock(&desktop.screen.control.front), is_back.then_some(1), "{told}");
        assert!(output::<ClickElementOutput>(answer).foreground_changed, "{told}");
    }
}

/// A yes of this moment to a press is one to where it leads, such as the page of a link.
#[tokio::test(start_paused = true)]
async fn what_the_user_has_just_agreed_to_stays_in_front() {
    let is_there = " In front now: hwnd 5.";
    for (is_now, told) in [(true, is_there), (false, BACK)] {
        let desktop = with_buttons();
        let args = desktop.aim(&SOMEBODY, 1, "Send").await;
        let question = desktop.press(&SOMEBODY, &args, None).await.question.unwrap();
        let yes = if is_now { Yes::Now(question) } else { Yes::Before(question) };
        desktop.screen.upon("press", |screen, _| {
            screen.show(&[window(5, "chrome.exe", "A page"), window(1, "notepad.exe", "Notes")]);
        });
        let answer = desktop.press(&SOMEBODY, &args, Some(yes)).await;
        assert_eq!(text(&answer), format!("Pressed Button \"Send\" in hwnd 1.{told}\n"));
    }
}

/// The user goes on typing while somebody presses a control like one that has covered their window.
#[tokio::test(start_paused = true)]
async fn what_has_covered_the_users_window_is_known_by_its_app_kind_name_and_id() {
    let known = ("film.exe", "Button", "Play", Some("play"));
    for (like, is_known) in [
        (known, true),
        (("FILM.EXE", "Button", "Play", Some("play")), true),
        (("notepad.exe", "Button", "Play", Some("play")), false),
        (("film.exe", "CheckBox", "Play", Some("play")), false),
        (("film.exe", "Button", "Stop", Some("play")), false),
        (("film.exe", "Button", "Play", Some("stop")), false),
        (("film.exe", "Button", "Play", None), false),
    ] {
        let desktop = with_buttons();
        // It is in another window by then.
        for (hwnd, (process, kind, name, id)) in [(2, known), (7, like)] {
            let film = window(hwnd, process, "Film");
            let own = element(&film, kind, name);
            let id = id.map(|id| Untrusted::new(id.to_owned()));
            let own = ElementInfo { automation_id: id, patterns: vec!["Invoke".to_owned()], ..own };
            desktop.screen.fill(&film, &[own]);
            desktop.screen.show(&[window(1, "notepad.exe", "Notes"), film]);
            let args = desktop.aim(&SOMEBODY, hwnd, name).await;
            desktop.screen.upon("press", |screen, _| opens(screen));
            let answer = desktop.press(&SOMEBODY, &args, None).await;
            let is_refused = hwnd == 7 && is_known;
            assert_eq!(answer.result.is_error, is_refused, "{like:?} {}", text(&answer));
            desktop.screen.idle_ms.store(0, Ordering::SeqCst);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn of_all_that_have_covered_the_users_window_the_last_64_are_known() {
    let desktop = with_buttons();
    let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"));
    let names: Vec<_> = (0..=64).map(|number| format!("Clip {number}")).collect();
    let inside: Vec<_> = names.iter().map(|name| element(&film, "Button", name)).collect();
    desktop.screen.fill(&film, &inside);
    // The same one again is no other.
    for name in names.iter().chain([&names[64]; 2]) {
        desktop.screen.show(&[notes.clone(), film.clone()]);
        let args = desktop.aim(&SOMEBODY, 2, name).await;
        desktop.screen.upon("press", |screen, _| opens(screen));
        let answer = desktop.press(&SOMEBODY, &args, None).await;
        assert!(text(&answer).ends_with("is back there.\n"), "{}", text(&answer));
    }
    desktop.screen.idle_ms.store(0, Ordering::SeqCst);
    for (name, is_known) in [(&names[1], true), (&names[0], false)] {
        desktop.screen.show(&[notes.clone(), film.clone()]);
        let answer = desktop.press_in(&SOMEBODY, 2, name).await;
        assert_eq!(answer.result.is_error, is_known, "{name} {}", text(&answer));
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

    // Whether the user's window is back is asked once more when nobody has said so.
    let is_back = "The user's window is back there";
    let is_not = "The user's window did not come back";
    let unknown = "Whether the user's window is back is not known";
    for (hangs, comes, can_look, back) in [
        (false, false, true, is_not),
        (true, true, true, is_back),
        (true, false, true, is_not),
        (true, true, false, unknown),
    ] {
        let desktop = with_buttons();
        let args = desktop.aim(&SOMEBODY, 2, "Play").await;
        desktop.screen.always(move |screen, _| match lock(&screen.asked).last() {
            Some(&"press") => opens(screen),
            Some(&"bring forward") => {
                if !comes {
                    opens(screen);
                }
                if !can_look {
                    screen.fail("windows", PlatformError::Unavailable { what: "the windows" });
                }
            }
            _ => {}
        });
        desktop.screen.control.refuse_focus.store(!hangs, Ordering::SeqCst);
        if hangs {
            let hangs = PlatformError::DeadlineExceeded { call: "focus" };
            desktop.screen.fail("bring forward", hangs);
        }
        let answer = desktop.press(&SOMEBODY, &args, None).await;
        let told =
            format!("Pressed Button \"Play\" in hwnd 2. That put hwnd 3 in front. {back}.\n");
        assert_eq!(text(&answer), told, "{hangs} {comes} {can_look}");
    }

    // It was pressed, whatever nobody can say after that.
    let desktop = with_buttons();
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    desktop.screen.upon("press", |screen, _| {
        screen.fail("windows", PlatformError::Unavailable { what: "the windows" });
    });
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    let told = "Pressed Button \"Play\" in hwnd 2. What is in front now is not known.\n";
    assert_eq!(text(&answer), told);
    assert!(output::<ClickElementOutput>(answer).foreground_changed, "it can have");
}

/// Its app gives no answer because it asks the user something, in front of what they are at.
#[tokio::test(start_paused = true)]
async fn a_user_whose_window_is_covered_gets_it_back_when_nobody_knows_what_came_of_the_press() {
    let hangs = PlatformError::DeadlineExceeded { call: "invoke" };
    let broken = PlatformError::Io { what: "the app", detail: "it left".to_owned() };
    let refused = PlatformError::NotFound { what: "the button" };
    for (error, takes_ms, is_seen_to) in
        [(hangs, 2_000, true), (broken, 0, true), (refused, 0, false)]
    {
        let desktop = with_buttons();
        let args = desktop.aim(&SOMEBODY, 2, "Play").await;
        desktop.screen.fail("press", error.clone());
        lock(&desktop.screen.lasts).insert("press", Duration::from_millis(takes_ms));
        // It takes its time to come up after that.
        let mut looks = 0;
        desktop.screen.always(move |screen, _| {
            let is_pressed = lock(&screen.asked).contains(&"press");
            looks += usize::from(is_pressed && lock(&screen.asked).last() == Some(&"windows"));
            if looks == 3 {
                opens(screen);
            }
        });
        let answer = desktop.press(&SOMEBODY, &args, None).await;
        assert!(answer.result.is_error, "{error}");
        let is_unsure = text(&answer).contains("so nobody knows what came of the change");
        assert_eq!(is_unsure, is_seen_to, "{}", text(&answer));
        let changes: &[&str] = if is_seen_to { &["press", "bring forward"] } else { &["press"] };
        assert_eq!(desktop.screen.changes(), changes, "{error}");
    }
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

/// The user brings a window forward, which takes its app a while, and it comes as a button is
/// pressed. A call that hangs for longer than any may last counts for nothing.
#[tokio::test(start_paused = true)]
async fn what_a_change_that_was_under_way_leads_to_is_not_put_back() {
    for (since, told) in [
        (LONGEST.saturating_sub(Duration::from_nanos(1)), " In front now: hwnd 5."),
        (LONGEST, BACK),
    ] {
        let desktop = with_buttons();
        let page = window(5, "chrome.exe", "A page");
        let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"));
        let now = [notes.clone(), film.clone(), page.clone()];
        desktop.screen.show(&now);
        let args = desktop.aim(&SOMEBODY, 2, "Play").await;
        let (tells, is_asked) = oneshot::channel();
        let (mut tells, then) = (Some(tells), [page, notes, film]);
        let is_over = Arc::new(AtomicBool::new(false));
        let over = Arc::clone(&is_over);
        desktop.screen.upon("bring forward", move |screen, _| {
            let Some(tells) = tells.take() else { return };
            // It is not there yet.
            screen.show(&now);
            *lock(&screen.spent) += since;
            let then = then.clone();
            screen.upon("press", move |screen, _| screen.show(&then));
            tells.send(()).unwrap();
            while lock(&screen.fake.windows)[0].hwnd != 5 && !over.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
        });
        let press = async {
            is_asked.await.unwrap();
            let answer = desktop.press(&SOMEBODY, &args, None).await;
            is_over.store(true, Ordering::SeqCst);
            text(&answer)
        };
        let focus = json!({ "hwnd": 5, "action": "focus" });
        let user = desktop.call_as(CallOrigin::Core, "desktop_window", focus);
        let (pressed, _) = tokio::join!(press, user);
        assert_eq!(pressed, format!("Pressed Button \"Play\" in hwnd 2.{told}\n"));
    }
}

/// An app can take longer than any other change to show its window, and that comes to the front.
#[tokio::test(start_paused = true)]
async fn the_window_of_an_app_that_starts_is_not_put_back() {
    let desktop = with_buttons();
    desktop.screen.apps.set_index(vec![app("cut", "Resolve")]);
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    // The first process that is started has the same number as that of the notes.
    let cut = WindowInfo { pid: 1_001, ..window(3, "resolve", "Two hours") };
    let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"));
    desktop.screen.upon("press", move |screen, _| {
        screen.show(&[cut.clone(), notes.clone(), film.clone()]);
        screen.apps.set_window(cut.pid, reference_to(&cut));
    });
    let launch = json!({ "name": "resolve", "wait_main_window_ms": 20_000 });
    let launch = desktop.call_as(CallOrigin::Core, "desktop_launch_app", launch);
    let press = async {
        sleep(LONGEST + Duration::from_secs(10)).await;
        desktop.press(&SOMEBODY, &args, None).await
    };
    let (opened, pressed) = tokio::join!(launch, press);
    assert_eq!(text(&pressed), "Pressed Button \"Play\" in hwnd 2. In front now: hwnd 3.\n");
    let told = "\"Resolve\" is open now. Its window is hwnd 3, in front.\n";
    assert_eq!(text(&opened), told);
    assert_eq!(desktop.screen.changes(), ["launch", "press"]);
}

/// What comes after another change can have come of that one, so it is not waited for.
#[tokio::test(start_paused = true)]
async fn nobody_waits_for_what_comes_once_something_else_is_changed() {
    let desktop = with_buttons();
    let page = window(5, "chrome.exe", "A page");
    let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"));
    desktop.screen.show(&[notes, film, page]);
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    let began = Instant::now();
    let press = async {
        let answer = desktop.press(&SOMEBODY, &args, None).await;
        (text(&answer), began.elapsed().as_millis())
    };
    let other = async {
        sleep(Duration::from_millis(120)).await;
        desktop.change_as(CallOrigin::Core, 5, json!("minimize")).await
    };
    let ((pressed, after_ms), other) = tokio::join!(press, other);
    assert_eq!((pressed.as_str(), after_ms), (PLAYED, 150));
    assert_eq!(text(&other), "hwnd 5 is minimized.\n");
}

/// The first press has covered the user's window, and the second is made just before that is back.
#[tokio::test(start_paused = true)]
async fn what_one_press_puts_back_is_not_what_another_has_brought_there() {
    let desktop = with_buttons();
    let (other, inside) = film(5, "film.exe", "Reel 1");
    desktop.screen.fill(&other, &inside);
    let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"));
    desktop.screen.show(&[notes.clone(), film.clone(), other.clone()]);
    let first = desktop.aim(&SOMEBODY, 2, "Play").await;
    let second = desktop.aim(&SOMEBODY, 5, "Play").await;
    let dialog = WindowInfo { pid: film.pid, ..window(3, "film.exe", "Save as") };
    let (tells, looks) = oneshot::channel();
    let (mut tells, mut then) = (Some(tells), Some([dialog, notes, film, other]));
    desktop.screen.always(move |screen, _| {
        let last = lock(&screen.asked).last().copied();
        if last == Some("press")
            && let Some(then) = then.take()
        {
            screen.show(&then);
        }
        if last == Some("idle")
            && then.is_none()
            && let Some(tells) = tells.take()
        {
            tells.send(()).unwrap();
            while lock(&screen.pressed).len() < 2 {
                std::thread::yield_now();
            }
        }
    });
    let second = async {
        looks.await.unwrap();
        desktop.press(&SOMEBODY, &second, None).await
    };
    let (first, second) = tokio::join!(desktop.press(&SOMEBODY, &first, None), second);
    let end = " That put hwnd 3 in front. The user's window is back there.\n";
    assert_eq!(text(&first), PLAYED.trim_end().to_owned() + end);
    // It says what is there at that moment, for which it waits no longer.
    assert!(!second.result.is_error, "{}", text(&second));
    assert_eq!(desktop.screen.changes(), ["press", "press", "bring forward"]);
}
