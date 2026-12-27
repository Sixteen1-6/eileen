//! The calls into macOS' frameworks: the audio devices' properties (`hal`), the processes that use
//! them (`processes`), the AUHAL units their audio runs through (`unit`), and the microphone's
//! access state and texts (`objc`). Each becomes a safe function that answers [`CoreAudioError`].

mod hal;
mod objc;
mod processes;
mod unit;

pub(crate) use hal::{Listening, Way, capture_delay, default_device, is_alive, layout};
pub(crate) use objc::{microphone_status, request_microphone};
pub(crate) use processes::processes;
pub(crate) use unit::{Heard, Played, Unit};

use crate::{CoreAudioError, Status};

/// A four-character code, as the frameworks' headers spell them.
const fn code(text: [u8; 4]) -> u32 {
    u32::from_be_bytes(text)
}

/// The size of a C value, whose every type here is a few dozen bytes long.
fn size_of_c<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}

/// What a call that answers an `OSStatus` said, `step` being what it was for.
const fn check(status: i32, step: &'static str) -> Result<(), CoreAudioError> {
    match status {
        0 => Ok(()),
        status => Err(CoreAudioError::Refused { step, status: Status(status) }),
    }
}
