//! What the crate does to real windows: where they go, how they stand, and that they close.

use std::time::Duration;

use eileen_contracts::desktop::{Monitor, Rect, WindowInfo, WindowRef};
use eileen_contracts::tools::desktop::WindowState::{Maximized, Minimized, Normal};
use eileen_desktop_mac::MacWindowControl;
use eileen_platform::{
    Deadline, Grounding as _, PlatformError, WindowControl as _, WindowPlacement,
};
use eileen_stdx::clock::{Clock as _, system};
use eileen_stdx::thread::spawn_named;

use super::app::{App, until};
use super::{front, of};

/// A test never runs on its process's first thread, which alone hears of the real screens.
static CONTROL: MacWindowControl = MacWindowControl::with_screens(screens);

/// The free area of a screen that is smaller than the real one.
const FREE: Rect = Rect { x: 40, y: 60, w: 900, h: 640 };

/// A guard against a hang, never a measurement.
const HANG: Deadline = Deadline::after(Duration::from_secs(10));

#[expect(clippy::unnecessary_wraps, reason = "macOS can have no answer")]
fn screens() -> Result<Vec<Monitor>, PlatformError> {
    Ok(vec![Monitor {
        ordinal: 1,
        device_path: "display 1".to_owned(),
        friendly_name: "Made up".to_owned(),
        rect: Rect { x: 0, y: 0, w: 1024, h: 768 },
        work_rect: FREE,
        dpi: 96,
        is_primary: true,
    }])
}

const fn normal(frame: Rect) -> WindowPlacement {
    WindowPlacement { state: Normal, frame, normal_frame: frame, was_maximized: false }
}

fn now(window: i64) -> WindowPlacement {
    CONTROL.placement(window, HANG).unwrap()
}

/// The app's window with this number, as the list has it.
fn listed(app: &App, window: i64) -> Option<WindowInfo> {
    of(app).into_iter().find(|listed| listed.hwnd == window)
}

/// The screen shows a window there, as soon as the change that brought it there is over.
fn shows(app: &App, window: i64, frame: Rect) {
    let listed = listed(app, window).unwrap();
    let is_there = !listed.is_minimized && !listed.is_cloaked;
    assert!(is_there && listed.frame_rect == frame, "{listed:?}, and not at {frame:?}");
}

async fn seen_in_front(app: &App, window: i64) {
    let wanted = Some(WindowRef { hwnd: window, pid: app.pid });
    until(|| (front() == wanted).then_some(())).await;
}

#[tokio::test]
async fn a_window_goes_where_it_is_asked_to_go() {
    let windows = ["window:100,120,500,400", "steps:160,180,500,400", "fixed:500,440,300,200"];
    let app = App::open("Goes There", &windows).await;
    let [ordinary, steps, fixed] = [app.windows[0], app.windows[1], app.windows[2]];
    let there = Rect { x: 300, y: 200, w: 480, h: 360 };
    // The nearest size that it can have.
    let next = Rect { w: 500, h: 330, ..there };
    assert_eq!(CONTROL.place(steps, there, HANG), Ok(normal(next)));
    shows(&app, steps, next);
    let kept = Rect { w: 300, h: 200, ..there };
    assert_eq!(CONTROL.place(fixed, there, HANG), Ok(normal(kept)));
    shows(&app, fixed, kept);
    assert_eq!(CONTROL.place(ordinary, there, HANG), Ok(normal(there)));
    shows(&app, ordinary, there);
    assert_eq!(front(), Some(WindowRef { hwnd: ordinary, pid: app.pid }));
    app.quit().await;
}

/// Such an app shows a new place by and by, and until the window is there it grows only as far as the
/// screen goes from the old one.
#[tokio::test]
async fn a_window_whose_app_animates_it_goes_there_too() {
    let mut app = App::open("By And By", &["window:300,240,300,200"]).await;
    app.have("animate 0").await;
    let window = app.windows[0];
    let full = CONTROL.maximize(window, HANG).unwrap();
    assert_eq!((full.state, full.frame), (Maximized, FREE));
    shows(&app, window, FREE);
    for there in [Rect { x: 300, y: 200, w: 600, h: 440 }, Rect { x: 60, y: 80, w: 320, h: 240 }] {
        assert_eq!(CONTROL.place(window, there, HANG), Ok(normal(there)));
        shows(&app, window, there);
        assert_eq!(now(window), normal(there));
    }
    app.quit().await;
}

