//! Scenarios from real use (BUILD.md sections 3.3.14, 3.3.16 and 4.8): saving one from the
//! flight recorder, the automatic local scenarios, `check`, `bless`, `stale`, sharing with
//! generalisation and redaction, submitting through the contributor's own `gh`, and the
//! real-desktop runner. Shipped, so contributors can share from the first slice. The CLI
//! remains a stub while WP2 builds it.
//!
//! # Owns
//!
//! - `eileen scenario` ([`cli`]), every form but `replay`, which it passes to `eileen-replay`.
//! - The real-desktop runner: fixtures, steps through the test endpoint, transcript injection
//!   or `WavSource`, expectations through the replay matcher, `ci_factor` timing.
//! - The `scenario_file` fuzz entry, which checks privacy reports and typed round trips for
//!   scenario TOML and replay JSON lines.
//!
//! # Does not own
//!
//! - The scenario format and the expiry rule (`eileen-contracts::scenario`), the privacy rules
//!   (`eileen_trace::privacy`), replay (`eileen-replay`), or the fleet (`eileen-fleet`).
//!
//! # Invariants
//!
//! - `check` applies exactly the rules CI's check 18 applies, through `eileen_trace::privacy`
//!   and `eileen_contracts::scenario::status_problems` (WP2 acceptance 11).
//! - `bless` rewrites an expected trace only when every expectation still passes (WP2
//!   acceptance 11).
//! - A shared scenario holds only placeholders in its personal fields (WP2 acceptance 8: the
//!   redacted folder passes `scenarios check`).
//!
//! # Boundaries
//!
//! - Called by `eileen-cli`, `eileen-fleet` and `eileen-e2e`.
//! - May depend on `eileen-record`, `eileen-replay`, `eileen-supervisor`, `eileen-rt`,
//!   `eileen-contracts`, `eileen-stdx` and `eileen-trace`.
//! - Must not depend on `eileen-runtime`, `eileen-fleet`, `eileen-e2e`, `eileen-mcp` or rmcp, nor
//!   know vendor CLI flags (section 3.1); nor on a `-win` or `-linux` crate outside a matching
//!   target table (check 15).
//! - Wire types: scenario folders, in the contract format.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-scenarios`.
//! - Layers: save, share and submit round trips on fixtures, the `scenario_file` fuzz target,
//!   and the end-to-end smoke on `windows-latest`.
//! - A bug here starts as a shared scenario carrying a personal path, or a save that does not
//!   replay.
//!
//! # Traps
//!
//! - The machine hash comes from `fleet\machine.toml` in the user's own data directory, never a
//!   throwaway one.
//!
//! # Logs and tracing
//!
//! - None yet; WP2 declares its events in `eileen_trace::names`.
//!
//! # Do not change without a decision record
//!
//! - What `share` generalises and redacts, and the `stale` and quarantine caps.

#![forbid(unsafe_code)]

pub mod cli;
#[doc(hidden)]
pub mod fuzz_entry;
