//! [`MacMachineProbe`]: the machine profile's facts and load on macOS (BUILD.md section 2.16,
//! docs/MACOS.md section 4), from `sysctlbyname`, Mach's CPU ticks and `statfs`.
//!
//! - The processor: `machdep.cpu.brand_string`, `hw.logicalcpu`, `hw.physicalcpu`, and one
//!   class per `hw.perflevelN`, where level 0 is the fastest. Classes are numbered as Windows
//!   numbers efficiency classes, higher for faster, and listed fastest first. Apple silicon
//!   always has NEON; the dot-product extension is `hw.optional.arm.FEAT_DotProd`.
//! - The OS build is the product version with its build, as About This Mac shows it:
//!   `15.8.3 (24H241)`.
//! - macOS has no commit limit: the facts give physical memory plus the swap files' current
//!   size, which macOS grows on demand, so it is a floor.
//! - The data folder's volume comes from `statfs` on the folder, or on its nearest existing
//!   parent before setup creates it, on a named thread that the caller's deadline bounds: a
//!   network volume can hang. A hung read is abandoned, not joined, and no second read starts
//!   while it is out, so a hung volume holds one thread, however often the facts are asked.
//! - A sandbox that denies the swap query leaves the commit limit at physical memory, and the
//!   facts say so in `degraded`.
//! - The GPU (Metal), the power source (`IOKit`), the displays (Core Graphics) and the disk's
//!   media need system frameworks this crate does not link yet: the facts name each in
//!   `degraded`, and [`MachineProbe::watch`] answers `Unavailable`.
//! - The load's busy share is the change in Mach's user, system and nice ticks over all ticks
//!   since the previous call, or since the probe was made for the first call.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use eileen_contracts::connectors::Platform;
use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::machine::{
    AudioFacts, CoreClass, CpuFacts, CpuFeature, CpuVendor, DiskFacts, DiskMedia, MachineFacts,
    PowerState,
};
use eileen_platform::{Deadline, MachineChange, MachineProbe, PlatformError, Subscription};

use crate::ffi;

/// Bytes in a MB, as the facts count memory and disk.
const MB: u64 = 1024 * 1024;

/// `errno`'s `ENOENT`: a path component does not exist.
const ENOENT: i64 = 2;

/// What the facts say for the parts that need a framework this crate does not link yet.
const NOT_READ_YET: [&str; 4] = [
    "adapters: Metal is not read yet",
    "power: IOKit's power sources are not read yet",
    "monitors: Core Graphics is not read yet",
    "disk media: IOKit's storage properties are not read yet",
];

/// Mach's CPU ticks since boot, summed over every processor (`HOST_CPU_LOAD_INFO`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CpuTicks {
    pub(crate) user: u32,
    pub(crate) system: u32,
    pub(crate) idle: u32,
    pub(crate) nice: u32,
}

impl CpuTicks {
    /// Busy and total ticks since boot.
    fn busy_total(self) -> (u64, u64) {
        let busy = u64::from(self.user) + u64::from(self.system) + u64::from(self.nice);
        (busy, busy + u64::from(self.idle))
    }
}

/// The busy share between two readings, in percent; `None` when no tick passed, or a counter
/// went back (the 32-bit counters wrap after months of uptime on a large Mac).
pub(crate) fn busy_pct(before: CpuTicks, now: CpuTicks) -> Option<u8> {
    let (busy_before, total_before) = before.busy_total();
    let (busy_now, total_now) = now.busy_total();
    let total = total_now.checked_sub(total_before).filter(|ticks| *ticks > 0)?;
    let busy = busy_now.checked_sub(busy_before)?.min(total);
    u8::try_from(busy * 100 / total).ok()
}

/// The processor's readings, each as the OS answered it.
#[derive(Debug)]
pub(crate) struct CpuReadings {
    pub(crate) brand: Result<String, PlatformError>,
    pub(crate) logical: Result<u32, PlatformError>,
    pub(crate) physical: Result<u32, PlatformError>,
    /// Physical and logical cores per performance level, level 0 (the fastest) first.
    pub(crate) levels: Result<Vec<(u32, u32)>, PlatformError>,
    pub(crate) dot_product: Result<bool, PlatformError>,
}

