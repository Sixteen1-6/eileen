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
//!   [`LinuxMachineProbe::new`] reads `/proc/stat` once on its caller's thread, a kernel file no
//!   other process serves, so the first load's share covers the time since the probe was made.
//! - Given a bridge, `facts` and `load` take battery saver from the profiles daemon that runs on
//!   its system bus, the fact `watch` follows, a program's hold on `power-saver` included
//!   ([`LinuxPower::running_saver`]), within half the call's deadline and before the files, which
//!   get the rest. That call starts no daemon, so one the user stopped stays stopped. With no
//!   bridge, no system bus or no daemon running, the files give it, as they give the rest of the
//!   power state; with a daemon that runs and gives no answer, or a system bus that hangs or
//!   fails its connect, the files give it too, and the facts' `degraded` says why.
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
//! - Without a profiles daemon on the bus, `facts` and `load` read battery saver from sysfs (the
//!   `power` module), which does not see a program's hold on `power-saver`. `watch` keeps the
//!   last state it read from a daemon that stopped, so after the daemon stops the facts can
//!   differ from what it last reported.
//! - A profiles daemon that hangs costs `facts` and `load` half their deadline, on each call.
//! - `watch`'s sink runs on the bridge's thread, so it must not block, nor call the bridge, nor
//!   call `facts` or `load`, which call it.

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eileen_contracts::connectors::Platform;
use eileen_contracts::ids::WallTime;
use eileen_contracts::machine::{AudioFacts, DiskFacts, DiskMedia, MachineFacts, PowerState};
use eileen_dbus_linux::bounded::OneRead;
use eileen_dbus_linux::{Bridge, Buses, DEFAULT_DEADLINE};
use eileen_platform::{Deadline, MachineChange, MachineProbe, PlatformError, Subscription};
use eileen_stdx::clock::Clock as _;

use crate::adapters::read_adapters;
use crate::cpu::read_cpu;
use crate::disk::{Volume, read_media, read_volume};
use crate::displays::{Count, DisplayChanges, Uevents};
use crate::load::{CpuTimes, busy_pct, parse_proc_stat};
use crate::memory::{kb_to_mb, parse_meminfo};
use crate::monitors::{count_monitors, read_monitors};
use crate::os::{Guest, guest, read_os};
use crate::power::{RunningSaver, read_power};
use crate::upower::saver_unread;
use crate::{DbusError, LinuxPower, MachineChanges, ReadError, SysRoot};

/// What `facts` past its deadline names, as the fake probe names it.
const FACTS: &str = "MachineProbe::facts";
/// What `load` past its deadline names.
const LOAD: &str = "MachineProbe::load";
/// What `watch`'s errors name.
const WATCH: &str = "machine-change watch";
/// What the battery saver reading names past its deadline.
const SAVER: &str = "battery saver reading";