/// Such an app moves a window that would stand partly off the screen, so a large one gets to a place
/// near the edge only once it is small.
#[tokio::test]
async fn a_window_that_its_app_keeps_on_the_screen_goes_there_too() {
    let app = App::open("Stays Inside", &["inside:60,80,700,500"]).await;
    let there = Rect { x: 640, y: 480, w: 300, h: 220 };
    assert_eq!(CONTROL.place(app.windows[0], there, HANG), Ok(normal(there)));
    shows(&app, app.windows[0], there);
    app.quit().await;
}

#[tokio::test]
async fn a_maximized_window_fills_the_free_area_and_comes_back() {
    let app = App::open("Fills It", &["window:100,120,500,400", "steps:160,180,500,400"]).await;
    let whole = Rect { x: 160, y: 180, w: 500, h: 400 };
    for (window, before) in
        [(app.windows[0], Rect { x: 100, y: 120, ..whole }), (app.windows[1], whole)]
    {
        let full = CONTROL.maximize(window, HANG).unwrap();
        assert_eq!((full.state, full.normal_frame), (Maximized, before));
        assert_eq!((full.frame.x, full.frame.y), (FREE.x, FREE.y));
        let (w, h) = (FREE.w - full.frame.w, FREE.h - full.frame.h);
        // One that grows in steps is as large as it can be.
        assert!(w < 90 && h < 70, "{full:?}");
        assert_eq!((w, h) == (0, 0), window == app.windows[0], "{full:?}");
        shows(&app, window, full.frame);
        assert_eq!(CONTROL.maximize(window, HANG), Ok(full), "it is so already");
        let away = CONTROL.minimize(window, HANG).unwrap();
        assert!(away.state == Minimized && away.was_maximized && away.normal_frame == before);
        assert!(listed(&app, window).unwrap().is_minimized);
        assert_eq!(CONTROL.restore(window, HANG), Ok(full));
        shows(&app, window, full.frame);
        CONTROL.minimize(window, HANG).unwrap();
        assert_eq!(CONTROL.maximize(window, HANG), Ok(full), "and it still knows the way back");
        assert_eq!(CONTROL.restore(window, HANG), Ok(normal(before)));
        shows(&app, window, before);
        assert_eq!(CONTROL.restore(window, HANG), Ok(normal(before)), "with no way back");
    }
    app.quit().await;
}

/// Where it was before counts no more once it has gone elsewhere, though it comes to the same place.
#[tokio::test]
async fn a_window_that_has_left_the_free_area_has_no_way_back() {
    let app = App::open("Left It", &["steps:160,180,500,400"]).await;
    let window = app.windows[0];
    let full = CONTROL.maximize(window, HANG).unwrap();
    let elsewhere = Rect { x: 100, y: 120, w: 500, h: 400 };
    assert_eq!(CONTROL.place(window, elsewhere, HANG), Ok(normal(elsewhere)));
    assert_eq!(CONTROL.place(window, full.frame, HANG), Ok(normal(full.frame)));
    app.quit().await;
}

/// It would only move to the corner.
#[tokio::test]
async fn a_window_that_keeps_its_size_is_not_maximized() {
    let app = App::open("Keeps It", &["fixed:220,240,300,200"]).await;
    let before = Rect { x: 220, y: 240, w: 300, h: 200 };
    assert_eq!(CONTROL.maximize(app.windows[0], HANG), Ok(normal(before)));
    shows(&app, app.windows[0], before);
    app.quit().await;
}

/// macOS puts a window that comes back above every other one, and in the app in front it gets the
/// typing.
#[tokio::test]
async fn a_window_comes_back_behind_the_one_in_front() {
    let app = App::open("Comes Back", &["window:100,120,500,400", "window:160,180,500,400"]).await;
    let [typed, other] = [app.windows[0], app.windows[1]];
    let away = CONTROL.minimize(other, HANG).unwrap();
    assert!(away.state == Minimized && !away.was_maximized);
    let above = |window: i64, below: i64| {
        let place = |window| listed(&app, window).map(|listed| listed.z_order);
        place(window).zip(place(below)).is_some_and(|(window, below)| window < below)
    };
    assert_eq!(CONTROL.restore(other, HANG), Ok(normal(away.frame)));
    seen_in_front(&app, typed).await;
    until(|| above(typed, other).then_some(())).await;
    CONTROL.minimize(other, HANG).unwrap();
    let covers = App::open("Covers It", &["window:200,220,400,300"]).await;
    let there = Rect { x: 240, y: 260, w: 420, h: 320 };
    // It has its new place before anybody sees it.
    assert_eq!(CONTROL.place(other, there, HANG), Ok(normal(there)));
    shows(&app, other, there);
    seen_in_front(&covers, covers.windows[0]).await;
    let first = || super::SCREEN.windows(true).unwrap().into_iter().next();
    until(|| first().filter(|first| first.hwnd == covers.windows[0])).await;
    assert!(above(other, typed), "it is the first of its app");
    covers.quit().await;
    app.quit().await;
}

