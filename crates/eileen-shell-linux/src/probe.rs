//! [`LinuxMachineProbe`]: `eileen-platform`'s `MachineProbe` on Linux (BUILD.md sections 2.16
//! and 3.4). It reads every fact in one pass over `/proc`, `/sys`, `/etc`, `/usr/share` and
//! `/var/lib`, plus the data folder's volume, into `eileen-contracts::machine`'s shapes.
//!
//! - `facts` runs the pass on a named thread of its own and waits at most the caller's deadline
//!   (`bounded::OneRead`); past it the answer is `DeadlineExceeded` and the pass is left to its
//!   thread. Two kinds of read can hold it. Measuring the data folder's volume (its `stat`, the
//!   `statvfs` and resolving its path) waits on whoever serves the home folder, an NFS server or
//!   a FUSE daemon on some PCs, and a hard NFS mount whose server is gone waits for good. Some
//!   sysfs files ask a driver or the firmware: a battery's `status` runs the embedded
//!   controller's ACPI methods, a disk's `device/model` and a GPU's `mem_info_*` ask its driver,
//!   and a device that has hung holds the read. The audio endpoints and the execution providers
//!   are left empty, and `read_at` and `probe_ms` 0: their own components report the first two,
//!   and the caller stamps the others from its clock around the call.
//! - `load` is [`LinuxMachineProbe::load_within`] at `eileen-dbus-linux`'s [`DEFAULT_DEADLINE`],
//!   since the trait gives it none: `/proc/stat` on the caller's thread, and the power files,
//!   which the battery's `status` among them can hold, on a named thread within the deadline.
//! - `watch` follows the power daemons on the system bus of the bridge
//!   [`LinuxMachineProbe::with_bridge`] gave, and the kernel's DRM uevents on a netlink socket of
//!   its own, counting the monitors as the facts do, through
//!   [`MachineChanges`](crate::MachineChanges), whose module says which changes Linux reports.
//!   Without a bridge it is `Unavailable`; without the socket it reports the power changes alone.
//!
//! # Traps
//!
//! - A read held past its deadline keeps its thread until it returns, if ever. The facts' pass
//!   and the power read each run one at a time, so a hang keeps at most one thread of each,
//!   however the calls overlap: a call made while one runs waits for it within its own deadline.
//! - `facts` and `load` read the power state from sysfs (the `power` module), which does not see
//!   a program's hold on power-profiles-daemon's `power-saver`, while `watch` reports the hold's
//!   `BatterySaver`: until the facts read the daemons over D-Bus, the facts read after that change
//!   can still say battery saver is off.
//! - `watch`'s sink runs on the bridge's thread, so it must not block, nor call the bridge.

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use eileen_contracts::connectors::Platform;
use eileen_contracts::ids::WallTime;
use eileen_contracts::machine::{AudioFacts, DiskFacts, DiskMedia, MachineFacts, PowerState};
use eileen_dbus_linux::bounded::OneRead;
use eileen_dbus_linux::{Bridge, Buses, DEFAULT_DEADLINE};
use eileen_platform::{Deadline, MachineChange, MachineProbe, PlatformError, Subscription};

use crate::adapters::read_adapters;
use crate::cpu::read_cpu;
use crate::disk::{Volume, read_media, read_volume};
use crate::displays::{Count, DisplayChanges, Uevents};
use crate::load::{CpuTimes, busy_pct, parse_proc_stat};
use crate::memory::{kb_to_mb, parse_meminfo};
use crate::monitors::{count_monitors, read_monitors};
use crate::os::{Guest, guest, read_os};
use crate::power::read_power;
use crate::{LinuxPower, MachineChanges, ReadError, SysRoot};

/// What `facts` past its deadline names, as the fake probe names it.
const FACTS: &str = "MachineProbe::facts";
/// What `load` past its deadline names.
const LOAD: &str = "MachineProbe::load";
/// What `watch`'s errors name.
const WATCH: &str = "machine-change watch";

/// Reads the machine's facts on Linux (BUILD.md section 2.16), its load, and, given a bridge,
/// its changes.
#[derive(Debug)]
pub struct LinuxMachineProbe {
    root: SysRoot,
    data_dir: PathBuf,
    /// What measures the data folder's volume, inside the facts' pass.
    measure: Measure,
    /// The CPU times at the previous [`load_within`](Self::load_within), and the share it
    /// reported.
    cpu: Mutex<Option<(CpuTimes, u8)>>,
    /// The facts' passes, one at a time.
    passes: OneRead,
    /// The load's power reads, one at a time.
    power: OneRead,
    /// The bridge `watch` follows the power daemons on.
    bridge: Option<Bridge>,
    /// Where each `watch` hears the kernel's uevents of display changes.
    uevents: Uevents,
}

