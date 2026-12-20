//! The conformance suite of `MachineProbe` (BUILD.md sections 2.16 and 3.4; docs/LINUX.md section
//! 6), the power facts' cases among them: one case per rule of the trait's docs, of the facts'
//! where they say what a reading holds (`MachineFacts` in `eileen-contracts`), and of section
//! 3.4's for a method that takes the caller's deadline, each named after its rule and citing its
//! source, generic over the trait and run on a [`MachineStage`], the place it runs in. It names no
//! type of any one OS and takes and gives plain data, so it moves to `eileen-platform` unchanged,
//! for every implementation to run.
//!
//! A case ends at the first step that breaks its rule or that its stage lacks. It waits only for
//! what it or its stage caused, with no timer of its own: a change that never reaches a sink holds
//! it until the test harness's timeout. `load` takes no deadline, so no case holds it (CS8 in
//! docs/wp/WP10-linux.md).

use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use eileen_contracts::machine::{AudioFacts, MachineFacts, PowerState};
use eileen_platform::{Deadline, MachineChange, MachineProbe, PlatformError, Subscription};

use super::verdict::{Lacks, Verdict, check, failed, verdict};

/// Where a case runs: the implementation, and the machine around it, which the stage reads as its
/// OS reports it, and changes as its user and its hardware would.
pub trait MachineStage {
    /// The implementation under test.
    type Probe: MachineProbe;

    /// The implementation.
    fn probe(&self) -> &Self::Probe;

    /// The machine's total physical memory, MB, as the OS counts it.
    fn memory_total_mb(&mut self) -> Result<u32, Lacks>;

    /// A read the facts need stops answering, as one a hung mount or device holds, until
    /// [`Self::release_the_read`].
    fn hold_a_read(&mut self) -> Result<(), Lacks>;

    /// The held read answers, and so does every read after it.
    fn release_the_read(&mut self) -> Result<(), Lacks>;

    /// The OS stops giving the commit limit, as a kernel or a driver that leaves it out.
    fn hide_the_commit_limit(&mut self) -> Result<(), Lacks>;

    /// The CPU is busy `busy_pct` percent of the time from now to the next `load`, and some time
    /// passes.
    fn cpu_busy(&mut self, busy_pct: u8) -> Result<(), Lacks>;

    /// The power state as the OS reports it now.
    fn power(&mut self) -> Result<PowerState, Lacks>;

    /// The PC moves to its battery, or back to mains power, as when its user unplugs it or plugs
    /// it in.
    fn on_battery(&mut self, on_battery: bool) -> Result<(), Lacks>;

    /// Battery saver turns on or off, as when its user switches it.
    fn battery_saver(&mut self, on: bool) -> Result<(), Lacks>;

    /// Battery saver turns on or off without its user, as the OS or its desktop turns it on when
    /// the battery runs low and off again once it charges, leaving the user's own choice as it
    /// was.
    fn battery_saver_by_the_os(&mut self, on: bool) -> Result<(), Lacks>;

    /// A display is plugged in.
    fn plug_a_display(&mut self) -> Result<(), Lacks>;
}

/// The deadline of a reading the stage leaves alone: far past any reading's time.
const WITHIN: Deadline = Deadline::after(Duration::from_secs(30));

/// The deadline of a reading the stage holds: it passes whatever its length, and a short one keeps
/// the case short.
const PAST: Deadline = Deadline::after(Duration::from_millis(100));

/// How many changes a case's sink keeps unread, at most: far more than any case causes.
const SINK_BOUND: usize = 16;

/// `facts`: `deadline` bounds the reading; section 3.4: such a method answers within the
/// caller's deadline. A reading that ends within it answers the facts, of the machine the OS
/// counts (`memory_total_mb`: "Total physical memory, MB").
pub fn facts_answer_within_their_deadline<S: MachineStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let facts = stage.probe().facts(WITHIN).map_err(failed("facts"))?;
        let total = stage.memory_total_mb()?;
        let read = facts.memory_total_mb;
        check(read == total, || format!("the facts read {read} MB in all, the OS counts {total}"))
    })
}

/// Section 3.4: the implementation enforces the deadline on a helper thread, "which it abandons
/// past the deadline to answer `PlatformError::DeadlineExceeded`", and the deadline "bounds the
/// caller's wait, not the abandoned work". A reading held past its deadline answers that, and
/// once the held read answers again, so do the facts.
pub fn facts_past_their_deadline_are_deadline_exceeded<S: MachineStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        stage.hold_a_read()?;
        let held = stage.probe().facts(PAST);
        check(matches!(held, Err(PlatformError::DeadlineExceeded { .. })), || {
            format!("a reading held past its deadline answered {held:?}")
        })?;
        stage.release_the_read()?;
        stage.probe().facts(WITHIN).map_err(failed("facts once the held read answered"))?;
        Ok(())
    })
}

