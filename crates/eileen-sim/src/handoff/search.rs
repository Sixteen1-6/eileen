//! The exhaustive search over one handoff.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use eileen_core::handoff::Waits;

use super::driver::Driver;
use super::{Answer, Bench, Event, Fact, Fault, Step};
use crate::invariants::{HandoffWatch, Violation};

/// How much time one step of the search passes, ms: half of what all waits are multiples of, so
/// it also stops between them.
const STEP_MS: u64 = 250;

/// The search's waits: the plan's, but for the longest, which is 3 s and not 30. What came before
/// is forgotten within 2 s, the task's arrival and the looks included, so every second more adds
/// the same states again, at one more distance from the deadline: 82,928 of them, measured with
/// waits of 2, 3 and 4 s.
const WAITS: Waits = Waits { begin: 3_000_000_000, ..Waits::PLAN };

/// Every step of the search, in the order it tries them.
const STEPS: [Step; 17] = [
    Step::Tick,
    Step::Pass(STEP_MS),
    Step::Stop,
    Step::On(0, Event::Opens),
    Step::On(0, Event::OwnEnds),
    Step::On(0, Event::TaskArrives),
    Step::On(0, Event::TaskLost),
    Step::On(0, Event::Begins),
    Step::On(0, Event::Finishes),
    Step::On(0, Event::Leaves),
    Step::On(0, Event::Returns),
    Step::On(0, Event::ReturnsIdle),
    Step::On(0, Event::LookBegins),
    Step::On(0, Event::LookSays(Answer::Busy)),
    Step::On(0, Event::LookSays(Answer::Idle)),
    Step::On(0, Event::LookSays(Answer::Gone)),
    Step::On(0, Event::LookSays(Answer::Unknown)),
];

/// The longest a handoff may take to end once its driver is done, ms. The machine's longest waits
/// in a row, 2 s, 3 s and 30 s, and a few looks fit in it.
const MOST_MS: u64 = 40_000;

/// How much time a round at the end of a seeded run passes, ms. No whole number of these is as long
/// as looks have to agree, so the last look of a run comes later than it has to.
const ROUND_MS: u64 = 240;

/// What a search covered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explored {
    /// Distinct states reached.
    pub states: usize,
    /// Steps taken.
    pub steps: u64,
    /// The longest a handoff stayed open after its driver was done, with every look right, ms.
    pub longest_ms: u64,
    /// What it reached.
    pub facts: BTreeSet<Fact>,
}

/// A shortest run that broke the invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counterexample {
    /// Its steps, from the start of the handoff.
    pub steps: Vec<Step>,
    /// How it broke.
    pub violation: Violation,
}

impl fmt::Display for Counterexample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "after {:?}: {}", self.steps, self.violation)
    }
}

impl std::error::Error for Counterexample {}

/// Takes one handoff, with the machine altered by `fault`, through every state on the search's
/// grid, breadth first, and returns what it covered or a shortest run that broke invariant 17.
pub fn explore(fault: Fault) -> Result<Explored, Counterexample> {
    let mut search = Search::default();
    for driver in [Driver::CLOSED, Driver::IDLE, Driver::OWN] {
        let bench = Bench::new(vec![driver], WAITS, fault);
        search.step(&bench, None, Step::On(0, Event::Starts))?;
    }
    while let Some((bench, at)) = search.queue.pop_front() {
        for step in STEPS {
            if bench.allows(step) {
                search.step(&bench, Some(at), step)?;
            }
        }
    }
    Ok(Explored {
        states: search.seen.len(),
        steps: search.steps,
        longest_ms: search.longest_ms,
        facts: search.facts,
    })
}

#[derive(Default)]
struct Search {
    seen: BTreeSet<u64>,
    /// How each state was first reached: from which other, and by which step.
    came: Vec<(Option<usize>, Step)>,
    queue: VecDeque<(Bench, usize)>,
    /// How long it was to the end from the states [`Search::ends`] went through, ms.
    left: BTreeMap<u64, u64>,
    longest_ms: u64,
    steps: u64,
    facts: BTreeSet<Fact>,
}

