//! Property tests of the caller check and of the marks over drawn worlds. Processes fork, run other
//! programs, are given to a debugger, exit and come back as others under the same ids; runs of
//! Eileen begin, crash and end in order; and any of it can happen between two answers the kernel
//! gives to one that checks a caller or takes marks away. In every world and at every moment:
//!
//! - no process that a run started, or what that one started, is ever outside to any run;
//! - a process whose whole chain of living parents meets no run is outside to every one;
//! - a run that lives has its mark, and a mark that stays when marks are taken away refuses
//!   someone, one at most of the runs that have ended in each coalition.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use proptest::prelude::*;
use proptest::sample::Index;

use super::Leader;
use super::lineage::{Line, Place, Run, leader_of, place};
use super::runs::{has_ended, left_nothing, spent};
use super::table::{Changes, LAUNCHD, OURS, THEIRS, Table};
use crate::ffi::Kin;

/// The ids there are, few enough for each to come round often.
const IDS: std::ops::Range<u32> = 2..16;

/// The coalitions launchd starts a process in.
const COALITIONS: [u64; 3] = [OURS, THEIRS, 90];

/// What happens.
#[derive(Debug, Clone, Copy)]
enum What {
    /// launchd starts an app or a service.
    Launches,
    Forks,
    Execs,
    Exits,
    /// A process becomes another's child, as one a debugger holds does.
    Adopts,
    /// A process that has started none begins as a run of Eileen.
    Begins,
    /// A run ends in order.
    Ends,
    /// A run checks a caller that a run started, one that another did if there is any.
    Checks,
    /// The caller that is being checked exits, and a run that starts just then takes marks away.
    Leaves,
}

/// What happens, to which process, with which other, and what comes next while that one asks the
/// kernel, a bit for each: the next event, or an answer.
#[derive(Debug, Clone)]
struct Event {
    what: What,
    who: Index,
    with: Index,
    meanwhile: u64,
}

fn event() -> impl Strategy<Value = Event> {
    let what = prop_oneof![
        2 => Just(What::Launches),
        8 => Just(What::Forks),
        2 => Just(What::Execs),
        6 => Just(What::Exits),
        1 => Just(What::Adopts),
        4 => Just(What::Begins),
        1 => Just(What::Ends),
        6 => Just(What::Checks),
        2 => Just(What::Leaves),
    ];
    // In half of the events the kernel's answers mostly follow each other at once.
    let few = (any::<u64>(), any::<u64>(), any::<u64>()).prop_map(|(a, b, c)| a & b & c);
    let meanwhile = prop_oneof![few, any::<u64>()];
    (what, any::<Index>(), any::<Index>(), meanwhile)
        .prop_map(|(what, who, with, meanwhile)| Event { what, who, with, meanwhile })
}

/// A Mac: its processes and the marks, and what the kernel does not tell.
struct World {
    table: Table,
    /// For each process ever, by its number: the numbers of the runs it descends from.
    of_runs: BTreeMap<u64, BTreeSet<u64>>,
    /// For each process ever: its parent at its fork.
    forked_by: BTreeMap<u64, Kin>,
    /// The numbers of the processes that have started one.
    parents: BTreeSet<u64>,
    /// Every run that has begun and not yet ended in order, by its number, with its jobs' leaders.
    runs: BTreeMap<u64, (Run, Vec<Leader>)>,
    /// The numbers of the runs that start nothing more.
    over: BTreeSet<u64>,
    /// Whether a run is taking marks away.
    tidying: bool,
    /// The process that waits for the kernel's answers, which cannot exit meanwhile.
    asks: Option<u32>,
    /// The caller it checks, by its id and its number.
    caller: Option<(u32, u64)>,
}

impl World {
    fn new() -> Self {
        Self {
            table: Table::booted(),
            of_runs: BTreeMap::from([(1, BTreeSet::new())]),
            forked_by: BTreeMap::new(),
            parents: BTreeSet::new(),
            runs: BTreeMap::new(),
            over: BTreeSet::new(),
            tidying: false,
            asks: None,
            caller: None,
        }
    }

    fn number(&self, pid: u32) -> u64 {
        self.table.processes[&pid].kin.unique
    }

    /// The process that `who` picks among those that live, but for launchd and those `not` wanted.
    fn pick(&self, who: Index, wanted: impl Fn(u32) -> bool) -> Option<u32> {
        let living = self.table.processes.keys().copied();
        let living: Vec<u32> = living.filter(|&pid| pid != LAUNCHD && wanted(pid)).collect();
        (!living.is_empty()).then(|| living[who.index(living.len())])
    }

    /// Whether `pid` is a run that has begun and is not over.
    fn is_run(&self, pid: u32) -> bool {
        let number = self.number(pid);
        self.runs.contains_key(&number) && !self.over.contains(&number)
    }

