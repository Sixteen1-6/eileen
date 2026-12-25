//! Eileen's shell on macOS (BUILD.md sections 2.5, 3.4 and 6.14, docs/MACOS.md section 4):
//! `eileen-platform`'s `SystemMemory`, `MachineIdentity` and `MachineProbe` for WP13's phase A1,
//! `PersonCheck` and the time zone reader. The menu-bar item, the mute hotkey, notifications,
//! login start and the Keychain follow.
//!
//! # Owns
//!
//! - `MacSystemMemory` (available memory, commit headroom and the paging rate from Mach's VM
//!   counters and `vm.swapusage`, by the build guard's macOS formula, and the largest process
//!   outside Eileen's tree from libproc), `MacMachineIdentity` (the platform UUID, through
//!   `gethostuuid`) and `MacMachineProbe` (processor, memory, OS build and data volume from
//!   `sysctlbyname` and `statfs`, load from Mach's CPU ticks; GPU, power and displays not yet).
//! - `MacPersonCheck`, Touch ID or the account's password for one question at a time, through
//!   `LocalAuthentication` (decision D108); the doc of `person_check` says how a question runs.
//! - `zone::local_offsets`, the offsets from UTC over two years, from `localtime_r`, for the
//!   core's local time (decision D86); and the private `ffi` module, every Darwin call the crate
//!   makes.
//!
//! # Does not own
//!
//! - The traits and the machine hash (`eileen-platform`), the sampler that turns memory figures
//!   into inputs (`eileen-runtime`), or admission's thresholds (`eileen-core`).
//!
//! # Invariants
//!
//! - Apple silicon only (decision D90): the crate is `cfg(all(target_os = "macos", target_arch =
//!   "aarch64"))` and compiles to an empty library with no dependencies elsewhere, because the
//!   layouts and page size it reads are arm64's; `logic-macos` in CI builds and tests it.
//! - Unsafe code only in the private `ffi` module, one operation per block (check 10). Its calls
//!   are libSystem's; `ffi/local_auth.rs` alone links more, `LocalAuthentication` and `libobjc`.
//! - A yes of the person counts for its own question, and only in that question's time
//!   (`person_check::tests::a_yes_after_its_time_counts_for_nothing`).
//! - Memory figures follow `eileen-buildguard`'s macOS formula, so the runtime and the guard
//!   agree (`memory::tests::available_memory_counts_speculative_pages_once_and_fits_in_ram`,
//!   `memory::tests::the_rate_counts_swapins_over_the_interval`).
//! - A failed read leaves the paging counters as they were.
//! - A fact the probe cannot read is named in `degraded`, never reported as zero.
//! - The zone reader finds each change to the second, and gives each once
//!   (`zone::tests::each_zone_reads_as_its_history_was`,
//!   `zone::tests::each_change_is_found_to_the_second_wherever_it_falls_in_the_day`).
//!
//! # Boundaries
//!
//! - Called by `eileen-cli` (under its macOS target table), the composition root: the zone reader
//!   today, the traits once WP2 wires them.
//! - May depend on `eileen-platform`, `eileen-contracts` and `eileen-stdx`.
//! - Must not depend on `eileen-cli` or `eileen-runtime`, another `-mac` crate, `eileen-rt` or
//!   rmcp, nor know vendor CLI flags (section 3.1).
//! - Wire types: none of its own.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-shell-mac` on a Mac; elsewhere it runs no test.
//! - Layers: unit tests of the formulas on fixed counters and a `ManualClock`, and tests that
//!   read this Mac's real memory, UUID, machine facts and time zone, which hold on any Mac, CI's
//!   runners included. Named zones are read in copies of the test binary with `TZ` set, started
//!   through the supervisor.
//! - No test brings up the system's window: no `LAContext` can in this crate's unit tests, nor in
//!   any process that nextest starts (`ffi::local_auth`). A `tests/it` binary would show the real
//!   one without that, and a doc test or an example does. Other crates use `FakePersonCheck`.
//! - A bug here starts as admission that lets a job in while macOS swaps, or a machine hash that
//!   changes between starts.
//!
//! # Traps
//!
//! - The raw platform UUID never reaches a file or a log: only its hash with the install id does.
//! - A `gethostuuid` wait of zero means "for ever" to the kernel; `ffi` raises it to 1 ms.
//! - The VM counters are revision 1 of `vm_statistics64`, `statfs` fills the 64-bit inode
//!   layout, the only one on arm64, and libproc's task info is 232 bytes; tests pin each.
//! - `localtime_r` follows the `TZ` variable and falls back to UTC without an error: `zone`'s
//!   module doc says what that means for Eileen.
//!
//! # Logs and tracing
//!
//! - None: errors return to the caller as `PlatformError`.
//!
//! # Do not change without a decision record
//!
//! - The memory formula, which the build guard's machine-wide files share (decision D54).

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

#[expect(
    unsafe_code,
    reason = "the Darwin calls for memory, processes, volumes, the UUID, the local time and the \
              check of the person"
)]
mod ffi;
mod identity;
mod memory;
mod person_check;
mod probe;
mod processes;
pub mod zone;

pub use identity::MacMachineIdentity;
pub use memory::{MIN_RATE_INTERVAL_MS, MacSystemMemory};
pub use person_check::MacPersonCheck;
pub use probe::MacMachineProbe;

#[cfg(test)]
mod tests {
    use eileen_platform::{MachineIdentity, MachineProbe, PersonCheck, SystemMemory};

    use super::{MacMachineIdentity, MacMachineProbe, MacPersonCheck, MacSystemMemory};

    /// The traits need them across threads: the runtime samples on a task of its own.
    #[test]
    fn each_serves_its_trait() {
        fn serves<T: Send + Sync + 'static>() {}
        serves::<MacSystemMemory>();
        serves::<MacMachineIdentity>();
        serves::<MacMachineProbe>();
        serves::<MacPersonCheck>();
        let probe: Box<dyn MachineProbe> = Box::new(MacMachineProbe::new(std::env::temp_dir()));
        assert!(probe.load().is_ok(), "a load through the trait");
        let memory: Box<dyn SystemMemory> = Box::new(MacSystemMemory::system().unwrap());
        let identity: Box<dyn MachineIdentity> = Box::new(MacMachineIdentity::system());
        let _person: Box<dyn PersonCheck> = Box::new(MacPersonCheck::system());
        assert!(memory.sample().is_ok(), "a sample through the trait");
        assert!(identity.os_machine_id().unwrap().is_some(), "an id through the trait");
    }
}
