//! `MachineProbe` on Linux through `LinuxMachineProbe`: the facts and the load's power read
//! within a deadline, with a FIFO that no one writes standing in for a read a hung mount or
//! device holds; and the changes `watch` reports, from the fake power daemons of the `upower`
//! module, first as the stream `MachineChanges`, then through a bridge on the private bus, called
//! from the test's thread as the core calls it; and battery saver in the facts and the load
//! through the same bridge: a program's hold on the profiles daemon, a daemon that stopped, which
//! a monitor of the bus shows is not started again, one asked for its profile alone, one that
//! does not answer, a system bus that hangs, and none.
//!
//! The stream's tests run in tokio's paused time and wait for each change with no timer of their
//! own: the signals pass through the private bus's `dbus-daemon`, another process, so a timer
//! would let paused time move on to it while a signal is on its way. nextest's slow-timeout ends
//! a wait for a change that never comes, and a paused clock that never moved shows that every
//! change came from a signal, none from a timer of the probe's. The bridge runs its own runtime
//! in real time on its own thread, so the trait's test waits for each change at most [`WAIT`].

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use eileen_contracts::connectors::Platform;
use eileen_contracts::ids::WallTime;
use eileen_contracts::machine::{AudioFacts, MachineFacts, PowerState};
use eileen_dbus_linux::testing::{PrivateBus, SilentBus, round_trip};
use eileen_dbus_linux::{Bridge, Names, owner_changes};
use eileen_platform::{Deadline, MachineChange, MachineProbe, PlatformError};
use eileen_shell_linux::{LinuxMachineProbe, MachineChanges, SysRoot, read_volume};
use rustix::fs::{CWD, Mode, mkfifoat};
use tokio::time::Instant;
use zbus::Message;

use crate::tree;
use crate::upower::{
    Monitor, PROFILES_NAME, Profiles, UPOWER_NAME, calls, current, described, follow, hold_saver,
    laptop, may_start_a_daemon, owner, set_on_battery, set_profile, stopped_in,
};

/// A deadline no read of a fixture tree comes near.
const LONG: Deadline = Deadline::after(Duration::from_secs(30));
/// The deadline of a read that never returns: it passes whatever its length, and a short one
/// keeps the test short.
const SHORT: Deadline = Deadline::after(Duration::from_millis(100));
/// How long the trait's test waits for a change it expects, far longer than one takes.
const WAIT: Duration = Duration::from_secs(10);

/// A data folder of the test's own that does not exist yet, on the volume the tests run on.
pub(super) fn data_dir(test: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("machine_probe").join(test).join("eileen")
}

/// `facts` with its free space set aside: other tests write to the same volume meanwhile.
fn without_free_space(mut facts: MachineFacts) -> MachineFacts {
    facts.disk.data_free_mb = 0;
    facts
}

#[test]
fn facts_within_the_deadline_measure_the_data_folders_volume_and_leave_the_rest_to_others() {
    let root = tree::build("intel-hybrid-laptop", "probe_facts");
    let data = data_dir("facts");
    let probe = LinuxMachineProbe::new(SysRoot::at(root), &data);
    let facts = probe.facts(LONG).unwrap();
    assert_eq!(facts.os, Platform::Linux, "Linux");
    assert_eq!(facts.cpu.performance_cores(), 6, "the fixture's processor");
    assert!(facts.disk.data_total_mb > 0, "the real volume, measured at the nearest parent");
    assert_eq!((facts.read_at, facts.probe_ms), (WallTime(0), 0), "the caller stamps these");
    assert_eq!(facts.audio, AudioFacts::default(), "the audio component reports the endpoints");
    assert!(facts.execution_providers.is_empty(), "the speech process reports the providers");
    let on_the_callers_thread = probe.facts_on(read_volume(&data)).unwrap();
    assert_eq!(
        without_free_space(facts),
        without_free_space(on_the_callers_thread),
        "the same pass as on the caller's thread"
    );
}

/// Replaces the file at `path` with a FIFO that no one writes, and answers the file's text.
pub(super) fn hold(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap();
    // Opening a FIFO to read waits for a writer, as a read of a hung device waits for it.
    std::fs::remove_file(path).unwrap();
    mkfifoat(CWD, path, Mode::RUSR | Mode::WUSR).unwrap();
    text
}

