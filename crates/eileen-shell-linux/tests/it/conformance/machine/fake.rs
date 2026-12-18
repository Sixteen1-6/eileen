//! The suite on `FakeMachineProbe` over WP0's `owners_shape` fixture machine, a laptop on mains
//! power whose audio endpoints and execution providers are filled in, for the fake to leave out.
//! The fake reads no OS, so the stage stands in for one: it sets what the OS shows (`set_facts`,
//! `set_load`), reports what it reports (`change`), and times each reading on a manual clock
//! (`set_probe_time`). What a case here checks is what the fake does itself: the two fields left
//! empty, the deadline, and its watchers. The load, the power state and each change are the
//! stage's, which the fake gives back, so those cases keep whatever the rules say: the rules'
//! own substance is the backend's run (`linux`). An unreadable fact it cannot have, since it
//! gives the facts a test sets whole.

use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::machine::{MachineFacts, PowerState};
use eileen_platform::{FakeMachineProbe, FixtureMachine, MachineChange, MachineProbe};
use eileen_stdx::clock::ManualClock;

use super::suite::{self, MachineStage};
use super::verdict::{Lacks, Verdict};

/// How long a reading takes on the stage's clock: within every deadline a case gives, but for a
/// held one's.
const READ_TAKES: Duration = Duration::from_millis(150);

/// How long a held read takes: past any deadline.
const HELD: Duration = Duration::from_secs(3_600);

/// What the fake lacks for the degraded case.
const SETS_WHOLE: &str =
    "an unreadable fact: FakeMachineProbe gives the facts a test sets whole, reading nothing";

/// `FakeMachineProbe`, and the clock its readings take their time on.
#[derive(Debug)]
struct OnTheFake {
    probe: FakeMachineProbe,
    clock: Arc<ManualClock>,
}

impl OnTheFake {
    fn new() -> Self {
        let (probe, clock) =
            (FakeMachineProbe::new(FixtureMachine::owners_shape()), Arc::default());
        probe.set_probe_time(Arc::clone(&clock), READ_TAKES);
        Self { probe, clock }
    }

    /// The facts as the OS shows them now.
    fn facts(&self) -> MachineFacts {
        self.probe.machine().facts
    }

    /// The OS shows `facts`, its power state in the load too, and reports `change`.
    fn shows(&self, facts: MachineFacts, change: MachineChange) {
        let (busy, _) = self.probe.load().unwrap();
        self.probe.set_load(busy, facts.power);
        self.probe.set_facts(facts);
        self.probe.change(change);
    }

    /// The OS's power state, changed by `change`, and reported as `kind`.
    fn power_changes(&self, change: impl FnOnce(&mut PowerState), kind: MachineChange) {
        let mut facts = self.facts();
        change(&mut facts.power);
        self.shows(facts, kind);
    }
}

impl MachineStage for OnTheFake {
    type Probe = FakeMachineProbe;

    fn probe(&self) -> &FakeMachineProbe {
        &self.probe
    }

    fn memory_total_mb(&mut self) -> Result<u32, Lacks> {
        Ok(self.facts().memory_total_mb)
    }

    fn hold_a_read(&mut self) -> Result<(), Lacks> {
        self.probe.set_probe_time(Arc::clone(&self.clock), HELD);
        Ok(())
    }

    fn release_the_read(&mut self) -> Result<(), Lacks> {
        self.probe.set_probe_time(Arc::clone(&self.clock), READ_TAKES);
        Ok(())
    }

    fn hide_the_commit_limit(&mut self) -> Result<(), Lacks> {
        Err(Lacks(SETS_WHOLE))
    }

    fn cpu_busy(&mut self, busy_pct: u8) -> Result<(), Lacks> {
        self.probe.set_load(busy_pct, self.facts().power);
        Ok(())
    }

    fn power(&mut self) -> Result<PowerState, Lacks> {
        Ok(self.facts().power)
    }

    fn on_battery(&mut self, on_battery: bool) -> Result<(), Lacks> {
        self.power_changes(|power| power.on_battery = on_battery, MachineChange::PowerSource);
        Ok(())
    }

    fn battery_saver(&mut self, on: bool) -> Result<(), Lacks> {
        self.power_changes(|power| power.battery_saver = on, MachineChange::BatterySaver);
        Ok(())
    }

    fn battery_saver_by_the_os(&mut self, on: bool) -> Result<(), Lacks> {
        self.battery_saver(on)
    }

    fn plug_a_display(&mut self) -> Result<(), Lacks> {
        let mut facts = self.facts();
        facts.monitors += 1;
        self.shows(facts, MachineChange::Displays);
        Ok(())
    }
}

#[test]
fn facts_answer_within_their_deadline() {
    let verdict = suite::facts_answer_within_their_deadline(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "a 150 ms reading within 30 s");
}

#[test]
fn facts_past_their_deadline_are_deadline_exceeded() {
    let verdict = suite::facts_past_their_deadline_are_deadline_exceeded(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "a reading of an hour, past 100 ms");
}

#[test]
fn facts_leave_the_audio_endpoints_and_execution_providers_empty() {
    let mut stage = OnTheFake::new();
    let verdict = suite::facts_leave_the_audio_endpoints_and_execution_providers_empty(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the fake clears the fixture's endpoints and providers");
}

#[test]
fn an_unreadable_fact_is_named_in_degraded_never_a_real_zero() {
    let mut stage = OnTheFake::new();
    let verdict = suite::an_unreadable_fact_is_named_in_degraded_never_a_real_zero(&mut stage);
    assert_eq!(verdict, Verdict::Unchecked(SETS_WHOLE), "nothing beneath the fake can fail");
}

#[test]
fn load_gives_a_busy_percent_within_0_to_100() {
    let verdict = suite::load_gives_a_busy_percent_within_0_to_100(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "idle, as the fake starts");
}

#[test]
fn load_gives_the_cpu_busy_percent_since_the_last_call() {
    let verdict = suite::load_gives_the_cpu_busy_percent_since_the_last_call(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the load the stage set");
}

#[test]
fn load_gives_the_power_state_the_os_reports() {
    let verdict = suite::load_gives_the_power_state_the_os_reports(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the power state the stage set");
}

#[test]
fn watch_reports_a_power_source_change_once() {
    let verdict = suite::watch_reports_a_power_source_change_once(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "each change the stage reports, to each watcher once");
}

#[test]
fn watch_reports_a_battery_saver_change_once() {
    let verdict = suite::watch_reports_a_battery_saver_change_once(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "each change the stage reports, to each watcher once");
}

#[test]
fn the_facts_show_a_battery_saver_change_watch_reported() {
    let verdict =
        suite::the_facts_show_a_battery_saver_change_watch_reported(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the facts and the load the stage set with each change");
}

#[test]
fn watch_reports_a_display_count_change_once() {
    let verdict = suite::watch_reports_a_display_count_change_once(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "each change the stage reports, to each watcher once");
}

#[test]
fn dropping_the_subscription_ends_its_calls() {
    let verdict = suite::dropping_the_subscription_ends_its_calls(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the fake forgets a sink whose subscription dropped");
}
