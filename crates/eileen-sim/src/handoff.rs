//! Handoffs to screen drivers (BUILD.md sections 2.18 and 6.16): the real
//! [`eileen_core::handoff::Handoffs`] among simulated drivers, with invariant 17 checked after
//! every step.
//!
//! A `Bench` holds the machine and one driver a desktop, each with the looks at it and a
//! [`HandoffWatch`]. The module `driver` says what is assumed of a driver and of the looks. Two
//! ways lead through it:
//!
//! - [`explore`] takes one handoff through every order of [`Step`]s, with time passing a quarter of
//!   a second at a time, until it meets no new state. What comes next depends on ages and not on
//!   the clock, and all waits are multiples of that quarter, so this is every state on its grid.
//!   From each it also lets the driver begin nothing more and every look be right, and the handoff
//!   has to end unless the driver is at work: one that never did would keep the desktop for good.
//! - [`run_seed`] hands task after task to drivers with habits drawn from a seed, on several
//!   desktops at once and to the millisecond, which the search's grid leaves out.
//!
//! The core does not hand anything off yet, so the world of `crate::world` has no driver in it.
//! Once `Core::step` does, a driver becomes one of the world's parts, with this one's rules and
//! its watch.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use eileen_contracts::ids::{JobId, MonoTime};
use eileen_core::handoff::{Act, Desktop, End, Handoffs, Look, Out, Phase, Waits};

use crate::invariants::{HandoffWatch, Violation};

mod driver;
mod key;
mod search;
mod seeded;

use driver::{Driver, LOOK_MS, SETTLE_MS};
use key::Key;
pub use search::{Counterexample, Explored, explore};
pub use seeded::{Broken, Seeded, TURNS, run_seed};

const NS_PER_MS: u64 = 1_000_000;
/// The clock of every bench, ms. It stands still, and what has happened moves away from it
/// instead, so states that differ only in when they came about are one. It moves no further than
/// to zero. The machine compares how long ago things were only with a look, which is no older
/// than [`LOOK_MS`], and with [`SETTLE_MS`] before one. Zero is further back than both, and how
/// much further makes no difference.
const NOW_MS: u64 = SETTLE_MS + LOOK_MS + 1;
/// How long looks have to agree for [`Fault::BelievesEarly`], ms.
const EARLY_MS: u64 = 300;

/// What a look says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Answer {
    /// The driver acts.
    Busy,
    /// It is there and does not.
    Idle,
    /// Its processes are not there.
    Gone,
    /// It cannot tell.
    Unknown,
}

/// What happens to one driver or to the look at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Event {
    /// A new handoff starts on its desktop.
    Starts,
    /// It opens, with nothing to do.
    Opens,
    /// The user gives it something of their own. They do not while it has a handoff.
    OwnBegins,
    /// It finishes that.
    OwnEnds,
    /// The task reaches it.
    TaskArrives,
    /// The task does not reach it, and never will.
    TaskLost,
    /// It begins the task, or goes on with it.
    Begins,
    /// It is done with the task, gives up, or stops as it was asked to.
    Finishes,
    /// Its processes go away.
    Leaves,
    /// They are back, and it is where it was.
    Returns,
    /// They are back, and it sits idle before it goes on.
    ReturnsIdle,
    /// A look at it begins.
    LookBegins,
    /// The oldest look under way arrives and says so.
    LookSays(Answer),
}

/// One step of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Step {
    /// So many milliseconds pass.
    Pass(u64),
    /// A deadline of the machine's has come.
    Tick,
    /// The user says stop.
    Stop,
    /// The user tells the driver on this desktop to stop, by its name.
    StopOne(usize),
    /// Something happens on this desktop.
    On(usize, Event),
}

/// Something a run can reach. A search that covers what it claims to has reached them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fact {
    /// A handoff was in this phase.
    Phase(Phase),
    /// A handoff ended so.
    Ended(End),
    /// A handoff started with its driver at work on something of the user's own.
    StartedBusy,
    /// A look spoke for the end of a handoff whose driver went on.
    Misled,
    /// A driver that began after the request to stop was asked again.
    AskedAgain,
    /// A driver's processes were ended again within the same stop.
    EndedAgain,
    /// A driver whose processes Eileen ended went on with the task.
    WentOn,
    /// A handoff ended after Eileen had said that its driver did not stop.
    StoppedAfterAll,
}

