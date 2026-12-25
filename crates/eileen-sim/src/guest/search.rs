//! The exhaustive search: every state that a few agents and their user can reach, for one part
//! of the rules at a time.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;

use eileen_contracts::ids::{MonoTime, WallTime};
use eileen_contracts::jobs::Tier::{Consequential, Reversible};
use eileen_contracts::jobs::{Route, TurnSource};
use eileen_core::guest::{Answer, Connection, Given, Need, Now, Question, Told, Waits};

use super::{Bench, Event, Fact, Fault, NS_PER_MS, Step, Want, id, key, own_name};
use crate::invariants::{Limits, Violation};

/// How much time one step of a search passes, ms. Every wait of a scene is a multiple of it.
const UNIT: u64 = 1_000;

const CODEX: Route = Route::CODEX;
const GROK: Route = Route::GROK;

/// A part of the rules, small enough to go through all of it. Its waits are short, and in the
/// plan's order where the order matters.
#[derive(Debug, Clone, Copy)]
pub struct Scene {
    /// What it is about.
    pub name: &'static str,
    limits: Limits,
    /// What has happened when it begins.
    before: fn() -> Vec<Event>,
    /// What can happen next, besides the passing of time.
    next: fn(&Bench) -> Vec<Event>,
}

/// The scenes. Together they reach every fact but those that take many agents or calls.
pub const SCENES: [Scene; 13] = [
    Scene {
        name: "an action that takes a yes and the input lock",
        limits: Limits { answer: 2 * UNIT, question: 3 * UNIT, keep: UNIT, run: UNIT, ..SHORT },
        before: codex,
        next: |bench| {
            let mut events = calls(bench, &[Want::Close(1), Want::Close(2)], 3);
            events.extend(answers(bench, &TurnSource::Voice, &[Answer::Yes, Answer::No]));
            events.extend(the_rest(bench));
            events.extend(late(2));
            events
        },
    },
    Scene {
        name: "an app that takes a consent and the input lock",
        limits: SHORT,
        before: codex,
        next: |bench| {
            let wants = [
                Want::Move(1, Reversible, true),
                Want::Move(1, Consequential, true),
                Want::Move(1, Consequential, false),
                Want::Move(2, Consequential, true),
            ];
            let mut events = calls(bench, &wants, 2);
            let every = [Answer::Yes, Answer::No, Answer::FromNowOn];
            events.extend(answers(bench, &TurnSource::Hud, &every));
            events.extend(the_rest(bench));
            events
        },
    },
    Scene {
        name: "runs that outlast their calls",
        limits: SHORT,
        before: codex,
        next: |bench| {
            let wants = [Want::NextTrack, Want::Focus, Want::Grade, Want::Blocked];
            let mut events = calls(bench, &wants, 3);
            events.extend(the_rest(bench));
            events
        },
    },
    Scene {
        name: "calls that Eileen is still finding out about",
        limits: Limits { answer: 2 * UNIT, run: 2 * UNIT, ..SHORT },
        before: codex,
        next: |bench| {
            let wants = [Want::Move(1, Consequential, false), Want::Move(2, Consequential, true)];
            let mut events = arrivals(bench, &wants[..1], 2);
            events.extend(finds(bench, &wants, 2));
            events.extend(answers(bench, &TurnSource::Voice, &[Answer::Yes, Answer::No]));
            events.extend(the_rest(bench));
            events.push(Event::Stop(TurnSource::Hotkey, None, Given::ShortMute));
            events.push(Event::GoOn(TurnSource::Voice, None));
            let by = Connection(1);
            let open = bench.watch.connections().contains_key(&by);
            events.push(if open { Event::Leaves(by) } else { Event::Joins(by, key(1)) });
            events
        },
    },
    Scene {
        name: "one call made again and again before Eileen has found out about it",
        limits: Limits { answer: 2 * UNIT, question: 3 * UNIT, keep: UNIT, ..SHORT },
        before: codex,
        next: |bench| {
            let wants = [Want::Move(1, Consequential, false), Want::Move(2, Consequential, false)];
            let mut events = arrivals(bench, &wants[..1], 3);
            events.extend(finds(bench, &wants, 3));
            events.extend(answers(bench, &TurnSource::Voice, &[Answer::Yes]));
            events.extend(the_rest(bench));
            events
        },
    },
    Scene {
        name: "sites, schemes and noes",
        limits: Limits { run: UNIT, keep: UNIT, ..SHORT },
        before: codex,
        next: |bench| {
            let page = |n| Want::Page(n, Reversible);
            let mut events = calls(bench, &[page(1), page(2), Want::Link(1)], 2);
            let every = [Answer::Yes, Answer::No, Answer::FromNowOn, Answer::EverySite];
            events.extend(answers(bench, &TurnSource::Hud, &every));
            events.push(Event::OpensRow(TurnSource::Hud, CODEX));
            events.push(Event::OpensRow(TurnSource::Cli, CODEX));
            events.extend(the_rest(bench));
            events
        },
    },
    Scene {
        name: "connecting and raising",
        limits: SHORT,
        before: Vec::new,
        next: |bench| {
            let mut events = calls(bench, &[Want::Click], 2);
            events.extend(answers(bench, &TurnSource::Hotkey, &[Answer::Yes, Answer::No]));
            // The user's own, but neither is a way to say yes to anything.
            events.extend(answers(bench, &TurnSource::Tray, &[Answer::Yes]));
            events.extend(answers(bench, &TurnSource::Cli, &[Answer::Yes]));
            events.extend(the_rest(bench));
            events.extend(programs(bench));
            events.extend(connects(bench, &[TurnSource::Voice, TurnSource::Cli], CODEX));
            events.extend(own_name().map(|agent| Event::Connect(TurnSource::Voice, agent)));
            events.extend([
                Event::Raise(TurnSource::Hud, CODEX),
                Event::Raise(TurnSource::Cli, CODEX),
                Event::Disconnect(TurnSource::Hud, CODEX),
                Event::Restart,
            ]);
            events
        },
    },
    Scene {
        name: "a stop while the user is asked about the agent itself",
        limits: SHORT,
        before: codex,
        next: |bench| {
            let mut events = calls(bench, &[Want::NextTrack], 1);
            events.extend(answers(bench, &TurnSource::Voice, &[Answer::Yes, Answer::No]));
            events.extend(connects(bench, &[TurnSource::Voice, TurnSource::Cli], CODEX));
            events.extend(connects(bench, &[TurnSource::Cli], GROK));
            events.extend([
                Event::Raise(TurnSource::Voice, CODEX),
                Event::Stop(TurnSource::Hotkey, None, Given::ShortMute),
                Event::Stop(TurnSource::Voice, Some(CODEX), Given::ByHand),
                Event::GoOn(TurnSource::Voice, Some(CODEX)),
                Event::Disconnect(TurnSource::Hud, CODEX),
                Event::Disconnect(TurnSource::Cli, CODEX),
                Event::Restart,
            ]);
            events
        },
    },
    Scene {
        name: "keys that lapse",
        limits: Limits { unused: 2 * UNIT, silent: 3 * UNIT, noted: 2 * UNIT, ..SHORT },
        before: Vec::new,
        next: |bench| {
            let mut events = calls(bench, &[Want::NextTrack], 1);
            events.extend(answers(bench, &TurnSource::Voice, &[Answer::Yes]));
            events.extend(the_rest(bench));
            events.extend(programs(bench));
            events.extend(connects(bench, &[TurnSource::Voice], CODEX));
            events
        },
    },
    Scene {
        name: "stops",
        limits: Limits { keep: UNIT, tell: 2 * UNIT, ..SHORT },
        before: || {
            let mut events = codex();
            events.push(Event::Joins(Connection(2), key(1)));
            events
        },
        next: |bench| {
            let mut events = calls(bench, &[Want::NextTrack], 2);
            events.extend(the_rest(bench));
            events.extend(stops());
            events.extend(tells(bench, &[Told::Stopped, Told::NotSeenToStop, Told::NotReached]));
            events
        },
    },
    Scene {
        name: "a stop of an agent whose windows come and go",
        limits: Limits { run: UNIT, keep: UNIT, tell: 2 * UNIT, ..SHORT },
        before: codex,
        next: |bench| {
            let mut events = calls(bench, &[Want::NextTrack], 1);
            events.extend(the_rest(bench));
            events.extend(tells(bench, &[Told::Stopped, Told::NotReached]));
            events.push(Event::Stop(TurnSource::Tray, None, Given::ByHand));
            events.push(Event::Stop(TurnSource::Hud, Some(CODEX), Given::ByHand));
            events.push(Event::GoOn(TurnSource::Voice, Some(CODEX)));
            let (open, told) = (bench.watch.connections(), bench.watch.being_told());
            events.extend(open.keys().map(|by| Event::Leaves(*by)));
            // No connection gets the number of one that was closed while that still counts.
            let used = |by: &Connection| open.contains_key(by) || told.contains_key(by);
            let new = (1..=3).map(Connection).find(|by| !used(by)).filter(|_| open.len() < 2);
            events.extend(new.map(|by| Event::Joins(by, key(1))));
            events
        },
    },
    Scene {
        name: "stops among two agents",
        limits: Limits { answer: 2 * UNIT, run: 2 * UNIT, keep: UNIT, idle: 3 * UNIT, ..SHORT },
        before: || [codex(), connected(GROK, 2, 2)].concat(),
        next: |bench| {
            let mut events = calls(bench, &[Want::NextTrack], 2);
            events.extend(the_rest(bench));
            events.extend(stops());
            events.extend(tells(bench, &[Told::Stopped, Told::NotSeenToStop, Told::NotReached]));
            events
        },
    },
    Scene {
        name: "a stop or a new key while something waits",
        limits: SHORT,
        before: codex,
        next: |bench| {
            let mut events = calls(bench, &[Want::Close(1)], 2);
            events.extend(answers(bench, &TurnSource::Voice, &[Answer::Yes, Answer::No]));
            events.extend(the_rest(bench));
            events.push(Event::Stop(TurnSource::Hotkey, None, Given::ShortMute));
            events.push(Event::GoOn(TurnSource::Voice, None));
            events.extend(connects(bench, &[TurnSource::Voice], CODEX));
            events.push(Event::Disconnect(TurnSource::Hud, CODEX));
            events
        },
    },
];