/// The processor's facts from its readings, naming each one that failed in `degraded`.
pub(crate) fn cpu_facts(readings: CpuReadings, degraded: &mut Vec<String>) -> CpuFacts {
    let mut known = |what: &str, reading: Result<u32, PlatformError>| {
        reading.map_or_else(
            |error| {
                degraded.push(format!("cpu {what}: {error}"));
                0
            },
            |count| u16::try_from(count).unwrap_or(u16::MAX),
        )
    };
    let logical = known("logical processors", readings.logical);
    let physical = known("physical cores", readings.physical);
    let name = readings.brand.unwrap_or_else(|error| {
        degraded.push(format!("cpu name: {error}"));
        String::new()
    });
    let classes = match readings.levels {
        Ok(levels) => classes(&levels),
        Err(error) => {
            degraded.push(format!("cpu classes: {error}"));
            Vec::new()
        }
    };
    let mut features = std::collections::BTreeSet::from([CpuFeature::Neon]);
    match readings.dot_product {
        Ok(true) => {
            features.insert(CpuFeature::DotProd);
        }
        Ok(false) => {}
        Err(error) => degraded.push(format!("cpu dot product: {error}")),
    }
    CpuFacts {
        name: Untrusted::new(name),
        vendor: CpuVendor::Arm,
        logical,
        physical,
        classes,
        features,
    }
}

/// One class per performance level, fastest first, numbered so the fastest is highest.
fn classes(levels: &[(u32, u32)]) -> Vec<CoreClass> {
    let count = levels.len();
    levels
        .iter()
        .enumerate()
        .map(|(level, &(physical, logical))| CoreClass {
            efficiency_class: u8::try_from(count - 1 - level).unwrap_or(u8::MAX),
            physical: u16::try_from(physical).unwrap_or(u16::MAX),
            logical: u16::try_from(logical).unwrap_or(u16::MAX),
        })
        .collect()
}

/// The OS build as About This Mac shows it, or what could be read of it.
pub(crate) fn os_build(
    product: Result<String, PlatformError>,
    build: Result<String, PlatformError>,
    degraded: &mut Vec<String>,
) -> String {
    match (product, build) {
        (Ok(product), Ok(build)) => format!("{product} ({build})"),
        (Ok(product), Err(error)) => {
            degraded.push(format!("os build: {error}"));
            product
        }
        (Err(error), Ok(build)) => {
            degraded.push(format!("os version: {error}"));
            build
        }
        (Err(error), Err(_)) => {
            degraded.push(format!("os version and build: {error}"));
            String::new()
        }
    }
}

/// Free and total bytes of a volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Volume {
    pub(crate) free_bytes: u64,
    pub(crate) total_bytes: u64,
}

/// The volume of `dir`, or of its nearest parent that exists: `read` answers `ENOENT` for a
/// folder setup has not made yet. Any other error ends the walk.
fn nearest_volume(
    dir: &Path,
    read: impl Fn(&Path) -> Result<Volume, PlatformError>,
) -> Result<Volume, PlatformError> {
    let mut last = PlatformError::NotFound { what: "the data folder or a parent" };
    for folder in dir.ancestors().filter(|folder| !folder.as_os_str().is_empty()) {
        match read(folder) {
            Err(error @ PlatformError::Os { code: ENOENT, .. }) => last = error,
            answer => return answer,
        }
    }
    Err(last)
}

/// Reads the volume holding `dir` on a named thread, waiting at most the deadline's budget.
/// Past it the read is abandoned and the thread left to end on its own, holding nothing but
/// `reading`, which it clears when the call returns. While `reading` is set no thread starts and
/// the answer is `DeadlineExceeded` at once: the volume has not answered the last read yet.
fn read_volume(
    dir: &Path,
    deadline: Deadline,
    reading: &Arc<AtomicBool>,
) -> Result<Volume, PlatformError> {
    if reading.swap(true, Ordering::AcqRel) {
        return Err(PlatformError::DeadlineExceeded { call: "statfs" });
    }
    let (tx, rx) = mpsc::sync_channel(1);
    let dir = dir.to_path_buf();
    let done = Arc::clone(reading);
    let spawned = eileen_stdx::thread::spawn_named("eileen-mac-statfs", move || {
        let volume = nearest_volume(&dir, ffi::volume);
        done.store(false, Ordering::Release);
        let _gone: Result<(), _> = tx.send(volume);
    });
    if let Err(error) = spawned {
        reading.store(false, Ordering::Release);
        return Err(PlatformError::Io { what: "statfs thread", detail: error.to_string() });
    }
    match rx.recv_timeout(deadline.budget()) {
        Ok(volume) => volume,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            Err(PlatformError::DeadlineExceeded { call: "statfs" })
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err(PlatformError::Io { what: "statfs thread", detail: "ended without a reply".into() })
        }
    }
}

