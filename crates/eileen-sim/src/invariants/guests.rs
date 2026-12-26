//! Invariant 18 of section 4.7: outside agents (section 2.19) do what the user let them and no
//! more, hear of every call in time and in truth, and are stopped in the step of the user's stop.
//!
//! [`GuestWatch`] is told all that happens to the agents, as the machine is, and keeps its own
//! account of it: what the user allowed, what each agent asked for and how far that is. Every act
//! of the machine is held against that account. Most acts are owed: an event calls for them, they
//! have to come in its step, in an order that makes sense to whoever carries them out, and no
//! other may. What starts something for an agent is judged by what acceptance 1 of section 6.17
//! asks for, one line for each.

use std::collections::BTreeMap;

use eileen_contracts::ids::CallId;
use eileen_contracts::jobs::{Route, Tier, TurnSource};
use eileen_core::guest::{
    Act, Answer, Call, Closed, Connection, Facts, Given, Guests, KeyDigest, NotAsked, NotJoined,
    Now, Question, Refusal, Reply, Table,
};

use super::Violation;
use crate::guest::{Event, OWN_NAME, Outcome};

mod seats;
mod tellings;
mod view;
mod wishes;

use seats::{Seat, Sign};
use tellings::{Telling, tells};
use wishes::{Stage, Waiting, Wish};

const NUMBER: u8 = 18;
const NAME: &str = "guests_do_what_the_user_let_them";

/// The most agents, connections and things asked for by one agent at a time.
const AGENTS: usize = 4;
const CONNECTIONS: usize = 8;
const WISHES: usize = 8;
/// The ended keys that are remembered.
const ENDED: usize = 16;

/// How long things last at most, ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Limits {
    /// A call without an answer.
    pub answer: u64,
    /// A question.
    pub question: u64,
    /// A yes, a no or a result that no call came for.
    pub keep: u64,
    /// What an agent started.
    pub run: u64,
    /// A job with nothing open, after the agent's last call.
    pub idle: u64,
    /// The time after a call in which an agent is at work.
    pub at_work: u64,
    /// A stop without word of what came of it.
    pub tell: u64,
    /// A key that no program brought.
    pub unused: u64,
    /// A key with which nothing more is called.
    pub silent: u64,
    /// The time in which a call does not have to be written down because another was.
    pub noted: u64,
}

impl Limits {
    /// Section 2.19's.
    pub(crate) const PLAN: Self = Self {
        answer: 45_000,
        question: 30 * 60_000,
        keep: 5 * 60_000,
        run: 10 * 60_000,
        idle: 10 * 60_000,
        at_work: 60_000,
        tell: 5_000,
        unused: 24 * 3_600_000,
        silent: 90 * 24 * 3_600_000,
        noted: 24 * 3_600_000,
    };
    /// Longer than any run: what lasts this long at most is not counted.
    pub(crate) const NEVER: u64 = u64::MAX;
}

/// What still has to come out of a step, with the agent that each act is about, in an order in
/// which it can.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
struct Owed(Vec<(Option<Route>, Act)>);

impl Owed {
    fn add(&mut self, agent: impl Into<Option<Route>>, acts: impl IntoIterator<Item = Act>) {
        let agent = agent.into();
        self.0.extend(acts.into_iter().map(|act| (agent, act)));
    }

    /// Takes `act` off, if it was owed. Whether it was.
    fn take(&mut self, act: &Act) -> Result<bool, Violation> {
        let Some(at) = self.0.iter().position(|(_, owed)| owed == act) else { return Ok(false) };
        let (agent, _) = self.0.remove(at);
        self.can_come(act, agent, at)?;
        Ok(true)
    }

    /// Whether nothing that has to come before `act` is missing. That can only be among the first
    /// `earlier` acts and about the same `agent`.
    fn can_come(&self, act: &Act, agent: Option<Route>, earlier: usize) -> Result<(), Violation> {
        let mut earlier = self.0.iter().take(earlier).filter(|(of, _)| *of == agent);
        let missing = earlier.find(|(_, first)| comes_first(first, act));
        missing.map_or(Ok(()), |(_, first)| broken(format!("{act:?} came before {first:?}")))
    }
}