/// Its app stops as soon as the window is back, so the change has no answer.
#[tokio::test]
async fn the_window_in_front_stays_there_whatever_comes_of_the_other_one() {
    let app = App::open("Stands Still Then", &["stuck:100,120,500,400"]).await;
    let window = app.windows[0];
    CONTROL.minimize(window, HANG).unwrap();
    let covers = App::open("Stays There", &["window:160,180,500,400"]).await;
    let soon = Deadline::after(Duration::from_millis(1_500));
    let late = PlatformError::DeadlineExceeded { call: "restore" };
    assert_eq!(CONTROL.restore(window, soon), Err(late));
    let first = super::SCREEN.windows(true).unwrap().remove(0);
    assert!(first.is_foreground && first.hwnd == covers.windows[0], "{first:?}");
    covers.quit().await;
    app.quit().await;
}

/// The user can turn to another one of the app in front while the change waits for its own app.
#[tokio::test]
async fn a_window_that_the_user_turns_to_meanwhile_stays_in_front() {
    let app = App::open("Stands Still Too", &["stuck:100,120,500,400"]).await;
    let window = app.windows[0];
    CONTROL.minimize(window, HANG).unwrap();
    let windows = ["window:160,180,500,400", "window:220,240,500,400"];
    let mut covers = App::open("Turned To", &windows).await;
    let soon = Deadline::after(Duration::from_millis(2_500));
    let change = spawn_named("change", move || CONTROL.restore(window, soon)).unwrap();
    until(|| listed(&app, window).filter(|listed| !listed.is_minimized)).await;
    covers.have("front 1").await;
    assert!(change.join().unwrap().is_err(), "its app stands still");
    let first = super::SCREEN.windows(true).unwrap().remove(0);
    assert!(first.is_foreground && first.hwnd == covers.windows[1], "{first:?}");
    covers.quit().await;
    app.quit().await;
}

#[tokio::test]
async fn the_window_that_is_asked_for_comes_to_the_front_alone() {
    let mut app =
        App::open("Asked For", &["window:100,120,500,400", "window:160,180,500,400"]).await;
    let [first, second] = [app.windows[0], app.windows[1]];
    let other = App::open("Was There", &["window:200,220,400,300"]).await;
    let between = other.windows[0];
    let order = || {
        let ours = |window: &WindowInfo| [app.pid, other.pid].contains(&window.pid);
        let windows = super::SCREEN.windows(true).unwrap().into_iter().filter(ours);
        windows.map(|window| window.hwnd).collect::<Vec<_>>()
    };
    let comes = async |window: i64, wanted: [i64; 3]| {
        assert_eq!(CONTROL.focus(window, HANG), Ok(true));
        until(|| (order() == wanted).then_some(())).await;
    };
    comes(second, [second, between, first]).await;
    seen_in_front(&app, second).await;
    CONTROL.minimize(first, HANG).unwrap();
    comes(between, [between, second, first]).await;
    seen_in_front(&other, between).await;
    comes(first, [first, between, second]).await;
    seen_in_front(&app, first).await;
    assert_eq!(now(first).state, Normal);
    app.have("hide 0").await;
    seen_in_front(&other, between).await;
    assert_eq!(CONTROL.focus(second, HANG), Ok(true));
    let listed = until(|| listed(&app, second).filter(|listed| !listed.is_cloaked)).await;
    assert!(listed.is_foreground, "{listed:?}");
    other.quit().await;
    app.quit().await;
}