impl LinuxMachineProbe {
    /// A probe that reads under `root` and measures the volume of `data_dir`. Its `watch` is
    /// `Unavailable` until [`Self::with_bridge`] gives it a bridge.
    #[must_use]
    pub fn new(root: SysRoot, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            root,
            data_dir: data_dir.into(),
            measure: Measure(Arc::new(read_volume)),
            cpu: Mutex::new(None),
            passes: OneRead::new("eileen-facts"),
            power: OneRead::new("eileen-power"),
            bridge: None,
            uevents: Uevents::kernel(),
        }
    }

    /// A probe of the real machine, measuring the volume of `data_dir`.
    #[must_use]
    pub fn system(data_dir: impl Into<PathBuf>) -> Self {
        Self::new(SysRoot::system(), data_dir)
    }

    /// The probe, with `watch` following the power daemons on `bridge`'s system bus.
    #[must_use]
    pub fn with_bridge(mut self, bridge: Bridge) -> Self {
        self.bridge = Some(bridge);
        self
    }

    /// The probe, with each `watch` hearing uevents on a socket that `open` gives in place of the
    /// kernel's, each message on it counting as the kernel's: for tests, which cannot make the
    /// kernel announce a monitor. A watch whose `open` fails reports its power changes alone, as
    /// one whose kernel socket does not open does.
    #[must_use]
    pub fn hearing_uevents_from(
        mut self,
        open: impl Fn() -> io::Result<OwnedFd> + Send + Sync + 'static,
    ) -> Self {
        self.uevents = Uevents::given(Arc::new(open));
        self
    }

    /// The CPU's busy share since the previous call, in percent, and the power state: what
    /// `MachineProbe::load` gives every 30 s, at [`DEFAULT_DEADLINE`]. The power files are read
    /// first, on a named thread within `deadline` (past it, `DeadlineExceeded` naming
    /// `MachineProbe::load`, and the share is left for the next call); then `/proc/stat` on the
    /// caller's thread. The first share covers the time since boot; a call before another clock
    /// tick has passed repeats the previous share. Unreadable power facts are not reported here:
    /// the facts' `degraded` list names them.
    pub fn load_within(&self, deadline: Deadline) -> Result<(u8, PowerState), PlatformError> {
        let root = self.root.clone();
        let power =
            self.power.within(LOAD, deadline, move || read_power(&root, false, &mut Vec::new()))?;
        let text = self.root.read("proc/stat").map_err(ReadError::io("/proc/stat"))?;
        let now = parse_proc_stat(&text)
            .ok_or(ReadError::Missing { what: "/proc/stat", field: "cpu" })?;
        let pct = {
            let mut previous = self.cpu.lock().unwrap_or_else(PoisonError::into_inner);
            let (before, last_pct) = previous.unwrap_or((CpuTimes { busy: 0, total: 0 }, 0));
            match busy_pct(before, now) {
                Some(pct) => {
                    *previous = Some((now, pct));
                    pct
                }
                None => last_pct,
            }
        };
        Ok((pct, power))
    }

    /// Reads every fact under the root on the caller's thread, with the data folder's volume as
    /// given: a fixture tree has no volume of its own to measure. The fields `MachineProbe::facts`
    /// leaves to others are left empty, and `read_at` and `probe_ms` 0, as there.
    pub fn facts_on(&self, volume: io::Result<Volume>) -> Result<MachineFacts, ReadError> {
        read_facts(&self.root, volume)
    }

    /// The probe, measuring the data folder's volume with `measure` instead of [`read_volume`].
    #[cfg(test)]
    fn measuring_with(
        mut self,
        measure: impl Fn(&Path) -> io::Result<Volume> + Send + Sync + 'static,
    ) -> Self {
        self.measure = Measure(Arc::new(measure));
        self
    }
}

impl MachineProbe for LinuxMachineProbe {
    /// Every fact, the data folder's volume measured on the real file system, read on a thread
    /// of its own within `deadline`. A file every kernel provides that is unreadable is
    /// `PlatformError::Io`, naming it; past the deadline, `DeadlineExceeded`.
    fn facts(&self, deadline: Deadline) -> Result<MachineFacts, PlatformError> {
        let (root, data_dir) = (self.root.clone(), self.data_dir.clone());
        let measure = Arc::clone(&self.measure.0);
        Ok(self.passes.within(FACTS, deadline, move || read_facts(&root, measure(&data_dir)))??)
    }

