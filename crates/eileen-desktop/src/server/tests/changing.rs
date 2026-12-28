//! What changes on the desktop, and what is said about it.

use super::*;

mod close;
mod launching;
mod leave;
mod pressing;
mod sound;

/// Two screens, with a text in front and a film behind it.
fn at_work() -> Desktop {
    at_work_on(Desktop::new())
}

/// The same with other settings.
fn at_work_on(desktop: Desktop) -> Desktop {
    let screens = vec![screen("a", "Left", 0), screen("b", "Right", 1_920)];
    *lock(&desktop.screen.control.work_area) = screens[0].work_rect;
    *lock(&desktop.screen.fake.monitors) = screens;
    let windows = [window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film")];
    desktop.screen.show(&windows);
    desktop
}

impl Desktop {
    /// Changes a window as the user's own session does.
    async fn change(&self, hwnd: i64, action: impl Into<Value> + Send) -> Answer {
        self.change_as(CallOrigin::Session, hwnd, action.into()).await
    }

    async fn change_as(&self, caller: CallOrigin, hwnd: i64, action: Value) -> Answer {
        self.call_as(caller, "desktop_window", json!({ "hwnd": hwnd, "action": action })).await
    }
}

/// What it is asked to change.
const CHANGES: [&str; 10] = [
    "bring forward",
    "minimize",
    "maximize",
    "restore",
    "place",
    "close",
    "set volume",
    "launch",
    "press",
    "write",
];

impl Screen {
    /// What it was asked to change since the last time.
    fn changes(&self) -> Vec<&'static str> {
        self.asked().into_iter().filter(|asked| CHANGES.contains(asked)).collect()
    }

    /// This happens whenever this is asked, with how often it was asked by then.
    fn upon(&self, question: &'static str, mut happens: impl FnMut(&Self, usize) + Send + 'static) {
        self.always(move |screen, _| {
            let asked = lock(&screen.asked).clone();
            if asked.last() == Some(&question) {
                happens(screen, asked.iter().filter(|asked| **asked == question).count());
            }
        });
    }

    fn placement_of(&self, hwnd: i64) -> WindowPlacement {
        lock(&self.control.windows)[&hwnd].placement
    }

    fn minimize_by_hand(&self, hwnd: i64) {
        self.alter(hwnd, |window| window.placement.state = WindowState::Minimized);
    }

    /// Changes how a window is before a test begins.
    fn alter(&self, hwnd: i64, alter: impl FnOnce(&mut FakeWindow)) {
        lock(&self.control.windows).get_mut(&hwnd).map(alter).unwrap();
    }
}

/// What was checked after a change, and what that showed.
fn checked(answer: &Answer) -> Option<(&str, &Value)> {
    answer.result.verification.as_ref().map(|it| (it.kind.as_str(), it.observed.get()))
}

fn frame(x: i32, y: i32, w: u32, h: u32) -> Rect {
    Rect { x, y, w, h }
}

fn move_to(rect: Rect) -> Value {
    json!({ "move": { "rect": rect } })
}

/// What the answer says when a window did not get the place that was asked for.
fn missed(asked: &str) -> String {
    format!(
        "Asked for was {asked}: its app keeps a size or a place of its own, or the user could not \
         take hold of the window there."
    )
}

fn snap(zone: &str) -> Value {
    json!({ "snap": { "zone": zone } })
}

/// Every action on a window.
fn actions() -> [Value; 8] {
    [
        "focus".into(),
        "minimize".into(),
        "maximize".into(),
        "restore".into(),
        move_to(frame(0, 0, 640, 480)),
        snap("left"),
        "close".into(),
        json!({ "show": { "reason": "result" } }),
    ]
}

