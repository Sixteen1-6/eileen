//! What the crate reads of the real screen, against apps that each test opens and closes there.

use eileen_contracts::desktop::{Rect, WindowInfo, WindowRef};
use eileen_desktop_mac::MacGrounding;
use eileen_platform::Grounding as _;

use app::{App, until};

mod app;

const SCREEN: MacGrounding = MacGrounding::system();

/// The windows of an app, once there are this many.
async fn windows_of(app: &App, count: usize) -> Vec<WindowInfo> {
    until(|| {
        let mut windows = SCREEN.windows(true).unwrap();
        windows.retain(|window| window.pid == app.pid);
        (windows.len() == count).then_some(windows)
    })
    .await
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

/// While nothing asks for the user's finger or password, no window says that something does: such a
/// one keeps Eileen from every other window.
#[test]
fn nothing_asks_for_the_person_on_a_mac_left_alone() {
    let listed = SCREEN.windows(true).unwrap();
    let asks = ["SecurityAgent", "coreautha", "loginwindow"];
    let asking = listed.iter().find(|window| asks.contains(&window.process.as_str()));
    assert!(asking.is_none(), "{asking:?}");
}
