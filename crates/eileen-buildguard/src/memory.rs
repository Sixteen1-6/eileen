//! Reading the machine's memory: available memory, commit headroom and the paging rate.
//!
//! On Windows the guard reads free plus standby memory, the commit limit minus the commit
//! charge and `\Memory\Pages Input/sec` (section 2.5). [`pages_to_kb_s`] converts hard faults,
//! including memory-mapped file reads, with the system's page size.
//!
//! On macOS the guard counts free, file-backed and purgeable pages once, adds available swap
//! for headroom and measures paging input from Mach's `swapins` alone. Mach's `pageins` also
//! counts every file read through the unified buffer cache, which a build does in bulk with
//! memory to spare, so it would read source files and caches as paging (#254).
//!
//! On Linux the guard reads `/proc/meminfo` and the major-fault count in `/proc/vmstat`.
//! Linux enforces its commit limit only under strict overcommit, so commit headroom follows
//! `vm.overcommit_memory` as `eileen-shell-linux` reads it (docs/LINUX.md section 10).

use std::collections::VecDeque;
use std::io;
use std::marker::PhantomData;
use std::time::Duration;

use crate::clock::{Clock, millis};

/// The shortest time a real paging rate covers. [`SystemMemory`] primes its counter when it
/// opens, and a reading that comes sooner than this after the prime or the previous reading
/// first waits for the rest on the caller's clock, so no reading's rate covers a few
/// microseconds (a zero, a PDH status mapped to zero, or a spike) and lands in the shared
/// samples.
pub const MIN_RATE_INTERVAL: Duration = Duration::from_secs(1);

/// One reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemorySample {
    /// Available physical memory, MB.
    pub avail_mb: u32,
    /// Commit headroom, MB.
    pub headroom_mb: u32,
    /// The paging rate since the previous reading, KB/s.
    pub paging_kb_s: u32,
}

/// Where readings come from.
pub trait MemorySource {
    /// One reading. The paging rate covers the time since the previous reading, or for the
    /// first one since the source opened, never less than [`MIN_RATE_INTERVAL`] for a real
    /// source, which waits on `clock` when it must. The guard passes its own clock, so a test
    /// on a [`ManualClock`](crate::clock::ManualClock) never waits in real time.
    fn sample(&mut self, clock: &dyn Clock) -> io::Result<MemorySample>;

    /// The computer's physical memory, MB, when the source knows it: how many builds run at once
    /// follows from it ([`crate::capacity::Capacity`]).
    fn physical_mb(&self) -> Option<u32> {
        None
    }

    /// True for the PC's real memory. Only a real source writes the machine-wide files.
    fn is_real(&self) -> bool {
        false
    }
}

/// This computer's physical memory, MB; `None` when the OS does not say.
#[must_use]
pub fn physical_mb() -> Option<u32> {
    #[cfg(windows)]
    {
        crate::ffi::physical_bytes().ok().map(mb)
    }
    #[cfg(target_os = "macos")]
    {
        crate::ffi::sysctl(c"hw.memsize").ok().map(|[bytes]| mb(bytes))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
        u32::try_from(meminfo_kb(&meminfo, "MemTotal")? / 1024).ok()
    }
}

/// Converts a paging counter in pages per second to KB/s with the system's page size.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "NaN and the range are checked first, and the value is rounded, so the cast is exact"
)]
pub fn pages_to_kb_s(pages_per_sec: f64, page_size_bytes: u32) -> u32 {
    let kb_per_page = f64::from(page_size_bytes) / 1024.0;
    let kb_s = (pages_per_sec * kb_per_page).round();
    if kb_s.is_nan() || kb_s <= 0.0 {
        0
    } else if kb_s >= f64::from(u32::MAX) {
        u32::MAX
    } else {
        kb_s as u32
    }
}

/// Bytes to whole MB, saturating.
#[cfg(any(windows, target_os = "macos", test))]
fn mb(bytes: u64) -> u32 {
    u32::try_from(bytes / (1024 * 1024)).unwrap_or(u32::MAX)
}

