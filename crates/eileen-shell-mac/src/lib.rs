//! Eileen's shell on macOS (BUILD.md sections 2.5, 3.4 and 6.14, docs/MACOS.md section 4):
//! `eileen-platform`'s `SystemMemory` and `MachineIdentity` for WP13's phase A1. `MachineProbe`,
//! the menu-bar item, the mute hotkey, notifications, login start and the Keychain follow.
//!
//! # Owns
//!
//! - [`MacSystemMemory`]: available memory, commit headroom and the paging rate from Mach's VM
//!   counters and `vm.swapusage`, by the build guard's macOS formula.
//! - [`MacMachineIdentity`]: the platform UUID, read through `gethostuuid`.
//! - The private `ffi` module: every Darwin call the crate makes.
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
//! - Unsafe code only in the private `ffi` module, one operation per block (check 10), and only
//!   libSystem calls: no framework is linked and no native library declared (check 15).
//! - Memory figures follow `eileen-buildguard`'s macOS formula, so the runtime and the guard
//!   agree (`memory::tests::available_memory_counts_speculative_pages_once_and_fits_in_ram`,
//!   `memory::tests::the_rate_counts_swapins_over_the_interval`).
//! - A failed read leaves the paging counters as they were.
//!
//! # Boundaries
//!
//! - Called by `eileen-cli` (under its macOS target table, once WP2 wires it), the composition
//!   root.
//! - May depend on `eileen-platform`, `eileen-contracts` and `eileen-stdx`.
//! - Must not depend on `eileen-cli` or `eileen-runtime`, another `-mac` crate, `eileen-rt` or
//!   rmcp, nor know vendor CLI flags (section 3.1).
//! - Wire types: none of its own.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-shell-mac` on a Mac; elsewhere it runs no test.
//! - Layers: unit tests of the formulas on fixed counters and a `ManualClock`, and tests that
//!   read this Mac's real memory and UUID, which hold on any Mac, CI's runners included.
//! - A bug here starts as admission that lets a job in while macOS swaps, or a machine hash that
//!   changes between starts.
//!
//! # Traps
//!
//! - The raw platform UUID never reaches a file or a log: only its hash with the install id does.
//! - A `gethostuuid` wait of zero means "for ever" to the kernel; `ffi` raises it to 1 ms.
//! - The VM counters are revision 1 of `vm_statistics64`; a test pins its field offsets.
//!
//! # Logs and tracing
//!
//! - None: errors return to the caller as `PlatformError`.
//!
//! # Do not change without a decision record
//!
//! - The memory formula, which the build guard's machine-wide files share (decision D54).

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

#[expect(unsafe_code, reason = "the Darwin calls for memory, swap and the platform UUID")]
mod ffi;
mod identity;
mod memory;

pub use identity::MacMachineIdentity;
pub use memory::{MIN_RATE_INTERVAL_MS, MacSystemMemory};

#[cfg(test)]
mod tests {
    use eileen_platform::{MachineIdentity, SystemMemory};

    use super::{MacMachineIdentity, MacSystemMemory};

    /// The traits need both across threads: the runtime samples on a task of its own.
    #[test]
    fn both_serve_their_traits() {
        fn serves<T: Send + Sync + 'static>() {}
        serves::<MacSystemMemory>();
        serves::<MacMachineIdentity>();
        let memory: Box<dyn SystemMemory> = Box::new(MacSystemMemory::system().unwrap());
        let identity: Box<dyn MachineIdentity> = Box::new(MacMachineIdentity::system());
        assert!(memory.sample().is_ok(), "a sample through the trait");
        assert!(identity.os_machine_id().unwrap().is_some(), "an id through the trait");
    }
}
