//! Seeded runs: agents with habits, all together, for years on end.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use eileen_contracts::ids::{CallId, ConnectorId, MonoTime, WallTime};
use eileen_contracts::jobs::{Route, Tier, TurnSource};
use eileen_core::guest::{Answer, Connection, Given, Guests, KeyDigest, Now, Told, Waits};
use eileen_stdx::rng::CoreRng;

use super::{Bench, Event, Fact, Fault, Step, Want, id, own_name, tools};
use crate::hash::TraceHash;
use crate::invariants::{GuestWatch, Limits, Violation};

/// The turns of a run: each passes some time or lets one thing happen.
pub const TURNS: u32 = 200_000;
/// The turns after which the habits are drawn anew.
const SPELL: u32 = 500;
/// How many things that may be over by then can still come up.
const LATE: usize = 12;
/// How many of the last calls the agents come back for.
const CALLED: usize = 12;
/// How many of its last steps a broken run shows.
const SHOWN: usize = 40;
/// The most steps it takes until nothing is left, once everybody has gone.
const HOMEWARD: u32 = 1_000;

/// What a run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seeded {
    /// The calls the agents made.
    pub calls: u64,
    /// The time that passed, ms.
    pub ms: u64,
    /// The hash of its steps, of what the machine asked for and of the state they led to.
    pub hash: u64,
    /// What it reached.
    pub facts: BTreeSet<Fact>,
}

/// A run that broke the invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    /// The turn it broke in, from 1. [`run_seed`] with as many turns breaks the same way.
    pub turn: u32,
    /// It broke after that turn, when everybody had gone.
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

/// Runs `seed` for `turns` turns with the machine altered by `fault`. Then everybody goes, and
/// nothing of them may be left but the table.
pub fn run_seed(seed: u64, turns: u32, fault: Fault) -> Result<Seeded, Broken> {
    let mut run = Run::new(seed, fault);
    for turn in 1..=turns {
        if turn % SPELL == 1 {
            run.habits = Habits::draw(&mut run.rng);
        }
        if let Some(step) = run.next() {
            run.take(step).map_err(|violation| run.broken(turn, false, violation))?;
        }
    }
    run.everybody_goes().map_err(|violation| run.broken(turns, true, violation))?;
    run.hash.record(&run.bench.key().to_le_bytes());
    let Run { calls, ms, hash, facts, .. } = run;
    Ok(Seeded { calls, ms, hash: hash.value(), facts })
}

/// What is likely in a spell: how much time passes, what the agents call for, and how often each
/// thing happens beside the others.
#[derive(Debug, Clone, Default)]
struct Habits {
    /// How many turns in a thousand pass time, and the most that passes in one, ms.
    passes: u32,
    pace: u64,
    wants: Vec<Want>,
    /// How many calls in a thousand are for something that the agent called for before.
    again: u32,
    /// How many answers in a thousand are a yes.
    yes: u32,
    calls: u32,
    /// How many calls in a thousand the core knows all about at once.
    at_once: u32,
    finds: u32,
    gives_up: u32,
    answers: u32,
    lock: u32,
    done: u32,
    stops: u32,
    goes_on: u32,
    told: u32,
    joins: u32,
    leaves: u32,
    connects: u32,
    disconnects: u32,
    restarts: u32,
    late: u32,
}

impl Habits {
    fn draw(rng: &mut CoreRng) -> Self {
        const HOUR: u64 = 3_600_000;
        let paces = [900, 900, 5_000, 5_000, 30_000, 30_000, 400_000, 4 * HOUR, 9 * 24 * HOUR];
        let pace = any(rng, &paces).unwrap_or(1);
        let wants = (0..rng.range(1, 6)).map(|_| want(rng)).collect();
        let mut one_of = |rates: [u32; 4]| any(rng, &rates).unwrap_or(0);
        Self {
            passes: one_of([100, 300, 500, 700]),
            pace,
            wants,
            again: one_of([0, 200, 600, 950]),
            yes: one_of([50, 500, 800, 1_000]),
            calls: one_of([20, 200, 500, 900]),
            at_once: one_of([0, 500, 900, 1_000]),
            finds: one_of([20, 200, 500, 900]),
            gives_up: one_of([0, 0, 20, 200]),
            answers: one_of([20, 100, 300, 900]),
            lock: one_of([20, 200, 500, 900]),
            done: one_of([2, 100, 400, 900]),
            stops: one_of([0, 2, 10, 60]),
            goes_on: one_of([2, 10, 60, 300]),
            told: one_of([0, 100, 400, 900]),
            joins: one_of([20, 100, 300, 600]),
            leaves: one_of([0, 2, 10, 60]),
            connects: one_of([5, 20, 50, 200]),
            disconnects: one_of([0, 0, 2, 20]),
            restarts: one_of([0, 0, 1, 5]),
            late: one_of([0, 5, 50, 200]),
        }
    }
}

