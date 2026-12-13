//! [`MacSystemMemory`]: the memory sample BUILD.md section 2.5 takes every 5 s, from Mach's VM
//! counters and `vm.swapusage`, by the build guard's macOS formula, so the runtime's samples and
//! the guard's agree in the machine-wide files they share (docs/MACOS.md section 4, "Memory
//! admission").
//!
//! - Available memory counts free, purgeable and file-backed pages once, capped at physical
//!   memory. Mach counts speculative pages as both free and file-backed, so they come off the
//!   file cache; the inactive queue mixes anonymous and file pages, so it adds nothing.
//! - Commit headroom is available memory plus available swap. macOS has no commit limit, and a
//!   sandbox that denies the swap query leaves available memory alone.
//! - The paging rate counts swap-ins, each the host's page size, over the time since the
//!   previous sample. Pageouts can stay flat while macOS swaps heavily, and Mach's `pageins`
//!   also counts every file read through the unified buffer cache (#254), so neither is used.
//! - The largest process is the one with the most resident memory outside Eileen's own tree,
//!   this process and everything it started, among the processes this user may read (the
//!   `processes` module). A failed scan leaves it `None` rather than failing the sample.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use eileen_contracts::ids::Personal;
use eileen_contracts::jobs::MemoryPressure;
use eileen_platform::{PlatformError, SystemMemory};
use eileen_stdx::clock::{self, Clock};

use crate::ffi;
use crate::processes::largest_outside;

/// The shortest time a paging rate covers, ms. A sample sooner than this after the previous
/// one repeats the previous rate, so no rate covers a few milliseconds and spikes.
pub const MIN_RATE_INTERVAL_MS: u64 = 1_000;

/// Nanoseconds in a millisecond: the clock's monotonic nanoseconds to the sampler's ms.
const NS_PER_MS: u64 = 1_000_000;

/// The Mach counters admission uses, in pages, from `vm_statistics64`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Pages {
    /// Free pages, speculative ones included.
    pub(crate) free: u32,
    /// Purgeable anonymous pages, which the system can drop without writing them.
    pub(crate) purgeable: u32,
    /// Speculative pages, counted in both `free` and `external`.
    pub(crate) speculative: u32,
    /// File-backed pages.
    pub(crate) external: u32,
    /// Pages read back from swap since boot.
    pub(crate) swapins: u64,
}

impl Pages {
    /// What the system can hand out without swapping, bytes, never more than `physical_bytes`.
    /// When the speculative count passes the file-backed one, no file cache is credited.
    pub(crate) fn available_bytes(&self, page_bytes: u64, physical_bytes: u64) -> u64 {
        let file_cache = self.external.saturating_sub(self.speculative);
        let pages = u64::from(self.free) + u64::from(file_cache) + u64::from(self.purgeable);
        pages.saturating_mul(page_bytes).min(physical_bytes)
    }

    /// Pages read back from swap since `previous`; none when the counter went back.
    pub(crate) const fn paged_in_since(&self, previous: &Self) -> u64 {
        self.swapins.saturating_sub(previous.swapins)
    }
}

/// The counters at the previous rate, and the rate they gave.
#[derive(Debug, Clone, Copy)]
struct Counter {
    /// When they were read, monotonic ms.
    at_ms: u64,
    /// The counters then.
    pages: Pages,
    /// The rate the previous sample reported, KB/s.
    rate_kb_s: u32,
}

/// Samples the machine's memory on macOS, as `eileen-shell-linux`'s `LinuxSystemMemory` does
/// on Linux. Its time comes from the clock it is opened with, because the clock is a port
/// (`clippy.toml`): `eileen_stdx::clock::system()` on the real machine, a `ManualClock` in tests.
pub struct MacSystemMemory {
    clock: Arc<dyn Clock>,
    page_bytes: u64,
    physical_bytes: u64,
    /// The root of Eileen's own process tree, which the largest process is never taken from.
    own_pid: u32,
    counter: Mutex<Counter>,
}

impl MacSystemMemory {
    /// Opens the sampler at `clock`'s monotonic time, priming the paging counters so the first
    /// sample's rate covers the time since. `SystemMemory::sample` reads `clock` again.
    pub fn open(clock: Arc<dyn Clock>) -> Result<Self, PlatformError> {
        let page_bytes = ffi::page_bytes()?;
        let physical_bytes = ffi::physical_bytes()?;
        Ok(Self::with(clock, page_bytes, physical_bytes, ffi::vm_pages()?))
    }