/// Whether `first` has to be carried out before `then`, if both are about one agent.
fn comes_first(first: &Act, then: &Act) -> bool {
    let ends_a_call = matches!(
        first,
        Act::Answer(..) | Act::Cancel(_) | Act::Unlock(_) | Act::Withdraw(Question::Call { .. })
    );
    match then {
        // The lock is given back when nothing uses it any more.
        Act::Unlock(id) => *first == Act::Cancel(*id),
        // One job at a time, open for all that is about its calls.
        Act::JobOpened(_) => matches!(first, Act::JobEnded(_)),
        Act::Answer(..) | Act::LookUp(_) | Act::Lock(_) | Act::Run(_) => {
            matches!(first, Act::JobOpened(_))
        }
        Act::JobEnded(_) => ends_a_call || matches!(first, Act::Forget(_)),
        // Through a closed connection nobody hears an answer, and an agent is told to stop when
        // nothing that Eileen does for it goes on.
        Act::Close(_) | Act::Tell(_) => ends_a_call,
        // One question of a kind is up at a time.
        Act::Ask(Question::Call { .. }) => ends_a_call || matches!(first, Act::JobOpened(_)),
        Act::Ask(_) => matches!(first, Act::Withdraw(_)),
        Act::Withdraw(_)
        | Act::MakeKey(_)
        | Act::FirstCall(..)
        | Act::ToolsChanged(_)
        | Act::Cancel(_)
        | Act::Forget(_)
        | Act::CameOf { .. } => false,
    }
}

/// The account of all that happened to the outside agents.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct GuestWatch {
    limits: Limits,
    seats: BTreeMap<Route, Seat>,
    /// No program may ask to connect an agent.
    barred: bool,
    /// The keys that ended, the newest last.
    ended: Vec<KeyDigest>,
    /// The open question about an agent itself, with its age.
    asking: Option<(Question, u64)>,
    connections: BTreeMap<Connection, Route>,
    /// What the agents asked for, the oldest first.
    wishes: Vec<Wish>,
    /// The open jobs, with the time since the agent's last call.
    jobs: BTreeMap<Route, u64>,
    tellings: Vec<Telling>,
    owed: Owed,
}

/// What happens.
impl GuestWatch {
    /// No agent is connected.
    #[must_use]
    pub(crate) const fn new(limits: Limits) -> Self {
        Self {
            limits,
            seats: BTreeMap::new(),
            barred: false,
            ended: Vec::new(),
            asking: None,
            connections: BTreeMap::new(),
            wishes: Vec::new(),
            jobs: BTreeMap::new(),
            tellings: Vec::new(),
            owed: Owed(Vec::new()),
        }
    }

    /// `ms` pass. Nothing is counted past its limit, so what is long over is one state.
    pub(crate) fn pass(&mut self, ms: u64) {
        let limits = self.limits;
        let older = |age: &mut u64, limit: u64| {
            if limit != Limits::NEVER {
                *age = age.saturating_add(ms).min(limit);
            }
        };
        for seat in self.seats.values_mut() {
            let lapses = seat.lapses(&limits);
            older(&mut seat.age, lapses);
        }
        if let Some((_, age)) = &mut self.asking {
            older(age, limits.question);
        }
        for wish in &mut self.wishes {
            wish.pass(&limits, older);
        }
        for age in self.jobs.values_mut() {
            older(age, limits.idle.max(limits.at_work));
        }
        for telling in &mut self.tellings {
            older(&mut telling.age, limits.tell);
        }
    }

