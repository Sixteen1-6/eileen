//! Which apps there are, opening one for the user, and its main window.

use std::time::Duration;

use eileen_contracts::desktop::WindowRef;
use eileen_contracts::ids::Personal;
use eileen_desktop_mac::MacApps;
use eileen_platform::{AppEntry, AppKind, Apps as _, Deadline, PlatformError};

use super::app::{App, until};
use super::{front, of, windows_of};

static APPS: MacApps = MacApps::system();

/// A guard against a hang, never a measurement.
const HANG: Deadline = Deadline::after(Duration::from_secs(20));

/// As long as one look of the server's takes.
const GLANCE: Deadline = Deadline::after(Duration::from_secs(1));

/// An app as the list has it.
fn entry(app: &App) -> AppEntry {
    AppEntry {
        id: App::ID.to_owned(),
        name: "Opens".to_owned(),
        kind: AppKind::Desktop,
        path: Some(Personal::new(app.bundle.to_str().unwrap().to_owned())),
    }
}

/// Waits until a process has ended, and says what its main window is then.
async fn ended(pid: u32) -> PlatformError {
    until(|| APPS.main_window(pid, GLANCE).err()).await
}

#[test]
fn the_apps_of_this_mac_are_listed_under_what_people_call_them() {
    let apps = APPS.index().unwrap();
    for (name, id) in [
        ("Finder", "com.apple.finder"),
        ("Safari", "com.apple.Safari"),
        ("Calculator", "com.apple.calculator"),
        ("Activity Monitor", "com.apple.ActivityMonitor"),
        ("System Settings", "com.apple.systempreferences"),
        ("Settings", "com.apple.systempreferences"),
        ("Keychain Access", "com.apple.keychainaccess"),
    ] {
        let called: Vec<_> = apps.iter().filter(|app| app.name == name).collect();
        assert!(called.iter().any(|app| app.id == id), "{name}: {called:?}");
    }
    assert!(apps.iter().all(|app| app.path.is_some() && app.name.strip_suffix(".app").is_none()));
}

/// The app takes its time, and shows a picture meanwhile. Asked for once more, it comes back as it is.
#[tokio::test]
async fn an_app_is_opened_once_and_its_window_is_not_the_picture_before() {
    let mut app = App::installed("Opens", &["picture:300,200,400,300"]).await;
    let pid = APPS.launch(&entry(&app)).unwrap();
    app.comes_up(1).await;
    assert_eq!(pid, app.pid);
    assert_eq!(APPS.main_window(pid, Deadline::after(Duration::from_millis(400))), Ok(None));
    app.order("open window:100,120,500,400");
    let main = APPS.main_window(pid, HANG).unwrap().unwrap();
    app.comes_up(2).await;
    assert_eq!(main, WindowRef { hwnd: app.windows[1], pid });
    // Such a picture goes once there is a window. While one shows, macOS brings no other one back.
    app.have("close 0").await;
    windows_of(&app, 1).await;
    app.have("minimize 1").await;
    until(|| of(&app).iter().any(|window| window.is_minimized).then_some(())).await;
    let other = App::open("In Between", &["window:220,240,500,400"]).await;
    // An app that does not say which one it is goes by its place.
    let entry = entry(&app);
    let id = entry.path.as_ref().unwrap().get().clone();
    assert_eq!(APPS.launch(&AppEntry { id, ..entry }).unwrap(), pid);
    until(|| (front() == Some(main)).then_some(())).await;
    assert_eq!(APPS.main_window(pid, HANG), Ok(Some(main)));
    other.quit().await;
    app.end();
    assert!(matches!(ended(pid).await, PlatformError::NotFound { .. }));
}

/// Such a one hands over to another app, or finds that it cannot run.
#[tokio::test]
async fn an_app_that_ends_at_once_has_no_window() {
    let app = App::installed("Hands Over", &[]).await;
    app.end();
    let pid = APPS.launch(&entry(&app)).unwrap();
    assert!(matches!(ended(pid).await, PlatformError::NotFound { .. }), "{pid}");
}

/// It would come to the front and get what they type.
#[tokio::test]
async fn nothing_opens_while_macos_asks_for_the_person() {
    let mut app = App::installed("Opens", &["window:300,200,400,300"]).await;
    let asks = App::open("coreautha", &["high:100,120,300,200"]).await;
    let refused = APPS.launch(&entry(&app)).unwrap_err();
    assert!(matches!(refused, PlatformError::Refused { .. }), "{refused:?}");
    asks.quit().await;
    let pid = APPS.launch(&entry(&app)).unwrap();
    app.comes_up(1).await;
    assert_eq!(pid, app.pid);
    app.end();
    assert!(matches!(ended(pid).await, PlatformError::NotFound { .. }));
}

#[tokio::test]
async fn an_app_that_cannot_open_says_why_and_not_where_it_is() {
    let app = App::installed("Cannot Open", &[]).await;
    let mut entry = entry(&app);
    std::fs::remove_dir_all(app.bundle.join("Contents")).unwrap();
    let error = APPS.launch(&entry).unwrap_err();
    let PlatformError::Invalid { what: "app", detail } = &error else { panic!("{error:?}") };
    let place = app.bundle.parent().unwrap().to_str().unwrap();
    assert!(detail.starts_with("macOS says \"") && detail.contains("Opens"), "{detail}");
    assert!(!detail.contains(place), "{detail}");
    entry.path = None;
    assert_eq!(APPS.launch(&entry), Err(PlatformError::NotFound { what: "the app" }));
}