    /// The real machine on the process's real clock.
    pub fn system() -> Result<Self, PlatformError> {
        Self::open(Arc::new(*clock::system()))
    }

    /// A sampler primed with `pages` at the clock's time.
    fn with(clock: Arc<dyn Clock>, page_bytes: u64, physical_bytes: u64, pages: Pages) -> Self {
        let counter = Counter { at_ms: mono_ms(&*clock), pages, rate_kb_s: 0 };
        let own_pid = std::process::id();
        Self { clock, page_bytes, physical_bytes, own_pid, counter: Mutex::new(counter) }
    }

    /// One sample from `pages` and the available swap at monotonic time `now_ms`.
    /// `paging_limit_kb_s` is left 0: the effective limit is the runtime's to fill (BUILD.md 2.5
    /// rule 3), and `largest_process` is `None` for `sample` to fill.
    fn sample_from(&self, now_ms: u64, pages: Pages, swap_free: Option<u64>) -> MemoryPressure {
        let available = pages.available_bytes(self.page_bytes, self.physical_bytes);
        let headroom = available.saturating_add(swap_free.unwrap_or(0));
        MemoryPressure {
            available_mb: mb(available),
            commit_headroom_mb: mb(headroom),
            paging_kb_s: self.paging_rate(now_ms, pages),
            paging_limit_kb_s: 0,
            largest_process: None,
        }
    }

    /// The paging rate since the previous rate, KB/s; the previous rate when that was less than
    /// [`MIN_RATE_INTERVAL_MS`] ago, leaving the counters as they were.
    fn paging_rate(&self, now_ms: u64, pages: Pages) -> u32 {
        let mut counter = self.counter.lock().unwrap_or_else(PoisonError::into_inner);
        let elapsed_ms = now_ms.saturating_sub(counter.at_ms);
        if elapsed_ms < MIN_RATE_INTERVAL_MS {
            return counter.rate_kb_s;
        }
        let kb = pages.paged_in_since(&counter.pages).saturating_mul(self.page_bytes / 1024);
        let rate_kb_s = u32::try_from(kb.saturating_mul(1_000) / elapsed_ms).unwrap_or(u32::MAX);
        *counter = Counter { at_ms: now_ms, pages, rate_kb_s };
        rate_kb_s
    }
}

impl SystemMemory for MacSystemMemory {
    /// Reads the counters and the swap, then [`MacSystemMemory`]'s formula at the clock's time,
    /// then scans the processes for the largest one outside Eileen's tree. A failed counter or
    /// swap read is the call's `PlatformError` and leaves the counters as they were.
    fn sample(&self) -> Result<MemoryPressure, PlatformError> {
        let pages = ffi::vm_pages()?;
        let swap_free = ffi::swap_free_bytes()?;
        let mut sample = self.sample_from(mono_ms(&*self.clock), pages, swap_free);
        sample.largest_process = ffi::processes()
            .ok()
            .and_then(|processes| largest_outside(&processes, self.own_pid))
            .map(|(name, bytes)| (Personal::new(name), mb(bytes)));
        Ok(sample)
    }
}

impl fmt::Debug for MacSystemMemory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MacSystemMemory")
            .field("page_bytes", &self.page_bytes)
            .field("physical_bytes", &self.physical_bytes)
            .field("own_pid", &self.own_pid)
            .field("counter", &self.counter)
            .finish_non_exhaustive()
    }
}

/// `clock`'s monotonic time, ms.
fn mono_ms(clock: &dyn Clock) -> u64 {
    clock.mono().0 / NS_PER_MS
}