    /// This happens, and the machine says so to it at once. What is due comes first, as if its
    /// timer had run in time.
    pub(crate) fn event(&mut self, event: &Event, says: Outcome) -> Result<(), Violation> {
        if matches!(event, Event::Restart) {
            self.asking = None;
            self.connections.clear();
            self.wishes.clear();
            self.tellings.clear();
            // An agent whose job was open is at work, for all that Eileen knows.
            self.jobs.values_mut().for_each(|age| *age = 0);
            return Ok(());
        }
        // But what is done is done, however late that is heard.
        if !matches!(event, Event::Done(_)) {
            self.due();
        }
        let due = self.hears(event);
        self.due();
        if says != due {
            return broken(format!("{event:?} came to {says:?}, and not to {due:?}"));
        }
        Ok(())
    }

    fn hears(&mut self, event: &Event) -> Outcome {
        match event {
            Event::Connect(by, agent) => return Outcome::Asked(self.connect(by, *agent)),
            Event::Raise(by, agent) if the_user(by) => return Outcome::Asked(self.raise(*agent)),
            Event::Answer(by, question, answer) if can_approve(by) => {
                self.answer(question, *answer);
            }
            Event::Key(agent, key) => self.key(*agent, *key),
            Event::Disconnect(by, agent) => {
                // The question to connect it anew would not say that the user had stopped it, so a
                // program that ended it cannot raise that.
                let stopped = self.seats.get(agent).is_some_and(|seat| seat.stopped.is_some());
                self.barred |= stopped && !the_user(by);
                self.end(*agent);
            }
            Event::OpensRow(by, agent) if the_user(by) => {
                if let Some(seat) = self.seats.get_mut(agent) {
                    seat.noes = 0;
                }
            }
            Event::Joins(connection, key) => return Outcome::Joined(self.joins(*connection, key)),
            Event::Leaves(connection) => {
                self.connections.remove(connection);
                self.gone(|call| call.connection == *connection);
            }
            Event::Calls(call, _) => self.calls(call),
            Event::Found(id, facts) => self.found(*id, facts),
            Event::TakesBack(id) => self.gone(|call| call.id == *id),
            Event::LockComes(id) => {
                let queued = self.wishes.iter_mut().filter(|wish| wish.waits_as(*id));
                queued.for_each(Wish::gets_the_lock);
            }
            Event::Done(id) => {
                let Self { wishes, owed, .. } = self;
                if wishes.iter().any(|wish| wish.is_done_as(*id)) {
                    wishes.retain_mut(|wish| !wish.is_done_as(*id) || wish.done(*id, owed));
                } else {
                    owed.add(None, [Act::Forget(*id)]);
                }
            }
            Event::Stop(by, agent, given) if the_user(by) => self.stop(*agent, *given),
            Event::Told(connection, told) => {
                self.tellings.iter_mut().for_each(|telling| telling.heard(*connection, *told));
            }
            Event::GoOn(by, agent) if the_user(by) => {
                for (name, seat) in &mut self.seats {
                    let plain = seat.stopped == Some(Closed::UntilContinue);
                    if agent.map_or(plain, |agent| agent == *name) {
                        seat.stopped = None;
                    }
                }
            }
            // The first five change nothing when it is not the user, or not in a way that counts.
            Event::Answer(..)
            | Event::Raise(..)
            | Event::OpensRow(..)
            | Event::Stop(..)
            | Event::GoOn(..)
            | Event::Restart
            | Event::Tick => {}
        }
        Outcome::Nothing
    }