fn want(rng: &mut CoreRng) -> Want {
    let n = u8::try_from(rng.below(4)).unwrap_or(0);
    let every: Vec<u8> = (0..).zip(tools()).map(|(n, _)| n).collect();
    let wants = [
        Want::NextTrack,
        Want::Page(n, Tier::Reversible),
        Want::Page(n, Tier::Reversible),
        Want::Page(n, Tier::Consequential),
        Want::PageAsLink(n),
        Want::Link(n),
        Want::Render,
        Want::Grade,
        Want::Focus,
        Want::Close(n),
        Want::Close(n),
        Want::Move(n, Tier::Reversible, true),
        Want::Move(n, Tier::Consequential, true),
        Want::Move(n, Tier::Consequential, false),
        Want::Tool(any(rng, &every).unwrap_or(0)),
        Want::Click,
        Want::Blocked,
    ];
    any(rng, &wants).unwrap_or(Want::NextTrack)
}

/// One of `choices`, if there are any.
fn any<T: Clone>(rng: &mut CoreRng, choices: &[T]) -> Option<T> {
    let at = rng.below(u64::try_from(choices.len()).unwrap_or(0));
    choices.get(usize::try_from(at).ok()?).cloned()
}

struct Run {
    rng: CoreRng,
    bench: Bench,
    habits: Habits,
    calls: u64,
    connections: u64,
    keys: u64,
    /// What was called for last, and by which agent.
    called: VecDeque<(Route, Want)>,
    /// What the calls that the core is finding out about are for.
    arrived: BTreeMap<CallId, Want>,
    /// What comes up once more, though it may be over by then.
    late: VecDeque<Event>,
    ms: u64,
    hash: TraceHash,
    last: VecDeque<Step>,
    facts: BTreeSet<Fact>,
}

/// One way in which something can happen next.
type Way = fn(&mut Run) -> Option<Event>;

impl Run {
    fn new(seed: u64, fault: Fault) -> Self {
        let now = Now { mono: MonoTime(0), wall: WallTime(1_798_000_000_000_000) };
        let mut bench = Bench::new(Waits::PLAN, Limits::PLAN, now, fault);
        bench.still = false;
        Self {
            rng: CoreRng::from_seed(seed),
            bench,
            habits: Habits::default(),
            calls: 0,
            connections: 0,
            keys: 0,
            called: VecDeque::new(),
            arrived: BTreeMap::new(),
            late: VecDeque::new(),
            ms: 0,
            hash: TraceHash::default(),
            last: VecDeque::new(),
            facts: BTreeSet::new(),
        }
    }

    fn take(&mut self, step: Step) -> Result<(), Violation> {
        if let Step::Pass(ms) = step {
            self.ms = self.ms.saturating_add(ms);
        }
        self.hash.record(format!("{step:?}").as_bytes());
        if self.last.len() >= SHOWN {
            self.last.pop_front();
        }
        let took = self.bench.apply(&step);
        self.last.push_back(step);
        let (acts, facts) = took?;
        self.hash.record(format!("{acts:?}").as_bytes());
        self.facts.extend(facts);
        Ok(())
    }

    fn broken(&self, turn: u32, at_the_end: bool, violation: Violation) -> Broken {
        Broken { turn, at_the_end, last: self.last.iter().cloned().collect(), violation }
    }

