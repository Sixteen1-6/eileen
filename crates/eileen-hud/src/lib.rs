//! Eileen's on-screen layer (BUILD.md sections 2.9 and 3.3.6): the platform-neutral layout from
//! `HudState` to a draw list, the HUD protocol, and the `eileen-hud` process that shows it in the
//! windows of `eileen-hud-win` or `eileen-hud-mac`. A lib and a binary. Built so far: the
//! protocol's reader and writer ([`protocol`]), the accessibility table ([`access`]), the draw list
//! ([`draw`]), the layout of the strip and of the overlay ([`layout`]), the pages of a long text
//! ([`pages`]), the process's logic, which reads state lines, keeps the frame to draw and turns the
//! clicks that count into input lines ([`session`]), and its loop, which runs that on the core's
//! two pipes and any [`HudSurface`](eileen_platform::hud::HudSurface) ([`process`]). The binary
//! does so on a Mac; elsewhere it says that it is not built yet and ends.
//!
//! # Owns
//!
//! - The layout, with insta snapshots of the frames that it makes at each corner, at several
//!   scales and in high contrast, and what it asks the engine that draws a text: how many lines
//!   the text takes ([`text`]).
//! - The HUD protocol's reader and writer with the `physical` flag on every input
//!   ([`protocol`]), the process's loop ([`process`]) and its command line ([`cli`]).
//! - The `hud_line` fuzz target's entry (`fuzz_entry`).
//!
//! # Does not own
//!
//! - The frame's types and the trait of the windows that draw it (`eileen_platform::hud`), the
//!   windows and what makes a click the user's own (`eileen-hud-win`, `eileen-hud-mac`), what the
//!   HUD shows (`eileen-core` assembles `HudState`), or the settings flow its controls feed.
//!
//! # Invariants
//!
//! - Only a physical click allows something: every `HudInput` carries the `physical` flag of
//!   BUILD.md section 2.9's check (WP8 acceptance 2: a synthetic click on Allow is ignored).
//! - The core holds everything the HUD shows, the first run's consent box included, but for which
//!   page of a long text that is: a click asks, and the next state answers.
//! - A click allows, answers or starts something only on a control that the user had time to see
//!   there ([`session`]), after every page of what it agrees to ([`pages`]), and what a click sends
//!   names what it asks for, never a flip.
//! - While the bypass mode is on, its bar shows, also while everything else hides, and one click
//!   that need not be physical ends it (section 2.20).
//! - Every clickable `HudInput` has a grammar phrase or a hotkey ([`access::reach`]); a test fails
//!   on any gap beyond the four that docs/wp/WP8-hud.md names (WP8 acceptance 9).
//! - The window is excluded from capture (WP8 acceptance 2: a `desktop_screenshot` lacks it).
//! - An accepted protocol line is at most `MAX_LINE_BYTES` without its ending, one line, valid
//!   JSON throughout, with the line's `v` at 1 (the state's own `v` is not read), and a state
//!   carries at most 8 jobs and 3 suggestions. Anything else is refused whole, and a refusal
//!   names the rule, never the line's text.
//!
//! # Boundaries
//!
//! - Started by `eileen-runtime` through the supervisor; fed over the HUD pipe.
//! - May depend on `eileen-rt`, `eileen-contracts`, `eileen-platform`, `eileen-stdx` and
//!   `eileen-trace`; `eileen-hud-win` under the Windows target table and `eileen-hud-mac` under the
//!   macOS one.
//! - Must not depend on `eileen-core` or `eileen-runtime` (it is fed over the pipe) or rmcp, nor
//!   know vendor CLI flags (section 3.1); nor on any other `-win`, `-mac` or `-linux` crate, or on
//!   those two outside their target tables (check 15).
//! - Wire types: `HudStateLine`, `HudInputLine` and `HudTookLine` (`eileen-contracts::hud`).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-hud`. On a Mac, the example `demo` shows the HUD.
//! - Layers: protocol unit tests and the `hud_line` corpus replay (`it::fuzz_corpus`) on every OS,
//!   draw-list snapshots on Linux, the accessibility test, the `hud_line` fuzz target, and on a Mac
//!   frames of every kind drawn by its renderer (`layout::tests::mac`) and the program looked at by
//!   others (`it::mac::desktop`).
//! - A bug here starts as a draw-list snapshot diff nobody meant.
//!
//! # Traps
//!
//! - The HUD hides while an app has the display for itself, all but the bypass mode's bar; a test
//!   of that must set that state.
//! - The `desktop` tests take the Mac's screen for some seconds: an app of their own covers it, and
//!   a script moves the pointer onto the HUD and clicks.
//!
//! # Logs and tracing
//!
//! - `hud.state_refused`, `hud.undrawn`, `hud.click_lost` and `hud.pipe_broken`
//!   (`eileen_trace::names`): what kept the HUD from showing a state or handing on a click. None
//!   of them holds what a state says.
//!
//! # Do not change without a decision record
//!
//! - The HUD protocol's lines and the `physical` flag.

#![forbid(unsafe_code)]

pub mod access;
pub mod cli;
pub mod draw;
#[doc(hidden)]
pub mod fuzz_entry;
pub mod layout;
pub mod pages;
pub mod process;
pub mod protocol;
pub mod session;
pub mod text;