    /// Ends what has lasted as long as it may.
    fn due(&mut self) {
        let limits = self.limits;
        self.no_yes_to(|_, age| age >= limits.question);
        let Self { wishes, seats, owed, tellings, connections, .. } = self;
        wishes.retain_mut(|wish| {
            if let (true, Some(seat)) = (wish.unanswered(&limits), seats.get_mut(&wish.agent)) {
                seat.no();
            }
            wish.due(&limits, owed)
        });
        // By now no call is left that Eileen took too long to find out about.
        let lapsed = wishes.iter().map(|wish| wish.is_kept_for(wishes, &limits) == Some(0));
        let mut lapsed = lapsed.collect::<Vec<bool>>().into_iter();
        wishes.retain(|wish| {
            let lapsed = lapsed.next() == Some(true);
            owed.add(wish.agent, wish.forgets().filter(|_| lapsed));
            !lapsed
        });
        tellings.retain(|telling| {
            let agent = &telling.agent;
            let stopped = seats.get(agent).is_some_and(|seat| seat.stopped.is_some());
            let held = stopped && connections.values().any(|of| of == agent);
            let over = telling.waiting.is_empty() || telling.age >= limits.tell;
            owed.add(*agent, over.then(|| telling.came_of(held)));
            !over
        });
        self.jobs.retain(|agent, age| {
            let idle = *age >= limits.idle && !wishes.iter().any(|wish| wish.agent == *agent);
            owed.add(*agent, idle.then_some(Act::JobEnded(*agent)));
            !idle
        });
    }

    /// The open question about an agent itself, if it is `over`, gets no yes any more.
    fn no_yes_to(&mut self, over: impl Fn(&Question, u64) -> bool) {
        let Some((question, _)) = self.asking.take_if(|(open, age)| over(open, *age)) else {
            return;
        };
        self.barred |= matches!(question, Question::Connect { .. });
        self.owed.add(None, [Act::Withdraw(question)]);
    }

    fn connect(&mut self, by: &TurnSource, agent: Route) -> Result<(), NotAsked> {
        let program = !the_user(by);
        if agent.as_str().eq_ignore_ascii_case(OWN_NAME) {
            return Err(NotAsked::OwnName);
        }
        let seat = self.seats.get(&agent);
        if self.seats.len() >= AGENTS && seat.is_none() {
            return Err(NotAsked::Full);
        }
        if program && self.barred {
            return Err(NotAsked::Barred);
        }
        if program && self.asking.is_some() {
            return Err(NotAsked::Open);
        }
        let stopped = seat.is_some_and(|seat| seat.stopped.is_some());
        self.ask(Question::Connect { agent, program, stopped });
        Ok(())
    }

    fn raise(&mut self, agent: Route) -> Result<(), NotAsked> {
        let seat = self.seats.get(&agent).ok_or(NotAsked::NoAgent)?;
        if seat.raised {
            return Err(NotAsked::Raised);
        }
        self.ask(Question::Raise { agent });
        Ok(())
    }

    /// The user is asked about an agent itself, and about nothing else of the kind.
    fn ask(&mut self, question: Question) {
        let before = self.asking.replace((question.clone(), 0));
        self.owed.add(None, before.map(|(question, _)| Act::Withdraw(question)));
        self.owed.add(None, [Act::Ask(question)]);
    }

    fn answer(&mut self, question: &Question, answer: Answer) {
        if let Question::Call { agent, need, .. } = question {
            let open = |wish: &Wish| wish.question().as_ref() == Some(question);
            let Self { wishes, seats, owed, .. } = self;
            let Some(at) = wishes.iter().position(open) else { return };
            let (Some(seat), Some(wish)) = (seats.get_mut(agent), wishes.get_mut(at)) else {
                return;
            };
            let left = if answer == Answer::No {
                seat.no();
                wish.over(Reply::Refused(Refusal::Denied), owed)
            } else {
                wish.allowed(seat.yes(need, answer))
            };
            if !left {
                wishes.remove(at);
            }
            return;
        }
        if self.asking.take_if(|(open, _)| open == question).is_none() {
            return;
        }
        match question {
            Question::Connect { .. } if answer == Answer::No => self.barred = true,
            Question::Connect { agent, program, .. } => {
                self.end(*agent);
                self.seats.insert(*agent, Seat::new());
                self.barred &= *program;
                self.owed.add(*agent, [Act::MakeKey(*agent)]);
            }
            Question::Raise { agent } => {
                if let Some(seat) = self.seats.get_mut(agent).filter(|_| answer != Answer::No) {
                    seat.raised = true;
                    self.owed.add(*agent, [Act::ToolsChanged(*agent)]);
                }
            }
            Question::Call { .. } => {}
        }
    }