/// Releases the read waiting on the FIFO at `path`, then puts the file's `text` back.
pub(super) fn release(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_read_that_never_returns_passes_the_deadline_and_is_left_to_its_thread() {
    let root = tree::build("intel-hybrid-laptop", "probe_held_read");
    let meminfo = root.join("proc/meminfo");
    let text = hold(&meminfo);
    let probe = LinuxMachineProbe::new(SysRoot::at(&root), data_dir("held_read"));
    let held = Err(PlatformError::DeadlineExceeded { call: "MachineProbe::facts" });
    assert_eq!(probe.facts(SHORT), held, "the call answers at its deadline");
    assert_eq!(probe.facts(SHORT), held, "and the next, which waits for the same read");
    // The writer meets the read that waits, which then goes on and ends.
    release(&meminfo, &text);
    assert!(probe.facts(LONG).is_ok(), "the next call reads again, on a thread of its own");
}

#[test]
fn a_power_file_that_never_answers_holds_the_load_only_to_its_deadline() {
    let root = tree::build("intel-hybrid-laptop", "probe_held_load");
    // A battery's `status` runs the embedded controller's ACPI methods, which a hang holds.
    let status = root.join("sys/class/power_supply/BAT0/status");
    let text = hold(&status);
    let probe = LinuxMachineProbe::new(SysRoot::at(&root), data_dir("held_load"));
    // 200 ticks past the counters the probe primed, 100 of them busy, which a held call that
    // read `/proc/stat` would keep as its baseline.
    let stat = root.join("proc/stat");
    std::fs::write(&stat, "cpu  4805 356 584 3799 23 0 23 0 0 0\n").unwrap();
    let held = Err(PlatformError::DeadlineExceeded { call: "MachineProbe::load" });
    assert_eq!(probe.load_within(SHORT), held, "the call answers at its deadline");
    assert_eq!(probe.load_within(SHORT), held, "and the next, which waits for the same read");
    // 800 ticks more, 150 of them busy: 25% since the primed counters (250 of 1,000), where a
    // baseline the held calls kept would give 19% (150 of 800), and since boot 57%.
    std::fs::write(&stat, "cpu  4955 356 584 4449 23 0 23 0 0 0\n").unwrap();
    release(&status, &text);
    let on_battery_saver = PowerState { has_battery: true, on_battery: true, battery_saver: true };
    assert_eq!(
        probe.load_within(LONG),
        Ok((25, on_battery_saver)),
        "a read anew, and the share since the probe was made, which the held calls left"
    );
}

#[test]
fn a_root_without_meminfo_is_an_io_error_naming_it() {
    let root = tree::build("ubuntu-vm-qemu", "probe_no_meminfo");
    std::fs::remove_file(root.join("proc/meminfo")).unwrap();
    let probe = LinuxMachineProbe::new(SysRoot::at(root), data_dir("no_meminfo"));
    assert!(
        matches!(probe.facts(LONG), Err(PlatformError::Io { what: "/proc/meminfo", .. })),
        "no facts at all"
    );
}

#[test]
fn watch_without_a_bridge_is_unavailable() {
    let probe = LinuxMachineProbe::new(SysRoot::system(), data_dir("no_bridge"));
    let watch = probe.watch(Box::new(|_change| {}));
    assert_eq!(
        watch.err(),
        Some(PlatformError::Unavailable { what: "machine-change watch" }),
        "nothing to follow the daemons on"
    );
}

/// The next change `changes` yields, with no timer: nextest's slow-timeout ends a wait for one
/// that never comes.
async fn next(changes: &mut MachineChanges) -> Option<MachineChange> {
    changes.next().await
}

#[tokio::test(start_paused = true)]
async fn the_power_states_changes_are_the_power_source_and_battery_saver() {
    let start = Instant::now();
    let bus = PrivateBus::start();
    let (upower, _) = laptop(&bus, false).await;
    let profiles = current(&bus, Profiles::active("balanced")).await;
    let client = bus.connect().await;
    let mut changes = MachineChanges::new(follow(&client).await);

    set_on_battery(&upower, true).await;
    assert_eq!(next(&mut changes).await, Some(MachineChange::PowerSource), "unplugged");
    set_profile(&profiles, "power-saver").await;
    assert_eq!(next(&mut changes).await, Some(MachineChange::BatterySaver), "the saver profile");

    // Both signals wait together, so one reading of both daemons changes both facts.
    set_on_battery(&upower, false).await;
    set_profile(&profiles, "balanced").await;
    round_trip(&client, Some(UPOWER_NAME)).await;
    round_trip(&client, Some(PROFILES_NAME)).await;
    assert_eq!(next(&mut changes).await, Some(MachineChange::PowerSource), "plugged in, first");
    assert_eq!(next(&mut changes).await, Some(MachineChange::BatterySaver), "and the saver off");

    client.close().await.unwrap();
    assert_eq!(next(&mut changes).await, None, "the changes end with the connection");
    assert_eq!(start.elapsed(), Duration::ZERO, "every change came from a signal, not a timer");
}

#[tokio::test(start_paused = true)]
async fn the_changes_start_from_the_power_streams_first_reading() {
    let start = Instant::now();
    let bus = PrivateBus::start();
    let (upower, _) = laptop(&bus, false).await;
    // Battery saver on from the start: from any other state, a change would also name it.
    let _profiles = current(&bus, Profiles::active("power-saver")).await;
    let client = bus.connect().await;
    let mut changes = MachineChanges::new(follow(&client).await);

    set_on_battery(&upower, true).await;
    assert_eq!(next(&mut changes).await, Some(MachineChange::PowerSource), "unplugged");
    set_on_battery(&upower, false).await;
    assert_eq!(next(&mut changes).await, Some(MachineChange::PowerSource), "only the source");
    assert_eq!(start.elapsed(), Duration::ZERO, "every change came from a signal, not a timer");
}

/// The fake daemons, on a runtime of their own whose workers serve them while the test's thread
/// waits on the probe; dropped inside that runtime, a panicking test's included.
pub(super) struct Daemons {
    runtime: tokio::runtime::Runtime,
    /// `UPower`'s connection, then the profiles daemon's.
    services: Vec<zbus::Connection>,
}

impl Daemons {
    /// A laptop on mains power with the balanced profile.
    pub(super) fn start(bus: &PrivateBus) -> Self {
        let runtime = daemons_runtime();
        let services = runtime.block_on(async {
            vec![laptop(bus, false).await.0, current(bus, Profiles::active("balanced")).await]
        });
        Self { runtime, services }
    }

    /// A laptop on mains power whose profiles daemon owns its name and answers no call, as one
    /// that has hung.
    fn hung(bus: &PrivateBus) -> Self {
        let runtime = daemons_runtime();
        let services = runtime
            .block_on(async { vec![laptop(bus, false).await.0, owner(bus, PROFILES_NAME).await] });
        Self { runtime, services }
    }

    /// Sets `UPower`'s `OnBattery` and signals it.
    pub(super) fn set_on_battery(&self, on_battery: bool) {
        self.runtime.block_on(set_on_battery(&self.services[0], on_battery));
    }

    /// Sets the active profile and signals it.
    pub(super) fn set_profile(&self, active: &'static str) {
        self.runtime.block_on(set_profile(&self.services[1], active));
    }

    /// Holds `power-saver` on the profiles daemon, as GNOME does when the battery runs low, or
    /// releases the hold back to the balanced profile, and signals it.
    pub(super) fn hold_saver(&self, held: bool) {
        self.runtime.block_on(hold_saver(&self.services[1], held));
    }

    /// Stops the profiles daemon, as its user does with `systemctl stop`, and waits until the bus
    /// has seen it go.
    fn stop_profiles(&self, bus: &PrivateBus) {
        self.runtime.block_on(async {
            let client = bus.connect().await;
            let mut owners = owner_changes(&client, Names::Name(PROFILES_NAME)).await.unwrap();
            self.services[1].clone().close().await.unwrap();
            stopped_in(&mut owners).await;
        });
    }

    /// What `steps` answer, and the calls that every connection on `bus` made while they ran,
    /// which a monitor on the daemons' runtime sees.
    fn calls_during<T>(&self, bus: &PrivateBus, steps: impl FnOnce() -> T) -> (T, Vec<Message>) {
        let (mut monitor, client) =
            self.runtime.block_on(async { (Monitor::of_everyone(bus).await, bus.connect().await) });
        let answer = steps();
        let seen = self.runtime.block_on(monitor.seen(&client));
        let _context = self.runtime.enter();
        drop((monitor, client));
        (answer, seen)
    }
}

/// The runtime the fake daemons run on, whose workers serve them while the test's thread waits.
fn daemons_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

impl Drop for Daemons {
    fn drop(&mut self) {
        // The connections end inside their runtime's context.
        let _context = self.runtime.enter();
        self.services.clear();
    }
}

#[test]
fn watch_reports_each_change_through_the_bridge_until_its_subscription_drops() {
    let bus = PrivateBus::start();
    let daemons = Daemons::start(&bus);
    let bridge = Bridge::on_private_bus(&bus).unwrap();
    let probe = LinuxMachineProbe::new(SysRoot::system(), data_dir("watch")).with_bridge(bridge);
    let (heard, hear) = mpsc::sync_channel(8);
    let watch = probe
        .watch(Box::new(move |change| {
            let _ignored = heard.try_send(change);
        }))
        .unwrap();

    daemons.set_on_battery(true);
    assert_eq!(hear.recv_timeout(WAIT), Ok(MachineChange::PowerSource), "unplugged");
    daemons.set_profile("power-saver");
    assert_eq!(hear.recv_timeout(WAIT), Ok(MachineChange::BatterySaver), "the saver profile");

    drop(watch);
    assert_eq!(
        hear.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "the bridge dropped the sink with the subscription"
    );
}

/// What the facts name when the profiles daemon did not answer within half their deadline.
const SAVER_LATE: &str = "battery saver: the system bus or the power-profiles daemon did not \
                          answer in time; taken from the files";
/// Each call's deadline when the daemon never answers: it waits out its half, and the files get
/// the other 1.5 s. With 1 s, a loaded runner's files once took longer than their 500 ms.
const PAST_THE_HALF: Deadline = Deadline::after(Duration::from_secs(3));

/// A probe of the laptop fixture's tree, built afresh for the test `test`, on `bridge`.
fn bridged(test: &str, bridge: Bridge) -> (LinuxMachineProbe, PathBuf) {
    let root = tree::build("intel-hybrid-laptop", test);
    (LinuxMachineProbe::new(SysRoot::at(&root), data_dir(test)).with_bridge(bridge), root)
}

/// Battery saver as the facts and then the load give it.
fn saver_of(probe: &LinuxMachineProbe) -> (bool, bool) {
    let facts = probe.facts(LONG).unwrap();
    let (_, loaded) = probe.load_within(LONG).unwrap();
    (facts.power.battery_saver, loaded.battery_saver)
}

#[test]
fn a_programs_hold_on_power_saver_shows_in_the_facts_and_the_load() {
    let bus = PrivateBus::start();
    let daemons = Daemons::start(&bus);
    let (probe, root) = bridged("probe_saver_held", Bridge::on_private_bus(&bus).unwrap());
    // The files of a laptop whose user chose the balanced profile, which a hold does not change.
    std::fs::write(root.join("sys/firmware/acpi/platform_profile"), "balanced\n").unwrap();
    let state = root.join("var/lib/power-profiles-daemon/state.ini");
    std::fs::write(state, "[State]\nProfile=balanced\n").unwrap();
    assert_eq!(saver_of(&probe), (false, false), "the balanced profile");

    daemons.hold_saver(true);
    let facts = probe.facts(LONG).unwrap();
    assert!(facts.power.battery_saver, "the hold, which no file shows");
    let entries: Vec<&String> =
        facts.degraded.iter().filter(|entry| entry.starts_with("battery saver")).collect();
    assert!(entries.is_empty(), "read from the daemon, not degraded: {entries:?}");
    assert!(probe.load_within(LONG).unwrap().1.battery_saver, "and the load's");
    daemons.hold_saver(false);
    assert_eq!(saver_of(&probe), (false, false), "released");
}

#[test]
fn a_profiles_daemon_that_stopped_is_not_started_again_by_the_facts_or_the_load() {
    let bus = PrivateBus::start();
    let daemons = Daemons::start(&bus);
    // The fixture's files say battery saver is on; the running daemon's balanced profile wins.
    let (probe, _root) = bridged("probe_saver_stopped", Bridge::on_private_bus(&bus).unwrap());
    assert_eq!(saver_of(&probe), (false, false), "the running daemon's answer");

    daemons.stop_profiles(&bus);
    let (saver, seen) = daemons.calls_during(&bus, || saver_of(&probe));
    assert_eq!(saver, (true, true), "with no daemon running, the files' answer");
    let starting: Vec<String> =
        calls(&seen).into_iter().filter(|call| may_start_a_daemon(call)).map(described).collect();
    assert_eq!(starting, Vec::<String>::new(), "no call the bus could start the daemon for");
    let made: Vec<String> = calls(&seen).into_iter().map(described).collect();
    let asked = made.iter().filter(|call| *call == "GetNameOwner to org.freedesktop.DBus").count();
    assert!(asked >= 2, "the facts and the load asked who owns the name: {made:?}");
}

#[test]
fn the_facts_and_the_load_read_the_running_daemons_profile_alone() {
    let bus = PrivateBus::start();
    let daemons = Daemons::start(&bus);
    let (probe, _root) = bridged("probe_saver_profile", Bridge::on_private_bus(&bus).unwrap());
    let (saver, seen) = daemons.calls_during(&bus, || saver_of(&probe));
    assert_eq!(saver, (false, false), "the running daemon's balanced profile");
    let read: Vec<String> = calls(&seen).into_iter().filter_map(profile_property).collect();
    assert_eq!(read, ["ActiveProfile", "ActiveProfile"], "one each, not who holds it: {read:?}");
}

/// The profiles daemon's property that `call` gets, if it gets one of them.
fn profile_property(call: &Message) -> Option<String> {
    call.header().member().filter(|member| *member == "Get")?;
    let body = call.body();
    let (_, property) = body.deserialize::<(&str, &str)>().ok()?;
    property.starts_with("ActiveProfile").then(|| property.to_owned())
}

#[test]
fn a_profiles_daemon_that_does_not_answer_leaves_battery_saver_to_the_files() {
    let bus = PrivateBus::start();
    let _daemons = Daemons::hung(&bus);
    let (probe, _root) = bridged("probe_saver_hung", Bridge::on_private_bus(&bus).unwrap());
    // Half of each call's deadline for the daemon, which never answers, and the rest for the files.
    let facts = probe.facts(PAST_THE_HALF).unwrap();
    assert!(facts.power.battery_saver, "the fixture's files: the low-power platform profile");
    assert!(facts.degraded.contains(&SAVER_LATE.to_owned()), "named: {:?}", facts.degraded);
    let (_, loaded) = probe.load_within(PAST_THE_HALF).unwrap();
    assert!(loaded.battery_saver, "the load's from the files too");
}

#[test]
fn without_a_system_bus_battery_saver_comes_from_the_files_as_without_a_bridge() {
    // A bus at a socket that does not exist: connecting fails at once.
    let nowhere = "unix:path=/nonexistent-eileen-bus/socket";
    let (bridged, root) =
        bridged("probe_saver_no_bus", Bridge::on_addresses(nowhere, nowhere).unwrap());
    let alone = LinuxMachineProbe::new(SysRoot::at(&root), data_dir("probe_saver_no_bus"));
    assert_eq!(
        without_free_space(bridged.facts(LONG).unwrap()),
        without_free_space(alone.facts(LONG).unwrap()),
        "the same facts, their degraded entries included"
    );
    assert_eq!(
        bridged.load_within(LONG).unwrap().1,
        alone.load_within(LONG).unwrap().1,
        "the same power state"
    );
}

#[test]
fn a_system_bus_that_hangs_leaves_battery_saver_to_the_files() {
    // A bus that takes the connect and never answers its handshake.
    let silent = SilentBus::start();
    let bridge = Bridge::on_addresses(silent.address(), silent.address()).unwrap();
    let (probe, _root) = bridged("probe_saver_silent_bus", bridge);
    let facts = probe.facts(PAST_THE_HALF).unwrap();
    assert!(facts.power.battery_saver, "the fixture's files: the low-power platform profile");
    assert!(facts.degraded.contains(&SAVER_LATE.to_owned()), "named: {:?}", facts.degraded);
    let (_, loaded) = probe.load_within(PAST_THE_HALF).unwrap();
    assert!(loaded.battery_saver, "the load's from the files too");
}