/// A broken core, to prove that the checks catch it: the bench alters what the machine is told,
/// or what it asks for, before the driver and the watch see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fault {
    /// None: the machine as it is.
    Off,
    /// It never hears the user's stop.
    DeafToStop,
    /// A stop reaches only the first of its handoffs.
    StopsOne,
    /// A stop for one handoff reaches them all.
    StopsAll,
    /// It takes every handoff for one on a desktop of its own.
    SharesDesktops,
    /// It has no timer: a deadline is met only when a look or a stop comes.
    NoDeadlines,
    /// It asks and ends the processes in one step.
    EndsAtOnce,
    /// It ends the processes of a driver that did not begin, with no stop.
    EndsUnasked,
    /// It says nothing when a driver does not stop.
    KeepsQuiet,
    /// It gives the task to a driver it has just asked to stop.
    GivesAfterStop,
    /// It gives the task again to a driver that did not begin.
    GivesTwice,
    /// It believes one look.
    BelievesOneLook,
    /// It believes looks that agree for 0.3 s.
    BelievesEarly,
    /// It takes a look that cannot tell for one that found the driver idle.
    BelievesUnknown,
    /// It takes a look for as new as its arrival.
    BelievesOldLooks,
    /// It takes a driver that has the task for one that has begun it.
    BelievesItBegan,
    /// It never believes that a driver which had begun is idle.
    NeverBelieves,
}

impl Fault {
    /// Every broken core.
    pub const BROKEN: [Self; 16] = [
        Self::DeafToStop,
        Self::StopsOne,
        Self::StopsAll,
        Self::SharesDesktops,
        Self::NoDeadlines,
        Self::EndsAtOnce,
        Self::EndsUnasked,
        Self::KeepsQuiet,
        Self::GivesAfterStop,
        Self::GivesTwice,
        Self::BelievesOneLook,
        Self::BelievesEarly,
        Self::BelievesUnknown,
        Self::BelievesOldLooks,
        Self::BelievesItBegan,
        Self::NeverBelieves,
    ];
}

/// The machine among its drivers, one a desktop.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Bench {
    hands: Handoffs,
    sites: Vec<Site>,
    /// The machine's [`Waits::begin`], ms.
    begin: u64,
    /// The number of the next job.
    next_job: u64,
    fault: Fault,
}

/// One desktop.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Site {
    job: JobId,
    driver: Driver,
    watch: HandoffWatch,
}

impl Bench {
    /// Desktops with nothing handed off, a driver on each, and a machine altered by `fault`.
    fn new(drivers: Vec<Driver>, waits: Waits, fault: Fault) -> Self {
        let site = |driver| Site { job: job(0), driver, watch: HandoffWatch::NONE };
        let sites = drivers.into_iter().map(site).collect();
        let settle =
            if fault == Fault::BelievesEarly { EARLY_MS * NS_PER_MS } else { waits.settle };
        let hands = Handoffs::with_waits(Waits { settle, ..waits });
        Self { hands, sites, begin: waits.begin / NS_PER_MS, next_job: 1, fault }
    }

    /// How long until something has to happen, ms: 0 if a deadline has come.
    fn patience(&self) -> u64 {
        let driver = self.sites.iter().map(|site| site.driver.patience()).min();
        let deadline = self
            .hands
            .next_deadline()
            .filter(|_| self.fault != Fault::NoDeadlines)
            .map(|at| (at.0 / NS_PER_MS).saturating_sub(NOW_MS));
        driver.into_iter().chain(deadline).min().unwrap_or(u64::MAX)
    }

    /// Whether a deadline of the machine's has come.
    fn due(&self) -> bool {
        self.fault != Fault::NoDeadlines
            && self.hands.next_deadline().is_some_and(|at| at.0 <= NOW_MS * NS_PER_MS)
    }