/// Such a window has a desktop of its own, and its app names it as another one while it leaves.
#[tokio::test]
async fn a_window_in_full_screen_mode_counts_as_maximized() {
    let mut app = App::open("Full Screen", &["window:100,120,500,400"]).await;
    let (window, before) = (app.windows[0], Rect { x: 100, y: 120, w: 500, h: 400 });
    app.have("fill 0").await;
    let full = until(|| Some(now(window)).filter(|now| now.state == Maximized)).await;
    assert_eq!((full.frame.x, full.frame.y, full.normal_frame), (0, 0, full.frame));
    assert_eq!(CONTROL.maximize(window, HANG), Ok(full), "and stays there");
    let refused = CONTROL.minimize(window, HANG).unwrap_err();
    assert!(matches!(refused, PlatformError::Refused { .. }), "{refused:?}");
    assert_eq!(CONTROL.restore(window, HANG), Ok(normal(before)));
    shows(&app, window, before);
    app.have("fill 0").await;
    let there = Rect { x: 300, y: 200, w: 480, h: 360 };
    assert_eq!(CONTROL.place(window, there, HANG), Ok(normal(there)));
    shows(&app, window, there);
    seen_in_front(&app, window).await;
    app.quit().await;
}

/// It looks the same in that mode and after it.
#[tokio::test]
async fn a_window_as_large_as_the_screen_leaves_full_screen_mode_too() {
    let mut app = App::open("As Large", &["whole:0,0,0,0"]).await;
    let window = app.windows[0];
    let before = now(window);
    assert_eq!((before.state, before.frame.x, before.frame.y), (Normal, 0, 0));
    app.have("fill 0").await;
    until(|| Some(now(window)).filter(|now| now.state == Maximized)).await;
    assert_eq!(CONTROL.restore(window, HANG), Ok(before));
    shows(&app, window, before.frame);
    app.quit().await;
}

#[tokio::test]
async fn a_window_closes_unless_its_app_asks_first() {
    let windows = [
        "window:100,120,300,200",
        "window:420,120,300,200",
        "sheet:100,340,300,200",
        "question:420,340,300,200",
        "bare:740,120,250,200",
        "grey:740,340,250,200",
        "last:100,560,300,150",
        "hides:420,560,300,150",
    ];
    let app = App::open("Asks First", &windows).await;
    let [plain, minimized, sheet, question] =
        [app.windows[0], app.windows[1], app.windows[2], app.windows[3]];
    CONTROL.minimize(minimized, HANG).unwrap();
    for window in [plain, minimized, app.windows[7]] {
        assert_eq!(CONTROL.close(window, HANG), Ok(true));
        assert_eq!(listed(&app, window), None);
        let gone = PlatformError::NotFound { what: "the window" };
        assert_eq!(CONTROL.placement(window, HANG), Err(gone.clone()));
        assert_eq!(CONTROL.close(window, HANG), Err(gone));
    }
    for asks in [sheet, question] {
        assert_eq!(CONTROL.close(asks, Deadline::after(Duration::from_secs(2))), Ok(false));
        assert!(listed(&app, asks).is_some());
    }
    // The first one has a question before it now.
    for window in [app.windows[4], app.windows[5], sheet] {
        let refused = CONTROL.close(window, HANG).unwrap_err();
        assert!(matches!(refused, PlatformError::Refused { .. }), "{refused:?}");
    }
    // Its app does not answer what had it close, but there is time left to look.
    let last = Deadline::after(Duration::from_secs(2));
    assert_eq!(CONTROL.close(app.windows[6], last), Ok(true));
    app.quit().await;
}

/// The user can turn to another desktop while the app asks, and its app names the window no more then.
#[tokio::test]
async fn a_window_that_asks_first_is_open_on_a_desktop_that_the_user_has_left_too() {
    let app = App::open("Asks There", &["sheet:100,340,300,200"]).await;
    let mut other = App::open("Goes Away", &["window:160,180,500,400"]).await;
    let window = app.windows[0];
    let is_hidden = || listed(&app, window).unwrap().is_cloaked;
    assert!(!is_hidden());
    // It takes a second, in which the window is asked to close.
    other.order("fill 0");
    assert_eq!(CONTROL.close(window, Deadline::after(Duration::from_secs(3))), Ok(false));
    assert!(is_hidden(), "it is on the other desktop");
    other.quit().await;
    until(|| (!is_hidden()).then_some(())).await;
    app.quit().await;
}

/// The list knows such an app by its name alone.
#[tokio::test]
async fn a_window_in_which_macos_asks_for_the_user_is_left_alone() {
    let app = App::open("coreautha", &["window:100,120,500,400"]).await;
    let window = app.windows[0];
    let is_refused = |answer| matches!(answer, Some(PlatformError::Refused { .. }));
    assert!(is_refused(CONTROL.placement(window, HANG).err()));
    assert!(is_refused(CONTROL.place(window, FREE, HANG).err()));
    assert!(is_refused(CONTROL.minimize(window, HANG).err()));
    assert!(is_refused(CONTROL.focus(window, HANG).err()));
    assert!(is_refused(CONTROL.close(window, HANG).err()));
    shows(&app, window, Rect { x: 100, y: 120, w: 500, h: 400 });
    app.quit().await;
}

