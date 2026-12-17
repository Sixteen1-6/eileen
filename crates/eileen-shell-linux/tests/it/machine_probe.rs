//! `MachineProbe` on Linux through `LinuxMachineProbe`: the facts and the load's power read
//! within a deadline, with a FIFO that no one writes standing in for a read a hung mount or
//! device holds; and the changes `watch` reports, from the fake power daemons of the `upower`
//! module, first as the stream `MachineChanges`, then through a bridge on the private bus, called
//! from the test's thread as the core calls it.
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
use eileen_dbus_linux::Bridge;
use eileen_dbus_linux::testing::{PrivateBus, round_trip};
use eileen_platform::{Deadline, MachineChange, MachineProbe, PlatformError};
use eileen_shell_linux::{LinuxMachineProbe, MachineChanges, SysRoot, read_volume};
use rustix::fs::{CWD, Mode, mkfifoat};
use tokio::time::Instant;

use crate::tree;
use crate::upower::{
    PROFILES_NAME, Profiles, UPOWER_NAME, current, follow, laptop, set_on_battery, set_profile,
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
    let held = Err(PlatformError::DeadlineExceeded { call: "MachineProbe::load" });
    assert_eq!(probe.load_within(SHORT), held, "the call answers at its deadline");
    assert_eq!(probe.load_within(SHORT), held, "and the next, which waits for the same read");
    // As many idle ticks again: 30% busy since boot, and none since the fixture's 60%.
    let stat = root.join("proc/stat");
    let busy_since_boot = std::fs::read_to_string(&stat).unwrap().replacen(" 3699 ", " 13089 ", 1);
    std::fs::write(&stat, busy_since_boot).unwrap();
    release(&status, &text);
    let on_battery_saver = PowerState { has_battery: true, on_battery: true, battery_saver: true };
    assert_eq!(
        probe.load_within(LONG),
        Ok((30, on_battery_saver)),
        "a read anew, and the share since boot, which the held calls left"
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
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
        let runtime = runtime.unwrap();
        let services = runtime.block_on(async {
            vec![laptop(bus, false).await.0, current(bus, Profiles::active("balanced")).await]
        });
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