    /// Whether `step` can happen now.
    fn allows(&self, step: Step) -> bool {
        match step {
            Step::Pass(ms) => ms <= self.patience(),
            Step::Tick => self.due(),
            Step::Stop | Step::StopOne(_) | Step::On(_, Event::Starts) => true,
            Step::On(at, event) => self.sites.get(at).is_some_and(|site| {
                (event != Event::OwnBegins || site.watch.over()) && site.driver.allows(event)
            }),
        }
    }

    /// Takes a step that [`Self::allows`] allows, and returns what it reached or the invariant
    /// it broke.
    fn apply(&mut self, step: Step) -> Result<Vec<Fact>, Violation> {
        let mut out = Vec::new();
        let mut facts = Vec::new();
        let mut was = None;
        match step {
            Step::Pass(ms) => {
                self.hands = self.hands.earlier_by(ms * NS_PER_MS);
                for site in &mut self.sites {
                    site.driver.pass(ms);
                    site.watch.pass(ms);
                }
            }
            Step::Tick => self.hands.tick(now(), &mut out),
            Step::Stop => {
                let first = self.sites.iter().find(|site| !site.watch.over()).map(|site| site.job);
                self.sites.iter_mut().for_each(|site| site.watch.stop());
                self.stop(first.filter(|_| self.fault == Fault::StopsOne), &mut out);
            }
            Step::StopOne(at) => {
                if let Some(site) = self.sites.get_mut(at) {
                    site.watch.stop();
                    let job = (self.fault != Fault::StopsAll).then_some(site.job);
                    self.stop(job, &mut out);
                }
            }
            Step::On(at, Event::Starts) => {
                facts.extend(self.start(at, &mut out)?.then_some(Fact::StartedBusy));
            }
            Step::On(at, event) => {
                let Some(site) = self.sites.get(at) else { return Ok(facts) };
                was = self.hands.phase(site.job).map(|phase| (site.job, phase));
                facts.extend(site.driver.misleads(event).then_some(Fact::Misled));
                facts.extend(site.driver.goes_on(event).then_some(Fact::WentOn));
                self.event(at, event, &mut out);
            }
        }
        self.tamper(&mut out);
        facts.extend(self.answer(&out, was)?);
        for site in &self.sites {
            site.watch.settled()?;
            facts.extend(self.hands.phase(site.job).map(Fact::Phase));
        }
        Ok(facts)
    }

    fn stop(&mut self, job: Option<JobId>, out: &mut Vec<Out>) {
        if self.fault != Fault::DeafToStop {
            self.hands.stop(job, now(), out);
        }
    }

    /// Starts a handoff on a desktop, and returns whether its driver is at work on something of
    /// the user's own. The machine refuses while another handoff has the desktop.
    fn start(&mut self, at: usize, out: &mut Vec<Out>) -> Result<bool, Violation> {
        let Some(site) = self.sites.get_mut(at) else { return Ok(false) };
        let next = job(self.next_job);
        let number = if self.fault == Fault::SharesDesktops { self.next_job } else { at as u64 };
        let desktop = Desktop(u32::try_from(number).unwrap_or(u32::MAX));
        if self.hands.start(next, desktop, now(), out).is_err() {
            return Ok(false);
        }
        self.next_job = self.next_job.saturating_add(1);
        site.job = next;
        site.watch = site.watch.next()?;
        Ok(site.driver.has_own())
    }

    /// Something happens to a driver or to the look at it.
    fn event(&mut self, at: usize, event: Event, out: &mut Vec<Out>) {
        let Some(site) = self.sites.get_mut(at) else { return };
        let age = site.driver.look_age();
        site.driver.apply(event);
        let job = site.job;
        if event == Event::TaskLost {
            self.hands.undelivered(job, now(), out);
        }
        if let Event::LookSays(answer) = event {
            let began = self.hands.phase(job).is_some_and(|phase| phase != Phase::Starting);
            let answer = match (self.fault, answer) {
                (Fault::BelievesUnknown, Answer::Unknown) => Answer::Idle,
                (Fault::NeverBelieves, Answer::Idle) if began => Answer::Unknown,
                _ => answer,
            };
            let age = if self.fault == Fault::BelievesOldLooks { 0 } else { age };
            let (acting, processes) = answer.readings();
            let look = Look { began: MonoTime((NOW_MS - age) * NS_PER_MS), acting, processes };
            self.hands.look(job, look, now(), out);
            if self.fault == Fault::BelievesOneLook {
                let again = Look { began: MonoTime((NOW_MS + SETTLE_MS) * NS_PER_MS), ..look };
                self.hands.look(job, again, now(), out);
            }
        }
    }

