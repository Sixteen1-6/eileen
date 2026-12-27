//! Eileen's desktop control (BUILD.md section 2.6): the neutral MCP server behind the 18
//! `desktop_*` tools, with their per-op tiers, safety rules, grounding, element indexing,
//! self-healing selectors, DPI mapping and the insertion ladder, run as the `eileen-desktop`
//! sidecar. A lib and a binary. WP5 builds it a module at a time, and [`specs`] lists the tools
//! that are built. Until the server has its wire, the binary answers one call at a time ([`cli`]).
//!
//! # Owns
//!
//! - The tool handlers ([`server`]) and their `ToolSpec`s ([`specs`]), the target categories from
//!   `app-categories.toml` ([`categories`]), the key chords `desktop_press_keys` refuses, Eileen's
//!   own hotkeys among them ([`keys`]), typed-text redaction, the send-like word list with its
//!   localized forms ([`send_like`]), per-app grants, the per-call tier those rules set
//!   ([`tiers`]), the checks right before each input event ([`guard`]), whether closing a window
//!   could lose work ([`unsaved`]), and the host and address of a browser's page ([`address`]).
//! - Selector identity and evidence-based re-finding ([`refind`]), the outline of a window that
//!   gives its elements their indexes ([`tree`]), the reads those belong to ([`snapshots`]) and
//!   what changed since ([`recheck`]), what `desktop_wait_for` waits for ([`wait`]), what the user
//!   sees before input and the wait in which they can stop it ([`intent`]), how a job borrows the
//!   screen and the user takes it back ([`lease`]), set-of-mark drawing, which app a name means
//!   ([`app_name`]), the insertion ladder's decisions, the capture-to-screen mapping and its line
//!   ([`mapping`]), monitor ordinals and where a window goes ([`placement`]), when `Show` may bring
//!   one forward with the line Eileen says ([`show`]), the `DesktopState` cache ([`state`]), the
//!   selection ([`selection`]), and when an app that hangs is asked again ([`hangs`]).
//! - The sidecar's command line, `eileen-desktop doctor` included ([`cli`]).
//!
//! # Does not own
//!
//! - What a key chord means (`eileen_platform::chord`).
//! - The Windows backend: UI Automation, input, capture and windows (`eileen-desktop-win`), the
//!   permission gate (`eileen-core`), or MCP itself (`eileen-mcp`).
//!
//! # Invariants
//!
//! - Physical input during a lease stops synthetic input within one event (simulator invariant
//!   9; WP5 acceptance 1 on the desktop).
//! - Eileen's own hotkeys are blocked combos; typed text is redacted before any log (WP5
//!   acceptance 10 tests both). A blocked combo refuses every chord with its key and at least
//!   its modifiers, so another modifier never lowers a tier (`keys`'s tests, `key_chord`).
//! - Every text leaves the server through `eileen_contracts::desktop::sanitize`, and of a private
//!   window only its app and its place do (`server`'s tests).
//! - What could lose work, send or delete something waits for the user's yes. Nobody but them has
//!   a window come forward while they type, or any changed in a call or a presentation (the same).
//!
//! # Boundaries
//!
//! - Started by `eileen-runtime` through the supervisor; called over MCP.
//! - May depend on `eileen-mcp`, `eileen-platform`, `eileen-supervisor`, `eileen-rt`,
//!   `eileen-contracts`, `eileen-stdx` and `eileen-trace`; `eileen-desktop-win` under the
//!   Windows target table.
//! - Must not depend on `eileen-core`, `eileen-runtime`, another sidecar's crate or rmcp (only
//!   through `eileen-mcp`), nor know vendor CLI flags (section 3.1); nor on any other `-win` or
//!   `-linux` crate, or on `eileen-desktop-win` outside the Windows target table (check 15).
//! - Wire types: the `desktop` toolset's arguments and results (`eileen-contracts::tools`).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-desktop`.
//! - Layers: neutral unit tests on Linux against the platform fakes, and desktop tests in the
//!   `desktop` group under `desktop.lock`, on windows the test created.
//! - Fuzzing: `key_chord` and `address_bar` call the `fuzz_entry` functions of their names;
//!   `it::fuzz_corpus` replays their seeds in `fuzz/corpus/<target>/` on every OS.
//! - A bug here starts as a click that landed somewhere it should not have.
//!
//! # Traps
//!
//! - A browser page's category comes from its address bar's host, and from its title only when
//!   the host is on no listed site: any page can put a site's name in its title, which only
//!   makes its input stricter, and an edit left in the bar must not hide the site.
//! - A hotkey the chord grammar cannot read is not refused by chord
//!   ([`keys::KeyPolicy::unreadable`] lists it). That is safe only while the settings check
//!   reads hotkeys with the same grammar.
//!
//! # Logs and tracing
//!
//! - None yet. WP5's spans are `desktop.capture` and `desktop.action` from
//!   `eileen_trace::names`, each taking its remote parent from the call.
//!
//! # Do not change without a decision record
//!
//! - The per-op tiers and the safety rules of section 2.6.

#![forbid(unsafe_code)]

pub mod address;
pub mod app_name;
mod backend;
pub mod categories;
pub mod cli;
#[doc(hidden)]
pub mod fuzz_entry;
pub mod guard;
pub mod hangs;
pub mod intent;
pub mod keys;
pub mod lease;
pub mod mapping;
pub mod placement;
pub mod recheck;
pub mod refind;
pub mod selection;
pub mod send_like;
pub mod server;
pub mod show;
pub mod snapshots;
pub mod specs;
pub mod state;
pub mod tiers;
pub mod tree;
pub mod unsaved;
pub mod wait;