/// `facts`: "Everything but the audio endpoints and the execution providers, which their own
/// components report, so both are left empty".
pub fn facts_leave_the_audio_endpoints_and_execution_providers_empty<S: MachineStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let facts = stage.probe().facts(WITHIN).map_err(failed("facts"))?;
        check(facts.audio == AudioFacts::default(), || {
            format!("the facts hold audio endpoints: {:?}", facts.audio)
        })?;
        let providers = &facts.execution_providers;
        check(providers.is_empty(), || format!("the facts hold execution providers: {providers:?}"))
    })
}

/// `MachineFacts::degraded`: "The facts that could not be read: unknown, never reported as
/// zero." With the commit limit unreadable, the facts still answer, and an entry of `degraded`
/// that the reading before lacked names the commit limit (`commit_limit_mb`: "The commit limit,
/// MB"), so the field's value never reads as a real one. The docs set no form for an entry
/// (CS8): one names the fact when it holds its name.
pub fn an_unreadable_fact_is_named_in_degraded_never_a_real_zero<S: MachineStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let before = stage.probe().facts(WITHIN).map_err(failed("facts"))?;
        stage.hide_the_commit_limit()?;
        let after =
            stage.probe().facts(WITHIN).map_err(failed("facts, the commit limit hidden"))?;
        check(names_anew(&before, &after, "commit limit"), || {
            format!("no new entry of degraded names the commit limit: {:?}", after.degraded)
        })
    })
}

/// `load`: "CPU busy percent", a percent from 0 to 100, at the first call and at the next.
pub fn load_gives_a_busy_percent_within_0_to_100<S: MachineStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        for call in ["the first load", "the next load"] {
            let (busy, _) = stage.probe().load().map_err(failed("load"))?;
            check(busy <= 100, || format!("{call} gave a busy percent of {busy}"))?;
        }
        Ok(())
    })
}

/// `load`: "CPU busy percent since the last call (`GetSystemTimes` deltas)". With the CPU busy a
/// quarter of the time since the call before, then all of it, then none, the calls give 25, 100
/// and 0.
pub fn load_gives_the_cpu_busy_percent_since_the_last_call<S: MachineStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        // The call the next one counts from.
        stage.probe().load().map_err(failed("load"))?;
        for busy_pct in [25, 100, 0] {
            stage.cpu_busy(busy_pct)?;
            let (busy, _) = stage.probe().load().map_err(failed("load"))?;
            check(busy == busy_pct, || {
                format!("a CPU busy {busy_pct} percent since the last call read {busy}")
            })?;
        }
        Ok(())
    })
}

/// `load`: "and the power state", `PowerState`'s: whether the PC has a battery, runs on it, and
/// has battery saver on. It is the state the OS reports, then after a move to the other power
/// source, then after a switch of battery saver.
pub fn load_gives_the_power_state_the_os_reports<S: MachineStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let mut power = stage.power()?;
        loaded_power(stage, power, "as found")?;
        power.on_battery = !power.on_battery;
        stage.on_battery(power.on_battery)?;
        loaded_power(stage, power, "after a move to the other power source")?;
        power.battery_saver = !power.battery_saver;
        stage.battery_saver(power.battery_saver)?;
        loaded_power(stage, power, "after a switch of battery saver")
    })
}

/// `watch` reports the power source's changes (`MachineChange::PowerSource`: "The PC moved
/// between mains and battery power"), each once: the move's report comes before that of a battery
/// saver switch made after it, and alone.
pub fn watch_reports_a_power_source_change_once<S: MachineStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let now = stage.power()?;
        let (_watch, changes) = watched(stage)?;
        stage.on_battery(!now.on_battery)?;
        heard(&changes, MachineChange::PowerSource)?;
        stage.battery_saver(!now.battery_saver)?;
        heard(&changes, MachineChange::BatterySaver)
    })
}

/// `watch` reports battery saver's changes (`MachineChange::BatterySaver`: "Battery saver turned
/// on or off"), each once: the switch's report comes before that of a move to the other power
/// source made after it, and alone.
pub fn watch_reports_a_battery_saver_change_once<S: MachineStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let now = stage.power()?;
        let (_watch, changes) = watched(stage)?;
        stage.battery_saver(!now.battery_saver)?;
        heard(&changes, MachineChange::BatterySaver)?;
        stage.on_battery(!now.on_battery)?;
        heard(&changes, MachineChange::PowerSource)
    })
}

