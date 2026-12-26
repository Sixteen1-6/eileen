//! What this computer brings to the server. The part of it that is not built yet says so.

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use std::io;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::sync::Arc;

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
    Some(with(Arc::new(eileen_desktop_mac::MacGrounding::system()), first))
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
    use eileen_contracts::desktop::{Rect, Selector};
    use eileen_platform::{
        Automation, Deadline, ElementCandidate, ElementHandle, ElementTree, ForegroundGuard,
        ForegroundOutcome, Grounding, Input, InputEvent, PlatformError, RestoreToken, SendOutcome,
        SystemVolume, TreeLimits, VolumeState, WindowControl, WindowPlacement,
    };
    use eileen_stdx::clock::SystemClock;
    use eileen_trace::redact::Redactor;

    use crate::server::Setup;

    /// What a server works with that knows the screen from `grounding` and has nothing else yet. It
    /// counts from `first`. It knows no app that the user has made private, because nothing reads the
    /// settings yet.
    pub(crate) fn with(grounding: Arc<dyn Grounding>, first: u32) -> Setup {
        Setup {
            grounding,
            automation: Arc::new(Unbuilt),
            control: Arc::new(Unbuilt),
            volume: Arc::new(Unbuilt),
            input: Arc::new(Unbuilt),
            clock: Arc::new(SystemClock::new()),
            redactor: Arc::new(Redactor::new()),
            private_apps: Vec::new(),
            first,
        }
    }

    /// Stands in for each part that is not built yet.
    struct Unbuilt;

    const fn inside<T>() -> Result<T, PlatformError> {
        Err(PlatformError::Unavailable { what: "what is in a window" })
    }

    const fn change<T>() -> Result<T, PlatformError> {
        Err(PlatformError::Unavailable { what: "changing a window" })
    }

    const fn volume<T>() -> Result<T, PlatformError> {
        Err(PlatformError::Unavailable { what: "the computer's volume" })
    }

    const fn input<T>() -> Result<T, PlatformError> {
        Err(PlatformError::Unavailable { what: "the keyboard and the mouse" })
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

    impl WindowControl for Unbuilt {
        fn placement(&self, _: i64, _: Deadline) -> Result<WindowPlacement, PlatformError> {
            change()
        }

        fn focus(&self, _: i64, _: Deadline) -> Result<bool, PlatformError> {
            change()
        }

        fn minimize(&self, _: i64, _: Deadline) -> Result<WindowPlacement, PlatformError> {
            change()
        }

        fn maximize(&self, _: i64, _: Deadline) -> Result<WindowPlacement, PlatformError> {
            change()
        }

        fn restore(&self, _: i64, _: Deadline) -> Result<WindowPlacement, PlatformError> {
            change()
        }

        fn place(&self, _: i64, _: Rect, _: Deadline) -> Result<WindowPlacement, PlatformError> {
            change()
        }

        fn close(&self, _: i64, _: Deadline) -> Result<bool, PlatformError> {
            change()
        }
    }

    impl SystemVolume for Unbuilt {
        fn get(&self) -> Result<VolumeState, PlatformError> {
            volume()
        }

        fn set(&self, _: &VolumeState) -> Result<(), PlatformError> {
            volume()
        }
    }

    impl Input for Unbuilt {
        fn user_idle_ms(&self) -> Result<u32, PlatformError> {
            input()
        }

        fn take_foreground(&self, _: i64) -> Result<ForegroundOutcome, PlatformError> {
            input()
        }

        fn send(
            &self,
            _: i64,
            _: &[InputEvent],
            _: ForegroundGuard,
        ) -> Result<SendOutcome, PlatformError> {
            input()
        }

        fn restore(&self, _: RestoreToken, _: bool) -> Result<(), PlatformError> {
            input()
        }
    }
}
