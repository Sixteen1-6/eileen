//! How many builds a computer runs at once, and whether it has the room to start one before the
//! others' memory peak ([`Capacity`]).
//!
//! The numbers of section 6.1 rule 1 of BUILD.md were made for a PC with 16 GB: two builds, the
//! second one only once the first is past its peak. A computer has one slot per 16 GB of memory
//! and per 6 logical cores, at least 2 and at most 4, so that PC keeps its two. From 32 GB it is
//! roomy: the room rule ([`crate::admission`]) and the waiting line ([`crate::guard`]) apply.
//!
//! # Prior art
//!
//! Read at the commits named, for how several builds share one computer:
//!
//! - Bazel's `actions/ResourceManager.java` (bazelbuild/bazel 1d29529) admits an action when the
//!   sum of the declared estimates fits the computer, and with load scheduling counts what is
//!   measured plus the estimates of what started within the last window, because a measurement
//!   does not show those yet. The room rule is that sum. It counts every running build in full
//!   rather than only the newest, so it needs no window.
//! - ninja's `RealCommandRunner::CanRunMore` (ninja-build/ninja c81aa3f) and GNU make's
//!   `load_too_high` (mirror/make c63a5bc, `src/job.c`) hold jobs back by load average. The load
//!   says how busy the processor was, not what a build will need, so the bound here is the sum
//!   of the job counts instead.
//! - Buck2's `HostSharingBroker` (facebook/buck2 7559fff, `host_sharing/src/host_sharing.rs`)
//!   gives exclusive work every permit of the machine. Exclusive work takes every slot here.
//! - One jobserver for all builds (GNU make's `src/posixos.c`; cargo's `BuildRunner::new`,
//!   rust-lang/cargo 6467ce4, inherits one and then ignores `-j`) would share the cores more
//!   finely. It counts processes and not memory, which is what runs out first on a 16 GB PC,
//!   and jobserver-rs (3a2a60a, "Caveats") returns no token for a process that is killed, which
//!   is how this guard stops every build. A file lock is let go by the OS.

use crate::admission::logical_cores;
use crate::memory::physical_mb;
use crate::slots::Slot;

/// The most compile jobs an ordinary build gets, and so what a running one is counted at.
pub const MAX_JOBS: u32 = 6;
/// The physical memory that earns a computer one build slot, MB.
const MEMORY_PER_SLOT_MB: u32 = 16_384;
/// What firmware and integrated graphics may keep of the memory a computer is sold with, MB:
/// Linux and Windows report a little over 62 GB on one with 64.
const RESERVED_MB: u32 = 2_048;

/// How many builds a computer runs at once, and whether the room rule applies on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capacity {
    slots: usize,
    roomy: bool,
    logical_cores: Option<u32>,
}

impl Capacity {
    /// For a computer with `physical_mb` of memory and `logical_cores`. What is not known earns
    /// nothing, so such a computer has two slots and no room rule.
    #[must_use]
    pub fn of(physical_mb: Option<u32>, logical_cores: Option<u32>) -> Self {
        let by_memory =
            physical_mb.map_or(0, |mb| mb.saturating_add(RESERVED_MB) / MEMORY_PER_SLOT_MB);
        let by_cores = logical_cores.map_or(0, |cores| cores / MAX_JOBS);
        let slots = usize::try_from(by_memory.min(by_cores)).unwrap_or(0);
        let roomy = by_memory >= 2 && logical_cores.is_some();
        Self { slots: slots.clamp(2, Slot::ALL.len()), roomy, logical_cores }
    }

    /// For this computer.
    #[must_use]
    pub fn of_this_computer() -> Self {
        Self::of(physical_mb(), logical_cores())
    }

    /// The slots builds take on this computer, in the order they try them.
    pub fn slots(&self) -> impl Iterator<Item = Slot> + use<> {
        Slot::ALL.into_iter().take(self.slots)
    }

    /// Whether the computer has the memory of two 16 GB PCs and says how many processors it has.
    /// On one that has not, there are two slots, a second build always waits for the first one's
    /// peak, and no command is next in line.
    #[must_use]
    pub const fn roomy(&self) -> bool {
        self.roomy
    }

    /// The logical processors, when known.
    #[must_use]
    pub const fn logical_cores(&self) -> Option<u32> {
        self.logical_cores
    }
}

#[cfg(test)]
mod tests {
    use super::{Capacity, logical_cores, physical_mb};

    /// `gb` of memory as MB.
    const fn at_gb(gb: u32) -> u32 {
        gb * 1_024
    }

    #[test]
    fn a_computer_has_a_slot_per_16_gb_and_6_cores_from_two_to_four() {
        for (physical_mb, cores, slots, roomy) in [
            (Some(at_gb(64)), Some(18), 3, true),
            (Some(at_gb(16)), Some(22), 2, false),
            (Some(at_gb(8)), Some(4), 2, false),
            (Some(at_gb(24)), Some(24), 2, false),
            (Some(at_gb(32)), Some(32), 2, true),
            // What Linux and Windows report on computers sold with 32 and 64 GB.
            (Some(31_800), Some(32), 2, true),
            (Some(64_000), Some(24), 4, true),
            (Some(at_gb(512)), Some(128), 4, true),
            (Some(u32::MAX), Some(u32::MAX), 4, true),
            (Some(at_gb(128)), Some(4), 2, true),
            (Some(at_gb(128)), None, 2, false),
            (None, Some(64), 2, false),
        ] {
            let capacity = Capacity::of(physical_mb, cores);
            assert_eq!(
                (capacity.slots().count(), capacity.roomy()),
                (slots, roomy),
                "{physical_mb:?} MB and {cores:?} logical processors"
            );
        }
        let here = Capacity::of_this_computer();
        assert!(physical_mb().is_some_and(|mb| mb > 0), "this computer says");
        assert_eq!(here.logical_cores(), logical_cores(), "and how many processors");
    }
}