    /// [`LinuxMachineProbe::load_within`] at [`DEFAULT_DEADLINE`], since the trait gives `load`
    /// no deadline.
    fn load(&self) -> Result<(u8, PowerState), PlatformError> {
        self.load_within(DEFAULT_DEADLINE)
    }

    /// The power source's and battery saver's changes, from the power daemons on the bridge's
    /// system bus, waiting at most [`DEFAULT_DEADLINE`] for the subscriptions and the first
    /// reading; and the display count's, from the kernel's uevents on a socket that opens and is
    /// counted from before this returns, the count within [`DEFAULT_DEADLINE`] too. The count
    /// comes first, so a call waits at most twice [`DEFAULT_DEADLINE`] in all, and one made on
    /// the bridge's own thread is refused only after it. A socket that does not open, or a count
    /// past its deadline, is no error: the watch reports its power changes alone, and the first
    /// such watch logs why. `Unavailable` without a bridge.
    fn watch(
        &self,
        sink: Box<dyn Fn(MachineChange) + Send + Sync>,
    ) -> Result<Subscription, PlatformError> {
        let bridge = self.bridge.as_ref().ok_or(PlatformError::Unavailable { what: WATCH })?;
        let root = self.root.clone();
        let count: Count = Arc::new(move || count_monitors(&root).unwrap_or(0));
        let listening = self.uevents.listen(count);
        let open = |buses: Buses| async move {
            let power = LinuxPower::new(&buses.system().await?).changes().await?;
            let displays = listening.map(DisplayChanges::new);
            Ok::<_, PlatformError>(MachineChanges::new(power).with_displays(displays))
        };
        bridge.watch(WATCH, DEFAULT_DEADLINE, open, sink)
    }
}

/// Measures the data folder's volume: [`read_volume`], but for a test's stand-in.
struct Measure(Arc<MeasureVolume>);

/// What [`Measure`] holds.
type MeasureVolume = dyn Fn(&Path) -> io::Result<Volume> + Send + Sync;

impl fmt::Debug for Measure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Measure")
    }
}

/// Reads every fact under `root`, with the data folder's volume as given.
fn read_facts(root: &SysRoot, volume: io::Result<Volume>) -> Result<MachineFacts, ReadError> {
    let meminfo = root.read("proc/meminfo").map_err(ReadError::io("/proc/meminfo"))?;
    let cpuinfo = root.read("proc/cpuinfo").map_err(ReadError::io("/proc/cpuinfo"))?;
    let totals = parse_meminfo(&meminfo);
    let total_kb =
        totals.total_kb.ok_or(ReadError::Missing { what: "/proc/meminfo", field: "MemTotal" })?;
    let mut degraded = Vec::new();
    let (os_build, kernel) = read_os(root, &mut degraded);
    let guest = guest(root, &kernel, &cpuinfo);
    let wsl = guest == Guest::Wsl;
    let commit_limit_mb = totals.commit_limit_kb.map_or_else(
        || {
            degraded.push("commit limit: /proc/meminfo has no CommitLimit line".to_owned());
            0
        },
        kb_to_mb,
    );
    let cpu = read_cpu(root, &cpuinfo, &mut degraded);
    let adapters = read_adapters(root, &kernel, &cpu, &mut degraded);
    let disk = match volume {
        Ok(volume) => DiskFacts {
            data_free_mb: volume.free_mb,
            data_total_mb: volume.total_mb,
            media: read_media(root, &volume, guest, &mut degraded),
        },
        Err(err) => {
            degraded.push(format!("disk: the data folder's volume is unreadable ({})", err.kind()));
            DiskFacts { data_free_mb: 0, data_total_mb: 0, media: DiskMedia::Unknown }
        }
    };
    let power = read_power(root, wsl, &mut degraded);
    let monitors = read_monitors(root, wsl, &mut degraded);
    Ok(MachineFacts {
        read_at: WallTime(0),
        probe_ms: 0,
        os: Platform::Linux,
        os_build,
        memory_total_mb: kb_to_mb(total_kb),
        commit_limit_mb,
        cpu,
        adapters,
        execution_providers: Vec::new(),
        disk,
        power,
        audio: AudioFacts::default(),
        monitors,
        degraded,
    })
}

