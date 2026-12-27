//! Seeded runs: task after task on several desktops at once.
//!
//! They cover what the search leaves out: handoffs beside one another, a stop that has to reach
//! them all or only the one the user named, the plan's own 30 s, instants off the search's grid,
//! and a machine that has had many handoffs before this one.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;

use eileen_core::handoff::{Phase, Waits};
use eileen_stdx::rng::CoreRng;

use super::driver::Driver;
use super::{Answer, Bench, Event, Fact, Fault, Step};
use crate::hash::TraceHash;
use crate::invariants::Violation;

/// The turns of a run: each passes some time or lets one thing happen.
pub const TURNS: u32 = 100_000;
/// The desktops a run hands tasks to.
const DESKTOPS: usize = 3;
/// The most time one turn passes, ms.
const LONGEST_PASS_MS: u64 = 400;
/// How many of its last steps a broken run shows.
const SHOWN: usize = 60;

/// What a run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seeded {
    /// The handoffs it started.
    pub handoffs: u64,
    /// The time that passed, ms.
    pub ms: u64,
    /// The hash of its steps and of the state they led to.
    pub hash: u64,
    /// What it reached.
    pub facts: BTreeSet<Fact>,
}

/// A run that broke the invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    /// The turn it broke in, from 1. [`run_seed`] with as many turns breaks the same way.
    pub turn: u32,
    /// It broke after that turn, with every driver done and every look right.
    pub at_the_end: bool,
    /// Its last steps.
    pub last: Vec<Step>,
    /// How it broke.
    pub violation: Violation,
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let when = if self.at_the_end { "the end that followed turn" } else { "turn" };
        write!(f, "{when} {}, after {:?}: {}", self.turn, self.last, self.violation)
    }
}

impl std::error::Error for Broken {}

/// Runs `seed` for `turns` turns with the machine altered by `fault`, then lets every driver
/// finish and has every handoff end.
pub fn run_seed(seed: u64, turns: u32, fault: Fault) -> Result<Seeded, Broken> {
    let mut run = Run::new(seed, fault);
    for turn in 1..=turns {
        run.turn().map_err(|violation| run.broken(turn, false, violation))?;
    }
    let mut taken = Vec::new();
    if let Err(violation) = run.bench.wind_down(&mut taken) {
        for step in taken {
            run.took(step);
        }
        return Err(run.broken(turns, true, violation));
    }
    run.hash.record(&run.bench.key().to_le_bytes());
    let handoffs = run.bench.next_job.saturating_sub(1);
    Ok(Seeded { handoffs, ms: run.ms, hash: run.hash.value(), facts: run.facts })
}

/// How a driver and the looks at it behave: how likely a turn that could bring each of these
/// does, in thousandths. Now and then a driver changes its ways, so some never open, never
/// begin, take no notice of a stop, cannot be ended or cannot be read, and not for good.
#[derive(Debug, Clone, Copy)]
struct Habits {
    opens: u32,
    begins_own: u32,
    ends_own: u32,
    loses: u32,
    begins: u32,
    finishes: u32,
    /// Finishes once it was asked to stop.
    obeys: u32,
    leaves: u32,
    /// Leaves once its processes were ended.
    dies: u32,
    returns: u32,
    looks: u32,
    unknown: u32,
    wrong: u32,
}

impl Habits {
    fn draw(rng: &mut CoreRng) -> Self {
        let mut one_of = |choices: [u32; 4]| {
            let at = usize::try_from(rng.below(4)).unwrap_or(0);
            choices.get(at).copied().unwrap_or(0)
        };
        Self {
            opens: one_of([0, 5, 50, 500]),
            begins_own: one_of([0, 0, 5, 100]),
            ends_own: one_of([0, 5, 50, 500]),
            loses: one_of([0, 0, 5, 100]),
            begins: one_of([0, 5, 50, 500]),
            finishes: one_of([0, 1, 5, 200]),
            obeys: one_of([0, 5, 100, 500]),
            leaves: one_of([0, 0, 1, 20]),
            dies: one_of([0, 20, 200, 500]),
            returns: one_of([0, 100, 200, 500]),
            looks: one_of([20, 200, 500, 900]),
            unknown: one_of([0, 10, 100, 1000]),
            wrong: one_of([0, 10, 300, 900]),
        }
    }

