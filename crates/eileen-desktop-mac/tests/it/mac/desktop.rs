//! What the crate reads of the real screen and does there, against apps that each test opens and closes.
//! The terminal or the job that runs them has to have the permission for Accessibility.

use std::time::Duration;

use eileen_contracts::desktop::{Rect, WindowInfo, WindowRef};
use eileen_desktop_mac::MacGrounding;
use eileen_platform::Grounding as _;
use eileen_stdx::clock::{Clock as _, system};

use app::{App, until};

mod app;
mod changing;

static SCREEN: MacGrounding = MacGrounding::system();

/// The windows of an app as they are now.
fn of(app: &App) -> Vec<WindowInfo> {
    seen_by(&SCREEN, app)
}

fn seen_by(screen: &MacGrounding, app: &App) -> Vec<WindowInfo> {
    let mut windows = screen.windows(true).unwrap();
    windows.retain(|window| window.pid == app.pid);
    windows
}

/// Waits until an app says nothing, and gives a look at the screen that has never heard of it.
async fn silent(app: &App) -> MacGrounding {
    let stranger = || Some(MacGrounding::system());
    let hears_nothing = |screen: &MacGrounding| {
        let listed = seen_by(screen, app);
        !listed.is_empty() && titles(&listed).iter().all(|title| title.is_empty())
    };
    until(|| stranger().filter(hears_nothing)).await
}

/// The windows of an app, once there are this many.
async fn windows_of(app: &App, count: usize) -> Vec<WindowInfo> {
    until(|| Some(of(app)).filter(|windows| windows.len() == count)).await
}

fn titles(windows: &[WindowInfo]) -> Vec<&str> {
    windows.iter().map(|window| window.title.get().as_str()).collect()
}

fn front() -> Option<WindowRef> {
    SCREEN.foreground().unwrap()
}

/// Each window has the number and the place that its app has for it. The user types into the document,
/// and not into the palette above it.
#[tokio::test]
async fn an_app_s_windows_are_listed_as_they_are() {
    let app =
        App::open("Listed Here", &["window:100,120,500,400", "palette:640,150,200,300"]).await;
    let listed = windows_of(&app, 2).await;
    let places: Vec<_> = listed.iter().map(|window| (window.hwnd, window.frame_rect)).collect();
    let [document, palette] = [app.windows[0], app.windows[1]];
    let [here, beside] =
        [Rect { x: 100, y: 120, w: 500, h: 400 }, Rect { x: 640, y: 150, w: 200, h: 300 }];
    assert_eq!(places, [(palette, beside), (document, here)]);
    assert!(listed[0].z_order < listed[1].z_order);
    assert!(listed.iter().all(|window| window.process == "Listed Here" && !window.is_eileen));
    assert_eq!(titles(&listed), ["palette", "window"]);
    assert!(!listed.iter().any(|window| window.is_minimized || window.is_cloaked));
    assert_eq!(front(), Some(WindowRef { hwnd: document, pid: app.pid }));
    let id = SCREEN.app_id(front().unwrap()).unwrap();
    assert_eq!(id.as_deref(), Some(App::ID));
    app.quit().await;
}

/// This process runs no loop that would hear of another app coming to the front.
#[tokio::test]
async fn the_window_in_front_is_the_one_of_now() {
    let first = App::open("First", &["window:80,100,400,300"]).await;
    windows_of(&first, 1).await;
    assert_eq!(front().map(|front| front.pid), Some(first.pid));
    let second = App::open("Second", &["window:120,140,400,300"]).await;
    let above = windows_of(&second, 1).await.remove(0);
    assert_eq!(front().map(|front| front.pid), Some(second.pid));
    let below = windows_of(&first, 1).await.remove(0);
    assert!(above.z_order < below.z_order, "{above:?} {below:?}");
    let pid = second.pid;
    second.quit().await;
    until(|| SCREEN.windows(true).unwrap().iter().all(|window| window.pid != pid).then_some(()))
        .await;
    assert_ne!(front().map(|front| front.pid), Some(pid));
    first.quit().await;
}

