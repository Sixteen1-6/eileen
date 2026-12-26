//! What the crate does to real windows: where they go, how they stand, and that they close.

use std::time::Duration;

use eileen_contracts::desktop::{Monitor, Rect, WindowInfo, WindowRef};
use eileen_contracts::tools::desktop::WindowState::{Maximized, Minimized, Normal};
use eileen_desktop_mac::MacWindowControl;
use eileen_platform::{
    Deadline, Grounding as _, PlatformError, WindowControl as _, WindowPlacement,
};
use eileen_stdx::clock::{Clock as _, system};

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

/// Waits until the screen shows a window there.
async fn seen_at(app: &App, window: i64, frame: Rect) {
    let shows = |listed: &WindowInfo| {
        listed.frame_rect == frame && !listed.is_minimized && !listed.is_cloaked
    };
    until(|| listed(app, window).filter(shows)).await;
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
    seen_at(&app, steps, next).await;
    let kept = Rect { w: 300, h: 200, ..there };
    assert_eq!(CONTROL.place(fixed, there, HANG), Ok(normal(kept)));
    seen_at(&app, fixed, kept).await;
    assert_eq!(CONTROL.place(ordinary, there, HANG), Ok(normal(there)));
    seen_at(&app, ordinary, there).await;
    assert_eq!(front(), Some(WindowRef { hwnd: ordinary, pid: app.pid }));
    app.quit().await;
}

/// Such an app goes back to the old place while it shows the new size by and by.
#[tokio::test]
async fn a_window_whose_app_animates_it_goes_there_too() {
    let mut app = App::open("By And By", &["window:100,120,300,200"]).await;
    app.have("animate 0").await;
    let window = app.windows[0];
    for there in [Rect { x: 300, y: 200, w: 600, h: 440 }, Rect { x: 60, y: 80, w: 320, h: 240 }] {
        assert_eq!(CONTROL.place(window, there, HANG), Ok(normal(there)));
        seen_at(&app, window, there).await;
        assert_eq!(now(window), normal(there));
    }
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
        seen_at(&app, window, full.frame).await;
        assert_eq!(CONTROL.maximize(window, HANG), Ok(full), "it is so already");
        let away = CONTROL.minimize(window, HANG).unwrap();
        assert!(away.state == Minimized && away.was_maximized && away.normal_frame == before);
        assert!(listed(&app, window).unwrap().is_minimized);
        assert_eq!(CONTROL.restore(window, HANG), Ok(full));
        seen_at(&app, window, full.frame).await;
        CONTROL.minimize(window, HANG).unwrap();
        assert_eq!(CONTROL.maximize(window, HANG), Ok(full), "and it still knows the way back");
        assert_eq!(CONTROL.restore(window, HANG), Ok(normal(before)));
        seen_at(&app, window, before).await;
        assert_eq!(CONTROL.restore(window, HANG), Ok(normal(before)), "with no way back");
    }
    app.quit().await;
}

/// It would only move to the corner.
#[tokio::test]
async fn a_window_that_keeps_its_size_is_not_maximized() {
    let app = App::open("Keeps It", &["fixed:220,240,300,200"]).await;
    let before = Rect { x: 220, y: 240, w: 300, h: 200 };
    assert_eq!(CONTROL.maximize(app.windows[0], HANG), Ok(normal(before)));
    seen_at(&app, app.windows[0], before).await;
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
    seen_at(&app, other, there).await;
    seen_in_front(&covers, covers.windows[0]).await;
    let first = || super::SCREEN.windows(true).unwrap().into_iter().next();
    until(|| first().filter(|first| first.hwnd == covers.windows[0])).await;
    assert!(above(other, typed), "it is the first of its app");
    covers.quit().await;
    app.quit().await;
}

#[tokio::test]
async fn the_window_that_is_asked_for_comes_to_the_front_alone() {
    let app = App::open("Asked For", &["window:100,120,500,400", "window:160,180,500,400"]).await;
    let [first, second] = [app.windows[0], app.windows[1]];
    let other = App::open("Was There", &["window:200,220,400,300"]).await;
    assert_eq!(CONTROL.focus(second, HANG), Ok(true));
    seen_in_front(&app, second).await;
    let order = || {
        let ours = |window: &WindowInfo| [app.pid, other.pid].contains(&window.pid);
        let windows = super::SCREEN.windows(true).unwrap().into_iter().filter(ours);
        windows.map(|window| window.hwnd).collect::<Vec<_>>()
    };
    let wanted = [second, other.windows[0], first];
    until(|| (order() == wanted).then_some(())).await;
    CONTROL.minimize(first, HANG).unwrap();
    assert_eq!(CONTROL.focus(first, HANG), Ok(true), "out of being minimized");
    seen_in_front(&app, first).await;
    assert_eq!(now(first).state, Normal);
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
    seen_at(&app, window, before).await;
    app.have("fill 0").await;
    let there = Rect { x: 300, y: 200, w: 480, h: 360 };
    assert_eq!(CONTROL.place(window, there, HANG), Ok(normal(there)));
    seen_at(&app, window, there).await;
    seen_in_front(&app, window).await;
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
    ];
    let app = App::open("Asks First", &windows).await;
    let [plain, minimized, sheet, question] =
        [app.windows[0], app.windows[1], app.windows[2], app.windows[3]];
    CONTROL.minimize(minimized, HANG).unwrap();
    for window in [plain, minimized] {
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
    app.quit().await;
}

#[tokio::test]
async fn an_app_that_hangs_keeps_its_window_and_nobody_waiting() {
    let mut app = App::open("Stands Still", &["window:100,120,500,400"]).await;
    let window = app.windows[0];
    app.order("hang 6");
    let soon = Deadline::after(Duration::from_millis(400));
    let is_silent = || CONTROL.placement(window, soon).err();
    until(is_silent).await;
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

pub(super) mod trial {
    use super::*;

    /// Of the trial alone.
    #[tokio::test]
    async fn how_long() {
        let windows = ["window:100,120,500,400", "steps:160,180,500,400", "fixed:220,240,300,200"];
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
        for round in ["", " animated"] {
            for (window, kind) in app.windows.clone().into_iter().zip(["window", "steps", "fixed"])
            {
                let kind = format!("{kind}{round}");
                let there = Rect { x: 300, y: 200, w: 480, h: 360 };
                took(&format!("{kind} place"), &|| shown(CONTROL.place(window, there, HANG)));
                took(&format!("{kind} place again"), &|| shown(CONTROL.place(window, there, HANG)));
                took(&format!("{kind} maximize"), &|| shown(CONTROL.maximize(window, HANG)));
                took(&format!("{kind} restore"), &|| shown(CONTROL.restore(window, HANG)));
                took(&format!("{kind} minimize"), &|| shown(CONTROL.minimize(window, HANG)));
                took(&format!("{kind} restore"), &|| shown(CONTROL.restore(window, HANG)));
                took(&format!("{kind} focus"), &|| format!("{:?}", CONTROL.focus(window, HANG)));
            }
            app.have("animate 0").await;
        }
        app.quit().await;
    }
}