/// Short waits, for what a scene is not about.
const SHORT: Limits = Limits {
    answer: UNIT,
    question: 2 * UNIT,
    keep: 2 * UNIT,
    run: 3 * UNIT,
    idle: 2 * UNIT,
    at_work: UNIT,
    tell: UNIT,
    unused: Limits::NEVER,
    silent: Limits::NEVER,
    noted: Limits::NEVER,
};

/// The user has connected Codex, and a program has joined with its key.
fn codex() -> Vec<Event> {
    connected(CODEX, 1, 1)
}

/// The user has connected an agent, whose program has joined with key `n` as connection `by`.
fn connected(agent: Route, by: u64, n: u8) -> Vec<Event> {
    let question = Question::Connect { agent, program: false, stopped: false };
    vec![
        Event::Connect(TurnSource::Voice, agent),
        Event::Answer(TurnSource::Voice, question, Answer::Yes),
        Event::Key(agent, key(n)),
        Event::Joins(Connection(by), key(n)),
    ]
}

/// An agent calls for one of `wants`, by the first of `ids` ids that is free, and the core has the
/// facts at once.
fn calls(bench: &Bench, wants: &[Want], ids: u64) -> Vec<Event> {
    called(bench, wants, ids, true)
}

/// An agent calls for one of `wants`, and the core has to find out what that is about.
fn arrivals(bench: &Bench, wants: &[Want], ids: u64) -> Vec<Event> {
    called(bench, wants, ids, false)
}