/// Reads the machine's facts on Linux (BUILD.md section 2.16), its load, and, given a bridge,
/// its changes.
#[derive(Debug)]
pub struct LinuxMachineProbe {
    root: SysRoot,
    data_dir: PathBuf,
    /// What measures the data folder's volume, inside the facts' pass.
    measure: Measure,
    /// The CPU times at the previous [`load_within`](Self::load_within), or when the probe was
    /// made, and the share that call reported (0 before the first); `None` only while
    /// `/proc/stat` has not been read since the probe was made, its read in `new` having failed.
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
    /// A probe that reads under `root` and measures the volume of `data_dir`, priming the CPU
    /// times from `/proc/stat` so that the first load covers the time since. Where that read
    /// fails, nothing is primed, and the first load that reads the file covers the time since
    /// boot. Its `watch` is `Unavailable`, and its battery saver the files', until
    /// [`Self::with_bridge`] gives it a bridge.
    #[must_use]
    pub fn new(root: SysRoot, data_dir: impl Into<PathBuf>) -> Self {
        // Not an error of `new`, since the facts need no `/proc/stat`: a load names the file,
        // as every load does, while it stays unreadable.
        let primed = cpu_times(&root).ok().map(|now| (now, 0));
        Self {
            root,
            data_dir: data_dir.into(),
            measure: Measure(Arc::new(read_volume)),
            cpu: Mutex::new(primed),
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

    /// The probe, with `watch` following the power daemons on `bridge`'s system bus, and `facts`
    /// and `load` taking battery saver from the profiles daemon that runs there.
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
    /// `MachineProbe::load` gives every 30 s, at [`DEFAULT_DEADLINE`]. Battery saver is asked of
    /// the profiles daemon that runs, given a bridge, within half of `deadline`; the power files
    /// are read next, on a named thread within what is left of it (past it, `DeadlineExceeded`
    /// naming `MachineProbe::load`, and the share is left for the next call); then `/proc/stat`
    /// on the caller's thread. The first share covers the time since the probe was made
    /// ([`Self::new`]); a call before another clock tick has passed repeats the previous share,
    /// 0 before the first. Unreadable power facts are not reported here: the facts' `degraded`
    /// list names them.
    pub fn load_within(&self, deadline: Deadline) -> Result<(u8, PowerState), PlatformError> {
        let (running, left) = self.running_saver(deadline);
        let root = self.root.clone();
        let power = self
            .power
            .within(LOAD, left, move || read_power(&root, false, running, &mut Vec::new()))?;
        let now = cpu_times(&self.root)?;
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
    /// leaves to others are left empty, and `read_at` and `probe_ms` 0, as there. Battery saver
    /// comes from the files alone: no daemon is asked.
    pub fn facts_on(&self, volume: io::Result<Volume>) -> Result<MachineFacts, ReadError> {
        read_facts(&self.root, volume, RunningSaver::NotRunning)
    }

    /// Battery saver from the profiles daemon that runs on the bridge's system bus, asked within
    /// half of `deadline`, so a daemon that hangs leaves the files the other half; and what is
    /// left of `deadline` once it answered. Without a bridge, nothing is asked.
    fn running_saver(&self, deadline: Deadline) -> (RunningSaver, Deadline) {
        let Some(bridge) = self.bridge.as_ref() else {
            return (RunningSaver::NotRunning, deadline);
        };
        let clock = eileen_stdx::clock::system();
        let start = clock.mono();
        let half = Deadline::after(deadline.budget() / 2);
        let answer = bridge.call(SAVER, half, |buses: Buses| async move {
            match buses.system().await {
                Ok(bus) => Ok(Some(LinuxPower::new(&bus).running_saver().await)),
                Err(error) => unconnected(error),
            }
        });
        let spent = Duration::from_nanos(clock.mono().0.saturating_sub(start.0));
        (saver_of(answer), Deadline::after(deadline.budget().saturating_sub(spent)))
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
    /// of its own within `deadline`, once battery saver has been asked of the profiles daemon
    /// that runs, given a bridge, within half of it. A file every kernel provides that is
    /// unreadable is `PlatformError::Io`, naming it; past the deadline, `DeadlineExceeded`. A
    /// daemon past its half is no error: the files give battery saver, and `degraded` says why.
    fn facts(&self, deadline: Deadline) -> Result<MachineFacts, PlatformError> {
        let (running, left) = self.running_saver(deadline);
        let (root, data_dir) = (self.root.clone(), self.data_dir.clone());
        let measure = Arc::clone(&self.measure.0);
        let pass = move || read_facts(&root, measure(&data_dir), running);
        Ok(self.passes.within(FACTS, left, pass)??)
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

/// The battery saver reading's answer when connecting to the system bus failed with `error`.
/// With no system bus to connect to (no address, or no socket where it says) there is none to
/// ask, and the files answer, as without a bridge. A bus that hangs past its connect's own bound
/// is one past this call's half. A bus that is there and failed its connect otherwise, its
/// handshake or `Hello`, is named, as a failed reading is.
fn unconnected(error: DbusError) -> Result<Option<Result<bool, DbusError>>, PlatformError> {
    match error {
        DbusError::Unavailable { .. } => Ok(None),
        DbusError::DeadlineExceeded { .. } => Err(PlatformError::DeadlineExceeded { call: SAVER }),
        error @ (DbusError::Refused { .. }
        | DbusError::NotFound { .. }
        | DbusError::Invalid { .. }
        | DbusError::Io { .. }) => Ok(Some(Err(error))),
    }
}

/// What the bridge's answer to the battery saver reading says: the daemon's answer, none to
/// ask (no system bus, or no daemon under either name), or why one that runs gave none.
fn saver_of(answer: Result<Option<Result<bool, DbusError>>, PlatformError>) -> RunningSaver {
    match answer {
        Ok(Some(Ok(on))) => RunningSaver::Answered(on),
        Ok(None | Some(Err(DbusError::Unavailable { .. }))) => RunningSaver::NotRunning,
        Ok(Some(Err(error))) => RunningSaver::Failed(saver_unread(&error)),
        // Connecting to the bus is part of the job, so a bus that hangs ends here too.
        Err(PlatformError::DeadlineExceeded { .. }) => RunningSaver::Failed(
            "battery saver: the system bus or the power-profiles daemon did not answer in time; \
             taken from the files"
                .to_owned(),
        ),
        // The bridge's own: its thread has ended, the job ended without answering, or the call
        // came from the bridge's thread, a sink's.
        Err(error) => RunningSaver::Failed(format!(
            "battery saver: the D-Bus bridge failed ({error}); taken from the files"
        )),
    }
}

/// The whole machine's CPU times from `/proc/stat` under `root`, an unreadable file or one
/// without its `cpu` line named as the facts' reads name theirs.
fn cpu_times(root: &SysRoot) -> Result<CpuTimes, ReadError> {
    let text = root.read("proc/stat").map_err(ReadError::io("/proc/stat"))?;
    parse_proc_stat(&text).ok_or(ReadError::Missing { what: "/proc/stat", field: "cpu" })
}

/// Reads every fact under `root`, with the data folder's volume as given and battery saver
/// from `running` when it answered.
fn read_facts(
    root: &SysRoot,
    volume: io::Result<Volume>,
    running: RunningSaver,
) -> Result<MachineFacts, ReadError> {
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
    let power = read_power(root, wsl, running, &mut degraded);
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

    use super::{LinuxMachineProbe, data_dir_from, saver_of, unconnected};
    use crate::power::RunningSaver;
    use crate::{DbusError, SysRoot};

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
    fn the_bridges_answer_gives_the_daemons_saver_or_leaves_it_to_the_files() {
        let what = "the power-profiles daemon";
        let failed = |entry: &str| RunningSaver::Failed(entry.to_owned());
        assert_eq!(saver_of(Ok(Some(Ok(true)))), RunningSaver::Answered(true), "the daemon's");
        assert_eq!(saver_of(Ok(None)), RunningSaver::NotRunning, "no system bus");
        let absent = DbusError::Unavailable { what };
        assert_eq!(saver_of(Ok(Some(Err(absent)))), RunningSaver::NotRunning, "no daemon runs");
        let refused = DbusError::Refused { what, reason: "not authorized" };
        assert_eq!(
            saver_of(Ok(Some(Err(refused)))),
            failed(
                "battery saver: the power-profiles daemon refused the reading (not authorized); \
                 taken from the files"
            ),
            "one that runs and refused, in the power reading's words"
        );
        let late = PlatformError::DeadlineExceeded { call: "battery saver reading" };
        assert_eq!(
            saver_of(Err(late)),
            failed(
                "battery saver: the system bus or the power-profiles daemon did not answer in \
                 time; taken from the files"
            ),
            "past its half of the deadline"
        );
        let ended = PlatformError::Unavailable { what: "the D-Bus bridge" };
        assert_eq!(
            saver_of(Err(ended)),
            failed(
                "battery saver: the D-Bus bridge failed (the D-Bus bridge is not available \
                 here); taken from the files"
            ),
            "the bridge's thread has ended"
        );
    }

    #[test]
    fn only_a_system_bus_that_is_not_there_leaves_battery_saver_to_the_files_unnamed() {
        let what = "the system bus";
        let failed = |entry: &str| RunningSaver::Failed(entry.to_owned());
        let absent = DbusError::Unavailable { what };
        assert_eq!(saver_of(unconnected(absent)), RunningSaver::NotRunning, "no system bus");
        let hung = DbusError::DeadlineExceeded { call: what };
        assert_eq!(
            saver_of(unconnected(hung)),
            failed(
                "battery saver: the system bus or the power-profiles daemon did not answer in \
                 time; taken from the files"
            ),
            "a bus that hangs past its connect's bound"
        );
        let broken = DbusError::Io { what, detail: "handshake failed".to_owned() };
        assert_eq!(
            saver_of(unconnected(broken)),
            failed("battery saver: the system bus failed (handshake failed); taken from the files"),
            "a bus that is there and refused the handshake"
        );
        let reset = DbusError::Io { what, detail: "connection reset".to_owned() };
        assert_eq!(
            saver_of(unconnected(reset)),
            failed("battery saver: the system bus failed (connection reset); taken from the files"),
            "a bus that reset the connection during `Hello`"
        );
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
