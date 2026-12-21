//! Eileen's audio endpoints on Windows (BUILD.md sections 2.8 and 3.4): `eileen-platform`'s
//! `AudioEndpoints` through the WASAPI endpoint APIs, with the loopback of the default render
//! endpoint as the far-end reference, the Communications category with Windows ducking opted out,
//! and MMCSS for the audio threads. cpal does the streaming itself, in `eileen-audio`. Of these
//! only the MMCSS boost of cpal's audio threads is built; the endpoints are a stub until WP4
//! builds them, and every call on them answers `PlatformError::Unavailable`.
//!
//! # Owns
//!
//! - `WinAudioEndpoints`, the Windows implementation of `AudioEndpoints`, and from WP0 phase B
//!   its `endpoints` and `watch_endpoints` through `IMMNotificationClient`.
//! - MMCSS registration for the audio threads, reverted on the registering thread:
//!   [`AudioThreadBoost`] for the threads cpal starts, and `register_audio_thread` for Eileen's
//!   own, which is still a stub.
//!
//! # Does not own
//!
//! - Streaming and echo cancellation (`eileen-audio`), the system volume
//!   (`eileen-desktop-win`'s `SystemVolume`), or the trait (`eileen-platform`).
//!
//! # Invariants
//!
//! - Windows only: the crate is `cfg(windows)` and compiles to an empty library elsewhere (the
//!   `logic-linux` CI job builds it on Linux, where it has no dependencies).
//! - Unsafe code only in a private `ffi` module, one operation per block (check 10).
//! - Endpoint names leave the process only as `Personal` (check 26's text-wrapping test; WP4
//!   acceptance 14).
//! - The stub answers `PlatformError::Unavailable` (unit test
//!   `tests::the_stub_endpoints_answer_unavailable`, run on Windows).
//!
//! # Boundaries
//!
//! - Called by `eileen-audio`, whose audio callbacks take an [`AudioThreadBoost`], and
//!   `eileen-speech` (under their Windows target tables).
//! - May depend on `eileen-platform`, `eileen-contracts`, `eileen-stdx`, `eileen-trace` and
//!   `windows`.
//! - Must not depend on `eileen-audio` or `eileen-speech` (they depend on it), another `-win`
//!   crate, `eileen-rt` or rmcp, nor know vendor CLI flags (section 3.1); nor on a native library
//!   that section 4.1 keeps for other crates, such as `ort` (check 15).
//! - Wire types: none of its own.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-audio-win`.
//! - Layers: device tests on the owner's PC under `desktop.lock`; the hosted runner has no audio
//!   device.
//! - A bug here starts as echo cancellation fed the wrong reference.
//!
//! # Traps
//!
//! - An MMCSS ticket is not `Send`: it reverts on the thread that registered. An
//!   [`AudioThreadBoost`] is, since cpal takes only callbacks that are, so it carries its thread's
//!   ID and does nothing when it drops on another.
//! - Joining MMCSS is a call to a service. cpal gives Eileen no code on its audio threads but the
//!   callbacks, so the join is made in the first one, once, and allocates nothing of its own.
//!
//! # Logs and tracing
//!
//! - None yet; WP4 names its spans from `eileen_trace::names`.
//!
//! # Do not change without a decision record
//!
//! - The ducking opt-out and the stream category Eileen captures with.

#![cfg(windows)]

#[expect(unsafe_code, reason = "joining and leaving MMCSS are Win32 calls")]
mod ffi;

use std::ptr;
use std::thread::{self, ThreadId};

use eileen_platform::{AudioEndpoints, EndpointInfo, PlatformError, StreamCategory, ThreadTicket};
use windows::Win32::Foundation::HANDLE;

/// What every stub call answers.
const NOT_BUILT: PlatformError = PlatformError::Unavailable { what: "audio endpoints" };

/// The audio endpoints of this PC. A stub.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WinAudioEndpoints;

impl AudioEndpoints for WinAudioEndpoints {
    fn default_capture(&self, _category: StreamCategory) -> Result<EndpointInfo, PlatformError> {
        Err(NOT_BUILT)
    }

    fn default_render_loopback(&self) -> Result<EndpointInfo, PlatformError> {
        Err(NOT_BUILT)
    }

    fn set_communications_ducking(&self, _opt_out: bool) -> Result<(), PlatformError> {
        Err(NOT_BUILT)
    }

    fn register_audio_thread(&self) -> Result<ThreadTicket, PlatformError> {
        Err(NOT_BUILT)
    }
}

/// An audio thread's place in MMCSS' `Pro Audio` task, so other programs' work does not delay its
/// buffers. For a thread Eileen did not start: its callback joins and keeps this, and the thread
/// leaves when it drops the callback.
#[derive(Debug)]
pub struct AudioThreadBoost {
    /// The registration's handle, as an address so the callback that holds it is `Send`.
    handle: usize,
    /// The thread that joined, the only one that can leave.
    thread: ThreadId,
}

impl AudioThreadBoost {
    /// Joins the calling thread; `None` when Windows refused, and the thread then runs on as it
    /// was.
    #[must_use]
    pub fn join() -> Option<Self> {
        let HANDLE(handle) = ffi::join_pro_audio()?;
        Some(Self { handle: handle.expose_provenance(), thread: thread::current().id() })
    }
}

impl Drop for AudioThreadBoost {
    fn drop(&mut self) {
        if self.thread == thread::current().id() {
            ffi::leave(HANDLE(ptr::with_exposed_provenance_mut(self.handle)));
        }
    }
}

#[cfg(test)]
mod tests {
    use eileen_platform::{AudioEndpoints, PlatformError};

    use super::{AudioThreadBoost, WinAudioEndpoints};

    /// What cpal asks of a callback, so of what one holds.
    const fn held_by_a_callback<T: Send + 'static>() {}

    #[test]
    fn a_thread_joins_once_or_runs_on_and_a_boost_dropped_elsewhere_does_nothing() {
        const { held_by_a_callback::<AudioThreadBoost>() };
        // A hosted runner may have no MMCSS service, so a refusal passes too.
        drop(AudioThreadBoost::join());
        let elsewhere = AudioThreadBoost::join();
        std::thread::scope(|threads| {
            threads.spawn(move || drop(elsewhere));
        });
    }

    #[test]
    fn the_stub_endpoints_answer_unavailable() {
        let unavailable = PlatformError::Unavailable { what: "audio endpoints" };
        assert_eq!(WinAudioEndpoints.default_render_loopback(), Err(unavailable), "loopback");
    }
}