fn called(bench: &Bench, wants: &[Want], ids: u64, at_once: bool) -> Vec<Event> {
    let free = (1..=ids).map(id).find(|id| !bench.watch.knows(*id));
    let connections = bench.watch.connections().keys();
    let by = free.into_iter().flat_map(|id| connections.clone().map(move |by| (id, *by)));
    by.flat_map(|(id, by)| wants.iter().filter_map(move |want| want.call(id, by, at_once)))
        .collect()
}

/// The core finds that one of the first `ids` calls is about any of `wants`, or about nothing there
/// is. The call can be over by then.
fn finds(bench: &Bench, wants: &[Want], ids: u64) -> Vec<Event> {
    let of = |n: u64| wants.iter().map(move |want| Event::Found(id(n), want.facts()));
    let nothing_there = bench.watch.arrived().into_iter().map(Event::Done);
    (1..=ids).flat_map(of).chain(nothing_there).collect()
}

/// What is asked is answered, from `by`.
fn answers(bench: &Bench, by: &TurnSource, answers: &[Answer]) -> Vec<Event> {
    let questions = bench.watch.questions();
    let answer = |question: Question| {
        answers.iter().map(move |answer| Event::Answer(by.clone(), question.clone(), *answer))
    };
    questions.into_iter().flat_map(answer).collect()
}

