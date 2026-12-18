//! The `MachineProbe` suite (`tests/conformance/machine_probe.rs`) on `LinuxMachineProbe` over the
//! runner's own machine and the session's real power daemons: the facts and the load from its
//! `/proc` and sysfs, and `watch` on a bridge to the real system bus, made as the core makes one.
//! The stage reads the power state as `UPower` and power-profiles-daemon report it, through the
//! test's own connection, and switches battery saver as a desktop's power menu does, with
//! power-profiles-daemon's `ActiveProfile`, and as the OS does when the battery runs low, with a
//! program's hold on `power-saver` (`HoldProfile`, as GNOME's power plugin takes one), which it
//! releases to turn battery saver off again. When it drops it releases a hold it still has, then
//! sets back the profile it found, a panicking test's included (best effort, as `ProfileBack`;
//! the daemon also ends a hold once its holder's connection closes), and unless the test panicked
//! it checks that the daemon has the profile it found and no program's hold. What it lacks the
//! runner lacks: a read it can hold, a fact it can hide, a CPU load of its own, a battery, and a
//! display; and, where it finds battery saver on, a hold that turns it off without its user.

use std::collections::HashMap;
use std::path::Path;

use eileen_contracts::machine::PowerState;
use eileen_dbus_linux::Bridge;
use eileen_shell_linux::{LinuxMachineProbe, LinuxPower};
use zbus::OwnedVariant;

use super::judged;
use super::verdict::{self, Lacks, Verdict};
use crate::linux_session::{
    PROFILES, PROFILES_PATH, PROPERTIES, Session, active_profile, set_profile,
};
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
const NO_OS_SWITCH: &str = "a switch of battery saver off without its user, when the stage found it \
                            on: that needs a program's hold on performance, and the stage holds \
                            only power-saver";

/// The reason and the application id of the stage's hold, which the daemon lists with it.
const HOLD_REASON: &str = "Battery saver as the OS turns it on, for a session test of Eileen";
const HOLD_APP: &str = "eileen-conformance";

/// `LinuxMachineProbe` on the runner's machine, and the test's own connection to the system bus.
struct ThisMachine {
    probe: LinuxMachineProbe,
    session: Session,
    /// The profile the stage found, and whether it has switched away from it.
    found: String,
    switched: bool,
    /// The cookie of the stage's hold on `power-saver`, while it holds it.
    held: Option<u32>,
}

impl ThisMachine {
    fn new() -> Self {
        let session = Session::new();
        let found = session.block_on(active_profile(session.system())).unwrap();
        // A data folder that does not exist, measured at its nearest existing parent.
        let data_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("conformance").join("eileen");
        let probe = LinuxMachineProbe::system(data_dir).with_bridge(Bridge::start().unwrap());
        Self { probe, session, found, switched: false, held: None }
    }
}

impl Drop for ThisMachine {
    /// Releases the stage's hold first, since a switch of the profile would end every hold, then
    /// switches back. It then reads the daemon's profile and holds, which the output of a failed
    /// test shows, and checks them unless the test panicked.
    fn drop(&mut self) {
        let system = self.session.system();
        if let Some(cookie) = self.held.take() {
            let _ignored = self.session.block_on(release_hold(system, cookie));
        }
        if self.switched {
            let _ignored = self.session.block_on(set_profile(system, &self.found));
        }
        let (profile, holds) = self
            .session
            .block_on(async { (active_profile(system).await, held_profiles(system).await) });
        eprintln!("the stage leaves the profile {profile:?} and the holds {holds:?}");
        if !std::thread::panicking() {
            let left = (profile.unwrap(), holds.unwrap());
            let found = (self.found.clone(), Vec::new());
            assert_eq!(left, found, "the profile the stage found, and no program's hold");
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

    fn battery_saver_by_the_os(&mut self, on: bool) -> Result<(), Lacks> {
        let system = self.session.system();
        match (on, self.held) {
            (true, None) => self.held = Some(self.session.block_on(hold_saver(system)).unwrap()),
            (false, Some(cookie)) => {
                self.session.block_on(release_hold(system, cookie)).unwrap();
                self.held = None;
            }
            (true, Some(_)) => {}
            (false, None) => return Err(Lacks(NO_OS_SWITCH)),
        }
        Ok(())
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
    // The OS's switch off is a release of the stage's hold only when the stage found it off.
    let saver_found = stage.found == POWER_SAVER;
    judged(&found, &if saver_found { Verdict::Unchecked(NO_OS_SWITCH) } else { Verdict::Kept });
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

/// Holds `power-saver` with power-profiles-daemon's `HoldProfile`, as GNOME's power plugin does
/// when the battery runs low, and gives the hold's cookie. The daemon switches to the profile
/// held, and back to the one its user chose once the last hold is released, or once its holder's
/// connection closes. `org.freedesktop.UPower.PowerProfiles.hold-profile` is `allow_active`, as
/// `switch-profile` is (`set_profile`).
async fn hold_saver(system: &zbus::Connection) -> zbus::Result<u32> {
    let hold = (POWER_SAVER, HOLD_REASON, HOLD_APP);
    let reply =
        system.call_method(Some(PROFILES), PROFILES_PATH, Some(PROFILES), "HoldProfile", &hold);
    reply.await?.body().deserialize()
}

/// Ends the hold whose cookie is `cookie`, with `ReleaseProfile`.
async fn release_hold(system: &zbus::Connection, cookie: u32) -> zbus::Result<()> {
    let reply = system.call_method(
        Some(PROFILES),
        PROFILES_PATH,
        Some(PROFILES),
        "ReleaseProfile",
        &cookie,
    );
    reply.await.map(|_reply| ())
}

/// The profile of each program's hold on the daemon, from its `ActiveProfileHolds`.
async fn held_profiles(system: &zbus::Connection) -> zbus::Result<Vec<String>> {
    let property = (PROFILES, "ActiveProfileHolds");
    let reply =
        system.call_method(Some(PROFILES), PROFILES_PATH, Some(PROPERTIES), "Get", &property);
    let value: OwnedVariant = reply.await?.body().deserialize()?;
    let holds = Vec::<HashMap<String, OwnedVariant>>::try_from(value)?;
    let profile = |hold: &HashMap<String, OwnedVariant>| {
        let profile = hold.get("Profile").and_then(|profile| profile.downcast_ref::<&str>().ok());
        profile.unwrap_or("(none)").to_owned()
    };
    Ok(holds.iter().map(profile).collect())
}
