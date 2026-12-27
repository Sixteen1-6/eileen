//! Whether somebody may be looking at the screen, and whether the user is at the Mac.

use std::env::{temp_dir, var_os};
use std::process::id;
use std::time::Duration;

use eileen_contracts::desktop::PresentationState::{self, FullScreen, Normal, Recording};
use eileen_desktop_mac::MacInput;
use eileen_platform::{Grounding as _, Input as _, PlatformError};
use eileen_stdx::clock::{Clock as _, system};
use eileen_supervisor::{ChildClass, ChildSpec, spawn};

use super::SCREEN;
use super::app::{App, ended, until};

/// Waits until it is so. On the user's own Mac somebody may film the screen meanwhile, and then nothing
/// else shows.
#[track_caller]
fn comes(wanted: PresentationState) -> impl Future<Output = ()> {
    let is_so =
        move |state| state == wanted || state == Recording && var_os("GITHUB_ACTIONS").is_none();
    until(move || is_so(SCREEN.presentation_state().unwrap()).then_some(()))
}

/// Slides stay on the display while the user looks something up beside them.
#[tokio::test]
async fn an_app_with_a_whole_display_counts_also_behind_another_one() {
    let slides = App::open("Shows Slides", &["whole:0,0,0,0"]).await;
    comes(FullScreen).await;
    let other = App::open("Looks It Up", &["window:100,120,500,400"]).await;
    assert_ne!(SCREEN.presentation_state(), Ok(Normal));
    slides.quit().await;
    comes(Normal).await;
    other.quit().await;
}

#[tokio::test]
async fn full_screen_mode_counts_also_beside_a_notch() {
    let mut app = App::open("Has A Notch", &["notch:100,120,500,400"]).await;
    comes(Normal).await;
    app.have("fill 0").await;
    comes(FullScreen).await;
    let place = super::of(&app).remove(0).frame_rect;
    assert!(place.y > 0, "it does not cover the display: {place:?}");
    // The sheet gets the typing now, and is in no mode of its own.
    app.have("ask 0").await;
    comes(FullScreen).await;
    app.quit().await;
    comes(Normal).await;
}

#[tokio::test]
async fn an_app_in_front_that_hangs_leaves_it_open() {
    let mut app = App::open("Says Nothing", &["window:100,120,500,400"]).await;
    comes(Normal).await;
    app.hang(2).await;
    let silent = SCREEN.presentation_state();
    let is_filmed = silent == Ok(Recording) && var_os("GITHUB_ACTIONS").is_none();
    let is_late = matches!(silent, Err(PlatformError::DeadlineExceeded { .. }));
    assert!(is_filmed || is_late, "{silent:?}");
    app.quit().await;
}

/// Only GitHub's Mac is filmed for it.
#[tokio::test]
async fn a_film_of_the_screen_counts_for_as_long_as_it_takes() {
    if var_os("GITHUB_ACTIONS").is_none() {
        return;
    }
    comes(Normal).await;
    let film = temp_dir().join(format!("eileen-film-{}.mov", id()));
    let line = ["-x", "-V", "60", film.to_str().unwrap()];
    let films = ChildSpec::new("screencapture", "/usr/sbin/screencapture").args(line);
    let mut films = spawn(&films.class(ChildClass::Tool)).unwrap();
    comes(Recording).await;
    // One that is killed instead can count for minutes after its end on macOS 26.
    let its_id = films.id().unwrap().to_string();
    ended(ChildSpec::new("kill", "/bin/kill").args(["-INT", &its_id])).await;
    comes(Normal).await;
    let _ended = films.wait().await;
    let _gone = std::fs::remove_file(film);
}

/// Only on GitHub's Mac is the microphone opened for it.
#[tokio::test]
async fn whoever_uses_the_microphone_counts_as_in_a_call() {
    let comes = |wanted| until(move || (SCREEN.mic_in_use_elsewhere() == Ok(wanted)).then_some(()));
    if var_os("GITHUB_ACTIONS").is_none() {
        until(|| SCREEN.mic_in_use_elsewhere().ok()).await;
        return;
    }
    let app = App::open("Has An Ear", &["window:100,120,500,400"]).await;
    comes(false).await;
    let ear = app.hold("listen");
    comes(true).await;
    ear.let_go().await;
    comes(false).await;
    app.quit().await;
}

/// Only GitHub's Mac, at which nobody sits, has a key held down for it.
#[tokio::test]
async fn the_user_is_away_from_when_they_last_touched_something() {
    let input = MacInput::system();
    let idle = || Duration::from_millis(input.user_idle_ms().unwrap().into());
    let away = |time| move || (idle() > time).then_some(());
    let _is_told = idle();
    if var_os("GITHUB_ACTIONS").is_none() {
        return;
    }
    let app = App::open("Has A Hand", &["window:100,120,500,400"]).await;
    until(away(Duration::from_millis(300))).await;
    let hand = app.hold("hold");
    until(|| (idle() == Duration::ZERO).then_some(())).await;
    ended(ChildSpec::new("sleep", "/bin/sleep").args(["0.2"])).await;
    assert_eq!(idle(), Duration::ZERO, "a key that is held makes no event");
    let from = system().mono();
    hand.let_go().await;
    let away_for = idle();
    let since = Duration::from_nanos(system().mono().0 - from.0);
    assert!(away_for <= since, "{away_for:?}, and it was let go within {since:?}");
    let program = app.hold("send");
    // What another program sends is not the user's own, and goes on all the while.
    until(away(Duration::from_millis(900))).await;
    program.let_go().await;
    app.quit().await;
}