    fn key(&mut self, agent: Route, key: KeyDigest) {
        let Some(seat) = self.seats.get_mut(&agent) else { return self.retire(key) };
        if let Some(before) = seat.key.replace(key) {
            self.retire(before);
            self.cut(agent, Refusal::Ended);
            self.shut(agent);
        }
    }

    /// A key has ended.
    fn retire(&mut self, key: KeyDigest) {
        self.ended.push(key);
        let past = self.ended.len().saturating_sub(ENDED);
        self.ended.drain(..past);
    }

    /// An agent is no longer connected, and nothing of it is left.
    fn end(&mut self, agent: Route) {
        let Some(seat) = self.seats.remove(&agent) else { return };
        if let Some(key) = seat.key {
            self.retire(key);
        }
        self.cut(agent, Refusal::Ended);
        self.shut(agent);
        let raise = Question::Raise { agent };
        let raising = self.asking.take_if(|(question, _)| *question == raise);
        self.owed.add(None, raising.map(|(question, _)| Act::Withdraw(question)));
        let Self { wishes, owed, .. } = self;
        wishes.retain(|wish| {
            if wish.agent == agent {
                owed.add(agent, wish.forgets());
            }
            wish.agent != agent
        });
        let job = self.jobs.remove(&agent);
        self.owed.add(agent, job.map(|_| Act::JobEnded(agent)));
    }

    /// Nothing that an agent asked for goes on or waits.
    fn cut(&mut self, agent: Route, why: Refusal) {
        let Self { wishes, owed, .. } = self;
        wishes.retain_mut(|wish| wish.agent != agent || wish.cut(why, owed));
    }

    /// The connections of an agent are closed: the key they came with has ended.
    fn shut(&mut self, agent: Route) {
        let Self { connections, owed, .. } = self;
        connections.retain(|connection, of| {
            owed.add(agent, (*of == agent).then_some(Act::Close(*connection)));
            *of != agent
        });
    }

    fn joins(&mut self, connection: Connection, key: &KeyDigest) -> Result<Route, NotJoined> {
        let mut seats = self.seats.iter_mut();
        let Some((agent, seat)) = seats.find(|(_, seat)| seat.key.as_ref() == Some(key)) else {
            let ended = self.ended.contains(key);
            return Err(if ended { NotJoined::Ended } else { NotJoined::Unknown });
        };
        if seat.age >= seat.lapses(&self.limits) {
            return Err(NotJoined::Ended);
        }
        if self.connections.len() >= CONNECTIONS {
            return Err(NotJoined::Full);
        }
        if seat.sign == Sign::Connected {
            seat.sign = Sign::Joined;
        }
        self.connections.insert(connection, *agent);
        Ok(*agent)
    }

    /// The clients of these calls wait for them no more.
    fn gone(&mut self, gone: impl Fn(&Waiting) -> bool) {
        let Self { wishes, owed, limits, .. } = self;
        wishes.retain_mut(|wish| !wish.call.as_ref().is_some_and(&gone) || wish.left(limits, owed));
    }

    /// A call came. It is refused now, or Eileen finds out what it is about.
    fn calls(&mut self, call: &Call) {
        let refused = |why| [Act::Answer(call.id, Reply::Refused(why))];
        let agent = self.connections.get(&call.connection).copied();
        let seat = agent.and_then(|agent| self.seats.get_mut(&agent));
        let (Some(agent), Some(seat)) = (agent, seat) else {
            return self.owed.add(None, refused(Refusal::Ended));
        };
        let Self { wishes, owed, jobs, limits, .. } = self;
        let first = seat.called(limits);
        owed.add(agent, first.then_some(Act::FirstCall(agent, call.connection)));
        // Whatever comes of the call, the agent is at work, and a stop has to reach it.
        let new = jobs.insert(agent, 0).is_none();
        owed.add(agent, new.then_some(Act::JobOpened(agent)));
        if let Some(why) = seat.refuses(&call.request) {
            return owed.add(agent, refused(why));
        }
        let new = Wish::new(agent, call);
        let looked_into = wishes.iter().filter(|wish| wish.agent == agent && wish.has_arrived());
        let too_many = looked_into.count() >= WISHES;
        // Whoever comes for something again takes no new place.
        if too_many || (takes_a_place(wishes, &new) && places(wishes, agent) >= WISHES) {
            return owed.add(agent, refused(Refusal::Full));
        }
        let asked = wishes.iter_mut().filter(|wish| wish.is_like(&new));
        asked.filter(|wish| wish.question().is_some()).for_each(|wish| wish.made_again(owed));
        owed.add(agent, [Act::LookUp(call.id)]);
        wishes.push(new);
    }