#[tokio::test]
async fn an_app_that_hangs_keeps_its_window_and_nobody_waiting() {
    let mut app = App::open("Stands Still", &["window:100,120,500,400"]).await;
    let window = app.windows[0];
    app.hang(6).await;
    let soon = Deadline::after(Duration::from_millis(400));
    let there = Rect { x: 300, y: 200, w: 480, h: 360 };
    let from = system().mono();
    let late = |call| Some(PlatformError::DeadlineExceeded { call });
    assert_eq!(CONTROL.place(window, there, soon).err(), late("place"));
    assert_eq!(CONTROL.minimize(window, soon).err(), late("minimize"));
    assert_eq!(CONTROL.focus(window, soon).err(), late("focus"));
    assert_eq!(CONTROL.close(window, soon).err(), late("close"));
    let took = Duration::from_nanos(system().mono().0 - from.0);
    assert!(took < Duration::from_secs(3), "{took:?}");
    until(|| CONTROL.placement(window, soon).ok()).await;
    assert_eq!(now(window), normal(Rect { x: 100, y: 120, w: 500, h: 400 }));
    app.quit().await;
}

#[test]
fn a_window_that_is_none_is_not_found() {
    for window in [0, -1, i64::from(u32::MAX), i64::MAX] {
        let gone = PlatformError::NotFound { what: "the window" };
        assert_eq!(CONTROL.placement(window, HANG), Err(gone));
    }
}

#[tokio::test]
async fn how_long() {
    let windows = ["window:100,120,500,400", "steps:160,180,500,400", "fixed:500,440,300,200"];
    let mut app = App::open("How Long", &windows).await;
    let took = |what: &str, change: &dyn Fn() -> String| {
        let from = system().mono();
        let came = change();
        eprintln!("  {what}: {:?} {came}", Duration::from_nanos(system().mono().0 - from.0));
    };
    let shown = |place: Result<WindowPlacement, PlatformError>| match place {
        Ok(WindowPlacement { state, frame, .. }) => format!("{state:?} {frame:?}"),
        Err(error) => format!("{error:?}"),
    };
    let there = Rect { x: 300, y: 200, w: 480, h: 360 };
    let off = Rect { x: 2_000, y: 1_500, w: 480, h: 360 };
    for round in ["", " animated"] {
        for (window, kind) in app.windows.clone().into_iter().zip(["window", "steps", "fixed"]) {
            let kind = format!("{kind}{round}");
            took(&format!("{kind} place"), &|| shown(CONTROL.place(window, there, HANG)));
            took(&format!("{kind} place again"), &|| shown(CONTROL.place(window, there, HANG)));
            took(&format!("{kind} place off the screen"), &|| {
                shown(CONTROL.place(window, off, HANG))
            });
            took(&format!("{kind} place back"), &|| shown(CONTROL.place(window, there, HANG)));
            took(&format!("{kind} maximize"), &|| shown(CONTROL.maximize(window, HANG)));
            took(&format!("{kind} restore"), &|| shown(CONTROL.restore(window, HANG)));
            took(&format!("{kind} minimize"), &|| shown(CONTROL.minimize(window, HANG)));
            took(&format!("{kind} restore"), &|| shown(CONTROL.restore(window, HANG)));
            took(&format!("{kind} focus"), &|| format!("{:?}", CONTROL.focus(window, HANG)));
            took(&format!("{kind} list"), &|| of(&app).len().to_string());
        }
        app.have("animate 0").await;
    }
    let other = App::open("Another One", &["window:200,220,400,300"]).await;
    for _ in 0..3 {
        for window in [app.windows[0], other.windows[0], app.windows[1], app.windows[2]] {
            took("focus in turn", &|| format!("{:?}", CONTROL.focus(window, HANG)));
        }
    }
    for _ in 0..3 {
        took("presenting", &|| format!("{:?}", super::SCREEN.presentation_state()));
        took("idle", &|| {
            format!(
                "{:?}",
                eileen_platform::Input::user_idle_ms(&eileen_desktop_mac::MacInput::system())
            )
        });
    }
    other.quit().await;
    app.quit().await;
}