    /// The next step, if this turn brings one.
    fn next(&mut self) -> Option<Step> {
        if self.rng.chance(self.habits.passes, 1_000) {
            let ms = self.rng.range(1, self.habits.pace.saturating_add(1));
            // The timer runs late now and then.
            let late = self.rng.chance(1, 50);
            let due = self.bench.wakes().filter(|due| !late && *due <= ms);
            return Some(match due {
                Some(0) => Step::On(Event::Tick),
                Some(ms) => Step::Pass(ms),
                None => Step::Pass(ms),
            });
        }
        let habits = &self.habits;
        let making = if self.bench.keys.is_empty() { 0 } else { 300 };
        let ways: [(u32, Way); 17] = [
            (habits.calls, Self::calls),
            (habits.finds, Self::finds),
            (habits.gives_up, |run| {
                any(&mut run.rng, &run.bench.watch.waiting()).map(Event::TakesBack)
            }),
            (habits.answers, Self::answers),
            (habits.lock, |run| {
                run.bench.watch.lock_goes_to().first().copied().map(Event::LockComes)
            }),
            (habits.done, |run| {
                let watch = &run.bench.watch;
                any(&mut run.rng, &[watch.running(), watch.stopped()].concat()).map(Event::Done)
            }),
            (habits.stops, Self::stops),
            (habits.goes_on, |run| {
                let agent = run.agent().filter(|_| run.rng.chance(1, 2));
                Some(Event::GoOn(run.by(), agent))
            }),
            (habits.told, |run| {
                let told = run.bench.watch.being_told().into_iter();
                let unheard: Vec<Connection> =
                    told.filter_map(|(by, unheard)| unheard.then_some(by)).collect();
                let through = any(&mut run.rng, &unheard)?;
                let told = [Told::Stopped, Told::NotSeenToStop, Told::NotReached];
                Some(Event::Told(through, any(&mut run.rng, &told)?))
            }),
            (habits.joins, Self::joins),
            (habits.leaves, |run| run.connection().map(Event::Leaves)),
            (habits.connects, |run| Some(Event::Connect(run.by(), run.agent()?))),
            (habits.connects, |run| Some(Event::Raise(run.by(), run.agent()?))),
            (habits.connects, |run| Some(Event::OpensRow(run.by(), run.agent()?))),
            (habits.disconnects, |run| Some(Event::Disconnect(run.by(), run.agent()?))),
            (habits.restarts, |_| Some(Event::Restart)),
            (making, |run| {
                run.keys += 1;
                Some(Event::Key(any(&mut run.rng, &run.bench.keys)?, digest(run.keys)))
            }),
        ];
        let late = habits.late;
        let all = ways.iter().map(|(often, _)| u64::from(*often)).sum::<u64>() + u64::from(late);
        let mut at = self.rng.below(all);
        for (often, way) in ways {
            let often = u64::from(often);
            if at < often {
                return way(self).map(Step::On);
            }
            at -= often;
        }
        any(&mut self.rng, self.late.make_contiguous()).map(Step::On)
    }

    /// Who gives a command: mostly the user, one way or the other.
    fn by(&mut self) -> TurnSource {
        let connector =
            |name| ConnectorId::new(name).map_or(TurnSource::Cli, TurnSource::Connector);
        let user = [
            TurnSource::Voice,
            TurnSource::Typed,
            TurnSource::Hud,
            TurnSource::Hotkey,
            TurnSource::Tray,
            connector("phone"),
            connector("phone.main"),
        ];
        let others = [
            TurnSource::Cli,
            TurnSource::ClaudeSession,
            TurnSource::JobEvent,
            TurnSource::Scenario,
            TurnSource::FirstRun,
            connector("home"),
            connector("phonebook"),
        ];
        let sources = if self.rng.chance(3, 4) { user } else { others };
        any(&mut self.rng, &sources).unwrap_or(TurnSource::Cli)
    }

    /// Who answers a question: nearly always the user, in a way that counts.
    fn answerer(&mut self) -> TurnSource {
        if self.rng.chance(1, 20) {
            return self.by();
        }
        let sources = [TurnSource::Voice, TurnSource::Hud, TurnSource::Hotkey];
        any(&mut self.rng, &sources).unwrap_or(TurnSource::Voice)
    }

    /// Any agent there could be: one more than Eileen takes, and one of its own name.
    fn agent(&mut self) -> Option<Route> {
        if self.rng.chance(1, 20) {
            return own_name();
        }
        any(&mut self.rng, &Route::KNOWN)
    }

    fn connection(&mut self) -> Option<Connection> {
        let open: Vec<Connection> = self.bench.watch.connections().keys().copied().collect();
        any(&mut self.rng, &open)
    }

    fn calls(&mut self) -> Option<Event> {
        // A call can cross with the end of its connection.
        let crossed = self.rng.chance(1, 100).then_some(Connection(self.connections));
        let by = crossed.or_else(|| self.connection())?;
        let want = self.again(by).or_else(|| any(&mut self.rng, &self.habits.wants))?;
        let want = self.by_now(want);
        let agent = self.bench.watch.connections().get(&by).copied();
        self.called.extend(agent.map(|agent| (agent, want)));
        let past = self.called.len().saturating_sub(CALLED);
        self.called.drain(..past);
        self.calls += 1;
        let id = id(self.calls);
        self.comes_late([Event::Done(id), Event::LockComes(id), Event::TakesBack(id)]);
        let at_once = self.rng.chance(self.habits.at_once, 1_000);
        if !at_once {
            self.arrived.insert(id, want);
        }
        want.call(id, by, at_once)
    }

    /// The agent behind this connection comes back for something it called for before.
    fn again(&mut self, by: Connection) -> Option<Want> {
        let agent = self.bench.watch.connections().get(&by).copied()?;
        let its = self.called.iter().filter(|(of, _)| *of == agent);
        let its: Vec<Want> = its.map(|(_, want)| *want).collect();
        any(&mut self.rng, &its).filter(|_| self.rng.chance(self.habits.again, 1_000))
    }