    /// Eileen found out what a call is about.
    fn found(&mut self, id: CallId, facts: &Facts) {
        let Self { wishes, owed, .. } = self;
        let its = |wish: &Wish| wish.has_arrived() && wish.waits_as(id);
        let Some(at) = wishes.iter().position(its) else { return };
        let mut new = wishes.remove(at);
        let made_again =
            wishes.iter().skip(at).any(|wish| wish.has_arrived() && wish.is_like(&new));
        let agent = new.agent;
        let Some(seat) = self.seats.get_mut(&agent) else { return };
        new.need = seat.needs(facts);
        new.facts = Some(facts.clone());
        new.stage = Stage::New;
        for wish in wishes.extract_if(.., |wish| wish.is_outdated_by(&new)) {
            // The agent took it down itself, and the user said yes to nothing.
            if let Some(question) = wish.question() {
                owed.add(agent, [Act::Withdraw(question)]);
                seat.no();
            }
        }
        let asking = wishes.iter().any(|wish| wish.agent == agent && wish.question().is_some());
        let goes_on = wishes.iter().position(|wish| wish.is_for(&new));
        let why = if facts.tier == Tier::Blocked {
            Some(Refusal::Never)
        } else if goes_on.is_some() {
            None
        } else if places(wishes, agent) >= WISHES {
            Some(Refusal::Full)
        } else if new.need.is_some() && asking {
            Some(Refusal::Asking)
        } else if new.need.is_some() && seat.asked_enough() {
            Some(Refusal::AskedEnough)
        } else {
            None
        };
        if let Some(why) = why {
            new.over(Reply::Refused(why), owed);
            return;
        }
        // The user is asked once for all calls like it, and the last to come hears what they say.
        let its = goes_on.and_then(|at| wishes.get(at));
        if its.map_or_else(|| new.need.is_some(), Wish::is_the_users) {
            if made_again {
                return new.made_again(owed);
            }
            let before = |wish: &mut Wish| wish.has_arrived() && wish.is_like(&new);
            wishes.extract_if(.., before).for_each(|mut wish| wish.made_again(owed));
        }
        let mut new = Some(new);
        wishes.retain_mut(|wish| {
            new.take_if(|new| wish.is_for(new)).is_none_or(|new| wish.is_waited_for_by(new, owed))
        });
        wishes.extend(new);
    }

    fn stop(&mut self, named: Option<Route>, given: Given) {
        let open = self.jobs.keys().copied().collect();
        let reached: Vec<Route> = named.map_or(open, |agent| vec![agent]);
        // A yes that came after the stop would undo it, and the question says nothing of it.
        self.no_yes_to(|question, _| match question {
            Question::Connect { agent, .. } | Question::Raise { agent } => reached.contains(agent),
            Question::Call { .. } => false,
        });
        for agent in reached {
            let running = |wish: &Wish| wish.agent == agent && wish.runs();
            let lately = self.jobs.get(&agent).is_some_and(|age| *age <= self.limits.at_work);
            let at_work = lately || self.wishes.iter().any(running);
            let Some(seat) = self.seats.get_mut(&agent) else { continue };
            let closes = seat.stopped.is_none();
            // Only the agent's name undoes a stop that named it, whichever came first.
            if named.is_some() {
                seat.stopped = Some(Closed::UntilNamed);
            } else if closes {
                seat.stopped = Some(Closed::UntilContinue);
            }
            self.cut(agent, Refusal::Stopped);
            if named.is_some() || (tells(given) && at_work) {
                self.tell(agent, named.is_some(), closes);
            }
        }
    }