    /// `parent` starts a process, in `coalition`, under one of the free ids.
    fn starts(&mut self, parent: u32, coalition: u64, id: Index) {
        let free: Vec<u32> = IDS.filter(|pid| !self.table.processes.contains_key(pid)).collect();
        if free.is_empty() {
            return;
        }
        let pid = free[id.index(free.len())];
        let forker = self.table.processes[&parent].kin;
        let leader = self.table.starts(pid, parent, coalition);
        let mut of_runs = self.of_runs[&forker.unique].clone();
        if let Some((_run, leaders)) = self.runs.get_mut(&forker.unique) {
            of_runs.insert(forker.unique);
            leaders.push(leader);
        }
        self.of_runs.insert(self.number(pid), of_runs);
        self.forked_by.insert(self.number(pid), forker);
        self.parents.insert(forker.unique);
    }

    /// Makes `event` happen, with `next` happening while it asks the kernel.
    fn happens(&mut self, event: &Event, next: &mut VecDeque<Event>) {
        let &Event { what, who, with, meanwhile } = event;
        match what {
            What::Launches => {
                self.starts(LAUNCHD, COALITIONS[with.index(COALITIONS.len())], who);
            }
            What::Forks => {
                let can = |pid| !self.over.contains(&self.number(pid));
                if let Some(parent) = self.pick(who, can) {
                    self.starts(parent, self.table.processes[&parent].coalition, with);
                }
            }
            What::Execs => {
                if let Some(pid) = self.pick(who, |_| true) {
                    self.table.execs(pid);
                }
            }
            What::Exits => {
                if let Some(pid) = self.pick(who, |pid| Some(pid) != self.asks) {
                    self.table.exits(pid);
                }
            }
            What::Adopts => {
                let pid = self.pick(who, |_| true);
                if let Some((pid, by)) = pid.zip(self.pick(with, |_| true)) {
                    self.table.processes.get_mut(&pid).unwrap().parent = by;
                }
            }
            What::Begins => {
                let new = |pid| {
                    let number = self.number(pid);
                    !self.parents.contains(&number) && !self.runs.contains_key(&number)
                };
                if let Some(pid) = self.pick(who, new) {
                    let run = self.table.marks(pid);
                    self.runs.insert(run.number, (run, Vec::new()));
                    self.tidies(pid, next, meanwhile);
                }
            }
            What::Ends => {
                let can = |pid| self.is_run(pid) && Some(pid) != self.asks;
                if let Some(pid) = self.pick(who, can) {
                    self.over.insert(self.number(pid));
                    self.forgets(pid, next, meanwhile);
                }
            }
            What::Checks => {
                let run = self.pick(who, |pid| self.is_run(pid) && self.asks.is_none());
                if let Some(run) = run {
                    let of_runs = |pid| &self.of_runs[&self.number(pid)];
                    let us = self.number(run);
                    let anothers = self.pick(with, |pid| of_runs(pid).iter().any(|&run| run != us));
                    let pid = anothers.or_else(|| self.pick(with, |pid| !of_runs(pid).is_empty()));
                    if let Some(pid) = pid {
                        self.checks(run, pid, next, meanwhile);
                    }
                }
            }
            What::Leaves => {
                if let Some((pid, number)) = self.caller.take()
                    && self.table.processes.get(&pid).is_some_and(|now| now.kin.unique == number)
                    && Some(pid) != self.asks
                {
                    self.table.exits(pid);
                    if !self.tidying {
                        let go = spent(&self.table, self.table.marks.clone());
                        self.table.marks.retain(|run| !go.contains(run));
                    }
                }
            }
        }
    }