/// Readings a test scripts. The last one repeats once the queue runs dry.
#[derive(Debug, Default)]
pub struct FakeMemory {
    queue: VecDeque<MemorySample>,
    last: Option<MemorySample>,
    physical_mb: Option<u32>,
}

impl FakeMemory {
    /// Readings that start with `samples`.
    #[must_use]
    pub fn new(samples: impl IntoIterator<Item = MemorySample>) -> Self {
        Self { queue: samples.into_iter().collect(), last: None, physical_mb: None }
    }

    /// The same readings on a computer with `physical_mb` of memory, which is otherwise unknown.
    #[must_use]
    pub const fn on_computer_with(mut self, physical_mb: u32) -> Self {
        self.physical_mb = Some(physical_mb);
        self
    }

    /// One reading, repeated for ever.
    #[must_use]
    pub fn steady(avail_mb: u32, headroom_mb: u32, paging_kb_s: u32) -> Self {
        Self::new([MemorySample { avail_mb, headroom_mb, paging_kb_s }])
    }

    /// Queues more readings.
    pub fn push(&mut self, sample: MemorySample) {
        self.queue.push_back(sample);
    }
}

impl MemorySource for FakeMemory {
    fn sample(&mut self, _clock: &dyn Clock) -> io::Result<MemorySample> {
        if let Some(next) = self.queue.pop_front() {
            self.last = Some(next);
        }
        self.last.ok_or_else(|| io::Error::other("no fake memory reading queued"))
    }

    fn physical_mb(&self) -> Option<u32> {
        self.physical_mb
    }
}

/// The PC's real memory.
///
/// Not `Send` on any OS: on Windows it holds a PDH query handle, and the marker keeps Linux
/// to the same rule, so code that moves one to another thread fails on the Linux lane as it
/// would on Windows.
#[derive(Debug)]
pub struct SystemMemory {
    #[cfg(windows)]
    paging: crate::ffi::PagingCounter,
    #[cfg(windows)]
    page_size: u32,
    #[cfg(target_os = "macos")]
    physical_bytes: u64,
    #[cfg(target_os = "macos")]
    page_bytes: u64,
    #[cfg(target_os = "macos")]
    previous: MacPages,
    /// The major-fault count at the previous collect.
    #[cfg(not(any(windows, target_os = "macos")))]
    majfaults: u64,
    /// When the counter was last collected (primed or read), monotonic ms.
    collected_ms: u64,
    /// How long the last reading's paging rate covered.
    last_interval: Duration,
    _thread_bound: PhantomData<*const ()>,
}

impl SystemMemory {
    /// Opens the counters and primes the paging rate, so the first reading's rate covers the
    /// time since this call on `clock`, at least [`MIN_RATE_INTERVAL`]. Take every reading on
    /// the same clock.
    pub fn new(clock: &dyn Clock) -> io::Result<Self> {
        #[cfg(target_os = "macos")]
        let [physical_bytes] = crate::ffi::sysctl(c"hw.memsize")?;
        #[cfg(target_os = "macos")]
        let [page_bytes] = crate::ffi::sysctl(c"hw.pagesize")?;
        Ok(Self {
            #[cfg(windows)]
            paging: crate::ffi::PagingCounter::open()?,
            #[cfg(windows)]
            page_size: crate::ffi::page_size(),
            #[cfg(target_os = "macos")]
            physical_bytes,
            #[cfg(target_os = "macos")]
            page_bytes,
            #[cfg(target_os = "macos")]
            previous: crate::ffi::vm_pages()?,
            #[cfg(not(any(windows, target_os = "macos")))]
            majfaults: read_majfaults()?,
            collected_ms: clock.mono_ms(),
            last_interval: Duration::ZERO,
            _thread_bound: PhantomData,
        })
    }

    /// How long the last reading's paging rate covered; zero before the first reading.
    #[must_use]
    pub const fn last_interval(&self) -> Duration {
        self.last_interval
    }

