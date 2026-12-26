//! The deterministic simulator (BUILD.md section 4.7): a `World` of simulated parts around the
//! real core, inputs drawn from an `arbitrary::Unstructured` buffer, and invariants checked
//! after every step. Development only. WP0's `wp0/xtask` built this skeleton; WP1 owns it from
//! phase A's merge and grows it to every part, every fault and every invariant.
//!
//! # Owns
//!
//! - [`World`], the TOML [`Profile`]s with their schema, seeded and byte-driven runs, the
//!   fixed-column step log, `--doublecheck`, `SimRegression` replay, the invariants, the
//!   exhaustive enumeration of turn-taking over `eileen_core::turn::Turns` ([`exhaustive`]), and
//!   handoffs to screen drivers over `eileen_core::handoff::Handoffs` ([`handoff`]).
//! - The parts that answer the core ([`parts`]): the speech process, and the HUD's in a run with
//!   one, with their lives (a load, `Ready`, a heartbeat a second, and the hangs, crashes, slow
//!   loads and loads that never finish a test or a fault injects), the playback device in 10 ms
//!   callbacks, a scripted brain ([`BrainReply`]) with one process per slot, each with its own
//!   instance number, at the profile's pace, that can stall, fail, say nothing, crash and not
//!   start, and whose calls to the model can get no answer ([`parts::Outage`]), and scripted
//!   worker sessions that can crash or run slow; the PC ([`pc`]): available memory, commit
//!   headroom and paging read into `Input::Memory` every 5 s, `MachineEvent::Load`'s CPU load,
//!   power and build slot, and a heavy app that grows and closes; and [`SimResolver`], the
//!   scripted intent resolver beside its own settings validator.
//! - The world's fault points ([`faults`]), switched per run through `eileen_stdx::buggify`,
//!   each fire recorded with its step, and fired exactly from those records in a replay; one
//!   restarts the core from its snapshot, with its children gone.
//! - The profiles `default`, `barge-in-heavy`, `many-jobs`, `flaky-sidecars`, `media-playing`,
//!   `low-memory`, `room-talk` and `flaky-hud` (`heavy-app` and `roomy` follow with the machine's
//!   facts).
//! - Outside agents (section 2.19) on a bench of their own: every state of a few scenes, and
//!   seeded runs over years ([`guest`]). They join the world once the core serves them.
//! - The `eileen-sim` binary ([`cli`]) and the `sim` fuzz target's entry (`fuzz_entry`).
//!
//! # Does not own
//!
//! - The core's decisions (`eileen-core`), the recording formats (`eileen-record`), replay
//!   (`eileen-replay`), or the `cargo xtask sim` command line (`xtask`).
//!
//! # Invariants
//!
//! - One seed gives one trace, run after run (`--doublecheck` on every pull request seed of
//!   every profile, WP0 acceptance 7; test
//!   `run::tests::one_seed_gives_one_hash_and_two_seeds_two`). Pinning one trace across OSes
//!   waits for WP1's core, whose changes would move any pinned hash.
//! - A replay fires exactly the faults its regression records, at their steps, and a world a
//!   test builds fires none (`faults::tests::*`,
//!   `run::tests::a_run_with_faults_replays_with_exactly_its_fault_records`).
//! - Every world run uses the large stack of [`run::SIM_STACK_BYTES`] ([`run::on_sim_thread`]).
//! - Virtual time stops at the millisecond a timer, a part's answer or a memory reading is due,
//!   between the device's callbacks too, so a deadline such as invariant 2's 600 ms is never
//!   missed by a callback's grain
//!   (`world::tests::a_timer_between_callbacks_fires_at_its_own_millisecond`).
//! - Each invariant can fail: a hand-built violating trace per rule (`invariants::tests`);
//!   WP1 acceptance 1 extends this to every invariant of section 4.7.
//!
//! # Boundaries
//!
//! - Called by `xtask` (`cargo xtask sim` runs the binary) and the fuzz target `sim`; no shipped
//!   crate depends on it (development only: section 3.1's table and `process = "tests"` in its
//!   metadata; no repository check enforces it yet).
//! - May depend on `eileen-core`, `eileen-record`, `eileen-replay`, `eileen-intent`,
//!   `eileen-dictation`, `eileen-skills`, `eileen-contracts`, `eileen-stdx` and
//!   `eileen-trace`; not on `eileen-config`, so it carries its own settings validator, and
//!   until WP7's resolver it scripts its own (`eileen-intent` is not a dependency today).
//! - Must not depend on `eileen-runtime`, `eileen-harness` or `eileen-supervisor`, which its
//!   `World` simulates, or on rmcp, nor know vendor CLI flags (section 3.1); nor on a `-win` or
//!   `-linux` crate (check 15).
//! - Wire types: `SimRegression` and `InputRecord` (contract types).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask sim` (the pull request seed set, [`run::PR_SEEDS`], with
//!   every profile; `--profile <name>` for one).
//! - Layers: unit tests per module, one test per pull request seed and profile (`it::pr_seeds`),
//!   every stored regression (`it::regressions`), the fuzz corpus (`it::fuzz_corpus`), the PC,
//!   fault points and stalling brain through the real core (`it::world`), slice S1's flows, the
//!   speech process's life among them (`it::slice`), the HUD's process (`it::hud`), many jobs,
//!   invariant 4's deadline and a core restart (`it::jobs`), barge-in's timing and heard prefix,
//!   and invariants 2, 3 and 9 in the world's own check (`it::barge_in`), and
//!   `it::turn::exhaustive` to depth 6, or to the depth in `EILEEN_EXHAUSTIVE_DEPTH` (12 nightly);
//!   invariant 17 over handoffs (`it::handoff`, `it::pr_seeds::handoffs`), and invariant 18 over
//!   outside agents (`it::guest`, `it::pr_seeds::guests`).
//! - A bug here starts as a seed that fails only on one OS.
//!
//! # Traps
//!
//! - The core and the generator take separate random streams from the seed, so a replay,
//!   which mints no IDs, hands the core the numbers the run did. The input buffer takes a
//!   third and the parts' pace a fourth, so a new draw in one never moves the others.
//! - A world fault site is reached only inside a step, so the `seq` its record names is the
//!   same in the run and in the replay; a site reached between steps would not replay.
//! - A fault site is named where it is written (`buggify!("store.write")`), never by file and
//!   line, so a `SimRegression` written on one OS replays on the other.
//! - Hash with [`hash::TraceHash`], never std's `DefaultHasher`, whose algorithm may change.
//! - A playback report the device did not make (a drain it never reached) breaks invariant 3
//!   by construction, so the generator injects only the faults the device cannot contradict,
//!   its loss and a device change; the device makes its own reports. Barge-in windows are paced
//!   at 32 ms, never drawn at random times ([`inputs`]), or invariant 2 fails on the input.
//! - The device's callbacks run between steps, so a callback can break invariant 2, 3 or 9
//!   after a test's last step: the next step reports it, and `World::pending_violation` shows
//!   it before then.
//!
//! # Logs and tracing
//!
//! - The step log is the simulator's own output. The core's spans and log lines go to the
//!   span collector on the simulator's thread ([`collect`]), which invariant 13 checks after
//!   every step; replay a failure with the `replay:` command it prints.
//!
//! # Do not change without a decision record
//!
//! - The invariants' numbering (section 4.7), which regressions and acceptance lines cite.

#![forbid(unsafe_code)]

pub mod cli;
pub mod collect;
pub mod exhaustive;
pub mod faults;
#[doc(hidden)]
pub mod fuzz_entry;
pub mod guest;
pub mod handoff;
pub mod hash;
pub mod inputs;
pub mod invariants;
pub mod parts;
pub mod pc;
pub mod profile;
pub mod resolver;
pub mod run;
pub mod world;

pub use parts::BrainReply;
pub use profile::Profile;
pub use resolver::SimResolver;
pub use run::{RunReport, run_seed};
pub use world::World;
