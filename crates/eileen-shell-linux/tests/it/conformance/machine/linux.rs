//! The suite on `LinuxMachineProbe` over the `intel-hybrid-laptop` fixture's tree, measuring a data
//! folder of the test's own on the volume the tests run on, with its `watch` on a bridge to the
//! private bus, where the fake `UPower` and power-profiles-daemon of the `upower` module serve a
//! laptop on mains power with the balanced profile. The stage puts the tree's power files in the
//! same state and changes the two together, as the kernel and the daemons would: the facts and the
//! load read the tree, battery saver from the profiles daemon, and `watch` follows the daemons. The
//! OS's switch of battery saver is a program's hold on the daemon, which no file shows, since the
//! laptop has no ACPI platform profile. A display is plugged in as in `displays`: the stage marks a
//! connector of the tree connected and sends the kernel's hotplug uevent on the socket it gave the
//! probe. A read is held as in `machine_probe`, by a FIFO that no one writes in place of
//! `/proc/meminfo`.
//!
//! The bridge runs in real time on its own thread, and the suite waits for each change it caused
//! with no timer: nextest's slow-timeout ends a wait for one that never comes. The probe and its
//! bridge drop before the daemons and the bus.

use std::path::{Path, PathBuf};

use eileen_contracts::machine::PowerState;
use eileen_dbus_linux::Bridge;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_shell_linux::{LinuxMachineProbe, SysRoot};

use super::suite::{self, MachineStage};
use super::verdict::{Lacks, Verdict};
use crate::displays::{Kernel, PORT, set_status};
use crate::machine_probe::{Daemons, data_dir, hold, release};
use crate::tree;

/// The fixture's total memory, its `MemTotal` of 16,115,104 kB in whole MB.
const MEMORY_TOTAL_MB: u32 = 15_737;

/// The ticks of the tree's `cpu` line that the stage moves: user, then idle.
const CPU_START: (u64, u64) = (4_705, 3_699);

/// How many clock ticks pass between two loads the stage sets.
const TICKS: u64 = 1_000;

/// `LinuxMachineProbe` over a fixture tree of the test's own, the daemons its `watch` follows,
/// the kernel it hears, and what the stage keeps of the tree.
struct OnAFixture {
    probe: LinuxMachineProbe,
    daemons: Daemons,
    kernel: Kernel,
    _bus: PrivateBus,
    root: PathBuf,
    /// The power state the facts should show, an OS's hold on battery saver included.
    power: PowerState,
    /// Battery saver as its user chose it, which the daemon's saved state, a file, keeps.
    user_saver: bool,
    /// The text of `/proc/meminfo` while a FIFO holds its place.
    held: Option<String>,
    cpu: (u64, u64),
}

impl OnAFixture {
    /// The laptop fixture, built afresh for the test `test`, on mains power with the balanced
    /// profile, as the daemons start.
    fn new(test: &str) -> Self {
        let root = tree::build("intel-hybrid-laptop", test);
        let bus = PrivateBus::start();
        let daemons = Daemons::start(&bus);
        let bridge = Bridge::on_private_bus(&bus).unwrap();
        let kernel = Kernel::default();
        let probe = LinuxMachineProbe::new(SysRoot::at(&root), data_dir(test))
            .with_bridge(bridge)
            .hearing_uevents_from(kernel.open());
        let power = PowerState { has_battery: true, on_battery: true, battery_saver: false };
        let (user_saver, held, cpu) = (false, None, CPU_START);
        let mut stage =
            Self { probe, daemons, kernel, _bus: bus, root, power, user_saver, held, cpu };
        stage.write_power(false, false);
        stage
    }

    /// Writes the tree's power files for a laptop on battery or mains power, with battery saver
    /// on or off as its user chose: the AC adapter and the battery, and the profiles daemon's
    /// saved state. The laptop's firmware has no ACPI platform profile, as many have none, so the
    /// tree has none, and a program's hold on the daemon reaches no file the probe reads.
    fn write_power(&mut self, on_battery: bool, saver: bool) {
        let supply = Path::new("sys/class/power_supply");
        self.write(&supply.join("AC/online"), if on_battery { "0" } else { "1" });
        let status = if on_battery { "Discharging" } else { "Charging" };
        self.write(&supply.join("BAT0/status"), status);
        let _ignored = std::fs::remove_file(self.root.join("sys/firmware/acpi/platform_profile"));
        let profile = if saver { "power-saver" } else { "balanced" };
        let state = format!("[State]\nCpuDriver=intel_pstate\nProfile={profile}");
        self.write(Path::new("var/lib/power-profiles-daemon/state.ini"), &state);
        self.power.on_battery = on_battery;
        self.user_saver = saver;
    }

    /// Writes `text` and a newline to the tree's file at `path`.
    fn write(&self, path: &Path, text: &str) {
        std::fs::write(self.root.join(path), format!("{text}\n")).unwrap();
    }
}

impl MachineStage for OnAFixture {
    type Probe = LinuxMachineProbe;

    fn probe(&self) -> &LinuxMachineProbe {
        &self.probe
    }

    fn memory_total_mb(&mut self) -> Result<u32, Lacks> {
        Ok(MEMORY_TOTAL_MB)
    }

    fn hold_a_read(&mut self) -> Result<(), Lacks> {
        self.held = Some(hold(&self.root.join("proc/meminfo")));
        Ok(())
    }

