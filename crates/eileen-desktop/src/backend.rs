//! What this computer brings to the server. The part of it that is not built yet says so.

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

    use eileen_desktop_mac::{MacGrounding, MacInput, MacSystemVolume, MacWindowControl};

    Some(with(
        Arc::new(MacGrounding::system()),
        Arc::new(MacWindowControl::system()),
        Arc::new(MacSystemVolume::system()),
        Arc::new(MacInput::system()),
        first,
    ))
}

/// Does the whole work of a program in the way that this system needs it done.
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
#[expect(clippy::unnecessary_wraps, reason = "a Mac can refuse it")]
pub(crate) fn run<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
    Ok(work())
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(crate) use eileen_desktop_mac::beside_the_screens as run;

#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
pub(crate) use unbuilt::with;

#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
mod unbuilt {
    use std::sync::Arc;

    use eileen_contracts::core_io::Verification;
    use eileen_contracts::desktop::Selector;
    use eileen_platform::{
        Automation, Deadline, ElementCandidate, ElementHandle, ElementTree, Grounding, Input,
        PlatformError, SystemVolume, TreeLimits, WindowControl,
    };
    use eileen_stdx::clock::SystemClock;
    use eileen_trace::redact::Redactor;

    use crate::server::Setup;

    /// What a server works with that has all of this and cannot look into a window yet. It counts from
    /// `first`. It knows no app that the user has made private, because nothing reads the settings yet.
    pub(crate) fn with(
        grounding: Arc<dyn Grounding>,
        control: Arc<dyn WindowControl>,
        volume: Arc<dyn SystemVolume>,
        input: Arc<dyn Input>,
        first: u32,
    ) -> Setup {
        Setup {
            grounding,
            automation: Arc::new(Unbuilt),
            control,
            volume,
            input,
            clock: Arc::new(SystemClock::new()),
            redactor: Arc::new(Redactor::new()),
            // Nothing reads the settings yet, so no app is one that the user has made private or lets
            // others control, and nobody shows what is about to be pressed.
            private_apps: Vec::new(),
            desktop_apps: Vec::new(),
            events: Arc::new(|_| {}),
            visible_intent_ms: 0,
            first,
        }
    }

    /// Stands in for the part that is not built yet.
    struct Unbuilt;

    const fn inside<T>() -> Result<T, PlatformError> {
        Err(PlatformError::Unavailable { what: "what is in a window" })
    }

    impl Automation for Unbuilt {
        fn tree(&self, _: i64, _: TreeLimits, _: Deadline) -> Result<ElementTree, PlatformError> {
            inside()
        }

        fn invoke(&self, _: &ElementHandle, _: Deadline) -> Result<Verification, PlatformError> {
            inside()
        }

        fn set_value(
            &self,
            _: &ElementHandle,
            _: &str,
            _: Deadline,
        ) -> Result<Verification, PlatformError> {
            inside()
        }

        fn find(
            &self,
            _: i64,
            _: &Selector,
            _: Deadline,
        ) -> Result<Vec<ElementCandidate>, PlatformError> {
            inside()
        }
    }
}
