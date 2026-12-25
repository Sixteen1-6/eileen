//! Eileen's HUD renderer on macOS (draft).
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

#[expect(unsafe_code, reason = "the Core Foundation, Core Graphics, Core Text and AppKit calls")]
mod ffi;
mod paint;
mod surface;
#[cfg(feature = "testing")]
pub mod testing;
mod text;

pub use self::surface::MacHudSurface;