/// Where Eileen's data folder is by default on Linux: `$XDG_DATA_HOME/eileen`, or
/// `~/.local/share/eileen` when `XDG_DATA_HOME` is unset, empty or relative (the XDG base
/// directory rules; docs/LINUX.md section 5). `None` without a home folder. `EILEEN_DATA_DIR`
/// and `--data-dir` are the runtime's to apply.
#[must_use]
pub fn default_data_dir() -> Option<PathBuf> {
    data_dir_from(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
}

/// [`default_data_dir`] from the two variables' values.
fn data_dir_from(xdg_data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute =
        |value: Option<OsString>| value.map(PathBuf::from).filter(|path| path.is_absolute());
    absolute(xdg_data_home)
        .or_else(|| absolute(home).map(|home| home.join(".local").join("share")))
        .map(|base| base.join("eileen"))
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, mpsc};
    use std::time::Duration;

    use eileen_platform::{Deadline, MachineProbe, PlatformError};

    use super::{LinuxMachineProbe, data_dir_from};
    use crate::SysRoot;

    /// A deadline no pass in these tests comes near, unless it is held.
    const LONG: Deadline = Deadline::after(Duration::from_secs(30));
    /// The deadline of a held pass: it passes whatever its length.
    const SHORT: Deadline = Deadline::after(Duration::from_millis(20));

    /// A probe of a root with no files: its pass measures the volume, the pass's argument, then
    /// ends at `/proc/meminfo`.
    fn probe() -> LinuxMachineProbe {
        LinuxMachineProbe::new(SysRoot::at("/nonexistent-eileen-root"), "/unused")
    }

    /// Whether `facts` is the answer of a pass that ran: no `/proc/meminfo` under the root.
    fn ran(facts: &Result<eileen_contracts::machine::MachineFacts, PlatformError>) -> bool {
        matches!(facts, Err(PlatformError::Io { what: "/proc/meminfo", .. }))
    }

    #[test]
    fn the_data_folders_volume_is_measured_on_the_facts_thread() {
        let (to_test, measured) = mpsc::sync_channel(1);
        let probe = probe().measuring_with(move |_: &Path| {
            let _ignored = to_test.send(std::thread::current().name().map(str::to_owned));
            Err(io::Error::from(io::ErrorKind::NotFound))
        });
        assert!(ran(&probe.facts(LONG)), "the pass ran");
        assert_eq!(measured.recv(), Ok(Some("eileen-facts".to_owned())), "not the caller's");
    }

    #[test]
    fn a_volume_that_never_answers_holds_the_facts_only_to_their_deadline() {
        // Room for every measure that could start, so none waits to report it.
        let (to_test, measuring) = mpsc::sync_channel(3);
        let (release, released) = mpsc::sync_channel::<()>(0);
        let released = Mutex::new(released);
        let probe = probe().measuring_with(move |_: &Path| {
            let _ignored = to_test.send(());
            // Held only on a thread of its own: on the caller's, it would hold the test itself.
            if std::thread::current().name() == Some("eileen-facts") {
                let _released = released.lock().map(|released| released.recv());
            }
            Err(io::Error::from(io::ErrorKind::NotFound))
        });
        let held = Err(PlatformError::DeadlineExceeded { call: "MachineProbe::facts" });
        assert_eq!(probe.facts(SHORT), held, "the call answers at its deadline");
        measuring.recv().unwrap();
        assert_eq!(probe.facts(SHORT), held, "and the next, which waits for the same measure");
        drop(release);
        assert!(ran(&probe.facts(LONG)), "once it ends, the next call measures and reads anew");
        assert_eq!(measuring.try_iter().count(), 1, "none for the second held call, one anew");
    }

    #[test]
    fn the_data_folder_follows_the_xdg_rules() {
        let some = |text: &str| Some(text.into());
        assert_eq!(
            data_dir_from(some("/data/xdg"), some("/home/sam")),
            Some(PathBuf::from("/data/xdg/eileen")),
            "XDG_DATA_HOME first"
        );
        assert_eq!(
            data_dir_from(None, some("/home/sam")),
            Some(PathBuf::from("/home/sam/.local/share/eileen")),
            "the default under HOME"
        );
        assert_eq!(
            data_dir_from(some("relative/dir"), some("/home/sam")),
            Some(PathBuf::from("/home/sam/.local/share/eileen")),
            "a relative XDG_DATA_HOME is ignored"
        );
        assert_eq!(
            data_dir_from(some(""), some("/home/sam")),
            Some(PathBuf::from("/home/sam/.local/share/eileen")),
            "an empty XDG_DATA_HOME is ignored"
        );
        assert_eq!(data_dir_from(None, None), None, "no home");
    }
}