/// A client gives up on a call, the input lock comes free, or a tool is done, one that Eileen had
/// just stopped too.
fn the_rest(bench: &Bench) -> Vec<Event> {
    let watch = &bench.watch;
    let gives_up = watch.waiting().into_iter().map(Event::TakesBack);
    let lock = watch.lock_goes_to().into_iter().map(Event::LockComes);
    let done = watch.running().into_iter().chain(watch.stopped()).map(Event::Done);
    gives_up.chain(lock).chain(done).collect()
}

/// What was on its way when the machine was done with it: for the first `ids` calls, whether or
/// not there is still something to them.
fn late(ids: u64) -> Vec<Event> {
    let of = |n: u64| {
        let question = Question::Call { agent: CODEX, call: id(n), need: Need::Yes };
        [
            Event::Found(id(n), Want::Close(1).facts()),
            Event::Done(id(n)),
            Event::LockComes(id(n)),
            Event::TakesBack(id(n)),
            Event::Answer(TurnSource::Voice, question, Answer::Yes),
        ]
    };
    (1..=ids).flat_map(of).collect()
}

/// Someone asks to connect an agent, unless two keys are being made already.
fn connects(bench: &Bench, by: &[TurnSource], agent: Route) -> Vec<Event> {
    let by = by.iter().filter(|_| bench.keys.len() < 2);
    by.map(|by| Event::Connect(by.clone(), agent)).collect()
}

/// Keys are made, and a program comes with one, of now or of before, and goes.
fn programs(bench: &Bench) -> Vec<Event> {
    let watch = &bench.watch;
    let fresh = (1..=3).map(key).find(|key| {
        !watch.ended().contains(key) && watch.agents().all(|(_, its)| its != Some(*key))
    });
    let mut events: Vec<Event> = bench
        .keys
        .first()
        .zip(fresh)
        .into_iter()
        .map(|(agent, key)| Event::Key(*agent, key))
        .collect();
    for by in [Connection(1), Connection(2)] {
        if watch.connections().contains_key(&by) {
            events.push(Event::Leaves(by));
        } else {
            events.extend((1..=3).map(|n| Event::Joins(by, key(n))));
        }
    }
    events
}

/// The user, and programs that are not, stop agents and let them go on.
fn stops() -> Vec<Event> {
    vec![
        Event::Stop(TurnSource::Voice, None, Given::Spoken { named: false, over_audio: false }),
        Event::Stop(TurnSource::Voice, None, Given::Spoken { named: false, over_audio: true }),
        Event::Stop(TurnSource::Hotkey, None, Given::ShortMute),
        Event::Stop(TurnSource::Tray, None, Given::ByHand),
        Event::Stop(TurnSource::Hud, Some(CODEX), Given::ByHand),
        Event::Stop(TurnSource::Cli, None, Given::ByHand),
        Event::GoOn(TurnSource::Voice, None),
        Event::GoOn(TurnSource::Voice, Some(CODEX)),
        Event::GoOn(TurnSource::Cli, Some(CODEX)),
        Event::Restart,
    ]
}

/// One of `told` is heard of an agent that is being told to stop.
fn tells(bench: &Bench, told: &[Told]) -> Vec<Event> {
    let unheard = bench.watch.being_told().into_iter().filter(|(_, unheard)| *unheard);
    unheard.flat_map(|(by, _)| told.iter().map(move |told| Event::Told(by, *told))).collect()
}

/// What a search covered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explored {
    /// Distinct states reached.
    pub states: usize,
    /// Steps taken.
    pub steps: u64,
    /// What it reached.
    pub facts: BTreeSet<Fact>,
}

