//! How loud the Mac is that runs the tests.

use std::env::var_os;

use eileen_desktop_mac::MacSystemVolume;
use eileen_platform::{PlatformError, SystemVolume as _, VolumeState};

static VOLUME: MacSystemVolume = MacSystemVolume::system();

/// Only GitHub's Mac is changed for it, whose output nobody hears.
#[test]
fn a_level_and_a_mute_are_as_they_were_set() {
    let before = match VOLUME.get() {
        Err(PlatformError::Unavailable { .. }) => return,
        state => state.unwrap(),
    };
    assert!(before.percent <= 100);
    if var_os("CI").is_none() {
        return;
    }
    for (percent, muted) in
        [(37, false), (37, true), (64, true), (64, false), (0, false), (100, true)]
    {
        let wanted = VolumeState { percent, muted };
        VOLUME.set(&wanted).unwrap();
        assert_eq!(VOLUME.get(), Ok(wanted));
    }
    VOLUME.set(&before).unwrap();
    assert_eq!(VOLUME.get(), Ok(before));
}