impl Search {
    /// Takes `step` from `bench`, which is state `from`, and queues where it leads if that is new.
    fn step(
        &mut self,
        bench: &Bench,
        from: Option<usize>,
        step: Step,
    ) -> Result<(), Counterexample> {
        self.steps = self.steps.saturating_add(1);
        let mut next = bench.clone();
        let facts = next.apply(step).map_err(|broken| self.counterexample(from, step, broken))?;
        self.facts.extend(facts);
        if next.over() {
            return Ok(());
        }
        // A round ends with time passing, so what holds after each time some passed holds always.
        if matches!(step, Step::Pass(_)) {
            self.ends(&next).map_err(|(then, broken)| {
                let mut found = self.counterexample(from, step, broken);
                found.steps.extend(then);
                found
            })?;
        }
        if !self.seen.insert(next.key()) {
            return Ok(());
        }
        self.queue.push_back((next, self.came.len()));
        self.came.push((from, step));
        Ok(())
    }

    /// From `bench` the driver does nothing more but what it is at, and every look is right. The
    /// handoff has to end, unless the driver is at work on the task. Fails with the steps taken.
    fn ends(&mut self, bench: &Bench) -> Result<(), (Vec<Step>, Violation)> {
        let mut bench = bench.clone();
        let mut path = Vec::new();
        let mut taken = Vec::new();
        let mut passed = 0;
        let left = loop {
            if bench.over() || bench.at_work() {
                break 0;
            }
            let key = bench.key();
            if let Some(left) = self.left.get(&key) {
                break *left;
            }
            if passed > MOST_MS {
                break MOST_MS;
            }
            path.push((key, passed));
            match bench.round(STEP_MS, &mut taken) {
                Ok(ms) => passed += ms,
                Err(broken) => return Err((taken, broken)),
            }
        };
        if passed + left > MOST_MS {
            return Err((taken, HandoffWatch::stuck(MOST_MS)));
        }
        for (key, at) in path {
            let left = left + (passed - at);
            self.left.insert(key, left);
            self.longest_ms = self.longest_ms.max(left);
        }
        Ok(())
    }

    fn counterexample(
        &self,
        from: Option<usize>,
        step: Step,
        violation: Violation,
    ) -> Counterexample {
        let mut steps = vec![step];
        let mut at = from;
        while let Some((from, step)) = at.and_then(|at| self.came.get(at)) {
            steps.push(*step);
            at = *from;
        }
        steps.reverse();
        Counterexample { steps, violation }
    }
}

impl Bench {
    /// Whether every handoff has ended.
    fn over(&self) -> bool {
        self.sites.iter().all(|site| site.watch.over())
    }

    /// Whether every handoff still open has its driver at work.
    fn at_work(&self) -> bool {
        self.sites.iter().all(|site| site.watch.over() || site.driver.at_work())
    }

    /// Every driver finishes and every look is right, so every handoff has to end. The steps go to
    /// `taken`.
    pub(super) fn wind_down(&mut self, taken: &mut Vec<Step>) -> Result<(), Violation> {
        let mut passed = 0;
        while !self.over() {
            if passed > MOST_MS {
                return Err(HandoffWatch::stuck(MOST_MS));
            }
            for at in 0..self.sites.len() {
                self.take_first(&[Step::On(at, Event::Finishes)], taken)?;
            }
            passed += self.round(ROUND_MS, taken)?;
        }
        Ok(())
    }

    /// One round in which nobody does anything new: the task arrives or is lost, a look at each
    /// driver says what is true, deadlines are met and time passes, `most` ms or less. Returns how
    /// much, ms. The steps go to `taken`.
    fn round(&mut self, most: u64, taken: &mut Vec<Step>) -> Result<u64, Violation> {
        for at in 0..self.sites.len() {
            let on = |event| Step::On(at, event);
            let looked_at =
                |bench: &Self| bench.sites.get(at).is_some_and(|site| site.driver.looked_at());
            self.take_first(&[on(Event::TaskArrives), on(Event::TaskLost)], taken)?;
            if !looked_at(self) {
                self.take_first(&[on(Event::LookBegins)], taken)?;
            }
            while looked_at(self) {
                let right = self.sites.get(at).map_or(Answer::Unknown, |site| site.driver.right());
                let says = |answer| on(Event::LookSays(answer));
                self.take_first(&[says(right), says(Answer::Unknown)], taken)?;
            }
        }
        while self.allows(Step::Tick) {
            self.take_first(&[Step::Tick], taken)?;
        }
        let ms = self.patience().min(most);
        self.take_first(&[Step::Pass(ms)], taken)?;
        Ok(ms)
    }

    /// Takes the first of these steps that can happen, if any.
    fn take_first(&mut self, steps: &[Step], taken: &mut Vec<Step>) -> Result<(), Violation> {
        let Some(step) = steps.iter().copied().find(|step| self.allows(*step)) else {
            return Ok(());
        };
        taken.push(step);
        self.apply(step).map(|_| ())
    }
}