/// Reads the machine's facts and load on macOS.
#[derive(Debug)]
pub struct MacMachineProbe {
    data_dir: PathBuf,
    /// Set while a volume read is out, so a hung volume never holds more than one thread.
    reading: Arc<AtomicBool>,
    /// The ticks at the previous [`MachineProbe::load`], or when the probe was made, and the
    /// share that load reported.
    ticks: Mutex<Option<(CpuTicks, u8)>>,
}

impl MacMachineProbe {
    /// A probe that measures the volume of `data_dir`, priming the CPU ticks so the first load
    /// covers the time since.
    #[must_use]
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        let ticks = ffi::cpu_ticks().ok().map(|ticks| (ticks, 0));
        Self {
            data_dir: data_dir.into(),
            reading: Arc::new(AtomicBool::new(false)),
            ticks: Mutex::new(ticks),
        }
    }

    /// Everything [`MachineProbe::facts`] reads but the volume, which it is given.
    fn facts_with(volume: Result<Volume, PlatformError>) -> Result<MachineFacts, PlatformError> {
        let mut degraded = Vec::new();
        let memory_total = ffi::physical_bytes()?;
        let swap_total = match ffi::swap_total_bytes() {
            Ok(Some(total)) => total,
            Ok(None) => {
                degraded.push("commit limit: the swap query was denied".to_owned());
                0
            }
            Err(error) => {
                degraded.push(format!("commit limit: swap size unreadable ({error})"));
                0
            }
        };
        let os_build = os_build(
            ffi::sysctl_string(c"kern.osproductversion"),
            ffi::sysctl_string(c"kern.osversion"),
            &mut degraded,
        );
        let cpu = cpu_facts(cpu_readings(), &mut degraded);
        let disk = match volume {
            Ok(volume) => DiskFacts {
                data_free_mb: volume.free_bytes / MB,
                data_total_mb: volume.total_bytes / MB,
                media: DiskMedia::Unknown,
            },
            Err(error) => {
                degraded.push(format!("disk: the data folder's volume is unreadable ({error})"));
                DiskFacts { data_free_mb: 0, data_total_mb: 0, media: DiskMedia::Unknown }
            }
        };
        degraded.extend(NOT_READ_YET.iter().map(|&what| what.to_owned()));
        Ok(MachineFacts {
            read_at: WallTime(0),
            probe_ms: 0,
            os: Platform::MacOs,
            os_build,
            memory_total_mb: mb(memory_total),
            commit_limit_mb: mb(memory_total.saturating_add(swap_total)),
            cpu,
            adapters: Vec::new(),
            execution_providers: Vec::new(),
            disk,
            power: PowerState::default(),
            audio: AudioFacts::default(),
            monitors: 0,
            degraded,
        })
    }
}

/// Reads the processor's sysctls.
fn cpu_readings() -> CpuReadings {
    let levels = ffi::sysctl_u32(c"hw.nperflevels").and_then(|count| {
        (0..count)
            .map(|level| {
                let physical = ffi::sysctl_u32_named(&format!("hw.perflevel{level}.physicalcpu"))?;
                let logical = ffi::sysctl_u32_named(&format!("hw.perflevel{level}.logicalcpu"))?;
                Ok((physical, logical))
            })
            .collect()
    });
    CpuReadings {
        brand: ffi::sysctl_string(c"machdep.cpu.brand_string"),
        logical: ffi::sysctl_u32(c"hw.logicalcpu"),
        physical: ffi::sysctl_u32(c"hw.physicalcpu"),
        levels,
        dot_product: ffi::sysctl_u32(c"hw.optional.arm.FEAT_DotProd").map(|flag| flag == 1),
    }
}

/// Bytes to whole MB, saturating at `u32::MAX`.
fn mb(bytes: u64) -> u32 {
    u32::try_from(bytes / MB).unwrap_or(u32::MAX)
}

