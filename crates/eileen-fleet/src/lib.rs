//! Eileen's test fleet runner (BUILD.md section 4.8). [`safety`] handles one-time consent,
//! nightly scheduling and the rules for attended and armed runs. The command, scenario
//! execution, `FleetResult` lines and submission to the `devhub` branch are still to come.
//!
//! # Owns
//!
//! - The fleet runner and its safety rules: a throwaway data directory, owned fixtures, call and
//!   full-screen refusal, abort on physical input, tier 2 auto-denied with voice approval off.
//! - `eileen test --fleet` ([`cli`]) and the `fleet_result` fuzz target's entry (`fuzz_entry`).
//!
//! # Does not own
//!
//! - Replaying a scenario (`eileen-replay`), the scenarios (`eileen-scenarios`), the result
//!   format (`eileen-contracts::fleet`), or result validation and ingest (`eileen-e2e`).
//!
//! # Invariants
//!
//! - The machine hash comes from `fleet\machine.toml` in the user's own data directory, never a
//!   run's throwaway one (WP9 acceptance 4 tests it).
//! - An armed run starts only after 30 idle minutes and holds power until the scenario stops.
//!   The runner cancels on physical input before asking the shell to lock the workstation.
//!   Installing a nightly task needs its own yes. The [`safety`] tests check these rules.
//! - The command runs nothing yet. `eileen test --fleet` says it is not built yet (`eileen-cli`'s
//!   `it::commands::every_command_of_section_3_5_says_not_built_yet`).
//!
//! # Boundaries
//!
//! - Called by `eileen-cli` and `eileen-e2e`.
//! - May depend on `eileen-scenarios`, `eileen-replay`, `eileen-record`, `eileen-supervisor`,
//!   `eileen-rt`, `eileen-contracts`, `eileen-stdx` and `eileen-trace`.
//! - Must not depend on `eileen-e2e` (development only), `eileen-runtime`, `eileen-mcp` or rmcp,
//!   nor know vendor CLI flags (section 3.1); nor on a `-win` or `-linux` crate outside a
//!   matching target table (check 15).
//! - Wire types: `FleetResult` lines (`eileen-contracts::fleet`).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-fleet`.
//! - Unit tests for consent, scheduling and desktop safety use a fake contributor and desktop.
//!   Result line tests and the `fleet_result` fuzz target follow with the parser.
//! - A bug here starts as a result line with a personal value, or a run that touched a window it
//!   did not create.
//!
//! # Traps
//!
//! - `--submit` opens the pull request from the contributor's own account through their `gh`;
//!   the runner holds no token.
//!
//! # Logs and tracing
//!
//! - None yet; WP9 declares its events in `eileen_trace::names`.
//!
//! # Do not change without a decision record
//!
//! - What a result line may hold, and the armed run's safety rules.

#![forbid(unsafe_code)]

pub mod cli;
#[doc(hidden)]
pub mod fuzz_entry;
pub mod safety;