    fn release_the_read(&mut self) -> Result<(), Lacks> {
        let text = self.held.take().unwrap();
        release(&self.root.join("proc/meminfo"), &text);
        Ok(())
    }

    fn hide_the_commit_limit(&mut self) -> Result<(), Lacks> {
        let path = self.root.join("proc/meminfo");
        let meminfo = std::fs::read_to_string(&path).unwrap();
        let kept: Vec<&str> =
            meminfo.lines().filter(|line| !line.starts_with("CommitLimit:")).collect();
        std::fs::write(path, kept.join("\n") + "\n").unwrap();
        Ok(())
    }

    fn cpu_busy(&mut self, busy_pct: u8) -> Result<(), Lacks> {
        let busy = TICKS * u64::from(busy_pct) / 100;
        self.cpu = (self.cpu.0 + busy, self.cpu.1 + TICKS - busy);
        let (user, idle) = self.cpu;
        self.write(Path::new("proc/stat"), &format!("cpu  {user} 356 584 {idle} 23 0 23 0 0 0"));
        Ok(())
    }

    fn power(&mut self) -> Result<PowerState, Lacks> {
        Ok(self.power)
    }

    fn on_battery(&mut self, on_battery: bool) -> Result<(), Lacks> {
        self.write_power(on_battery, self.user_saver);
        self.daemons.set_on_battery(on_battery);
        Ok(())
    }

    fn battery_saver(&mut self, on: bool) -> Result<(), Lacks> {
        self.write_power(self.power.on_battery, on);
        self.daemons.set_profile(if on { "power-saver" } else { "balanced" });
        self.power.battery_saver = on;
        Ok(())
    }

    fn battery_saver_by_the_os(&mut self, on: bool) -> Result<(), Lacks> {
        // GNOME's hold at low battery, released back to the balanced profile the stage's user
        // keeps; the daemon's saved state, and so the files, keep the user's choice.
        self.daemons.hold_saver(on);
        self.power.battery_saver = on;
        Ok(())
    }

    fn plug_a_display(&mut self) -> Result<(), Lacks> {
        set_status(&self.root, PORT, "connected");
        self.kernel.hotplug();
        Ok(())
    }
}

#[test]
fn facts_answer_within_their_deadline() {
    let mut stage = OnAFixture::new("conformance_facts_within");
    let verdict = suite::facts_answer_within_their_deadline(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the tree's facts, the volume measured, within 30 s");
}

#[test]
fn facts_past_their_deadline_are_deadline_exceeded() {
    let mut stage = OnAFixture::new("conformance_facts_past");
    let verdict = suite::facts_past_their_deadline_are_deadline_exceeded(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "a held /proc/meminfo, left to its thread at 100 ms");
}

#[test]
fn facts_leave_the_audio_endpoints_and_execution_providers_empty() {
    let mut stage = OnAFixture::new("conformance_facts_empty");
    let verdict = suite::facts_leave_the_audio_endpoints_and_execution_providers_empty(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "neither is read on Linux");
}

#[test]
fn an_unreadable_fact_is_named_in_degraded_never_a_real_zero() {
    let mut stage = OnAFixture::new("conformance_facts_degraded");
    let verdict = suite::an_unreadable_fact_is_named_in_degraded_never_a_real_zero(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "\"commit limit: /proc/meminfo has no CommitLimit line\"");
}

#[test]
fn load_gives_a_busy_percent_within_0_to_100() {
    let mut stage = OnAFixture::new("conformance_load_range");
    let verdict = suite::load_gives_a_busy_percent_within_0_to_100(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "no tick since the probe was made: 0, then the same again");
}

#[test]
fn load_gives_the_cpu_busy_percent_since_the_last_call() {
    let mut stage = OnAFixture::new("conformance_load_busy");
    let verdict = suite::load_gives_the_cpu_busy_percent_since_the_last_call(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "/proc/stat's deltas");
}

#[test]
fn load_gives_the_power_state_the_os_reports() {
    let mut stage = OnAFixture::new("conformance_load_power");
    let verdict = suite::load_gives_the_power_state_the_os_reports(&mut stage);
    assert_eq!(
        verdict,
        Verdict::Kept,
        "the power supplies in sysfs, battery saver from the daemon"
    );
}

#[test]
fn watch_reports_a_power_source_change_once() {
    let mut stage = OnAFixture::new("conformance_watch_source");
    let verdict = suite::watch_reports_a_power_source_change_once(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "UPower's OnBattery, then the profile");
}

#[test]
fn watch_reports_a_battery_saver_change_once() {
    let mut stage = OnAFixture::new("conformance_watch_saver");
    let verdict = suite::watch_reports_a_battery_saver_change_once(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the profile, then UPower's OnBattery");
}

#[test]
fn the_facts_show_a_battery_saver_change_watch_reported() {
    let mut stage = OnAFixture::new("conformance_facts_saver");
    let verdict = suite::the_facts_show_a_battery_saver_change_watch_reported(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the profile, then the hold, from the daemon the facts ask");
}

#[test]
fn watch_reports_a_display_count_change_once() {
    let mut stage = OnAFixture::new("conformance_watch_displays");
    let verdict = suite::watch_reports_a_display_count_change_once(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "a connector plugged in, then the uevent that announces it");
}

#[test]
fn dropping_the_subscription_ends_its_calls() {
    let mut stage = OnAFixture::new("conformance_watch_drop");
    let verdict = suite::dropping_the_subscription_ends_its_calls(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the bridge ends the dropped watch's calls");
}
