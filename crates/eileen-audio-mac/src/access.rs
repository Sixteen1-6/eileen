//! Whether the user lets Eileen use the microphone, and the one place that asks.

use crate::ffi;

/// Whether the user lets Eileen use the microphone (`AVAuthorizationStatus`). macOS decides it for
/// the app it holds responsible: Eileen's own bundle, or the terminal a build was started from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MicrophoneAccess {
    /// The user has not been asked yet, so a stream opened now would ask.
    Undecided,
    /// Something other than the user keeps it from them, such as a managed Mac's profile.
    Restricted,
    /// The user refused it. Only System Settings changes that.
    Denied,
    /// The user allowed it.
    Allowed,
}

impl MicrophoneAccess {
    /// What a status says. Anything but the one that allows keeps the microphone closed, a status
    /// macOS adds later too.
    const fn of(status: Option<isize>) -> Self {
        match status {
            Some(0) => Self::Undecided,
            Some(1) => Self::Restricted,
            Some(3) => Self::Allowed,
            _ => Self::Denied,
        }
    }
}

/// Reads whether Eileen may use the microphone. It never asks the user, so anything may call it.
#[must_use]
pub fn microphone_access() -> MicrophoneAccess {
    MicrophoneAccess::of(ffi::microphone_status())
}

/// Has macOS ask the user for the microphone, if they were never asked, and says what the state
/// was. It returns at once: [`microphone_access`] gives the answer once there is one, and a
/// microphone that is wanted meanwhile opens within 4 s of it.
///
/// Only for when the user turns listening on: a background start, a worker's request and
/// `eileen doctor` never bring up a dialog (docs/MACOS.md section 3). The app macOS holds
/// responsible needs `NSMicrophoneUsageDescription` in its `Info.plist`, since macOS ends one that
/// asks without it.
#[must_use = "only the first call can ask; a refusal is for the user to hear about"]
pub fn ask_for_microphone() -> MicrophoneAccess {
    let access = microphone_access();
    if asks(access) {
        ffi::request_microphone();
    }
    access
}

/// Only a user who was not asked yet is.
const fn asks(access: MicrophoneAccess) -> bool {
    matches!(access, MicrophoneAccess::Undecided)
}

#[cfg(test)]
mod tests {
    use super::MicrophoneAccess::{Allowed, Denied, Restricted, Undecided};
    use super::{MicrophoneAccess, asks};

    #[test]
    fn only_the_status_that_allows_opens_the_microphone_and_only_the_first_asks() {
        let read = [Some(0), Some(1), Some(2), Some(3), Some(4), Some(-1), None];
        let access = read.map(MicrophoneAccess::of);
        assert_eq!(access, [Undecided, Restricted, Denied, Allowed, Denied, Denied, Denied]);
        assert_eq!(access.map(asks), [true, false, false, false, false, false, false]);
    }
}