#[tokio::test]
async fn a_minimized_window_is_listed_as_one_and_a_hidden_one_too() {
    let mut app =
        App::open("Put Away", &["window:100,120,500,400", "window:160,180,500,400"]).await;
    let states = |windows: &[WindowInfo]| {
        let state = |window: &WindowInfo| (window.hwnd, window.is_minimized, window.is_cloaked);
        windows.iter().map(state).collect::<Vec<_>>()
    };
    let [first, second] = [app.windows[0], app.windows[1]];
    let frame = windows_of(&app, 2).await[0].frame_rect;
    app.have("minimize 0").await;
    let minimized = [(second, false, false), (first, true, false)];
    until(|| (states(&of(&app)) == minimized).then_some(())).await;
    let listed = of(&app);
    assert_eq!((titles(&listed), listed[1].frame_rect), (vec!["window", "window"], frame));
    let shown = SCREEN.windows(false).unwrap();
    assert!(shown.iter().all(|window| window.hwnd != first));
    assert_eq!(front(), Some(WindowRef { hwnd: second, pid: app.pid }));
    app.have("restore 0").await;
    until(|| (!of(&app).iter().any(|window| window.is_minimized)).then_some(())).await;
    app.have("hide 0").await;
    let hidden = |window: &WindowInfo| window.is_cloaked && !window.is_minimized;
    until(|| of(&app).iter().all(hidden).then_some(())).await;
    assert_eq!(of(&app).len(), 2);
    assert_ne!(front().map(|front| front.pid), Some(app.pid));
    app.quit().await;
}

/// Its main thread is busy with the picture of a window on its way to the Dock or back.
#[tokio::test]
async fn an_app_whose_window_is_on_its_way_keeps_its_titles() {
    let mut app =
        App::open("On Its Way", &["window:100,120,500,400", "window:160,180,500,400"]).await;
    windows_of(&app, 2).await;
    for (order, is_away) in [("minimize 0", true), ("restore 0", false)] {
        app.order(order);
        let arrives = || {
            let listed = of(&app);
            assert_eq!(titles(&listed), ["window", "window"], "{order}");
            (listed.iter().any(|window| window.is_minimized) == is_away).then_some(())
        };
        until(arrives).await;
    }
    app.quit().await;
}

/// What the user types can go to a window that others cover, and a sheet is a part of its window.
#[tokio::test]
async fn the_window_in_front_is_the_one_that_gets_the_typing() {
    let mut app =
        App::open("Typed Into", &["window:100,120,500,400", "window:160,180,500,400"]).await;
    let [first, second] = [app.windows[0], app.windows[1]];
    windows_of(&app, 2).await;
    assert_eq!(front(), Some(WindowRef { hwnd: first, pid: app.pid }));
    app.have("type 1").await;
    let behind = WindowRef { hwnd: second, pid: app.pid };
    until(|| (front() == Some(behind)).then_some(())).await;
    app.have("ask 0").await;
    let asks = WindowRef { hwnd: first, pid: app.pid };
    until(|| (front() == Some(asks)).then_some(())).await;
    assert_eq!(of(&app).len(), 2);
    app.quit().await;
}

/// The list is there soon all the same, and sooner the next time. The other apps have their titles.
#[tokio::test]
async fn an_app_that_hangs_keeps_nobody_waiting() {
    let mut hangs = App::open("Hangs", &["window:100,120,500,400"]).await;
    let other = App::open("Answers", &["window:160,180,500,400"]).await;
    hangs.order("hang 4");
    let stranger = silent(&hangs).await;
    let from = system().mono();
    let is_so = titles(&seen_by(&stranger, &hangs)) == [""]
        && titles(&seen_by(&stranger, &other)) == ["window"];
    let took = Duration::from_nanos(system().mono().0 - from.0);
    assert!(is_so && took < Duration::from_millis(300), "{is_so} {took:?}");
    until(|| (titles(&seen_by(&stranger, &hangs)) == ["window"]).then_some(())).await;
    hangs.quit().await;
    other.quit().await;
}

/// To whoever waits for a window to close, one that is not listed has.
#[tokio::test]
async fn an_app_that_hangs_keeps_the_windows_that_it_had() {
    let windows = ["window:100,120,500,400", "window:160,180,500,400"];
    let mut app = App::open("Hangs Later", &windows).await;
    app.have("minimize 0").await;
    let away = |listed: &Vec<WindowInfo>| listed.iter().any(|window| window.is_minimized);
    let before = until(|| Some(of(&app)).filter(away)).await;
    assert_eq!(titles(&before), ["window", "window"]);
    app.order("hang 4");
    silent(&app).await;
    assert_eq!(of(&app), before);
    app.quit().await;
}

/// While nothing asks for the user's finger or password, no window says that something does: such a
/// one keeps Eileen from every other window.
#[test]
fn nothing_asks_for_the_person_on_a_mac_left_alone() {
    let listed = SCREEN.windows(true).unwrap();
    let asks = ["SecurityAgent", "coreautha", "loginwindow"];
    let asking = listed.iter().find(|window| asks.contains(&window.process.as_str()));
    assert!(asking.is_none(), "{asking:?}");
}