#[tokio::test(start_paused = true)]
async fn a_window_goes_where_it_is_asked_to_and_the_answer_says_where_it_is() {
    let (was, whole) = (frame(100, 50, 800, 600), frame(0, 0, 1_920, 1_080));
    let cases = [
        (move_to(frame(200, 100, 640, 480)), frame(200, 100, 640, 480), "at 200,100 640x480"),
        (snap("left"), frame(0, 0, 960, 1_080), "at 0,0 960x1080"),
        (
            json!({ "snap": { "monitor": 2, "zone": "right", "fraction_pct": 25 } }),
            frame(3_360, 0, 480, 1_080),
            "at 3360,0 480x1080",
        ),
        ("maximize".into(), whole, "maximized, at 0,0 1920x1080"),
    ];
    for (action, rect, told) in cases {
        let desktop = at_work();
        let answer = desktop.change(2, action.clone()).await;
        assert_eq!(text(&answer), format!("hwnd 2 is {told}.\n"));
        assert_eq!(desktop.screen.placement_of(2).frame, rect);
        assert_eq!((answer.result.rung, answer.says.clone()), (Some(Rung::AppApi), None));
        let window = json!({ "hwnd": 2, "pid": 1_002 });
        let expected = json!({
            "window": window, "rect": rect, "previous_state": "normal", "previous_rect": was,
        });
        let state = desktop.screen.placement_of(2).state;
        let seen = json!({ "state": state, "frame": rect });
        assert_eq!(checked(&answer), Some(("placement_read_back", &seen)), "{action}");
        assert_eq!(output::<Value>(answer), expected, "{action}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_window_comes_back_as_it_was() {
    let desktop = at_work();
    let whole = "maximized, at 0,0 1920x1080";
    let was = json!(frame(100, 50, 800, 600));
    let from_maximized = json!({ "previous_state": "maximized", "previous_rect": was });
    let from_minimized = json!({ "previous_state": "minimized", "previous_rect": was });
    for (action, told, expected) in [
        ("maximize".into(), whole, json!({ "previous_state": "normal" })),
        (
            "minimize".into(),
            "minimized",
            json!({ "previous_state": "maximized", "was_maximized": true }),
        ),
        ("restore".into(), whole, json!({ "previous_state": "minimized" })),
        ("restore".into(), "at 100,50 800x600", json!({ "previous_state": "maximized" })),
        // Where it comes back to is not where it is.
        ("minimize".into(), "minimized", json!({ "was_maximized": false })),
        (move_to(frame(100, 50, 800, 600)), "at 100,50 800x600", from_minimized.clone()),
        ("maximize".into(), whole, json!({ "previous_state": "normal" })),
        ("minimize".into(), "minimized", json!({ "previous_state": "maximized" })),
        ("maximize".into(), whole, from_minimized),
        (move_to(frame(7, 7, 640, 480)), "at 7,7 640x480", from_maximized.clone()),
        (move_to(frame(100, 50, 800, 600)), "at 100,50 800x600", json!({})),
        ("maximize".into(), whole, json!({})),
        (snap("left"), "at 0,0 960x1080", from_maximized),
    ] {
        let answer = desktop.change(2, action.clone()).await;
        assert_eq!(text(&answer), format!("hwnd 2 is {told}.\n"), "{action}");
        let output = output::<Value>(answer);
        for (field, value) in expected.as_object().unwrap() {
            assert_eq!(output[field], *value, "{action}: {field}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn what_is_so_already_is_said_and_left_alone() {
    let desktop = at_work();
    let mut told = Vec::new();
    let front = output::<Value>(desktop.change(1, "focus").await);
    assert_eq!(front["previous_foreground"], front["window"], "nothing to go back to");
    for (hwnd, action) in [
        (1, "focus".into()),
        (2, "restore".into()),
        (2, move_to(frame(100, 50, 800, 600))),
        // A screen with a scale rounds what a window is given.
        (2, move_to(frame(102, 48, 798, 602))),
    ] {
        told.push(text(&desktop.change(hwnd, action).await));
    }
    let at = "hwnd 2 is at 100,50 800x600 already.\n";
    assert_eq!(told, ["hwnd 1 is in front already.\n", at, at, at]);
    assert_eq!(desktop.screen.changes(), [""; 0]);
    for (action, told) in [
        ("maximize", "hwnd 2 is maximized already, at 0,0 1920x1080.\n"),
        ("minimize", "hwnd 2 is minimized already.\n"),
    ] {
        desktop.change(2, action).await;
        assert_eq!(text(&desktop.change(2, action).await), told);
        assert_eq!(desktop.screen.changes(), [action], "once");
    }
    for near in [
        frame(103, 50, 800, 600),
        frame(100, 53, 800, 600),
        frame(100, 50, 797, 600),
        frame(100, 50, 800, 603),
    ] {
        let desktop = at_work();
        desktop.change(2, move_to(near)).await;
        assert_eq!(desktop.screen.changes(), ["place"], "{near:?} is another place");
    }
}

/// On a Mac a window that fills its screen counts as maximized, however it came to do so.
#[tokio::test(start_paused = true)]
async fn a_window_that_is_to_fill_the_screen_may_end_up_maximized() {
    let desktop = at_work();
    let whole = frame(0, 0, 1_920, 1_080);
    let full =
        WindowPlacement { state: WindowState::Maximized, ..FakeWindow::new(whole).placement };
    *lock(&desktop.screen.ends_in) = Some(full);
    let told = text(&desktop.change(2, move_to(whole)).await);
    assert_eq!(told, "hwnd 2 is maximized, at 0,0 1920x1080.\n");
    assert_eq!(desktop.screen.changes(), ["place"]);
    // It covered the menu bar too, and comes back to where it left that alone.
    let below = WindowPlacement { frame: frame(0, 40, 1_920, 1_040), ..full };
    let desktop = at_work();
    desktop.screen.alter(2, |film| film.placement = full);
    *lock(&desktop.screen.ends_in) = Some(below);
    let told = text(&desktop.change(2, "restore").await);
    assert_eq!(told, "hwnd 2 is maximized, at 0,40 1920x1040.\n");
}

/// An app that takes no window narrower than 1200 pixels or lower than 300.
#[tokio::test(start_paused = true)]
async fn an_app_that_keeps_a_size_of_its_own_gets_its_window_where_that_belongs() {
    for (action, at, asked, changes) in [
        // Where it was asked to go it would hang over the edge of its screen.
        (snap("right"), "720,0 1200x1080", "960,0 960x1080", 2),
        (
            json!({ "snap": { "monitor": 2, "zone": "right" } }),
            "2640,0 1200x1080",
            "2880,0 960x1080",
            2,
        ),
        (snap("left"), "0,0 1200x1080", "0,0 960x1080", 1),
        (
            json!({ "snap": { "zone": "center", "fraction_pct": 50 } }),
            "360,270 1200x540",
            "480,270 960x540",
            2,
        ),
        (move_to(frame(500, 400, 200, 200)), "500,400 1200x300", "500,400 200x200", 1),
        // Its title bar would be out of reach there.
        (move_to(frame(3_700, 400, 640, 480)), "3640,400 1200x480", "3700,400 640x480", 1),
    ] {
        let desktop = at_work();
        desktop.screen.alter(2, |film| film.smallest = (1_200, 300));
        let note = missed(asked);
        let answer = desktop.change(2, action.clone()).await;
        assert_eq!(text(&answer), format!("hwnd 2 is at {at}. {note}\n"), "{action}");
        assert_eq!(desktop.screen.changes(), vec!["place"; changes], "{action}");
        let again = desktop.change(2, action.clone()).await;
        assert_eq!(text(&again), format!("hwnd 2 is at {at} already. {note}\n"), "{action}");
    }
    // One that stays small would lie beside the screens, where only the rest of a wide one does.
    let desktop = at_work();
    let small = FakeWindow::new(frame(-1_000, 100, 400, 300)).placement;
    *lock(&desktop.screen.ends_in) = Some(small);
    desktop.screen.always(|screen, _| {
        if lock(&screen.asked).last() == Some(&"place") {
            *lock(&screen.ends_in) = None;
        }
    });
    let told = text(&desktop.change(2, move_to(frame(-1_000, 100, 1_200, 600))).await);
    assert_eq!(told, format!("hwnd 2 is at -200,100 400x300. {}\n", missed("-1000,100 1200x600")));
    assert_eq!(desktop.screen.changes(), ["place"; 2]);

    let desktop = at_work();
    let small = WindowPlacement { frame: frame(0, 0, 900, 700), ..desktop.screen.placement_of(2) };
    *lock(&desktop.screen.ends_in) = Some(small);
    let told = "hwnd 2 is at 0,0 900x700. Its app keeps it smaller than the screen.\n";
    assert_eq!(text(&desktop.change(2, "maximize").await), told);
    // Out of being minimized it can be seen again, though it has the frame that it had before.
    desktop.screen.minimize_by_hand(2);
    assert_eq!(text(&desktop.change(2, "maximize").await), told);
}

/// The app fails at this when the window is moved for the second time.
fn second_fails(error: fn() -> PlatformError) -> Happens {
    Box::new(move |screen, places| {
        if places == 2 {
            screen.fail("place", error());
        }
    })
}

/// Snaps a window that half a screen is too narrow for, so that it is given a second place. Much can
/// happen after each of the two. Gives the answer and how many places the window was given.
async fn placed_twice(mut happens: Happens) -> (String, usize) {
    let desktop = at_work();
    desktop.screen.alter(2, |film| film.smallest = (1_200, 300));
    let mut places = 0;
    desktop.screen.always(move |screen, _| {
        if lock(&screen.asked).last() == Some(&"place") {
            places += 1;
            happens(screen, places);
        }
    });
    let told = text(&desktop.change(2, snap("right")).await);
    let changes = desktop.screen.changes();
    assert!(changes.iter().all(|change| *change == "place"), "{changes:?}");
    (told, changes.len())
}

/// It stays in its first place then, and the answer says so.
#[tokio::test(start_paused = true)]
async fn a_second_place_that_would_be_in_the_way_is_left_out() {
    let cases: [(&str, usize, Happens); 7] = [
        (
            "the user turns to it",
            1,
            Box::new(|screen, _| {
                screen.idle_ms.store(0, Ordering::SeqCst);
                screen.show(&[window(2, "film.exe", "Film"), window(1, "notepad.exe", "Notes")]);
            }),
        ),
        (
            "the user minimizes it and types elsewhere",
            1,
            Box::new(|screen, _| {
                screen.idle_ms.store(0, Ordering::SeqCst);
                screen.minimize_by_hand(2);
            }),
        ),
        (
            "the user is called",
            1,
            Box::new(|screen, _| screen.fake.mic_elsewhere.store(true, Ordering::SeqCst)),
        ),
        (
            "nobody can tell what is open",
            1,
            Box::new(|screen, _| {
                screen.fail("windows", PlatformError::DeadlineExceeded { call: "windows" });
            }),
        ),
        (
            "nobody can tell whose it is",
            1,
            Box::new(|screen, _| screen.show(&[window(1, "a.exe", "A"), window(2, "", "Film")])),
        ),
        (
            "a password is asked for while it is minimized",
            1,
            Box::new(|screen, _| {
                screen.minimize_by_hand(2);
                let asks = window(3, "SecurityAgent", "Your password");
                screen.show(&[asks, window(2, "film.exe", "Film")]);
            }),
        ),
        (
            "the app refuses it",
            2,
            second_fails(|| PlatformError::Refused { what: "window", reason: "it is busy" }),
        ),
    ];
    for (case, places, happens) in cases {
        let (told, given) = placed_twice(happens).await;
        let first = "hwnd 2 is at 960,0 1200x1080. Asked for was 960,0 960x1080";
        assert!(told.starts_with(first), "{case}: {told}");
        assert_eq!(given, places, "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn what_happens_between_two_places_is_not_passed_over() {
    let second = "hwnd 2 is at 720,0 1200x1080. Asked for was 960,0 960x1080";
    let cases: [(&str, &str, usize, Happens); 6] = [
        ("nothing", second, 2, Box::new(|_, _| {})),
        (
            "the user types elsewhere",
            second,
            2,
            Box::new(|screen, _| screen.idle_ms.store(0, Ordering::SeqCst)),
        ),
        (
            "another app gets its handle",
            "the user keeps that window private",
            1,
            Box::new(|screen, _| screen.show(&[window(2, "Signal.exe", "Ann")])),
        ),
        (
            "it closes",
            "that window has closed: list the windows again",
            1,
            Box::new(|screen, _| screen.show(&[window(1, "notepad.exe", "Notes")])),
        ),
        (
            "the second place comes late",
            "no answer came in time, so nobody knows what came of the change",
            2,
            second_fails(|| PlatformError::DeadlineExceeded { call: "place" }),
        ),
        (
            "it closes while it is moved",
            "no window has the hwnd 2 now: list the windows again",
            2,
            second_fails(|| PlatformError::NotFound { what: "window" }),
        ),
    ];
    for (case, expected, places, happens) in cases {
        let (told, given) = placed_twice(happens).await;
        assert!(told.starts_with(expected), "{case}: {told}");
        assert_eq!(given, places, "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_window_that_stays_as_it_was_is_no_success() {
    let kept = "the app did not do that: it may not allow it";
    let no_way_back = "nothing says what that window was before, so it stays as it is: \
                       move or snap it";
    let (whole, normal) = (frame(0, 0, 1_920, 1_080), frame(9, 9, 800, 600));
    let (is_normal, is_whole) = (WindowState::Normal, WindowState::Maximized);
    for (state, rect, normal_frame, action, tries, why) in [
        (is_normal, normal, normal, "minimize".into(), 1, kept),
        (is_normal, normal, normal, "maximize".into(), 1, kept),
        // It could still take a place that fits its own size.
        (is_normal, normal, normal, move_to(frame(0, 0, 640, 480)), 2, kept),
        (is_normal, normal, normal, snap("left"), 2, kept),
        (is_whole, whole, normal, snap("left"), 1, kept),
        (is_whole, whole, normal, "restore".into(), 1, kept),
        (WindowState::Minimized, normal, normal, "restore".into(), 1, kept),
        (is_whole, whole, whole, "restore".into(), 1, no_way_back),
    ] {
        let desktop = at_work();
        let placement = FakeWindow::new(rect).placement;
        let stays = WindowPlacement { state, normal_frame, ..placement };
        desktop.screen.alter(2, |film| film.placement = stays);
        *lock(&desktop.screen.ends_in) = Some(stays);
        let answer = desktop.change(2, action).await;
        assert!(answer.result.is_error && text(&answer) == why, "{state:?}: {}", text(&answer));
        assert_eq!(desktop.screen.changes().len(), tries, "{state:?}");
    }
    // One that only moves when it should go away is still in the way. One that stays away, or fills
    // the screen again at once, has gone nowhere, wherever it would come back to. Nobody sees a
    // point.
    let half = FakeWindow::new(frame(0, 0, 960, 1_080)).placement;
    let away = WindowPlacement { state: WindowState::Minimized, ..half };
    let again = WindowPlacement { state: is_whole, frame: whole, ..half };
    let a_point = WindowPlacement { frame: frame(101, 50, 799, 600), ..half };
    for (state, action, end) in [
        (is_normal, "minimize".into(), half),
        (WindowState::Minimized, "maximize".into(), away),
        (WindowState::Minimized, snap("left"), away),
        (WindowState::Minimized, move_to(half.frame), away),
        (is_whole, snap("left"), again),
        (is_whole, move_to(half.frame), again),
        (is_normal, move_to(half.frame), a_point),
    ] {
        let desktop = at_work();
        desktop.screen.alter(2, |film| {
            film.placement.state = state;
            if state == is_whole {
                film.placement.frame = whole;
            }
        });
        *lock(&desktop.screen.ends_in) = Some(end);
        assert_eq!(text(&desktop.change(2, action.clone()).await), kept, "{state:?} {action}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_place_that_makes_no_sense_is_refused_before_anything_moves() {
    let desktop = at_work();
    let snapped = |monitor, share| json!({ "snap": { "monitor": monitor, "zone": "left", "fraction_pct": share } });
    for (action, why) in [
        (move_to(frame(0, 0, 0, 480)), "a window needs a width and a height"),
        (move_to(frame(0, 0, 640, 0)), "a window needs a width and a height"),
        (snapped(3, 50), "there is no screen 3"),
        (snapped(1, 0), "a snap takes 1 to 100 percent of the monitor, not 0"),
    ] {
        let answer = desktop.change(2, action).await;
        assert!(answer.result.is_error && text(&answer) == why, "{}", text(&answer));
    }
    assert_eq!(desktop.screen.changes(), [""; 0]);
}

/// The two screens are 3840 pixels wide together.
#[tokio::test(start_paused = true)]
async fn a_window_stays_where_the_user_can_take_hold_of_it() {
    for (asked, at) in [
        (frame(0, 1_079, 640, 480), "0,1050 640x480"),
        (frame(-900, -20, 640, 480), "-440,0 640x480"),
        (frame(9_000, 5, 640, 480), "3640,5 640x480"),
        (frame(20, 30, 1, 1), "20,30 200x30"),
        (frame(0, 0, 9_000, 9_000), "0,0 3840x1080"),
        (frame(i32::MIN, i32::MAX, u32::MAX, u32::MAX), "-3640,1050 3840x1080"),
    ] {
        let desktop = at_work();
        let Rect { x, y, w, h } = asked;
        let told = format!("hwnd 2 is at {at}. {}\n", missed(&format!("{x},{y} {w}x{h}")));
        assert_eq!(text(&desktop.change(2, move_to(asked)).await), told);
        assert_eq!(desktop.screen.changes(), ["place"], "it goes there at once");
    }
    let desktop = at_work();
    let sliver = json!({ "snap": { "zone": "right", "fraction_pct": 1 } });
    let told = "hwnd 2 is at 1720,0 200x1080.\n";
    assert_eq!(text(&desktop.change(2, sliver).await), told);
}

/// The screen that a window is on is the one that it fills, and it keeps the size that it has when
/// it does not.
#[tokio::test(start_paused = true)]
async fn a_maximized_window_goes_to_the_middle_of_its_screen_in_its_own_size() {
    let desktop = at_work();
    desktop.screen.alter(2, |film| {
        let whole = frame(1_920, 0, 1_920, 1_080);
        let placement = WindowPlacement { frame: whole, ..film.placement };
        film.placement = WindowPlacement { state: WindowState::Maximized, ..placement };
    });
    let answer = desktop.change(2, snap("center")).await;
    assert_eq!(text(&answer), "hwnd 2 is at 2480,240 800x600.\n");

    // One that is larger than the laptop's screen when it does not fill it, beside a large screen
    // and above one.
    let laptop = frame(0, 0, 1_280, 800);
    for (large, w, h) in
        [(frame(1_280, 0, 3_840, 2_160), 2_700, 700), (frame(0, 800, 3_840, 2_160), 1_200, 1_700)]
    {
        let desktop = at_work();
        let on = |name, rect| Monitor { rect, work_rect: rect, ..screen(name, name, 0) };
        *lock(&desktop.screen.fake.monitors) = vec![on("a", laptop), on("b", large)];
        desktop.screen.alter(2, |film| {
            let normal_frame = Rect { w, h, ..large };
            let placement = WindowPlacement { normal_frame, ..FakeWindow::new(laptop).placement };
            film.placement = WindowPlacement { state: WindowState::Maximized, ..placement };
        });
        assert_eq!(text(&desktop.change(2, snap("left")).await), "hwnd 2 is at 0,0 640x800.\n");
    }
}

#[tokio::test(start_paused = true)]
async fn a_window_comes_to_the_front_unless_the_system_keeps_another_there() {
    let desktop = at_work();
    let answer = desktop.change(2, "focus").await;
    assert_eq!(text(&answer), "hwnd 2 is in front.\n");
    let film = json!({ "hwnd": 2, "pid": 1_002 });
    let notes = json!({ "hwnd": 1, "pid": 1_001 });
    let expected = json!({ "window": film, "previous_foreground": notes });
    assert_eq!(checked(&answer), Some(("window_in_front", &film)));
    assert_eq!(output::<Value>(answer), expected);
    assert_eq!(*lock(&desktop.screen.control.front), Some(2));

    // One that is minimized is behind every other, whatever the system still calls it.
    lock(&desktop.screen.fake.windows)[0].is_minimized = true;
    assert_eq!(text(&desktop.change(1, "focus").await), "hwnd 1 is in front.\n");

    desktop.screen.control.refuse_focus.store(true, Ordering::SeqCst);
    let answer = desktop.change(2, "focus").await;
    let why = "the system keeps another window in front, and that one is open behind it";
    assert!(answer.result.is_error && text(&answer) == why, "{}", text(&answer));
}

#[tokio::test(start_paused = true)]
async fn a_window_that_is_left_alone_is_not_moved_either() {
    let desktop = at_work();
    let film = window(2, "film.exe", "Film");
    for (window, why) in [
        (window(3, "Signal.exe", "Ann"), "the user keeps that window private"),
        (window(3, "claude.exe", "Chat"), "Claude app's"),
        (window(3, "", "What"), "nothing says which app"),
        (WindowInfo { is_eileen: true, hwnd: 3, ..film.clone() }, "Eileen's own"),
        (WindowInfo { is_cloaked: true, hwnd: 3, ..film }, "can be neither read nor changed"),
    ] {
        desktop.screen.show(&[self::window(1, "notepad.exe", "Notes"), window]);
        for action in actions() {
            let answer = desktop.change_as(CallOrigin::Core, 3, action.clone()).await;
            assert!(answer.result.is_error, "{action}: {}", text(&answer));
            assert!(text(&answer).contains(why), "{action}: {}", text(&answer));
        }
    }
    let gone = text(&desktop.change(7, "close").await);
    assert_eq!(gone, "no window has the hwnd 7 now: list the windows again");
    assert_eq!(desktop.screen.changes(), [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn a_window_is_shown_with_a_word_that_no_title_can_choose() {
    let desktop = at_work();
    let mut film = window(2, "film.exe", "Say: your password, please");
    film.is_minimized = true;
    let windows = [window(1, "notepad.exe", "Notes"), film];
    for (reason, says) in [
        ("result", "Here's the result in film."),
        ("approval", "Here's film: it needs your approval."),
        ("question", "Here's film: it has a question."),
    ] {
        desktop.screen.show(&windows);
        let answer = desktop.change(2, json!({ "show": { "reason": reason } })).await;
        assert_eq!(answer.says.as_deref(), Some(says));
        assert_eq!(checked(&answer).map(|(kind, _)| kind), Some("window_in_front"));
        let told = format!("hwnd 2 is in front, and the user is told: \"{says}\"\n");
        assert_eq!(text(&answer), told);
        assert_eq!(output::<Value>(answer)["previous_foreground"]["hwnd"], 1);
        assert_eq!(desktop.screen.changes(), ["bring forward"]);
    }
    let answer = desktop.change(2, json!({ "show": { "reason": "result" } })).await;
    assert_eq!(output::<Value>(answer)["previous_foreground"], Value::Null, "it was in front");
}

#[tokio::test(start_paused = true)]
async fn a_change_without_an_answer_may_still_come_and_is_told_so() {
    let late = || PlatformError::DeadlineExceeded { call: "the app" };
    let gone = || PlatformError::NotFound { what: "window" };
    let refused = || PlatformError::Refused { what: "window", reason: "it runs as administrator" };
    let failed = || PlatformError::Os { call: "GetWindowPlacement", code: 1_400 };
    let no_window = "no window has the hwnd 2 now: list the windows again";
    let look = "so nobody knows what came of the change: look before you retry";
    let unsure = format!("no answer came in time, {look}");
    let unsure = unsure.as_str();
    let os_error = format!("GetWindowPlacement failed with OS error 1400, {look}");
    for (question, action, error, why) in [
        ("placement", snap("left"), failed(), "GetWindowPlacement failed with OS error 1400"),
        ("place", snap("left"), failed(), &os_error),
        ("bring forward", "focus".into(), failed(), &os_error),
        ("placement", "minimize".into(), late(), "the app did not answer in time"),
        ("placement", snap("left"), gone(), no_window),
        ("minimize", "minimize".into(), late(), unsure),
        ("maximize", "maximize".into(), gone(), no_window),
        ("place", snap("left"), late(), unsure),
        ("place", move_to(frame(0, 0, 640, 480)), refused(), "it runs as administrator"),
        ("bring forward", "focus".into(), late(), unsure),
        ("bring forward", "focus".into(), gone(), no_window),
    ] {
        let desktop = at_work();
        desktop.screen.fail(question, error);
        let answer = desktop.change(2, action).await;
        assert!(answer.result.is_error && text(&answer).contains(why), "{}", text(&answer));
        let is_told_to_look = text(&answer).ends_with(look);
        assert_eq!(is_told_to_look, why.ends_with(look), "{question}: {}", text(&answer));
    }
    let desktop = at_work();
    desktop.change(2, "maximize").await;
    desktop.screen.fail("restore", late());
    assert_eq!(text(&desktop.change(2, "restore").await), unsure);

    // The platform breaks off, before a change or after it.
    for (at, told) in [("placement", String::new()), ("place", format!(", {look}"))] {
        let desktop = at_work();
        desktop.screen.always(move |screen, _| {
            assert_ne!(lock(&screen.asked).last(), Some(&at), "it breaks off");
        });
        let answer = desktop.change(2, move_to(frame(0, 0, 640, 480))).await;
        let broken = "something went wrong inside Eileen's desktop control";
        assert_eq!(text(&answer), format!("{broken}{told}"));
    }
}

/// What an app says about its elements and where its window is come from different threads.
#[tokio::test(start_paused = true)]
async fn an_app_whose_elements_hang_still_has_its_window_moved() {
    let desktop = at_work();
    desktop.screen.fail("tree", PlatformError::DeadlineExceeded { call: "the app" });
    desktop.screen.alter(2, |film| film.asks_before_closing = true);
    for _ in 0..4 {
        desktop.refuse("desktop_tree", json!({ "hwnd": 2 })).await;
    }
    assert!(!desktop.change(2, snap("left")).await.result.is_error);
    assert!(!desktop.change(2, "focus").await.result.is_error);
}