    /// Waits on `clock` until [`MIN_RATE_INTERVAL`] has passed since the previous collection.
    fn wait_for_interval(&self, clock: &dyn Clock) {
        let since = clock.mono_ms().saturating_sub(self.collected_ms);
        let min = millis(MIN_RATE_INTERVAL);
        if since < min {
            clock.sleep(Duration::from_millis(min - since));
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn settle(&mut self, clock: &dyn Clock) {
        self.wait_for_interval(clock);
        let now = clock.mono_ms();
        self.last_interval = Duration::from_millis(now.saturating_sub(self.collected_ms));
        self.collected_ms = now;
    }
}

#[cfg(windows)]
impl MemorySource for SystemMemory {
    fn sample(&mut self, clock: &dyn Clock) -> io::Result<MemorySample> {
        self.settle(clock);
        let avail = crate::ffi::available_physical_bytes()?;
        let headroom = crate::ffi::commit_headroom_bytes()?;
        let pages = self.paging.pages_per_sec()?;
        Ok(MemorySample {
            avail_mb: mb(avail),
            headroom_mb: mb(headroom),
            paging_kb_s: pages_to_kb_s(pages, self.page_size),
        })
    }

    fn physical_mb(&self) -> Option<u32> {
        physical_mb()
    }

    fn is_real(&self) -> bool {
        true
    }
}

/// The Mach counters used by admission. The inactive queue mixes anonymous and file-backed
/// pages, so it cannot tell us how much memory the system can reclaim without swapping.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Default)]
pub(crate) struct MacPages {
    pub(crate) free: u32,
    pub(crate) purgeable: u32,
    pub(crate) speculative: u32,
    pub(crate) external: u32,
    pub(crate) swapins: u64,
}

#[cfg(any(target_os = "macos", test))]
impl MacPages {
    pub(crate) fn sample(
        &self,
        previous: &Self,
        interval: Duration,
        page_bytes: u64,
        physical_bytes: u64,
        swap: io::Result<[u64; 4]>,
    ) -> io::Result<MemorySample> {
        // sys/sysctl.h's xsw_usage starts with total, available and used bytes. A sandbox
        // can deny this query. Count only available RAM in that case.
        let swap_free = match swap {
            Ok([_, available, _, _]) => available,
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => 0,
            Err(e) => return Err(e),
        };
        // Mach includes speculative pages in both free and file-backed memory. If the
        // counts disagree, credit no extra file cache. Purgeable pages are anonymous.
        let file_cache = self.external.saturating_sub(self.speculative);
        let pages = u64::from(self.free) + u64::from(file_cache) + u64::from(self.purgeable);
        let available = pages.saturating_mul(page_bytes).min(physical_bytes);
        let delta = self.swapins.saturating_sub(previous.swapins);
        let kb = delta.saturating_mul(page_bytes / 1024);
        let rate = kb.saturating_mul(1_000) / millis(interval).max(1);
        Ok(MemorySample {
            avail_mb: mb(available),
            headroom_mb: mb(available.saturating_add(swap_free)),
            paging_kb_s: u32::try_from(rate).unwrap_or(u32::MAX),
        })
    }
}

#[cfg(target_os = "macos")]
impl SystemMemory {
    fn sample_macos(
        &mut self,
        clock: &dyn Clock,
        read: impl FnOnce() -> io::Result<MacPages>,
        swap: impl FnOnce() -> io::Result<[u64; 4]>,
    ) -> io::Result<MemorySample> {
        self.wait_for_interval(clock);
        let pages = read()?;
        let now = clock.mono_ms();
        let interval = Duration::from_millis(now.saturating_sub(self.collected_ms));
        let sample =
            pages.sample(&self.previous, interval, self.page_bytes, self.physical_bytes, swap())?;
        // A failed Mach or swap read must leave the counters and their timestamp together.
        self.previous = pages;
        self.collected_ms = now;
        self.last_interval = interval;
        Ok(sample)
    }
}

#[cfg(target_os = "macos")]
impl MemorySource for SystemMemory {
    fn sample(&mut self, clock: &dyn Clock) -> io::Result<MemorySample> {
        self.sample_macos(clock, crate::ffi::vm_pages, || crate::ffi::sysctl(c"vm.swapusage"))
    }

    fn physical_mb(&self) -> Option<u32> {
        physical_mb()
    }

    fn is_real(&self) -> bool {
        true
    }
}

/// The major-fault count from `/proc/vmstat`.
#[cfg(not(any(windows, target_os = "macos")))]
fn read_majfaults() -> io::Result<u64> {
    let vmstat = std::fs::read_to_string("/proc/vmstat")?;
    vmstat
        .lines()
        .find_map(|line| line.strip_prefix("pgmajfault ")?.trim().parse().ok())
        .ok_or_else(|| io::Error::other("pgmajfault missing from /proc/vmstat"))
}

#[cfg(not(any(windows, target_os = "macos")))]
impl MemorySource for SystemMemory {
    fn sample(&mut self, clock: &dyn Clock) -> io::Result<MemorySample> {
        self.settle(clock);
        let interval_ms = millis(self.last_interval).max(1);
        let meminfo = std::fs::read_to_string("/proc/meminfo")?;
        let missing = |what: &str| io::Error::other(format!("{what} missing from /proc/meminfo"));
        let avail_kb =
            meminfo_kb(&meminfo, "MemAvailable").ok_or_else(|| missing("MemAvailable"))?;
        // Unreadable, it counts as the kernel's default policy.
        let overcommit = std::fs::read_to_string("/proc/sys/vm/overcommit_memory").ok();
        let headroom_kb = linux_headroom_kb(&meminfo, overcommit.as_deref())
            .ok_or_else(|| missing("CommitLimit, Committed_AS or SwapFree"))?;
        let majfaults = read_majfaults()?;
        let pages = majfaults.saturating_sub(self.majfaults);
        self.majfaults = majfaults;
        // Each major fault reads at least one 4 KB page.
        let paging_kb_s = u32::try_from(pages.saturating_mul(4).saturating_mul(1000) / interval_ms)
            .unwrap_or(u32::MAX);
        Ok(MemorySample {
            avail_mb: u32::try_from(avail_kb / 1024).unwrap_or(u32::MAX),
            headroom_mb: u32::try_from(headroom_kb / 1024).unwrap_or(u32::MAX),
            paging_kb_s,
        })
    }

    fn physical_mb(&self) -> Option<u32> {
        physical_mb()
    }

    fn is_real(&self) -> bool {
        true
    }
}

/// One `/proc/meminfo` field, KB.
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn meminfo_kb(meminfo: &str, name: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| {
        let rest = line.strip_prefix(name)?.strip_prefix(':')?;
        rest.split_whitespace().next()?.parse().ok()
    })
}

/// Commit headroom on Linux, KB, as `vm.overcommit_memory` (`overcommit`, the file's text)
/// defines it: `CommitLimit` minus `Committed_AS` under strict overcommit (2), the only mode in
/// which the kernel enforces that limit; otherwise `MemAvailable` plus `SwapFree`, the memory
/// that can still be backed before the OOM killer acts. In the default mode `Committed_AS`
/// passes `CommitLimit` on a busy desktop while gigabytes are free, and the first form would
/// refuse every build. An unreadable or unknown mode counts as the default. This is
/// `eileen-shell-linux`'s rule, so the guard's samples and the runtime's agree in the files they
/// share. `None` when a field it needs is missing.
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn linux_headroom_kb(meminfo: &str, overcommit: Option<&str>) -> Option<u64> {
    let kb = |name: &str| meminfo_kb(meminfo, name);
    if overcommit.map(str::trim) == Some("2") {
        Some(kb("CommitLimit")?.saturating_sub(kb("Committed_AS")?))
    } else {
        Some(kb("MemAvailable")?.saturating_add(kb("SwapFree")?))
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::time::Duration;

    use super::{
        FakeMemory, MIN_RATE_INTERVAL, MacPages, MemorySample, MemorySource, SystemMemory,
        linux_headroom_kb, pages_to_kb_s,
    };
    use crate::clock::{Clock as _, ManualClock};

    /// A busy Linux desktop in the default mode: `Committed_AS` past `CommitLimit` while
    /// 13.7 GB is available, the shape docs/LINUX.md section 10 describes.
    const MEMINFO: &str = "MemTotal:       16337548 kB\nMemFree:        13000000 kB\n\
                           MemAvailable:   14404764 kB\nSwapTotal:       4194304 kB\n\
                           SwapFree:        4194304 kB\nCommitLimit:    12363076 kB\n\
                           Committed_AS:   14883076 kB\n";

    #[test]
    fn linux_headroom_follows_the_overcommit_policy() {
        assert_eq!(
            linux_headroom_kb(MEMINFO, Some("2\n")),
            Some(0),
            "strict: the limit the kernel enforces, as on Windows"
        );
        assert_eq!(
            linux_headroom_kb(MEMINFO, Some("0\n")),
            Some(14_404_764 + 4_194_304),
            "the default heuristic: what can still be backed, not the unenforced limit"
        );
        let default = linux_headroom_kb(MEMINFO, Some("0"));
        assert_eq!(linux_headroom_kb(MEMINFO, Some("1")), default, "mode 1 enforces nothing");
        assert_eq!(linux_headroom_kb(MEMINFO, None), default, "unreadable: the default");
        assert_eq!(linux_headroom_kb(MEMINFO, Some("7")), default, "unknown: the default");
        assert_eq!(
            linux_headroom_kb("MemAvailable: 1 kB\n", Some("0")),
            None,
            "a missing line is not a zero"
        );
    }

    #[test]
    fn macos_counts_speculative_pages_only_once() {
        let mut pages = MacPages {
            free: 128,
            speculative: 64,
            external: 256,
            purgeable: 64,
            ..MacPages::default()
        };
        let available = |pages: &MacPages| {
            pages
                .sample(&MacPages::default(), MIN_RATE_INTERVAL, 16_384, 8 << 30, Ok([0; 4]))
                .unwrap()
                .avail_mb
        };
        assert_eq!(available(&pages), 6, "free and file-backed include the speculative MiB");
        pages.external = 32;
        assert_eq!(available(&pages), 3, "inconsistent counts leave only free and purgeable");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_failed_read_preserves_the_previous_counter_and_time() {
        let clock = ManualClock::new(0);
        let mut memory = SystemMemory {
            physical_bytes: 8 << 30,
            page_bytes: 16_384,
            previous: MacPages::default(),
            collected_ms: 0,
            last_interval: Duration::ZERO,
            _thread_bound: std::marker::PhantomData,
        };
        let pages = |n| Ok(MacPages { swapins: n, ..MacPages::default() });
        let swap = || Ok([0; 4]);
        memory.sample_macos(&clock, || pages(100), swap).unwrap();
        clock.advance(Duration::from_secs(5));
        assert!(
            memory.sample_macos(&clock, || Err(io::Error::other("Mach failed")), swap).is_err(),
            "the guard retries a failed Mach read"
        );
        assert_eq!(memory.last_interval(), MIN_RATE_INTERVAL, "last successful interval");
        clock.advance(Duration::from_secs(5));
        let s = memory.sample_macos(&clock, || pages(2_100), swap).unwrap();
        assert_eq!(memory.last_interval(), Duration::from_secs(10), "both five-second ticks");
        assert_eq!(s.paging_kb_s, 3_200, "the delta spans ten seconds");

        clock.advance(Duration::from_secs(5));
        assert!(
            memory
                .sample_macos(&clock, || pages(2_200), || Err(io::ErrorKind::InvalidData.into()))
                .is_err(),
            "malformed swap data invalidates the whole reading"
        );
        clock.advance(Duration::from_secs(5));
        let s = memory.sample_macos(&clock, || pages(4_100), swap).unwrap();
        assert_eq!(s.paging_kb_s, 3_200, "the failed sample advanced neither counter nor time");
    }

    #[test]
    fn macos_counts_reclaimable_pages_free_swap_and_paging_input() {
        let previous = MacPages { swapins: u64::from(u32::MAX) - 1, ..MacPages::default() };
        let pages = MacPages {
            free: 64,
            external: 128,
            purgeable: 256,
            swapins: previous.swapins + 5,
            ..MacPages::default()
        };
        let swap = [16 << 20, 6 << 20, 10 << 20, 4096];
        let sample =
            pages.sample(&previous, Duration::from_millis(2_500), 16_384, 8 << 30, Ok(swap));
        assert_eq!(
            sample.unwrap(),
            MemorySample { avail_mb: 7, headroom_mb: 13, paging_kb_s: 32 },
            "the VM page size applies to both memory and paging, even across a 32-bit boundary"
        );
    }

    #[test]
    fn macos_bounds_available_memory_and_discounts_unreadable_swap() {
        let previous = MacPages { swapins: 20, ..MacPages::default() };
        let pages = MacPages {
            free: 256,
            external: 512,
            purgeable: 512,
            swapins: 25,
            ..MacPages::default()
        };
        let read = |error| pages.sample(&previous, MIN_RATE_INTERVAL, 4096, 4 << 20, Err(error));
        assert_eq!(
            read(io::ErrorKind::PermissionDenied.into()).unwrap(),
            MemorySample { avail_mb: 4, headroom_mb: 4, paging_kb_s: 20 },
            "cap at RAM and count no hidden swap"
        );
        assert!(read(io::ErrorKind::InvalidData.into()).is_err(), "a malformed result fails");
    }

    #[test]
    fn pages_convert_with_the_page_size() {
        assert_eq!(pages_to_kb_s(1_000.0, 4096), 4_000, "4 KB pages: times four");
        assert_eq!(pages_to_kb_s(1_000.0, 16_384), 16_000, "16 KB pages");
        assert_eq!(pages_to_kb_s(-1.0, 4096), 0, "negative");
        assert_eq!(pages_to_kb_s(f64::NAN, 4096), 0, "not a number");
        assert_eq!(pages_to_kb_s(1e12, 4096), u32::MAX, "saturates");
    }

    #[test]
    fn a_fake_repeats_its_last_reading() {
        let clock = ManualClock::new(0);
        let mut fake =
            FakeMemory::new([MemorySample { avail_mb: 1, headroom_mb: 2, paging_kb_s: 3 }]);
        assert_eq!(fake.sample(&clock).unwrap().avail_mb, 1, "first");
        assert_eq!(fake.sample(&clock).unwrap().avail_mb, 1, "repeated");
        assert!(!fake.is_real(), "a fake is not real memory");
        assert!(FakeMemory::default().sample(&clock).is_err(), "nothing queued");
    }

    #[test]
    fn the_real_source_reads_plausible_figures() {
        let clock = ManualClock::new(0);
        let mut memory = SystemMemory::new(&clock).unwrap();
        let first = memory.sample(&clock).unwrap();
        assert!(first.avail_mb > 0, "some memory is available");
        assert!(memory.is_real(), "real");
        assert!(memory.physical_mb().is_some_and(|mb| mb > 0), "the computer's own memory");
    }

    #[test]
    fn the_first_reading_after_new_covers_the_minimum_interval() {
        // Called straight after opening, as xtask's acquire does: the rate must not cover the
        // few microseconds since the prime. The wait runs on the injected clock, so the test
        // spends no real second on it.
        let clock = ManualClock::new(0);
        let mut memory = SystemMemory::new(&clock).unwrap();
        memory.sample(&clock).unwrap();
        assert!(
            memory.last_interval() >= MIN_RATE_INTERVAL,
            "the first rate covered {:?}",
            memory.last_interval()
        );
        assert_eq!(clock.mono_ms(), 1_000, "the wait for the rest ran on the injected clock");
    }
}