    /// An agent is told to stop. This stop may be the one that `closes` the tools to it.
    fn tell(&mut self, agent: Route, named: bool, closes: bool) {
        let Self { tellings, connections, owed, .. } = self;
        let under_way = tellings.iter().position(|telling| telling.agent == agent);
        let at = under_way.unwrap_or(tellings.len());
        if under_way.is_none() {
            tellings.push(Telling::new(agent));
        }
        let Some(telling) = tellings.get_mut(at) else { return };
        telling.named |= named;
        telling.news |= closes;
        let its = connections.iter().filter(|(_, of)| **of == agent);
        owed.add(agent, telling.through(its.map(|(connection, _)| *connection)));
    }
}

/// What comes of it.
impl GuestWatch {
    /// This act came out.
    pub(crate) fn act(&mut self, act: &Act) -> Result<(), Violation> {
        if self.owed.take(act)? {
            return Ok(());
        }
        match act {
            Act::Ask(question @ Question::Call { agent, call, need }) => {
                self.owed.can_come(act, Some(*agent), usize::MAX)?;
                let about = |wish: &&mut Wish| wish.waits_as(*call) && wish.agent == *agent;
                let wish = self.wishes.iter_mut().find(about);
                let wish = wish.filter(|wish| wish.stage == Stage::New);
                let Some(wish) = wish.filter(|wish| wish.need.as_ref() == Some(need)) else {
                    return broken(format!("{question:?} is about no call that needs it"));
                };
                wish.stage = Stage::Card { raised: *call, age: 0 };
                Ok(())
            }
            Act::Lock(id) => self.starts(act, *id, true),
            Act::Run(id) => self.starts(act, *id, false),
            Act::Ask(_)
            | Act::Withdraw(_)
            | Act::MakeKey(_)
            | Act::FirstCall(..)
            | Act::ToolsChanged(_)
            | Act::Close(_)
            | Act::JobOpened(_)
            | Act::JobEnded(_)
            | Act::LookUp(_)
            | Act::Unlock(_)
            | Act::Cancel(_)
            | Act::Answer(..)
            | Act::Forget(_)
            | Act::Tell(_)
            | Act::CameOf { .. } => broken(format!("nothing calls for {act:?}")),
        }
    }

    /// Something starts for an agent, or queues for the input lock so that it can.
    fn starts(&mut self, act: &Act, id: CallId, queues: bool) -> Result<(), Violation> {
        let Some(wish) = self.wishes.iter_mut().find(|wish| wish.waits_as(id)) else {
            return broken(format!("{id} started, and no such call waits"));
        };
        let Some(seat) = self.seats.get(&wish.agent) else {
            return broken(format!("{id} started, and its agent is not connected"));
        };
        if let Some(why) = seat.refuses(&wish.request) {
            return broken(format!("{id} started, which is refused: {why}"));
        }
        self.owed.can_come(act, Some(wish.agent), usize::MAX)?;
        let (yes, got) = match wish.stage {
            Stage::New if wish.need.is_none() => (None, false),
            Stage::Yes { age } => (age, false),
            Stage::Queued { yes, got } => (yes, got),
            Stage::Arrived
            | Stage::New
            | Stage::Card { .. }
            | Stage::Runs { .. }
            | Stage::Over { .. } => {
                return broken(format!("{id} started at {:?}", wish.stage));
            }
        };
        if (wish.takes_the_input() && !got) != queues {
            return broken(format!("{id} started without the input lock, or queued for nothing"));
        }
        wish.stage =
            if queues { Stage::Queued { yes, got: false } } else { Stage::Runs { id, age: 0 } };
        Ok(())
    }