/// Section 2.16: the facts "are read again when Windows reports a change: ... the power source
/// or battery saver changing", which `watch` reports (`MachineChange::BatterySaver`: "Battery
/// saver turned on or off"). So the facts read after the report show battery saver as it now is
/// (`MachineFacts::power`: "The power source and battery saver"), and so does `load` ("and the
/// power state"). Its user switches it on and back, then the OS does, which some OSes keep apart
/// from the user's choice.
pub fn the_facts_show_a_battery_saver_change_watch_reported<S: MachineStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let found = stage.power()?.battery_saver;
        let (_watch, changes) = watched(stage)?;
        for (on, by_the_os) in [(!found, false), (found, false), (!found, true), (found, true)] {
            if by_the_os {
                stage.battery_saver_by_the_os(on)?;
            } else {
                stage.battery_saver(on)?;
            }
            heard(&changes, MachineChange::BatterySaver)?;
            shown(stage, on, if by_the_os { "the OS" } else { "its user" })?;
        }
        Ok(())
    })
}

/// `watch` reports the display count's changes (`MachineChange::Displays`: "The number of displays
/// changed"), each once: a display plugged in is reported before a battery saver switch made after
/// it, and alone.
pub fn watch_reports_a_display_count_change_once<S: MachineStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let now = stage.power()?;
        let (_watch, changes) = watched(stage)?;
        stage.plug_a_display()?;
        heard(&changes, MachineChange::Displays)?;
        stage.battery_saver(!now.battery_saver)?;
        heard(&changes, MachineChange::BatterySaver)
    })
}

/// `Subscription`: "dropping it unsubscribes". Two changes made after the drop reach a watcher
/// still there, and the one that dropped has taken neither. The case reads the dropped sink once
/// the kept one has the second change, which it causes only after the kept one had the first: an
/// implementation that calls its sinks in any order but takes each change to every sink before
/// it takes the next has called a sink it failed to drop with the first change by then, whichever
/// watch was made first. One that called a sink with a change only after a later change reached
/// another sink could still pass (Still open in docs/wp/WP10-linux.md).
pub fn dropping_the_subscription_ends_its_calls<S: MachineStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let now = stage.power()?;
        let (dropped, gone) = watched(stage)?;
        let (_kept, changes) = watched(stage)?;
        drop(dropped);
        stage.battery_saver(!now.battery_saver)?;
        heard(&changes, MachineChange::BatterySaver)?;
        stage.battery_saver(now.battery_saver)?;
        heard(&changes, MachineChange::BatterySaver)?;
        let late: Vec<MachineChange> = gone.try_iter().collect();
        check(late.is_empty(), || format!("the dropped subscription's sink still took {late:?}"))
    })
}

/// Whether `after` names `fact` in an entry of `degraded` that `before` lacked.
fn names_anew(before: &MachineFacts, after: &MachineFacts, fact: &str) -> bool {
    let new = after.degraded.iter().filter(|entry| !before.degraded.contains(entry));
    new.map(|entry| entry.to_lowercase()).any(|entry| entry.contains(fact))
}

/// A step that holds when `load` gives the power state `expected`.
fn loaded_power<S: MachineStage>(
    stage: &S,
    expected: PowerState,
    when: &str,
) -> Result<(), Verdict> {
    let (_, loaded) = stage.probe().load().map_err(failed("load"))?;
    check(loaded == expected, || {
        format!("{when}, load gave {loaded:?}, the OS reports {expected:?}")
    })
}

/// A step that holds when the facts and then `load` both show battery saver `on`, as `who`
/// switched it.
fn shown<S: MachineStage>(stage: &S, on: bool, who: &str) -> Result<(), Verdict> {
    let word = |on: bool| if on { "on" } else { "off" };
    let facts = stage.probe().facts(WITHIN).map_err(failed("facts"))?;
    let read = facts.power.battery_saver;
    check(read == on, || {
        format!("after {who} turned battery saver {}, the facts read it {}", word(on), word(read))
    })?;
    let (_, loaded) = stage.probe().load().map_err(failed("load"))?;
    let read = loaded.battery_saver;
    check(read == on, || {
        format!("after {who} turned battery saver {}, load gave it {}", word(on), word(read))
    })
}

/// A watch of the stage's machine, and where its sink sends each change.
fn watched<S: MachineStage>(stage: &S) -> Result<(Subscription, Receiver<MachineChange>), Verdict> {
    let (sender, changes) = sync_channel(SINK_BOUND);
    let sink = Box::new(move |change| {
        // A full channel drops the change: no case causes that many.
        let _ignored = sender.try_send(change);
    });
    let watch = stage.probe().watch(sink).map_err(failed("watch"))?;
    Ok((watch, changes))
}

/// A step that holds when the next change the sink takes is `expected`.
fn heard(changes: &Receiver<MachineChange>, expected: MachineChange) -> Result<(), Verdict> {
    let next = changes.recv();
    check(next == Ok(expected), || match next {
        Ok(change) => format!("the sink took {change:?} where {expected:?} came next"),
        Err(_) => format!("the sink was dropped before it took {expected:?}"),
    })
}
