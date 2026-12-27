//! Eileen's audio on macOS (BUILD.md sections 2.8 and 6.14, docs/MACOS.md sections 3 and 4): the
//! default microphone and speakers through Core Audio, and the user's word on the microphone. It
//! is the macOS counterpart of cpal and `eileen-audio-win` together. `AudioEndpoints`, the process
//! tap for echo cancellation, ducking and the global mute follow.
//!
//! # Owns
//!
//! - `Microphone` and `Speakers`: the default device, a `Stream` on it through an AUHAL unit, and a
//!   `Change` when that stream is to be opened again.
//! - `microphone_access` and `ask_for_microphone`: the state `AVFoundation` keeps, and the dialog;
//!   and `audio_processes`: who uses a microphone or plays now, and whether it serves macOS itself;
//!   `elsewhere`: whether a program that is neither Eileen nor one of those does, by which the core
//!   tells a call.
//! - The private `ffi` module: every Core Audio, Audio Toolbox and Objective-C call.
//!
//! # Does not own
//!
//! - When a stream opens, closes and opens again, the conversion to 16 kHz, or what a refusal
//!   means to the user (`eileen-audio`'s `device`); when to ask for the microphone (`eileen-cli`);
//!   which of the processes are Eileen's own, how often they are read, and what another one that
//!   captures or plays means.
//!
//! # Invariants
//!
//! - The microphone opens only once the user has allowed it, whoever opens it, so neither an open
//!   nor a retry ever brings up a dialog, and none gives the zeros macOS sends an app it refuses
//!   (`stream::tests::the_microphone_opens_only_when_the_user_allowed_it`). Only
//!   `ask_for_microphone` asks, and only a user who was never asked
//!   (`access::tests::only_the_status_that_allows_opens_the_microphone_and_only_the_first_asks`).
//! - A dropped `Stream` has closed its device and freed its callback: the unit is stopped and
//!   disposed of, not paused.
//! - A real-time callback allocates, frees, locks, waits and logs nothing. A captured buffer longer
//!   than the room made at the open is dropped (`ffi::unit::tests`).
//! - No setting of a device changes: a stream takes the rate it finds, which other apps share.
//! - Speakers never open a microphone, nor the other way round, even on one device that is both.
//! - Apple silicon only (decision D90): elsewhere the crate is empty and has no dependencies.
//! - Unsafe code only in the private `ffi` module, one operation per block (check 10).
//!
//! # Boundaries
//!
//! - Called by `eileen-audio` under its macOS target table, and by `eileen-cli`, once it is wired,
//!   for `ask_for_microphone`. By `eileen-desktop-mac`, in the desktop process, for
//!   `audio_processes` alone.
//! - May depend on `eileen-platform`, `eileen-contracts`, `eileen-stdx` and `eileen-trace`; today
//!   it needs `thiserror` alone. It links system frameworks, and no crate brings one.
//! - Must not depend on `eileen-audio`, another `-mac` crate or rmcp, nor know vendor CLI flags
//!   (section 3.1).
//! - Wire types: none.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-audio-mac` on a Mac; elsewhere it runs no test.
//! - Layers: unit tests of the rules, of the structs' layouts against the headers, of the callbacks
//!   on buffers a test makes, and of the calls that open nothing, which hold on a machine with no
//!   audio device. Streams on real devices are owner tests in `eileen-audio`
//!   (`device::coreaudio::owner_pc`).
//! - A bug here starts as an Eileen that hears nothing and says nothing, or an orange dot that
//!   stays on after a mute.
//!
//! # Traps
//!
//! - Without the user's permission macOS gives a capture stream exact zeros and no error, and an
//!   open while they are undecided brings up the dialog. Hence the gate.
//! - The permission belongs to the app macOS holds responsible: a terminal, for a build it started.
//! - AUHAL converts rates on the way out only. On the way in the client's must be the device's own.
//! - AUHAL's input callback carries no samples: it has to ask the unit to render them, into a
//!   buffer list whose byte count is exactly what the frames take.
//! - The device is the one that was the default at the open, named by its id. The unit that follows
//!   the default by itself (`kAudioUnitSubType_DefaultOutput`) plays only, and says nothing.
//! - macOS' own listeners are processes like any other, some with no identifier (`processes`).
//! - The callbacks run on the device's own real-time thread, in its audio workgroup already. A
//!   thread of Eileen's that has to keep pace with it would join that.
//!
//! # Logs and tracing
//!
//! - None: errors return to the caller as `CoreAudioError`, which names no device.
//!
//! # Do not change without a decision record
//!
//! - The gate before the microphone, and that nothing here changes a device's settings.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use std::fmt;

mod access;
#[expect(unsafe_code, reason = "the Core Audio, Audio Toolbox and Objective-C calls")]
mod ffi;
mod processes;
mod stream;

pub use access::{MicrophoneAccess, ask_for_microphone, microphone_access};
pub use processes::{AudioProcess, Elsewhere, audio_processes, elsewhere};
pub use stream::{Change, Microphone, Speakers, Stream};

/// A device's or a stream's rate and channels. Samples are interleaved `f32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Layout {
    /// Samples per second per channel.
    pub sample_rate_hz: u32,
    /// Channels per frame.
    pub channels: u32,
}

/// Why a device did not open or start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum CoreAudioError {
    /// No device of the kind is there.
    #[error("no audio device is available")]
    NoDevice,
    /// The user has not allowed the microphone.
    #[error("the microphone is not allowed: {0:?}")]
    NoAccess(MicrophoneAccess),
    /// Core Audio refused a call.
    #[error("Core Audio did not {step}: {status}")]
    Refused {
        /// What the call was for.
        step: &'static str,
        /// What it answered.
        status: Status,
    },
}

/// An `OSStatus`, shown as the headers write it: four characters where it is four, and a number
/// otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Status(pub i32);

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = self.0.to_be_bytes();
        match str::from_utf8(&text) {
            Ok(code) if text.iter().all(|byte| (b' '..=b'~').contains(byte)) => {
                write!(f, "'{code}'")
            }
            _ => write!(f, "{}", self.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CoreAudioError, Status};

    #[test]
    fn a_refusal_shows_its_status_as_the_headers_write_it() {
        // `kAudioHardwareBadDeviceError` and `kAudioUnitErr_CannotDoInCurrentContext`.
        let bad_device = i32::from_be_bytes(*b"!dev");
        for (status, shown) in [(bad_device, "'!dev'"), (-10_863, "-10863")] {
            let refused = CoreAudioError::Refused { step: "start", status: Status(status) };
            assert_eq!(refused.to_string(), format!("Core Audio did not start: {shown}"));
        }
    }
}
