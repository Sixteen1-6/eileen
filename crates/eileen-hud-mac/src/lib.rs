//! Eileen's HUD on macOS (BUILD.md sections 2.9 and 3.4, docs/MACOS.md section 4). Built so far is
//! the engine that lays out a frame's texts, on Core Text. The painting of a frame and the two
//! windows that show it follow, and with them the `HudSurface` of `eileen-platform`.
//!
//! # Owns
//!
//! - The text engine: `eileen-platform`'s `TextMeasure` with the system's own font, and the lines
//!   of a text, where each goes in the text's box.
//! - The private `ffi` module: every call into the system's frameworks.
//!
//! # Does not own
//!
//! - What a frame holds and how its texts look (`eileen-hud`); the trait and the frame's types
//!   (`eileen-platform`).
//!
//! # Invariants
//!
//! - A text is drawn in the lines that it was measured in
//!   (`text::tests::a_text_fits_in_the_room_the_engine_says_it_takes`), and one that does not fit
//!   its box ends in an ellipsis
//!   (`text::tests::a_text_with_more_lines_than_its_box_shows_the_first_ones_and_says_so`).
//! - Apple silicon only (decision D90): elsewhere the crate is empty and has no dependencies.
//! - Unsafe code only in the private `ffi` module, one operation per block (check 10).
//!
//! # Boundaries
//!
//! - `eileen-hud` calls it under its macOS target table once there are windows. Nothing does yet.
//! - May depend on `eileen-platform`, `eileen-contracts`, `eileen-stdx` and `eileen-trace`; today
//!   it needs the first alone. It links system frameworks, and no crate brings one.
//! - Must not depend on `eileen-hud` (the dependency runs the other way), another `-mac` crate or
//!   rmcp, nor know vendor CLI flags (section 3.1).
//! - Wire types: none.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-hud-mac` on a Mac; elsewhere it runs no test.
//! - Layers: unit tests of the texts with the system's real font, on any Mac. None needs a screen.
//! - A bug here starts as a question whose last line is cut off beside its Allow button.
//!
//! # Traps
//!
//! - Core Text counts in points and in UTF-16 units, and the frame in pixels and in characters.
//! - The system's font has other shapes and distances at each size in points, so a text measured
//!   for one screen is wrong for another.
//!
//! # Logs and tracing
//!
//! - None: a text that cannot be laid out is `None` to the caller.
//!
//! # Do not change without a decision record
//!
//! - Nothing here has a decision of its own.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

#[expect(unsafe_code, reason = "the calls into macOS' own frameworks, which no crate brings")]
mod ffi;
#[cfg_attr(not(test), expect(dead_code, reason = "the painting that draws the texts comes next"))]
mod text;
