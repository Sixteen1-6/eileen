//! The `MachineProbe` suite (`tests/conformance/machine_probe.rs`) on `LinuxMachineProbe` over the
//! runner's own machine and the session's real power daemons: the facts and the load from its
//! `/proc` and sysfs, and `watch` on a bridge to the real system bus, made as the core makes one.
//! The stage reads the power state as `UPower` and power-profiles-daemon report it, through the
//! test's own connection, and switches battery saver as a desktop's power menu does, with
//! power-profiles-daemon's `ActiveProfile`; it sets back the profile it found when it drops, a
//! panicking test's included (best effort, as `ProfileBack`). What it lacks the runner lacks: a
//! read it can hold, a fact it can hide, a CPU load of its own, a battery, and a display; and it
//! takes no program's hold on the daemon, which the OS's switch of battery saver would be.

use std::path::Path;

use eileen_contracts::machine::PowerState;
use eileen_dbus_linux::Bridge;
use eileen_shell_linux::{LinuxMachineProbe, LinuxPower};

use super::judged;
use super::verdict::{self, Lacks, Verdict};
use crate::linux_session::{Session, active_profile, set_profile};
use suite::MachineStage;

#[path = "../../../conformance/machine_probe.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;

/// The profile that is battery saver, and the one the stage turns it off with when it found it
/// on.
const POWER_SAVER: &str = "power-saver";
const BALANCED: &str = "balanced";

/// What the stage lacks, as the cases' verdicts name it.
const NO_HOLD: &str =
    "a read the stage can hold: the runner's files answer as its kernel serves them";
const NO_HIDE: &str = "a fact the stage can make unreadable: the runner's own /proc and sysfs";
const NO_LOAD: &str = "a CPU load of the stage's making: the runner's CPU runs what it runs";
const ON_MAINS: &str = "a move between mains and battery power: the runner is a virtual machine on \
                        mains power";
const NO_DISPLAY: &str = "a display to plug in: the lane's weston runs headless";
const NO_OS_SWITCH: &str = "a switch of battery saver without its user: the stage takes no hold on \
                            the session's power-profiles-daemon";

/// `LinuxMachineProbe` on the runner's machine, and the test's own connection to the system bus.
struct ThisMachine {
    probe: LinuxMachineProbe,
    session: Session,
    /// The profile the stage found, and whether it has switched away from it.
    found: String,
    switched: bool,
}

impl ThisMachine {
    fn new() -> Self {
        let session = Session::new();
        let found = session.block_on(active_profile(session.system())).unwrap();
        // A data folder that does not exist, measured at its nearest existing parent.
        let data_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("conformance").join("eileen");
        let probe = LinuxMachineProbe::system(data_dir).with_bridge(Bridge::start().unwrap());
        Self { probe, session, found, switched: false }
    }
}

impl Drop for ThisMachine {
    fn drop(&mut self) {
        if self.switched {
            let _ignored = self.session.block_on(set_profile(self.session.system(), &self.found));
        }
    }
}

impl MachineStage for ThisMachine {
    type Probe = LinuxMachineProbe;

    fn probe(&self) -> &LinuxMachineProbe {
        &self.probe
    }

    fn memory_total_mb(&mut self) -> Result<u32, Lacks> {
        let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap();
        let line = meminfo.lines().find_map(|line| line.strip_prefix("MemTotal:")).unwrap();
        let kb: u64 = line.split_whitespace().next().unwrap().parse().unwrap();
        Ok(u32::try_from(kb / 1_024).unwrap())
    }

    fn hold_a_read(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_HOLD))
    }

    fn release_the_read(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_HOLD))
    }

    fn hide_the_commit_limit(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_HIDE))
    }

    fn cpu_busy(&mut self, _busy_pct: u8) -> Result<(), Lacks> {
        Err(Lacks(NO_LOAD))
    }

    fn power(&mut self) -> Result<PowerState, Lacks> {
        let system = self.session.system();
        Ok(self.session.block_on(async { LinuxPower::new(system).read().await }).state)
    }

    fn on_battery(&mut self, _on_battery: bool) -> Result<(), Lacks> {
        Err(Lacks(ON_MAINS))
    }

    fn battery_saver(&mut self, on: bool) -> Result<(), Lacks> {
        let profile = match (on, self.found.as_str()) {
            (true, _) => POWER_SAVER,
            (false, POWER_SAVER) => BALANCED,
            (false, found) => found,
        };
        self.session.block_on(set_profile(self.session.system(), profile)).unwrap();
        self.switched = profile != self.found;
        Ok(())
    }

    fn battery_saver_by_the_os(&mut self, _on: bool) -> Result<(), Lacks> {
        Err(Lacks(NO_OS_SWITCH))
    }

    fn plug_a_display(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_DISPLAY))
    }
}

#[test]
fn facts_answer_within_their_deadline() {
    judged(&suite::facts_answer_within_their_deadline(&mut ThisMachine::new()), &Verdict::Kept);
}

#[test]
fn facts_past_their_deadline_are_deadline_exceeded() {
    let found = suite::facts_past_their_deadline_are_deadline_exceeded(&mut ThisMachine::new());
    judged(&found, &Verdict::Unchecked(NO_HOLD));
}

#[test]
fn facts_leave_the_audio_endpoints_and_execution_providers_empty() {
    let mut stage = ThisMachine::new();
    let found = suite::facts_leave_the_audio_endpoints_and_execution_providers_empty(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn an_unreadable_fact_is_named_in_degraded_never_a_real_zero() {
    let mut stage = ThisMachine::new();
    let found = suite::an_unreadable_fact_is_named_in_degraded_never_a_real_zero(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_HIDE));
}

#[test]
fn load_gives_a_busy_percent_within_0_to_100() {
    let found = suite::load_gives_a_busy_percent_within_0_to_100(&mut ThisMachine::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn load_gives_the_cpu_busy_percent_since_the_last_call() {
    let mut stage = ThisMachine::new();
    let found = suite::load_gives_the_cpu_busy_percent_since_the_last_call(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_LOAD));
}

#[test]
fn load_gives_the_power_state_the_os_reports() {
    let found = suite::load_gives_the_power_state_the_os_reports(&mut ThisMachine::new());
    judged(&found, &Verdict::Unchecked(ON_MAINS));
}

#[test]
fn watch_reports_a_power_source_change_once() {
    let found = suite::watch_reports_a_power_source_change_once(&mut ThisMachine::new());
    judged(&found, &Verdict::Unchecked(ON_MAINS));
}

#[test]
fn watch_reports_a_battery_saver_change_once() {
    let found = suite::watch_reports_a_battery_saver_change_once(&mut ThisMachine::new());
    judged(&found, &Verdict::Unchecked(ON_MAINS));
}

#[test]
fn the_facts_show_a_battery_saver_change_watch_reported() {
    let mut stage = ThisMachine::new();
    let found = suite::the_facts_show_a_battery_saver_change_watch_reported(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_OS_SWITCH));
}

#[test]
fn watch_reports_a_display_count_change_once() {
    let found = suite::watch_reports_a_display_count_change_once(&mut ThisMachine::new());
    judged(&found, &Verdict::Unchecked(NO_DISPLAY));
}

#[test]
fn dropping_the_subscription_ends_its_calls() {
    let found = suite::dropping_the_subscription_ends_its_calls(&mut ThisMachine::new());
    judged(&found, &Verdict::Kept);
}