    /// The step is over. The machine keeps `table`, and says that it has something to do in
    /// `wakes` ms.
    pub(crate) fn settled(
        &self,
        table: &Table,
        now: Now,
        wakes: Option<u64>,
    ) -> Result<(), Violation> {
        if let Some((_, act)) = self.owed.0.first() {
            return broken(format!("{act:?} did not come"));
        }
        if let Some(wish) = self.wishes.iter().find(|wish| wish.is_stuck()) {
            return broken(format!("nothing came of {wish:?}"));
        }
        let Self { seats, jobs, barred, ended, limits, .. } = self;
        let kept = |(name, seat): (&Route, &Seat)| {
            let agent = table.agents.get(name);
            agent.is_some_and(|agent| seat.is(agent, jobs.contains_key(name), limits, now.wall))
        };
        let same = seats.len() == table.agents.len() && seats.iter().all(kept);
        if !same || *barred != table.barred || !ended.iter().eq(&table.ended) {
            let open: Vec<&Route> = jobs.keys().collect();
            let account = format!("{seats:?}, jobs {open:?}, barred {barred}, ended {ended:?}");
            return broken(format!("{table:?} is kept, and not {account}"));
        }
        let due = self.due_in();
        if wakes != due {
            return broken(format!("it wakes in {wakes:?} ms, and something is due in {due:?}"));
        }
        Ok(())
    }

    /// Everybody is gone for longer than anything lasts, and this is left.
    pub(crate) fn left_over(guests: &Guests) -> Violation {
        Violation::new(NUMBER, NAME, format!("{guests:?} is left when all are gone"))
    }

    /// How long until something is due, ms.
    fn due_in(&self) -> Option<u64> {
        let limits = &self.limits;
        let asking = self.asking.iter().map(|(_, age)| limits.question - age);
        let wishes = self.wishes.iter().filter_map(|wish| wish.due_in(&self.wishes, limits));
        let open = |agent: &Route| self.wishes.iter().any(|wish| wish.agent == *agent);
        let jobs = self.jobs.iter().filter(|(agent, _)| !open(agent));
        let jobs = jobs.map(|(_, age)| limits.idle.saturating_sub(*age));
        let tellings = self.tellings.iter().map(|telling| limits.tell - telling.age);
        asking.chain(wishes).chain(jobs).chain(tellings).min()
    }
}

/// Whether the call of `new` takes a place among `wishes`: not if it is one of them made again.
fn takes_a_place(wishes: &[Wish], new: &Wish) -> bool {
    !wishes.iter().any(|wish| !wish.has_arrived() && wish.is_like(new))
}

/// How many of the places for its calls `agent` has taken.
fn places(wishes: &[Wish], agent: Route) -> usize {
    let its = wishes.iter().filter(|wish| wish.agent == agent);
    its.filter(|wish| !wish.has_arrived() || takes_a_place(wishes, wish)).count()
}

/// Whether this comes from the user's own input: their voice, their hands or their phone.
fn the_user(by: &TurnSource) -> bool {
    match by {
        TurnSource::Voice
        | TurnSource::Typed
        | TurnSource::Hud
        | TurnSource::Hotkey
        | TurnSource::Tray => true,
        TurnSource::Connector(from) => {
            from.as_str() == "phone" || from.as_str().starts_with("phone.")
        }
        TurnSource::Cli
        | TurnSource::ClaudeSession
        | TurnSource::JobEvent
        | TurnSource::Scenario
        | TurnSource::FirstRun => false,
    }
}

/// Whether an answer that comes from here can be the user's: the ways of section 2.5.
const fn can_approve(by: &TurnSource) -> bool {
    matches!(by, TurnSource::Voice | TurnSource::Hud | TurnSource::Hotkey)
}

fn broken<T>(detail: impl Into<String>) -> Result<T, Violation> {
    Err(Violation::new(NUMBER, NAME, detail))
}
