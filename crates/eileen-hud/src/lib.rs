//! Eileen's on-screen layer (BUILD.md sections 2.9 and 3.3.6): the platform-neutral layout from
//! `HudState` to a draw list (the mic, the conversation ring, the heard line, jobs, approvals,
//! panels, suggestions, the first run, the machine panel), the HUD protocol, and the `eileen-hud`
//! process that drives `eileen-hud-win`. A lib and a binary. Built so far: the protocol's reader
//! and writer ([`protocol`]), the accessibility table ([`access`]), the draw list ([`draw`]) and
//! the layout's strip (mic and conversation ring, the bypass mode's bar, the first run, approvals,
//! lease, queued jobs, every panel, Back and "Save a test", heard line, live thumbnail) and overlay
//! (indicators, machine chip, the input lock, what Eileen says, jobs, suggestions, the intent
//! outline) ([`layout`]). The process's logic ([`session`]) reads state lines, keeps the frame to
//! draw and the page of a long text that shows ([`pages`]), and turns the clicks that count into
//! input lines, and its loop ([`process`]) runs that on the core's two pipes and any
//! [`HudSurface`](eileen_platform::hud::HudSurface); no system has one yet, as the binary says.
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
//!   windows, Raw Input and DWM thumbnails (`eileen-hud-win`), what the HUD shows (`eileen-core`
//!   assembles `HudState`), or the settings flow its controls feed.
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
//!   `eileen-trace`; `eileen-hud-win` under the Windows target table.
//! - Must not depend on `eileen-core` or `eileen-runtime` (it is fed over the pipe) or rmcp, nor
//!   know vendor CLI flags (section 3.1); nor on any other `-win` or `-linux` crate, or on
//!   `eileen-hud-win` outside the Windows target table (check 15).
//! - Wire types: `HudStateLine` and `HudInputLine` (`eileen-contracts::hud`).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-hud`.
//! - Layers: protocol unit tests and the `hud_line` corpus replay (`it::fuzz_corpus`) on every OS,
//!   draw-list snapshots on Linux, on a Mac frames of every kind drawn by its renderer
//!   (`layout::tests::mac`), the accessibility test, the `hud_line` fuzz target, and desktop tests
//!   of the overlay on the owner's PC.
//! - A bug here starts as a draw-list snapshot diff nobody meant.
//!
//! # Traps
//!
//! - The HUD hides in presentation and full-screen states, all but the bypass mode's bar; a test of
//!   it must set that state.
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