    /// What a call for `want` is about by now: another window or app can have come to the front
    /// since, or something else happens there.
    fn by_now(&mut self, want: Want) -> Want {
        if !self.rng.chance(1, 4) {
            return want;
        }
        let tier = any(&mut self.rng, &[Tier::Reversible, Tier::Consequential]);
        let tier = tier.unwrap_or(Tier::Reversible);
        match want {
            Want::Close(window) => Want::Close(window ^ 1),
            Want::Move(app, tier, input) if self.rng.chance(1, 3) => {
                Want::Move(app ^ 1, tier, input)
            }
            Want::Move(app, ..) => Want::Move(app, tier, self.rng.chance(1, 2)),
            Want::Page(site, _) => Want::Page(site, tier),
            Want::NextTrack
            | Want::PageAsLink(_)
            | Want::Link(_)
            | Want::Render
            | Want::Grade
            | Want::Focus
            | Want::Tool(_)
            | Want::Click
            | Want::Blocked => want,
        }
    }

    /// The core finds out what a call is about, or that there is nothing for it to act on.
    fn finds(&mut self) -> Option<Event> {
        let calls = self.bench.watch.arrived();
        self.arrived.retain(|call, _| calls.contains(call));
        let call = any(&mut self.rng, &calls)?;
        let want = self.arrived.get(&call).copied()?;
        let found = Event::Found(call, self.by_now(want).facts());
        self.comes_late([found.clone()]);
        Some(if self.rng.chance(1, 10) { Event::Done(call) } else { found })
    }

    fn answers(&mut self) -> Option<Event> {
        let question = any(&mut self.rng, &self.bench.watch.questions())?;
        let yes = [Answer::Yes, Answer::Yes, Answer::FromNowOn, Answer::EverySite];
        let yes = any(&mut self.rng, &yes).filter(|_| self.rng.chance(self.habits.yes, 1_000));
        let by = self.answerer();
        self.comes_late([Event::Answer(by.clone(), question.clone(), Answer::Yes)]);
        Some(Event::Answer(by, question, yes.unwrap_or(Answer::No)))
    }

    fn stops(&mut self) -> Option<Event> {
        let named = self.rng.chance(1, 2);
        let over_audio = self.rng.chance(1, 2);
        let given = [Given::ByHand, Given::ShortMute, Given::Spoken { named, over_audio }];
        let agent = self.agent().filter(|_| self.rng.chance(1, 3));
        let through = Connection(self.connections);
        self.comes_late([Event::Told(through, Told::Stopped)]);
        Some(Event::Stop(self.by(), agent, any(&mut self.rng, &given)?))
    }

    fn joins(&mut self) -> Option<Event> {
        let watch = &self.bench.watch;
        let mut keys: Vec<KeyDigest> = watch.agents().filter_map(|(_, key)| key).collect();
        if self.rng.chance(1, 20) {
            keys = watch.ended().to_vec();
            keys.push(digest(0));
        }
        let key = any(&mut self.rng, &keys)?;
        self.connections += 1;
        let connection = Connection(self.connections);
        self.comes_late([Event::Leaves(connection)]);
        Some(Event::Joins(connection, key))
    }

    /// These come up again, if nothing pushes them out first.
    fn comes_late(&mut self, events: impl IntoIterator<Item = Event>) {
        self.late.extend(events);
        let past = self.late.len().saturating_sub(LATE);
        self.late.drain(..past);
    }

    /// Every program goes and nobody does anything more. All that was open ends by itself, and in
    /// the end the machine holds nothing but its table.
    fn everybody_goes(&mut self) -> Result<(), Violation> {
        while let Some(connection) = self.connection() {
            self.take(Step::On(Event::Leaves(connection)))?;
        }
        for _ in 0..HOMEWARD {
            match self.bench.wakes() {
                Some(0) => self.take(Step::On(Event::Tick))?,
                Some(ms) => self.take(Step::Pass(ms))?,
                None => break,
            }
        }
        let Bench { guests, waits, now, .. } = &self.bench;
        let table = guests.table().clone();
        let over = table.agents.values().all(|agent| !agent.job_open);
        if over && *guests == Guests::restore(table, *waits, now.mono) {
            return Ok(());
        }
        Err(GuestWatch::left_over(guests))
    }
}

/// The digest of the `n`th key.
fn digest(n: u64) -> KeyDigest {
    let mut digest = [0; 32];
    for (byte, of) in digest.iter_mut().zip(n.to_be_bytes()) {
        *byte = of;
    }
    KeyDigest(digest)
}