    /// Alters what the machine asked for, as the fault would.
    fn tamper(&mut self, out: &mut Vec<Out>) {
        let added = |on: Act, act: Act, out: &mut Vec<Out>| {
            let more: Vec<Out> =
                out.iter().filter(|o| o.act == on).map(|o| Out { job: o.job, act }).collect();
            out.extend(more);
        };
        match self.fault {
            Fault::EndsAtOnce => added(Act::AskStop, Act::Kill, out),
            Fault::EndsUnasked => added(Act::NotBegun, Act::Kill, out),
            Fault::GivesAfterStop => added(Act::AskStop, Act::GiveTask, out),
            Fault::GivesTwice => added(Act::NotBegun, Act::GiveTask, out),
            Fault::KeepsQuiet => out.retain(|o| o.act != Act::NotStopped),
            Fault::BelievesItBegan => {
                let began = MonoTime(NOW_MS * NS_PER_MS + 1);
                let (acting, processes) = Answer::Busy.readings();
                for given in out.clone().iter().filter(|o| o.act == Act::GiveTask) {
                    self.hands.look(given.job, Look { began, acting, processes }, now(), out);
                }
            }
            Fault::Off
            | Fault::DeafToStop
            | Fault::StopsOne
            | Fault::StopsAll
            | Fault::SharesDesktops
            | Fault::NoDeadlines
            | Fault::BelievesOneLook
            | Fault::BelievesEarly
            | Fault::BelievesUnknown
            | Fault::BelievesOldLooks
            | Fault::NeverBelieves => {}
        }
    }

    /// Hands every act to its driver and its watch, in order. `was` is the handoff that something
    /// happened to, and its phase before.
    fn answer(&mut self, out: &[Out], was: Option<(JobId, Phase)>) -> Result<Vec<Fact>, Violation> {
        let mut facts = Vec::new();
        for Out { job, act } in out {
            let was = was.filter(|(one, _)| one == job).map(|(_, phase)| phase);
            for site in self.sites.iter_mut().filter(|site| site.job == *job) {
                let reported = site.watch.reported();
                site.watch.act(*act, site.driver.truth())?;
                site.driver.answer(*act, self.begin);
                facts.extend(match (act, was) {
                    (Act::Ended(_), _) if reported => Some(Fact::StoppedAfterAll),
                    (Act::AskStop, Some(Phase::StopAsked)) => Some(Fact::AskedAgain),
                    (Act::Kill, Some(Phase::Killing)) => Some(Fact::EndedAgain),
                    _ => None,
                });
                if let Act::Ended(end) = act {
                    facts.push(Fact::Ended(*end));
                }
            }
        }
        Ok(facts)
    }

    /// A key of the state: two states with one key go on alike.
    fn key(&self) -> u64 {
        let mut key = Key::default();
        self.hash(&mut key);
        key.finish()
    }
}

fn job(n: u64) -> JobId {
    JobId::from_parts(n, u128::from(n))
}

const fn now() -> MonoTime {
    MonoTime(NOW_MS * NS_PER_MS)
}

/// Every fact [`explore`] has to reach.
#[must_use]
pub fn facts() -> BTreeSet<Fact> {
    let phases =
        [Phase::Starting, Phase::Running, Phase::StopAsked, Phase::Killing, Phase::NotStopped];
    let ends = [
        End::NotReady,
        End::Withdrawn,
        End::NotBegun,
        End::Idle,
        End::Gone,
        End::Stopped,
        End::Killed,
    ];
    let others = [
        Fact::StartedBusy,
        Fact::Misled,
        Fact::AskedAgain,
        Fact::EndedAgain,
        Fact::WentOn,
        Fact::StoppedAfterAll,
    ];
    let phases = phases.into_iter().map(Fact::Phase);
    phases.chain(ends.into_iter().map(Fact::Ended)).chain(others).collect()
}