/// Bytes to whole MB, saturating.
fn mb(bytes: u64) -> u32 {
    u32::try_from(bytes / (1024 * 1024)).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use eileen_platform::SystemMemory;
    use eileen_stdx::clock::ManualClock;

    use super::{MIN_RATE_INTERVAL_MS, MacSystemMemory, Pages};
    use crate::ffi::VmStatistics64;

    /// Apple silicon's page.
    const PAGE: u64 = 16_384;
    /// 8 GB.
    const PHYSICAL: u64 = 8 << 30;

    fn sampler(clock: &Arc<ManualClock>, pages: Pages) -> MacSystemMemory {
        MacSystemMemory::with(Arc::<ManualClock>::clone(clock), PAGE, PHYSICAL, pages)
    }

    #[test]
    fn available_memory_counts_speculative_pages_once_and_fits_in_ram() {
        // The build guard's case: 64 free, 64 purgeable and 128 file-backed pages, with
        // 1,024 inactive ones that add nothing, give 4 MB at 16 KB a page.
        let vm = VmStatistics64 {
            free: 64,
            inactive: 1_024,
            purgeable: 64,
            external_page_count: 128,
            ..VmStatistics64::default()
        };
        assert_eq!(vm.pages().available_bytes(PAGE, PHYSICAL), 4 << 20, "the guard's figure");
        let speculative = Pages { free: 100, speculative: 40, external: 140, ..Pages::default() };
        assert_eq!(speculative.available_bytes(PAGE, PHYSICAL), 200 * PAGE, "counted once");
        let more_speculative =
            Pages { free: 100, speculative: 50, external: 10, ..Pages::default() };
        assert_eq!(more_speculative.available_bytes(PAGE, PHYSICAL), 100 * PAGE, "no file cache");
        let all = Pages { free: u32::MAX, purgeable: u32::MAX, ..Pages::default() };
        assert_eq!(all.available_bytes(PAGE, PHYSICAL), PHYSICAL, "capped at physical memory");
    }

    #[test]
    fn the_rate_counts_swapins_over_the_interval() {
        let clock = Arc::new(ManualClock::default());
        let start = Pages { swapins: 300, ..Pages::default() };
        let memory = sampler(&clock, start);
        // The build guard's case: 2,000 swap-ins in 5 s at 16 KB a page, and no page-out.
        clock.advance(Duration::from_secs(5));
        let swapping = Pages { swapins: 2_300, ..start };
        assert_eq!(memory.sample_from(5_000, swapping, None).paging_kb_s, 6_400, "swap-ins");
        clock.advance(Duration::from_secs(2));
        let reset = Pages { swapins: 100, ..swapping };
        assert_eq!(memory.sample_from(7_000, reset, None).paging_kb_s, 0, "a counter gone back");
    }

    #[test]
    fn a_sample_within_a_second_repeats_the_rate_and_keeps_the_counters() {
        let clock = Arc::new(ManualClock::default());
        let memory = sampler(&clock, Pages::default());
        let first = Pages { swapins: 1_000, ..Pages::default() };
        assert_eq!(memory.sample_from(2_000, first, None).paging_kb_s, 8_000, "over 2 s");
        let soon = Pages { swapins: 9_000, ..Pages::default() };
        let too_soon = 2_000 + MIN_RATE_INTERVAL_MS - 1;
        assert_eq!(memory.sample_from(too_soon, soon, None).paging_kb_s, 8_000, "repeated");
        // The pages read too soon are counted in the next rate, from the last one's counters.
        assert_eq!(memory.sample_from(4_000, soon, None).paging_kb_s, 64_000, "8,000 over 2 s");
    }

    #[test]
    fn headroom_adds_swap_only_when_it_could_be_read() {
        let clock = Arc::new(ManualClock::default());
        let memory = sampler(&clock, Pages::default());
        let pages = Pages { free: 64 * 1_024, ..Pages::default() };
        let denied = memory.sample_from(0, pages, None);
        assert_eq!((denied.available_mb, denied.commit_headroom_mb), (1_024, 1_024), "no swap");
        let swap = memory.sample_from(0, pages, Some(2 << 30));
        assert_eq!((swap.available_mb, swap.commit_headroom_mb), (1_024, 3_072), "with swap");
        assert_eq!(swap.paging_limit_kb_s, 0, "the runtime sets the limit");
        assert_eq!(swap.largest_process, None, "the formula leaves it to the scan");
    }

    #[test]
    fn this_macs_memory_reads_plausibly() {
        let clock = Arc::new(ManualClock::default());
        let memory = MacSystemMemory::open(Arc::<ManualClock>::clone(&clock)).unwrap();
        clock.advance(Duration::from_secs(5));
        let sample = memory.sample().unwrap();
        let physical_mb = super::mb(memory.physical_bytes);
        assert!(sample.available_mb > 0, "some memory is free: {sample:?}");
        assert!(sample.available_mb <= physical_mb, "within {physical_mb} MB: {sample:?}");
        assert!(sample.commit_headroom_mb >= sample.available_mb, "{sample:?}");
        // A test machine is not paging in gigabytes a second.
        assert!(sample.paging_kb_s < 4_000_000, "{sample:?}");
        // The test runner that started this test is outside its tree and runs as its user.
        assert!(sample.largest_process.is_some(), "{sample:?}");
    }
}
