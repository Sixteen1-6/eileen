//! Eileen's HUD on macOS (BUILD.md sections 2.9 and 3.4, docs/MACOS.md section 4): the
//! `HudSurface` of `eileen-platform` as two panels above every app's windows, the overlay, which
//! lets every click through, and the strip, which takes them. Core Text lays out and draws a
//! frame's texts, Core Graphics its shapes, and the system's own symbols are its icons. Each panel
//! shows the finished picture.
//!
//! # Owns
//!
//! - `MacHudSurface`: this process as an app with no icon in the Dock, the two panels, what is new
//!   about the display and the app in front, and the clicks on the strip.
//! - The engine that says how many lines a text takes and draws those very lines, and the painting
//!   of a frame. The feature `testing` gives both without a window, to the tests of `eileen-hud`.
//! - The private `ffi` module: every call into the system's frameworks.
//!
//! # Does not own
//!
//! - What a frame holds, what a click on it means, and whether the HUD hides while an app has the
//!   screen for itself (`eileen-hud`); the trait and the frame's types (`eileen-platform`).
//!
//! # Invariants
//!
//! - No panel takes the keyboard or brings Eileen to the front, whatever is clicked.
//! - A text is drawn in the lines that it was measured in
//!   (`text::tests::a_text_fits_in_the_room_the_engine_says_it_takes`), and one that does not fit
//!   its box ends in an ellipsis (`a_text_with_more_lines_than_its_box_shows_the_first_ones_and_says_so`).
//! - A layer with a part that cannot be drawn is refused whole, since a click may agree only to
//!   what shows (`paint::tests::a_layer_with_something_that_cannot_be_drawn_is_refused_whole`).
//! - What a click hits is the pixel that shows there
//!   (`surface::tests::every_pixel_of_a_window_comes_back`).
//! - Apple silicon only (decision D90): elsewhere the crate is empty and has no dependencies.
//! - Unsafe code only in the private `ffi` module, one operation per block (check 10).
//!
//! # Boundaries
//!
//! - Called by `eileen-hud` under its macOS target table, on the first thread of the process.
//! - May depend on `eileen-platform`, `eileen-contracts`, `eileen-stdx` and `eileen-trace`; today
//!   it needs the first alone. It links system frameworks, and no crate brings one.
//! - Must not depend on `eileen-hud` (the dependency runs the other way), another `-mac` crate or
//!   rmcp, nor know vendor CLI flags (section 3.1).
//! - Wire types: none.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-hud-mac` on a Mac; elsewhere it runs no test.
//! - Layers: unit tests of the texts, the pictures and the places on a display, none of which needs
//!   a screen. The windows themselves are tested through the program, in the `desktop` tests of
//!   `eileen-hud`, which look at them from other programs.
//! - A bug here starts as a HUD in someone's screen share, or a button that answers beside itself.
//!
//! # Traps
//!
//! - `AppKit` counts points from the lower left corner of the first display, and the frame pixels
//!   from its upper left one.
//! - A window goes by whole points, and a click beside the last pixel of one is still on it.
//! - The system ends a process that starts `AppKit` in a session with no screen, as over SSH.
//! - The run loop's own thread is the only one that may touch a window. Another ends its wait with
//!   an event of the HUD's own.
//!
//! # Logs and tracing
//!
//! - None: errors return to the caller as `PlatformError`, which holds no text of the frame.
//!
//! # Do not change without a decision record
//!
//! - What makes a click the user's own, and that the panels stay out of captures.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

#[expect(unsafe_code, reason = "the calls into macOS' own frameworks, which no crate brings")]
mod ffi;
mod paint;
mod surface;
#[cfg(feature = "testing")]
pub mod testing;
mod text;

pub use self::surface::MacHudSurface;
