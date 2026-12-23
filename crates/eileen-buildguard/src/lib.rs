//! Build slots with memory admission, so agents building Eileen on a 16 GB PC never thrash it
//! and one with room runs more at once (BUILD.md section 6.1 rule 1). `cargo xtask` and the
//! harness's build-heavy coding jobs take a slot through [`acquire`]; Eileen's runtime reads
//! the machine-wide memory files through [`samples`].
//!
//! # Owns
//!
//! - Two to four slot locks ([`capacity`]) and `desktop.lock` with their holder records
//!   ([`slots`]), admission by available memory, commit headroom and paging ([`admission`]),
//!   the wait, its order and exit 75 ([`guard`]).
//! - The machine-wide files: the memory samples, the 30 s paging windows, the hourly summaries
//!   and `buildguard.toml`, with the baseline that writes it ([`samples`], [`baseline`]).
//! - [`spawn_cargo`]: cargo in a kill-on-close Job Object at below-normal priority, or on Unix
//!   in a process group its watchdog kills, at nice +10 ([`spawn`]).
//!
//! # Does not own
//!
//! - The `cargo xtask` command line (`xtask`), runtime memory admission (`eileen-core` decides,
//!   `eileen-runtime` samples), `procinfo` for `measure-idle` (phase B).
//!
//! # Invariants
//!
//! - std and `windows-sys` only, so xtask compiles in seconds; unsafe code only in `ffi`.
//! - The job count never falls as available memory rises, nor exceeds the logical core count
//!   (`admission::tests::jobs_never_exceed_logical_cores_and_never_fall_as_memory_rises`).
//! - A 16 GB PC with at least 12 logical processors keeps two slots and their rules
//!   (`it::roomy::a_16_gb_pc_keeps_two_slots_the_peak_and_its_waiting`).
//! - A fake memory source never writes the machine-wide files (`guard::take_sample`).
//! - The rule a build is admitted under depends on whether another build holds a slot, never
//!   on which index is free, and a refused attempt takes no lock and writes no record
//!   (`it::admission::a_second_build_on_slot0_meets_slot1s_requirement_while_slot1_runs`,
//!   `guard::tests::a_refused_attempt_takes_no_lock_and_writes_no_record`).
//! - A guard that knows only slots 0 and 1 may run beside this one ([`slots`]).
//! - The only `#[expect(clippy::disallowed_methods)]`: [`spawn_cargo`] and the sampling clock
//!   and sleep in [`clock`] (check 14).
//!
//! # Boundaries
//!
//! - Called by `xtask`, `eileen-harness` (slots for coding jobs) and `eileen-runtime` (the
//!   [`samples`] module only).
//! - Must not depend on any other crate: no Eileen crate, no serde, no tokio.
//! - Wire types: the three JSON-lines formats and `buildguard.toml` (see [`samples`]).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-buildguard`.
//! - Layers: unit tests of the rules with fake memory and a manual clock; integration tests
//!   with child processes (the test binary re-run as a helper) for the cross-process files,
//!   the stale holder, and the kill-on-close job or (on Unix) process group and nice value.
//! - A bug here starts as a build that ran when it should have waited, or waited for ever.
//!
//! # Traps
//!
//! - Windows file locks are mandatory: a holder's record lives beside its lock, never in it.
//! - Point a test at a temporary root with [`samples::Store::at`]; the machine root comes from
//!   `LOCALAPPDATA`, never from `EILEEN_DATA_DIR`. When unset, macOS uses
//!   `~/Library/Application Support`, Linux uses the XDG state folder and Windows returns an error.
//! - Every wait runs on the caller's [`clock::Clock`] (admission, the re-check, a reading's
//!   minimum interval, the samples lock), so a test on a `ManualClock` never waits for real.
//! - The paging rate is judged as a 30 s average against limits measured on this PC; a
//!   number from elsewhere means nothing.
//! - [`SystemMemory`] is not `Send` on any OS (its Windows PDH query stays on its thread), and
//!   its first reading waits until its rate covers [`memory::MIN_RATE_INTERVAL`].
//! - A probe of a slot lock ([`samples::Store::slot_held`]) holds it for an instant, so a take
//!   that meets a probe refuses for that tick and decides again on the next.
//! - Unlock a lock before its handle closes: Windows releases a lock left on a closed handle
//!   only when the system gets to it, so a probe or a finished build could hold a slot longer
//!   (`slots::tests::a_slot_is_free_to_take_straight_after_a_release_and_a_probe`).
//! - On Unix a guarded build runs in a process group of its own, not the terminal's: Ctrl-C
//!   stops it by ending xtask, Ctrl-Z pauses xtask alone, and a process that leaves the group
//!   (each test `cargo nextest` runs) is not killed with it ([`spawn`]).
//!
//! # Logs and tracing
//!
//! - None. Waiting reasons go to the caller's `report`, which xtask prints every 30 s.
//!
//! # Do not change without a decision record
//!
//! - The line and record formats, the lock file names and `buildguard.toml`'s keys (the runtime
//!   and older guards read them); exit code 75; the job formula; [`capacity`]'s numbers.

pub mod admission;
pub mod baseline;
pub mod capacity;
pub mod clock;
pub mod disk;
#[cfg(windows)]
#[expect(unsafe_code, reason = "the Win32 calls for memory, paging, disk and the cargo Job Object")]
mod ffi;
#[cfg(target_os = "macos")]
#[path = "ffi/macos.rs"]
#[expect(unsafe_code, reason = "the Darwin calls for memory, paging and process liveness")]
mod ffi;
pub mod guard;
mod json;
pub mod memory;
pub mod pressure;
pub mod procs;
pub mod samples;
pub mod slots;
pub mod spawn;

pub use admission::{Reason, Thresholds, jobs_for};
pub use capacity::Capacity;
pub use guard::{
    EXIT_NO_SLOT, Env, Refusal, Request, SLOT_HELD_ENV, Slots, Ticket, acquire, acquire_desktop,
};
pub use memory::{FakeMemory, MemorySample, MemorySource, SystemMemory};
pub use samples::Store;
pub use spawn::{CargoChild, CargoInvocation, spawn_cargo};