/// A shortest run that broke the invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counterexample {
    /// The scene.
    pub scene: &'static str,
    /// The steps, from the scene's beginning.
    pub steps: Vec<Step>,
    /// How it broke.
    pub violation: Violation,
}

impl fmt::Display for Counterexample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, after {:?}: {}", self.scene, self.steps, self.violation)
    }
}

impl std::error::Error for Counterexample {}

/// Takes a scene, with the machine altered by `fault`, through every state it can reach, breadth
/// first, and returns what it covered or a shortest run that broke invariant 18.
pub fn explore(scene: &Scene, fault: Fault) -> Result<Explored, Counterexample> {
    let mut bench = Bench::new(waits(scene.limits), scene.limits, now(scene.limits), fault);
    let mut steps = Vec::new();
    for event in (scene.before)() {
        let step = Step::On(event);
        steps.push(step.clone());
        if let Err(violation) = bench.apply(&step) {
            return Err(Counterexample { scene: scene.name, steps, violation });
        }
    }
    let mut search = Search::default();
    search.seen.insert(bench.key());
    search.queue.push_back((bench, None));
    while let Some((bench, at)) = search.queue.pop_front() {
        let due = bench.wakes() == Some(0);
        let time = if due { Step::On(Event::Tick) } else { Step::Pass(UNIT) };
        let events = (scene.next)(&bench).into_iter().map(Step::On);
        for step in std::iter::once(time).chain(events) {
            if let Err(violation) = search.step(&bench, at, &step) {
                let steps = search.steps_to(at, step);
                return Err(Counterexample { scene: scene.name, steps, violation });
            }
        }
    }
    Ok(Explored { states: search.seen.len(), steps: search.steps, facts: search.facts })
}

#[derive(Debug, Default)]
struct Search {
    seen: BTreeSet<u64>,
    /// How each state but the first was reached: from which one, and by which step.
    came: Vec<(Option<usize>, Step)>,
    /// The states still to go on from, with their place in `came`.
    queue: VecDeque<(Bench, Option<usize>)>,
    steps: u64,
    facts: BTreeSet<Fact>,
}

impl Search {
    /// Takes `step` from `bench`, which is state `from`, and queues where it leads if that is new.
    fn step(&mut self, bench: &Bench, from: Option<usize>, step: &Step) -> Result<(), Violation> {
        self.steps = self.steps.saturating_add(1);
        let mut next = bench.clone();
        let (_, reached) = next.apply(step)?;
        self.facts.extend(reached);
        if self.seen.insert(next.key()) {
            self.queue.push_back((next, Some(self.came.len())));
            self.came.push((from, step.clone()));
        }
        Ok(())
    }

    /// The steps to state `at`, and then `last`.
    fn steps_to(&self, mut at: Option<usize>, last: Step) -> Vec<Step> {
        let mut steps = vec![last];
        while let Some((from, step)) = at.and_then(|at| self.came.get(at)) {
            steps.push(step.clone());
            at = *from;
        }
        steps.reverse();
        steps
    }
}

/// The machine's waits, for these limits.
const fn waits(limits: Limits) -> Waits {
    const fn ns(ms: u64) -> u64 {
        ms.saturating_mul(NS_PER_MS)
    }
    Waits {
        answer: ns(limits.answer),
        question: ns(limits.question),
        keep: ns(limits.keep),
        run: ns(limits.run),
        idle: ns(limits.idle),
        at_work: ns(limits.at_work),
        tell: ns(limits.tell),
        unused: ns(limits.unused),
        silent: ns(limits.silent),
        noted: ns(limits.noted),
    }
}

/// The clock of a search. Nothing the machine remembers is older than its longest wait, and what
/// is moved back to zero is as old as can be.
fn now(limits: Limits) -> Now {
    let Limits { answer, question, keep, run, idle, at_work, unused, silent, noted, .. } = limits;
    let longest = answer.max(question).max(keep).max(run).max(idle).max(at_work);
    let lasts =
        [unused, silent.saturating_add(noted)].into_iter().filter(|ms| *ms != Limits::NEVER);
    let wall = lasts.max().unwrap_or(0);
    Now {
        mono: MonoTime(longest.saturating_mul(NS_PER_MS)),
        wall: WallTime(i64::try_from(wall.saturating_mul(1_000)).unwrap_or(i64::MAX)),
    }
}
