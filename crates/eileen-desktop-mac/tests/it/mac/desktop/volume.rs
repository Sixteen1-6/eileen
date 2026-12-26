//! How loud the Mac is that runs the tests.

use std::env::var_os;

use eileen_desktop_mac::MacSystemVolume;
use eileen_platform::{PlatformError, SystemVolume as _, VolumeState};
use eileen_supervisor::ChildSpec;

use super::app::ended;

static VOLUME: MacSystemVolume = MacSystemVolume::system();

/// The level that macOS shows, or nothing for an output without one.
async fn shown() -> Option<u8> {
    let line = ["-e", "output volume of (get volume settings)"];
    let level = ended(ChildSpec::new("osascript", "/usr/bin/osascript").args(line)).await;
    level.trim().parse().ok()
}

/// Only GitHub's Mac is changed for it, whose output nobody hears.
#[tokio::test]
async fn the_level_is_the_one_that_macos_shows_and_stays_as_it_was_set() {
    let before = match VOLUME.get() {
        Err(PlatformError::Unavailable { .. }) => return assert_eq!(shown().await, None),
        state => state.unwrap(),
    };
    let is_it = |shown: Option<u8>| shown.is_some_and(|shown| shown.abs_diff(before.percent) < 2);
    let shows = shown().await;
    assert!(is_it(shows), "{shows:?} is shown, and it is {before:?}");
    if var_os("GITHUB_ACTIONS").is_none() {
        return;
    }
    for (percent, muted) in
        [(37, false), (37, true), (64, true), (64, false), (0, false), (100, true)]
    {
        let wanted = VolumeState { percent, muted };
        VOLUME.set(&wanted).unwrap();
        assert_eq!((VOLUME.get(), shown().await), (Ok(wanted), Some(percent)));
    }
    VOLUME.set(&before).unwrap();
    assert_eq!(VOLUME.get(), Ok(before));
}
