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
mod filling;
mod opening;
mod presenting;
mod pressing;
mod reading;
mod volume;

static SCREEN: MacGrounding = MacGrounding::system();

/// The windows of an app as they are now.
fn of(app: &App) -> Vec<WindowInfo> {
    let mut windows = SCREEN.windows(true).unwrap();
    windows.retain(|window| window.pid == app.pid);
    windows
}

/// The windows of an app, once there are this many.
#[track_caller]
fn windows_of(app: &App, count: usize) -> impl Future<Output = Vec<WindowInfo>> {
    until(move || Some(of(app)).filter(|windows| windows.len() == count))
}

fn titles(windows: &[WindowInfo]) -> Vec<&str> {
    windows.iter().map(|window| window.title.get().as_str()).collect()
}

/// Which windows are minimized, and which of them hidden.
fn states(windows: &[WindowInfo]) -> Vec<(i64, bool, bool)> {
    windows.iter().map(|window| (window.hwnd, window.is_minimized, window.is_cloaked)).collect()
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

/// Its main thread is busy with the picture of a window on its way to the Dock or back, now and then for
/// longer than anybody waits for a title.
#[tokio::test]
async fn an_app_whose_window_is_on_its_way_keeps_both() {
    let mut app =
        App::open("On Its Way", &["window:100,120,500,400", "window:160,180,500,400"]).await;
    windows_of(&app, 2).await;
    for (order, is_away) in [("minimize 0", true), ("restore 0", false)] {
        app.order(order);
        let arrives = || {
            let listed = of(&app);
            let is_one = |title: &&str| title.is_empty() || *title == "window";
            assert!(listed.len() == 2 && titles(&listed).iter().all(is_one), "{order}: {listed:?}");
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
    windows_of(&other, 1).await;
    hangs.hang(4).await;
    let took = |look: &dyn Fn() -> bool| {
        let from = system().mono();
        let is_so = look();
        (is_so, Duration::from_nanos(system().mono().0 - from.0))
    };
    let is_silent = || titles(&of(&hangs)) == [""];
    until(|| is_silent().then_some(())).await;
    let (is_so, time) = took(&|| is_silent() && titles(&of(&other)) == ["window"]);
    // Less than one question to the app that hangs would take.
    assert!(is_so && time < Duration::from_millis(600), "{is_so} {time:?}");
    until(|| (titles(&of(&hangs)) == ["window"]).then_some(())).await;
    hangs.quit().await;
    other.quit().await;
}

/// It names none, and to whoever waits for a window to close, one that is not listed has.
#[tokio::test]
async fn an_app_that_hangs_keeps_the_windows_that_it_had() {
    let windows = ["window:100,120,500,400", "window:160,180,500,400"];
    let mut app = App::open("Hangs Later", &windows).await;
    let [first, second] = [app.windows[0], app.windows[1]];
    app.have("minimize 0").await;
    let away = [(second, false, false), (first, true, false)];
    until(|| (states(&of(&app)) == away).then_some(())).await;
    app.hang(4).await;
    let silent = until(|| Some(of(&app)).filter(|listed| titles(listed) != ["window"; 2])).await;
    assert_eq!((titles(&silent), states(&silent)), (vec![""; 2], away.to_vec()));
    until(|| (titles(&of(&app)) == ["window"; 2]).then_some(())).await;
    app.quit().await;
}

/// Its app names it no more, and keeps it when it has closed there.
#[tokio::test]
async fn a_window_on_a_desktop_that_the_user_has_left_is_listed_until_it_closes() {
    let windows = ["window:100,120,500,400", "window:160,180,500,400"];
    let mut app = App::open("Left There", &windows).await;
    windows_of(&app, 2).await;
    let mut other = App::open("Goes Away", &["window:220,240,500,400"]).await;
    other.have("fill 0").await;
    let is_hidden = |window: &WindowInfo| window.is_cloaked && !window.is_minimized;
    until(|| of(&app).iter().all(is_hidden).then_some(())).await;
    assert_eq!(titles(&of(&app)), ["window", "window"]);
    app.have("close 0").await;
    let left = windows_of(&app, 1).await.remove(0);
    assert!(left.hwnd == app.windows[1] && is_hidden(&left), "{left:?}");
    other.quit().await;
    until(|| (states(&of(&app)) == [(left.hwnd, false, false)]).then_some(())).await;
    app.quit().await;
}

/// No app names one that is there, and this is the first look at it. What an app has closed is no window
/// any more, nor is what it has put away to show it again later.
#[tokio::test]
async fn a_window_that_was_on_another_desktop_from_the_start_is_listed_too() {
    let windows = ["window:100,120,500,400", "window:160,180,500,400", "window:220,240,500,400"];
    let mut app = App::open("Was There", &windows).await;
    app.have("close 0").await;
    app.have("put 2").await;
    let mut other = App::open("Goes Away First", &["window:280,300,500,400"]).await;
    other.have("fill 0").await;
    let first_look = || {
        let mut windows = MacGrounding::system().windows(true).unwrap();
        windows.retain(|window| window.pid == app.pid);
        windows
    };
    let left = [(app.windows[1], false, true)];
    until(|| Some(first_look()).filter(|listed| states(listed) == left)).await;
    assert_eq!(titles(&first_look()), [""]);
    other.quit().await;
    // It can be in sight for a moment before its app names it.
    until(|| Some(first_look()).filter(|listed| titles(listed) == ["window"])).await;
    assert_eq!(states(&first_look()), [(app.windows[1], false, false)]);
    app.quit().await;
}

/// It is busy at the first look, and what it had put away itself is no window.
#[tokio::test]
async fn what_the_user_has_put_away_is_listed_while_its_app_hangs() {
    let windows = ["window:100,120,500,400", "window:160,180,500,400", "window:220,240,500,400"];
    let mut app = App::open("Put Away", &windows).await;
    app.have("put 2").await;
    app.have("minimize 0").await;
    app.have("hide 0").await;
    let in_order = |listed: &[WindowInfo]| {
        let mut states = states(listed);
        states.sort_unstable();
        states
    };
    let mut put_away = [(app.windows[0], true, false), (app.windows[1], false, true)];
    put_away.sort_unstable();
    until(|| (in_order(&of(&app)) == put_away).then_some(())).await;
    app.hang(4).await;
    let mut listed = MacGrounding::system().windows(true).unwrap();
    listed.retain(|window| window.pid == app.pid);
    assert_eq!(titles(&listed), ["", ""], "its app has said nothing");
    assert_eq!(in_order(&listed), put_away);
    app.quit().await;
}

/// Nobody asks such an app about windows that do not show, but for those that did.
#[tokio::test]
async fn an_app_without_a_place_in_the_dock_keeps_a_minimized_window() {
    let mut app = App::open("Not In The Dock", &["window:100,120,500,400"]).await;
    app.have("undock 0").await;
    windows_of(&app, 1).await;
    app.have("minimize 0").await;
    until(|| (states(&of(&app)) == [(app.windows[0], true, false)]).then_some(())).await;
    assert_eq!(titles(&of(&app)), ["window"]);
    app.quit().await;
}

/// The list knows such an app by its name alone, and the user can turn to another one while it asks.
#[tokio::test]
async fn a_question_for_the_person_is_listed_behind_another_app_too() {
    let asks = App::open("coreautha", &["high:100,120,300,200"]).await;
    let other = App::open("Comes After", &["window:160,380,500,300"]).await;
    assert_eq!(front().map(|front| front.pid), Some(other.pid));
    let listed = of(&asks);
    let there: Vec<_> = listed.iter().map(|one| (one.process.as_str(), one.frame_rect)).collect();
    assert_eq!(there, [("coreautha", Rect { x: 100, y: 120, w: 300, h: 200 })]);
    other.quit().await;
    asks.quit().await;
}

/// The first one is on nobody's list of browsers, and came after the first look at what is open. The
/// second one does not say which app it is.
#[tokio::test]
async fn an_app_that_may_open_web_pages_keeps_its_titles_to_itself() {
    let app = App::open("Reads Files", &["window:100,120,500,400"]).await;
    let seen = |app| {
        let one = |listed: WindowInfo| (listed.title.get().clone(), listed.is_private);
        of(app).into_iter().map(one).collect::<Vec<_>>()
    };
    assert_eq!(seen(&app), [("window".to_owned(), false)]);
    let browser = App::open_browser("Opens Pages", &["window:160,180,500,400"]).await;
    let unnamed = App::open_unnamed("Says Nothing", &["window:220,240,500,400"]).await;
    let kept_to_itself = [(String::new(), true)];
    assert_eq!(seen(&browser), kept_to_itself);
    assert_eq!(seen(&unnamed), kept_to_itself);
    let window = WindowRef { hwnd: unnamed.windows[0], pid: unnamed.pid };
    assert_eq!(SCREEN.app_id(window).unwrap(), None);
    assert_eq!(seen(&app), [("window".to_owned(), false)]);
    unnamed.quit().await;
    browser.quit().await;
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