impl MachineProbe for MacMachineProbe {
    /// The facts; `read_at` and `probe_ms` are the caller's to stamp. Past `deadline` the
    /// volume's read is abandoned and the call answers `DeadlineExceeded`.
    fn facts(&self, deadline: Deadline) -> Result<MachineFacts, PlatformError> {
        let volume = read_volume(&self.data_dir, deadline, &self.reading);
        if let Err(PlatformError::DeadlineExceeded { call }) = volume {
            return Err(PlatformError::DeadlineExceeded { call });
        }
        Self::facts_with(volume)
    }

    /// The busy share since the previous call, and the power state, which is not read yet: the
    /// facts' `degraded` list says so.
    fn load(&self) -> Result<(u8, PowerState), PlatformError> {
        let now = ffi::cpu_ticks()?;
        let pct = {
            let mut previous = self.ticks.lock().unwrap_or_else(PoisonError::into_inner);
            let (before, last_pct) = previous.unwrap_or((CpuTicks::default(), 0));
            let pct = busy_pct(before, now).unwrap_or(last_pct);
            *previous = Some((now, pct));
            pct
        };
        Ok((pct, PowerState::default()))
    }

    /// Not yet: power and display changes need `IOKit` and Core Graphics.
    fn watch(
        &self,
        _sink: Box<dyn Fn(MachineChange) + Send + Sync>,
    ) -> Result<Subscription, PlatformError> {
        Err(PlatformError::Unavailable { what: "machine change notifications on macOS" })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eileen_contracts::machine::{CoreClass, CpuFeature, CpuVendor, DiskMedia};
    use eileen_platform::{Deadline, MachineProbe, PlatformError};

    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{
        CpuReadings, CpuTicks, MacMachineProbe, Volume, busy_pct, cpu_facts, nearest_volume,
        os_build, read_volume,
    };

    fn denied() -> PlatformError {
        PlatformError::Os { call: "sysctlbyname", code: 2 }
    }

    #[test]
    fn performance_levels_become_classes_fastest_first_and_highest() {
        let readings = CpuReadings {
            brand: Ok("Apple M4 Max".to_owned()),
            logical: Ok(16),
            physical: Ok(16),
            levels: Ok(vec![(12, 12), (4, 4)]),
            dot_product: Ok(true),
        };
        let mut degraded = Vec::new();
        let cpu = cpu_facts(readings, &mut degraded);
        assert!(degraded.is_empty(), "{degraded:?}");
        assert_eq!(cpu.name.get(), "Apple M4 Max");
        assert_eq!(cpu.vendor, CpuVendor::Arm);
        assert_eq!((cpu.logical, cpu.physical), (16, 16));
        assert_eq!(
            cpu.classes,
            vec![
                CoreClass { efficiency_class: 1, physical: 12, logical: 12 },
                CoreClass { efficiency_class: 0, physical: 4, logical: 4 },
            ],
            "level 0 is the fastest and comes first with the highest class"
        );
        assert_eq!(cpu.performance_cores(), 12, "the fastest class's physical cores");
        assert!(
            cpu.features.contains(&CpuFeature::Neon) && cpu.features.contains(&CpuFeature::DotProd)
        );
    }

    #[test]
    fn an_unreadable_cpu_fact_is_named_and_never_guessed() {
        let readings = CpuReadings {
            brand: Err(denied()),
            logical: Ok(8),
            physical: Err(denied()),
            levels: Err(denied()),
            dot_product: Err(denied()),
        };
        let mut degraded = Vec::new();
        let cpu = cpu_facts(readings, &mut degraded);
        assert_eq!(degraded.len(), 4, "{degraded:?}");
        assert!(degraded.iter().any(|d| d.starts_with("cpu physical cores")), "{degraded:?}");
        assert_eq!((cpu.logical, cpu.physical), (8, 0));
        assert!(cpu.classes.is_empty(), "no classes are made up");
        assert!(!cpu.features.contains(&CpuFeature::DotProd), "not claimed unread");
        assert!(cpu.features.contains(&CpuFeature::Neon), "every Apple silicon core has NEON");
    }

    #[test]
    fn the_os_build_reads_as_about_this_mac_shows_it() {
        let mut degraded = Vec::new();
        let both = os_build(Ok("15.8.3".into()), Ok("24H241".into()), &mut degraded);
        assert_eq!(both, "15.8.3 (24H241)");
        assert_eq!(degraded, Vec::<String>::new());
        let product = os_build(Ok("15.8.3".into()), Err(denied()), &mut degraded);
        assert_eq!(product, "15.8.3");
        assert_eq!(degraded.len(), 1, "the missing build is named");
    }

    #[test]
    fn the_busy_share_is_the_tick_change_and_survives_a_wrap() {
        let at = |user, system, idle, nice| CpuTicks { user, system, idle, nice };
        assert_eq!(busy_pct(at(0, 0, 0, 0), at(30, 10, 50, 10)), Some(50), "since boot");
        assert_eq!(busy_pct(at(30, 10, 50, 10), at(40, 10, 140, 10)), Some(10), "a delta");
        assert_eq!(busy_pct(at(30, 10, 50, 10), at(30, 10, 50, 10)), None, "no tick passed");
        assert_eq!(busy_pct(at(u32::MAX, 0, 9, 0), at(5, 0, 10, 0)), None, "a wrapped counter");
    }

    #[test]
    fn a_data_folder_not_made_yet_reads_its_nearest_parent() {
        let volume = Volume { free_bytes: 1, total_bytes: 2 };
        let read = |folder: &Path| {
            if folder == Path::new("/Users/someone") {
                Ok(volume)
            } else {
                Err(PlatformError::Os { call: "statfs", code: 2 })
            }
        };
        assert_eq!(nearest_volume(Path::new("/Users/someone/Library/Eileen"), read), Ok(volume));
        let denied = |_: &Path| Err(PlatformError::Os { call: "statfs", code: 13 });
        assert_eq!(
            nearest_volume(Path::new("/Users/someone/Eileen"), denied),
            Err(PlatformError::Os { call: "statfs", code: 13 }),
            "only a missing folder walks up"
        );
    }

    #[test]
    fn no_second_volume_read_starts_while_one_is_out() {
        let reading = Arc::new(AtomicBool::new(true));
        let dir = std::env::temp_dir();
        let deadline = Deadline::after(Duration::from_secs(5));
        assert_eq!(
            read_volume(&dir, deadline, &reading),
            Err(PlatformError::DeadlineExceeded { call: "statfs" }),
            "a read still out answers at once"
        );
        reading.store(false, Ordering::Release);
        assert!(read_volume(&dir, deadline, &reading).is_ok(), "a fresh read");
        assert!(!reading.load(Ordering::Acquire), "cleared once the read returned");
    }

    #[test]
    fn this_mac_has_facts_and_a_load() {
        let dir = std::env::temp_dir();
        let probe = MacMachineProbe::new(&dir);
        let facts = probe.facts(Deadline::after(Duration::from_secs(5))).unwrap();
        assert!(facts.memory_total_mb >= 1024, "{facts:?}");
        assert!(facts.commit_limit_mb >= facts.memory_total_mb, "{facts:?}");
        assert!(facts.cpu.logical >= facts.cpu.physical && facts.cpu.physical >= 1, "{facts:?}");
        assert!(!facts.cpu.classes.is_empty(), "Apple silicon reports performance levels");
        let in_classes: u16 = facts.cpu.classes.iter().map(|class| class.physical).sum();
        assert_eq!(in_classes, facts.cpu.physical, "every core is in one class");
        assert!(facts.os_build.contains(" ("), "version and build: {}", facts.os_build);
        assert!(facts.disk.data_total_mb >= facts.disk.data_free_mb, "{:?}", facts.disk);
        assert!(facts.disk.data_total_mb > 0, "{:?}", facts.disk);
        assert_eq!(facts.disk.media, DiskMedia::Unknown);
        assert!(
            !facts.degraded.iter().any(|d| d.starts_with("cpu") || d.starts_with("os")),
            "every sysctl answers on a Mac: {:?}",
            facts.degraded
        );
        let (first, _) = probe.load().unwrap();
        assert!(first <= 100);
        let (second, _) = probe.load().unwrap();
        assert!(second <= 100);
    }

    #[test]
    fn watching_is_unavailable_until_a_framework_is_linked() {
        let probe = MacMachineProbe::new(std::env::temp_dir());
        let watched = probe.watch(Box::new(|_| {}));
        assert!(matches!(watched, Err(PlatformError::Unavailable { .. })), "{watched:?}");
    }
}
