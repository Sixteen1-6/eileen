//! Eileen's HUD on macOS (BUILD.md sections 2.9 and 3.4, docs/MACOS.md section 4): the `HudSurface`
//! of `eileen-platform` as two panels above every app's windows, the overlay, which lets every
//! click through, and the strip, which takes them. Core Text lays out and draws a frame's texts,
//! Core Graphics its shapes, and the system's own symbols are its icons. Each panel shows the
//! finished picture.
//!
//! # Owns
//!
//! - `MacHudSurface`: this process as an app with no icon in the Dock, the two panels, what is new
//!   about the display, when an app has it for itself, and the clicks on the strip.
//! - The engine that says how many lines a text takes and draws those very lines, and the painting
//!   of a layer. The feature `testing` gives both without a window, to the tests of `eileen-hud`.
//! - The private `ffi` module: every call into the system's frameworks.
//!
//! # Does not own
//!
//! - What a frame holds and what a click on it means (`eileen-hud`); the trait and the frame's
//!   types (`eileen-platform`).
//!
//! # Invariants
//!
//! - No panel takes the keyboard or brings Eileen to the front, whatever is clicked.
//! - A text is drawn in the lines that it was measured in
//!   (`text::tests::a_text_fits_in_the_room_the_engine_says_it_takes`), and one that does not fit
//!   its box ends in an ellipsis
//!   (`text::tests::a_text_with_more_lines_than_its_box_shows_the_first_ones_and_says_so`).
//! - A layer with a part that cannot be drawn is refused whole, since a click may agree only to
//!   what shows (`paint::tests::a_layer_with_something_that_cannot_be_drawn_is_refused_whole`).
//!   Only a live thumbnail may be missing.
//! - What a click hits is the pixel of the display that it was made at, wherever the strip is by
//!   now (`place::tests::every_pixel_of_a_window_comes_back`).
//! - Apple silicon only (decision D90): elsewhere the crate is empty and has no dependencies.
//! - Unsafe code only in the private `ffi` module, one operation per block (check 10).
//!
//! # Boundaries
//!
//! - Called by `eileen-hud` under its macOS target table: by its program, on the first thread of
//!   the process, and by its tests, to draw their samples.
//! - May depend on `eileen-platform`, `eileen-contracts`, `eileen-stdx` and `eileen-trace`; today
//!   it needs the first and the last. It links system frameworks, and no crate brings one.
//! - Must not depend on `eileen-hud` (the dependency runs the other way), another `-mac` crate or
//!   rmcp, nor know vendor CLI flags (section 3.1).
//! - Wire types: none.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-hud-mac` on a Mac; elsewhere it runs no test.
//! - Layers: unit tests of the texts with the system's real font, of the pictures pixel by pixel,
//!   and of the places on a display, on any Mac. None needs a screen. The windows need a process's
//!   first thread, which no test has, so the `desktop` tests of `eileen-hud` look at its program.
//! - A bug here starts as a HUD in someone's screen share, or a button that answers beside itself.
//!
//! # Traps
//!
//! - Core Text counts in points and in UTF-16 units, and the frame in pixels and in characters.
//! - The system's font has other shapes and distances at each size in points, so a text measured
//!   for one screen is wrong for another.
//! - A picture's origin is its lower left corner, and `AppKit` counts points from the lower left
//!   corner of the first display. The frame's pixels and an event's points count from the upper
//!   left.
//! - A window goes by whole points, so on a display with two pixels a point it can be a pixel wider
//!   than its layer on each side.
//! - The system ends a process that starts `AppKit` in a session with no screen, as over SSH.
//! - Only the thread that made the windows may touch them. Another ends its wait with an event of
//!   the HUD's own.
//! - The system tells nobody when an app begins to keep the display awake, so the HUD looks every 2
//!   seconds while its window of one point does not show, as behind an app in full-screen mode.
//! - No loop of `AppKit`'s runs here, so each entry of the surface makes the pool that what the
//!   frameworks leave behind goes into. Without one it stays until the process ends.
//!
//! # Logs and tracing
//!
//! - `hud.click_source` (`eileen_trace::names`), at debug level: the two marks that tell a press of
//!   the user's hand from a program's (docs/MACOS.md section 4), of each press on the strip.
//! - Nothing of what fails: a text that cannot be laid out is `None` to the caller, and a layer
//!   that cannot be drawn a `PlatformError`, which holds no text of the frame.
//!
//! # Do not change without a decision record
//!
//! - What makes a click the user's own, and that the panels stay out of captures.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]
#![allow(clippy::print_stderr, clippy::allow_attributes, reason = "TRIAL")]

#[expect(unsafe_code, reason = "the calls into macOS' own frameworks, which no crate brings")]
mod ffi;
mod paint;
mod place;
mod surface;
#[cfg(feature = "testing")]
pub mod testing;
mod text;

pub use self::surface::MacHudSurface;
