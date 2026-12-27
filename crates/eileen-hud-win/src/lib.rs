//! Eileen's HUD renderer on Windows (BUILD.md sections 2.9 and 3.4): `eileen-platform`'s
//! `HudSurface` as the overlay and the strip, with Raw Input on the strip so only physical clicks
//! count, `WDA_EXCLUDEFROMCAPTURE`, per-monitor DPI, the DWM live thumbnail and `WM_DROPFILES`
//! for voice clips. A stub until WP8 builds it, after its renderer probe: there is no surface, and
//! asking for one answers `PlatformError::Unavailable`.
//!
//! # Owns
//!
//! - `WinHudSurface`, the Windows implementation of `HudSurface`.
//! - The renderer WP8's probe picks (`DirectWrite` into `Direct2D` on a `DirectComposition`
//!   surface, or the colour-keyed GDI fallback).
//!
//! # Does not own
//!
//! - The layout and the HUD protocol (`eileen-hud`), what the HUD shows (`eileen-core`), or the
//!   trait (`eileen-platform`).
//!
//! # Invariants
//!
//! - Windows only: the crate is `cfg(windows)` and compiles to an empty library elsewhere (the
//!   `logic-linux` CI job builds it on Linux, where it has no dependencies).
//! - Unsafe code only in a private `ffi` module, one operation per block (check 10).
//! - The Raw Input module forwards only a "came from a device" flag, never a key code or a
//!   pointer position (check 25).
//! - The stub makes no surface (unit test `tests::there_is_no_surface_yet`, run on Windows).
//!
//! # Boundaries
//!
//! - Called by `eileen-hud` (under its Windows target table), on the HUD's own thread.
//! - May depend on `eileen-platform`, `eileen-contracts`, `eileen-stdx` and `eileen-trace`.
//! - Must not depend on `eileen-hud` (the dependency runs the other way), another `-win` crate,
//!   `eileen-rt` or rmcp, nor know vendor CLI flags (section 3.1); nor on a native library that
//!   section 4.1 keeps for other crates, such as `cpal` or `ort` (check 15).
//! - Wire types: none of its own.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-hud-win`.
//! - Layers: desktop tests of the overlay in the `desktop` group, and idle cost through
//!   `cargo xtask measure-idle`.
//! - A bug here starts as the HUD showing in a screen share, or a click that was not physical
//!   being taken.
//!
//! # Traps
//!
//! - `HudSurface` is not `Send`: the surface lives on the HUD's thread.
//!
//! # Logs and tracing
//!
//! - None yet; WP8 names its events from `eileen_trace::names`.
//!
//! # Do not change without a decision record
//!
//! - Capture exclusion and the physical-click rule.

#![cfg(windows)]

use std::rc::Rc;
use std::time::Duration;

use eileen_platform::PlatformError;
use eileen_platform::hud::{Frame, HudEvent, HudSurface, HudWaker, Screen, TextMeasure};

/// The overlay and the strip. A stub, so there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinHudSurface {}

impl WinHudSurface {
    /// The two windows on the primary monitor, showing nothing yet.
    ///
    /// # Errors
    ///
    /// [`PlatformError::Unavailable`] until WP8 builds them.
    pub const fn new() -> Result<Self, PlatformError> {
        Err(PlatformError::Unavailable { what: "the HUD overlay" })
    }
}

impl HudSurface for WinHudSurface {
    fn text(&self) -> Rc<dyn TextMeasure> {
        match *self {}
    }

    fn screen(&self) -> Screen {
        match *self {}
    }

    fn full_screen(&self) -> bool {
        match *self {}
    }

    fn double_click(&self) -> Duration {
        match *self {}
    }

    fn draw(&mut self, _frame: &Frame) -> Result<(), PlatformError> {
        match *self {}
    }

    fn hide(&mut self) -> Result<(), PlatformError> {
        match *self {}
    }

    fn wait(&mut self, _timeout: Option<Duration>) -> Result<HudEvent, PlatformError> {
        match *self {}
    }

    fn waker(&self) -> HudWaker {
        match *self {}
    }
}

#[cfg(test)]
mod tests {
    use eileen_platform::PlatformError;

    use super::WinHudSurface;

    #[test]
    fn there_is_no_surface_yet() {
        let unavailable = PlatformError::Unavailable { what: "the HUD overlay" };
        assert_eq!(WinHudSurface::new(), Err(unavailable));
    }
}