    /// What this turn brings to `driver`, whose handoff is in `phase`, if anything.
    fn next(self, driver: &Driver, phase: Option<Phase>, rng: &mut CoreRng) -> Option<Event> {
        let asked = phase == Some(Phase::StopAsked);
        let killed = phase == Some(Phase::Killing);
        // What has to happen before time can pass does so within a few turns.
        let looks = self.looks.max(if driver.patience() == 0 { 500 } else { 0 });
        let answer = Event::LookSays(self.answer(driver, rng));
        let events = [
            (answer, looks),
            (Event::LookBegins, looks),
            (Event::Opens, self.opens),
            (Event::OwnBegins, if phase.is_none() { self.begins_own } else { 0 }),
            (Event::OwnEnds, self.ends_own),
            (Event::TaskArrives, 300),
            (Event::TaskLost, if driver.is_open() { self.loses } else { 300 }),
            (Event::Begins, self.begins),
            (Event::Finishes, if asked || killed { self.obeys } else { self.finishes }),
            (Event::Leaves, if killed { self.dies } else { self.leaves }),
            (Event::Returns, self.returns),
            (Event::ReturnsIdle, self.returns),
        ];
        let mut comes =
            |&(event, often): &(Event, u32)| driver.allows(event) && rng.chance(often, 1_000);
        events.into_iter().find(|event| comes(event)).map(|(event, _)| event)
    }

    /// What the oldest look at `driver` says if it arrives now.
    fn answer(self, driver: &Driver, rng: &mut CoreRng) -> Answer {
        let wrong = if rng.chance(1, 2) { Answer::Idle } else { Answer::Gone };
        let answer = if rng.chance(self.unknown, 1_000) {
            Answer::Unknown
        } else if rng.chance(self.wrong, 1_000) {
            wrong
        } else {
            driver.right()
        };
        if driver.allows(Event::LookSays(answer)) { answer } else { Answer::Unknown }
    }
}

struct Run {
    rng: CoreRng,
    bench: Bench,
    habits: Vec<Habits>,
    /// How often the user says stop, in 100,000 turns.
    stops: u32,
    ms: u64,
    hash: TraceHash,
    last: VecDeque<Step>,
    facts: BTreeSet<Fact>,
}

impl Run {
    fn new(seed: u64, fault: Fault) -> Self {
        let mut rng = CoreRng::from_seed(seed);
        Self {
            bench: Bench::new(vec![Driver::CLOSED; DESKTOPS], Waits::PLAN, fault),
            habits: (0..DESKTOPS).map(|_| Habits::draw(&mut rng)).collect(),
            stops: u32::try_from(rng.range(50, 500)).unwrap_or(500),
            rng,
            ms: 0,
            hash: TraceHash::default(),
            last: VecDeque::new(),
            facts: BTreeSet::new(),
        }
    }

    fn turn(&mut self) -> Result<(), Violation> {
        let Some(step) = self.next().filter(|step| self.bench.allows(*step)) else {
            return Ok(());
        };
        if let Step::Pass(ms) = step {
            self.ms = self.ms.saturating_add(ms);
        }
        self.hash.record(format!("{step:?}").as_bytes());
        self.took(step);
        self.facts.extend(self.bench.apply(step)?);
        Ok(())
    }

    /// Keeps `step` among the last ones.
    fn took(&mut self, step: Step) {
        if self.last.len() >= SHOWN {
            self.last.pop_front();
        }
        self.last.push_back(step);
    }

    /// The next step, if this turn has one.
    fn next(&mut self) -> Option<Step> {
        let at = usize::try_from(self.rng.below(DESKTOPS as u64)).ok()?;
        if self.rng.chance(self.stops, 100_000) {
            let named = self.rng.chance(1, 4);
            return Some(if named { Step::StopOne(at) } else { Step::Stop });
        }
        // A deadline that has come may still have other things happen first.
        if self.bench.due() && self.rng.chance(1, 2) {
            return Some(Step::Tick);
        }
        let patience = self.bench.patience().min(LONGEST_PASS_MS);
        if patience > 0 && self.rng.chance(1, 3) {
            return Some(Step::Pass(self.rng.range(1, patience + 1)));
        }
        let (site, habits) = (self.bench.sites.get(at)?, self.habits.get_mut(at)?);
        if self.rng.chance(1, 1_000) {
            *habits = Habits::draw(&mut self.rng);
        }
        // Often while another handoff has the desktop, which the machine has to refuse.
        if self.rng.chance(1, 100) {
            return Some(Step::On(at, Event::Starts));
        }
        let phase = self.bench.hands.phase(site.job);
        habits.next(&site.driver, phase, &mut self.rng).map(|event| Step::On(at, event))
    }

    fn broken(&self, turn: u32, at_the_end: bool, violation: Violation) -> Broken {
        Broken { turn, at_the_end, last: self.last.iter().copied().collect(), violation }
    }
}