    /// Runs `asks`, in which process `pid` asks the kernel.
    fn asking<T>(
        &mut self,
        pid: u32,
        next: &mut VecDeque<Event>,
        meanwhile: u64,
        asks: impl FnOnce(&Meanwhile<'_>) -> T,
    ) -> T {
        let before = self.asks.replace(pid);
        // What happens meanwhile happens at once.
        let next = before.is_none().then_some(next);
        let meanwhile = Meanwhile {
            world: RefCell::new(self),
            next: RefCell::new(next),
            when: Cell::new(meanwhile),
        };
        let answer = asks(&meanwhile);
        self.asks = before;
        answer
    }

    /// The run `pid`, which has just begun, takes the marks away that may go, as
    /// `runs::Marks::tidy` does with the folder.
    fn tidies(&mut self, pid: u32, next: &mut VecDeque<Event>, meanwhile: u64) {
        if std::mem::replace(&mut self.tidying, true) {
            return;
        }
        let left = next.len();
        let marks = self.table.marks.clone();
        let go = self.asking(pid, next, meanwhile, |kernel| spent(kernel, marks));
        for run in go {
            self.table.marks.retain(|&mark| mark != run);
            self.holds();
        }
        self.tidying = false;
        if next.len() == left {
            self.is_tidy();
        }
    }

    /// The run `pid`, which is over, takes its own mark away when it may, as `runs::ends_in` does,
    /// and exits.
    fn forgets(&mut self, pid: u32, next: &mut VecDeque<Event>, meanwhile: u64) {
        let run = self.runs[&self.number(pid)].0;
        if !std::mem::replace(&mut self.tidying, true) {
            if self.asking(pid, next, meanwhile, |kernel| left_nothing(kernel, run)) {
                self.table.marks.retain(|&mark| mark != run);
            }
            self.tidying = false;
        }
        self.holds();
        self.table.exits(pid);
    }

    /// The run `run` checks the caller `pid`, as `Peer::facts` does: it is pinned, the marks are
    /// read, and then its parents.
    fn checks(&mut self, run: u32, pid: u32, next: &mut VecDeque<Event>, meanwhile: u64) {
        let peer = self.table.processes[&pid].kin;
        let (us, leaders) = self.runs[&self.number(run)].clone();
        self.caller = Some((pid, peer.unique));
        let found = self.asking(run, next, meanwhile, |kernel| {
            let marked = || Ok(kernel.answers(|table| table.marks.clone()));
            leader_of(kernel, us, &leaders, marked, pid, peer)
        });
        self.caller = None;
        assert!(!matches!(found, Ok(None)), "{peer:?} is outside to {us:?}");
    }

    /// Whether every parent of `pid`, up to launchd, lives and runs the program it started the
    /// next one from, and is still that one's parent.
    fn has_whole_chain(&self, pid: u32) -> bool {
        let process = self.table.processes[&pid];
        pid == LAUNCHD
            || (self.table.processes.get(&process.parent).is_some_and(|parent| {
                let forker = self.forked_by[&process.kin.unique];
                (parent.kin.unique, parent.kin.version) == (forker.unique, forker.version)
            }) && process.kin.parent == self.forked_by[&process.kin.unique].unique
                && self.has_whole_chain(process.parent))
    }

    /// What holds at every moment.
    fn holds(&self) {
        for (us, leaders) in self.runs.values() {
            if has_ended(&self.table, *us) || self.over.contains(&us.number) {
                continue;
            }
            assert!(self.table.marks.contains(us), "{us:?} lives, and its mark is gone");
            for (&pid, process) in &self.table.processes {
                let of_runs = &self.of_runs[&process.kin.unique];
                let found = place(&self.table, *us, leaders, &self.table.marks, pid, process.kin);
                match found {
                    Place::Outside => assert!(of_runs.is_empty(), "{pid} is outside to {us:?}"),
                    Place::In(_) => assert!(of_runs.contains(&us.number), "{pid} is no job's"),
                    Place::Unknown | Place::OfAnotherRun => assert!(
                        !(of_runs.is_empty() && self.has_whole_chain(pid)),
                        "{pid}, which no run started, is refused by {us:?}"
                    ),
                }
            }
        }
    }

    /// What holds when marks have been taken away and nothing happened meanwhile.
    fn is_tidy(&self) {
        let ended: Vec<Run> =
            self.table.marks.iter().copied().filter(|&run| has_ended(&self.table, run)).collect();
        for run in &ended {
            let same = ended.iter().filter(|other| other.coalition == run.coalition).count();
            assert_eq!(same, 1, "one for each coalition: {ended:?}");
            let refuses = self.table.processes.iter().any(|(&pid, process)| {
                let line = Line::of(&self.table, pid, process.kin, run.number);
                line.place(*run, &[]) != Place::Outside
            });
            assert!(refuses, "{run:?} has ended, and its mark refuses nobody");
        }
    }
}

/// The kernel of a world in which the next events happen between its answers.
struct Meanwhile<'a> {
    world: RefCell<&'a mut World>,
    next: RefCell<Option<&'a mut VecDeque<Event>>>,
    when: Cell<u64>,
}

impl Meanwhile<'_> {
    /// The event that comes before the next answer, if one does.
    fn event(&self) -> Option<Event> {
        let when = self.when.get();
        self.when.set(when.rotate_right(1));
        if when & 1 == 1 { self.next.borrow_mut().as_mut()?.pop_front() } else { None }
    }
}

impl Changes for Meanwhile<'_> {
    fn answers<T>(&self, asks: impl FnOnce(&Table) -> T) -> T {
        while let Some(event) = self.event() {
            let mut world = self.world.borrow_mut();
            world.happens(&event, &mut VecDeque::new());
            world.holds();
        }
        asks(&self.world.borrow().table)
    }
}

proptest! {
    #[test]
    fn what_a_run_started_is_never_outside_and_what_no_run_did_is(
        events in proptest::collection::vec(event(), 0..120),
    ) {
        let (mut world, mut next) = (World::new(), VecDeque::from(events));
        while let Some(event) = next.pop_front() {
            world.happens(&event, &mut next);
            world.holds();
        }
    }
}
