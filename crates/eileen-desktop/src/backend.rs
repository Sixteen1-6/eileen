//! What this computer brings to the server. A part of it that is not built yet says so.

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use std::io;

use crate::server::Setup;

/// What a server on this computer works with, or `None` where nothing is built for its system yet.
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub(crate) const fn setup(_first: u32) -> Option<Setup> {
    None
}

/// What a server on this computer works with, or `None` where nothing is built for its system yet.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[expect(clippy::unnecessary_wraps, reason = "other systems have none yet")]
pub(crate) fn setup(first: u32) -> Option<Setup> {
    use std::sync::Arc;

    use eileen_desktop_mac::{
        MacApps, MacAutomation, MacGrounding, MacInput, MacSystemVolume, MacWindowControl,
    };
    use eileen_stdx::clock::SystemClock;
    use eileen_trace::redact::Redactor;

    Some(Setup {
        grounding: Arc::new(MacGrounding::system()),
        automation: Arc::new(MacAutomation::system()),
        control: Arc::new(MacWindowControl::system()),
        volume: Arc::new(MacSystemVolume::system()),
        apps: Arc::new(MacApps::system()),
        input: Arc::new(MacInput::system()),
        clock: Arc::new(SystemClock::new()),
        redactor: Arc::new(Redactor::new()),
        // Nothing reads the settings yet, so no app is one that the user has made private or lets
        // others control, and nobody shows what is about to be pressed.
        private_apps: Vec::new(),
        desktop_apps: Vec::new(),
        events: Arc::new(|_| {}),
        visible_intent_ms: 0,
        first,
    })
}

/// Does the whole work of a program in the way that this system needs it done.
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
#[expect(clippy::unnecessary_wraps, reason = "a Mac can refuse it")]
pub(crate) fn run<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
    Ok(work())
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(crate) use eileen_desktop_mac::beside_the_screens as run;
