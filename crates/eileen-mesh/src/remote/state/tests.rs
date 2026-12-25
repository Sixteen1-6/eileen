//! [`State`] against a computer and a network that each seed draws: connections are cut with
//! requests, pages and news on their way, pages come short or late, news goes missing, old
//! entries are dropped, and Eileen starts again over there. Whoever asks stops waiting, and asks
//! the same again at any time. A failure names its seed.

mod pages;

use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    Agent, AgentEnd, AgentEntry, AgentEvent, AgentNews, AgentPage, AgentState, MAX_ENTRIES,
    MAX_TEXT_BYTES, ReadAgent,
};
use serde_json::json;
use tokio::sync::oneshot::{Receiver, channel};

use super::super::follow::{MAX_FOLLOWED, MAX_LEFT};
use super::*;
use crate::node::NOT_SUPPORTED;

const SEEDS: Range<u64> = 0..500;
const STEPS: u32 = 600;
const ORDER: &str = "order";

/// `SplitMix64`, so that a seed means the same on every OS.
struct Draw(u64);

impl Draw {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % limit
    }
}

fn id(number: u128) -> AgentId {
    AgentId::from_parts(1, number)
}

/// What the other computer has of one agent.
#[derive(Debug, Clone, Copy)]
struct Kept {
    first: u64,
    last: u64,
    ended: bool,
}

impl Kept {
    fn agent(self, id: AgentId) -> Agent {
        Agent {
            id,
            route: Route::CLAUDE,
            label: Untrusted::new("fixer".to_owned()),
            folder: Untrusted::new("~/work".to_owned()),
            state: if self.ended { AgentState::Ended } else { AgentState::Working },
            since: None,
            question: None,
            wants: None,
            home: None,
            last: self.last,
        }
    }

    fn entry(self, seq: u64) -> AgentEntry {
        let event = if self.ended && seq == self.last {
            AgentEvent::Ended { reason: AgentEnd::Exited }
        } else {
            AgentEvent::Said { text: Untrusted::new(seq.to_string()) }
        };
        AgentEntry { seq, at: WallTime(0), event }
    }

    fn news(self, agent: AgentId) -> Heard {
        let news = AgentNews { agent, entry: self.entry(self.last) };
        Heard::Event { name: name::ENTRY.to_owned(), with: body(&news) }
    }

    fn page(self, id: AgentId, after: u64, most: usize) -> Body {
        let entries = (self.first.max(after + 1)..=self.last).take(most);
        let entries = entries.map(|seq| self.entry(seq)).collect();
        body(&AgentPage { agent: self.agent(id), first_kept: self.first, entries })
    }
}

fn listed(agents: impl IntoIterator<Item = (AgentId, Kept)>) -> Body {
    let agents = agents.into_iter().map(|(id, kept)| kept.agent(id)).collect();
    body(&AgentList { routes: Vec::new(), agents })
}

/// How often each thing happened, so that nothing passes because it never came up.
#[derive(Debug, Default)]
struct Seen {
    told: u32,
    lost: u32,
    gone: u32,
    cuts: u32,
    late: u32,
    answered: u32,
    again: u32,
    restarted: u32,
}

/// The two computers and what is on its way between them.
#[derive(Default)]
struct World {
    seed: u64,
    state: State,
    /// The last entry of each agent that home was told, or told that it is lost.
    have: BTreeMap<AgentId, u64>,
    /// The agents that home knows have ended or are gone.
    over: BTreeSet<AgentId>,
    /// How many orders were asked. Each says its number.
    asked: u64,
    /// Those that were asked again.
    again: BTreeSet<u64>,
    /// Those that somebody waits for, each with what [`State`] calls it.
    waiting: Vec<(u64, u64, Receiver<Answer>)>,
    /// The first run that each was made of.
    made: BTreeMap<u64, u8>,
    up: bool,
    id: u64,
    open: BTreeSet<u64>,
    there: VecDeque<(u64, String, Body)>,
    back: VecDeque<Heard>,
    /// The other computer's run, and what it did since it started.
    run: u8,
    agents: BTreeMap<AgentId, Kept>,
    did: BTreeSet<u64>,
    started: u128,
    /// All that was ever done, in order.
    done: Vec<u64>,
    seen: Seen,
}

fn run(number: u8) -> RunId {
    RunId::from_random([number; 16])
}

impl World {
    fn step(&mut self, draw: &mut Draw) {
        match draw.below(32) {
            0..=8 => self.work(draw),
            9 => {
                self.started += 1;
                self.agents.insert(id(self.started), Kept { first: 1, last: 0, ended: false });
            }
            10 => {
                let more = 1 + draw.below(6);
                if let Some((_, kept)) = self.one(draw) {
                    kept.first = (kept.first + more).min(kept.last + 1);
                }
            }
            11 => {
                // It keeps only so many that ended.
                let ended = self.agents.iter().find(|(_, kept)| kept.ended).map(|(id, _)| *id);
                self.agents.retain(|id, _| Some(*id) != ended);
            }
            12 => {
                self.asked += 1;
                self.order(self.asked);
            }
            13 if draw.below(4) == 0 && self.asked > 0 => {
                // One of the latest, whatever became of it.
                let number = self.asked - draw.below(self.asked.min(4));
                self.again.insert(number);
                self.seen.again += 1;
                self.order(number);
            }
            13..=14 => self.give_up(draw),
            15..=20 => self.settle(draw),
            21..=28 => self.deliver(),
            29 => {
                // An answer takes too long.
                if let Some(id) = self.open.pop_first() {
                    self.seen.late += 1;
                    self.hear(Heard::Expired(id));
                }
            }
            30 if draw.below(8) == 0 => {
                // It starts again, and has forgotten everything.
                self.cut();
                self.agents.clear();
                self.did.clear();
                self.run += 1;
            }
            _ if !self.up => self.link(),
            _ if draw.below(4) == 0 => self.cut(),
            _ => {}
        }
    }

    fn cut(&mut self) {
        self.seen.cuts += u32::from(self.up);
        self.up = false;
        self.open.clear();
        self.there.clear();
        self.back.clear();
    }

    fn link(&mut self) {
        self.up = true;
        for happened in self.state.up(&run(self.run), Duration::ZERO) {
            self.happened(happened);
        }
        self.make();
    }

    fn make(&mut self) {
        let Self { state, open, there, id, made, run, waiting, seed, up: true, .. } = self else {
            return;
        };
        state.make(|name, with| {
            if open.len() > MAX_READS + 4 {
                return Err(AskError::Full.into());
            }
            if name == ORDER {
                let number = with["number"].as_u64().unwrap();
                let wanted = waiting.iter().any(|(waits, ..)| *waits == number);
                assert!(wanted, "seed {seed}: nobody waits for {number}");
                made.entry(number).or_insert(*run);
            }
            *id += 1;
            open.insert(*id);
            there.push_back((*id, name.to_owned(), with.clone()));
            Ok(*id)
        });
    }

    /// One of the agents over there.
    fn one(&mut self, draw: &mut Draw) -> Option<(AgentId, &mut Kept)> {
        let count = u64::try_from(self.agents.len()).unwrap().max(1);
        let at = usize::try_from(draw.below(count)).unwrap();
        self.agents.iter_mut().nth(at).map(|(id, kept)| (*id, kept))
    }

    /// An agent does something, which may be its last. The news of it may go missing.
    fn work(&mut self, draw: &mut Draw) {
        let (ends, missing) = (draw.below(24) == 0, draw.below(8) == 0);
        let Some((id, kept)) = self.one(draw).filter(|(_, kept)| !kept.ended) else { return };
        kept.last += 1;
        kept.ended = ends;
        let news = kept.news(id);
        if self.up && !missing {
            self.back.push_back(news);
        }
    }

    /// Somebody asks for order `number`, and waits for its answer.
    fn order(&mut self, number: u64) {
        let (asker, answer) = channel();
        let with = json!({ "number": number }).as_object().unwrap().clone();
        let given = self.state.ask(ORDER, with, asker, Duration::ZERO).unwrap();
        self.waiting.push((number, given, answer));
        self.make();
    }

    /// Whoever asked last waits no more.
    fn give_up(&mut self, draw: &mut Draw) {
        let Some((number, given, mut answer)) = self.waiting.pop() else { return };
        if let Ok(answer) = answer.try_recv() {
            self.answered(number, answer);
        } else if draw.below(2) == 0 {
            // Its time is over. Otherwise it is just gone.
            let made = self.state.give_up(given).unwrap();
            assert!(!made || self.made.contains_key(&number), "seed {}: {number}", self.seed);
        }
    }

    fn answered(&mut self, number: u64, answer: Answer) {
        let seed = self.seed;
        match answer {
            Ok(answer) => {
                assert_eq!(answer["number"], number, "seed {seed}: another one's answer");
                assert!(self.done.contains(&number), "seed {seed}: {number} was not done");
                self.seen.answered += 1;
            }
            Err(MeshError::Restarted) => {
                let first = self.made.get(&number).copied().unwrap();
                assert!(first < self.run, "seed {seed}: {number} was asked of no run before");
                self.seen.restarted += 1;
            }
            Err(error) => panic!("seed {seed}: {number}: {error}"),
        }
    }

    /// The other computer settles the next request that reached it.
    fn settle(&mut self, draw: &mut Draw) {
        let Some((id, asked, with)) = self.there.pop_front() else { return };
        let answer = match asked.as_str() {
            name::MODE => Ok(with),
            name::LIST => Ok(listed(self.agents.clone())),
            name::READ => {
                let wanted: ReadAgent = read(with).unwrap();
                let most = usize::try_from(1 + draw.below(5)).unwrap();
                let kept = self.agents.get(&wanted.agent);
                kept.map(|kept| kept.page(wanted.agent, wanted.after, most))
                    .ok_or_else(|| Refusal::new(NO_AGENT, "it is not here"))
            }
            _ => {
                let number = with["number"].as_u64().unwrap();
                if self.did.insert(number) {
                    let twice = self.done.contains(&number);
                    assert!(!twice, "seed {}: {number} was done twice", self.seed);
                    self.done.push(number);
                }
                Ok(with)
            }
        };
        self.back.push_back(Heard::Answer { id, answer });
    }

    /// The next answer or event reaches home.
    fn deliver(&mut self) {
        let Some(heard) = self.back.pop_front() else { return };
        if let Heard::Answer { id, answer } = &heard {
            if !self.open.remove(id) {
                // It came too late, and the conversation passes it over.
                return;
            }
            let first = answer.clone().ok().filter(|_| !self.state.follow.listed());
            if let Some(first) = first.and_then(read::<AgentList>) {
                let ended = first.agents.iter().filter(|agent| agent.state == AgentState::Ended);
                self.over.extend(ended.map(|agent| agent.id));
                self.have.extend(first.agents.iter().map(|agent| (agent.id, agent.last)));
            }
        }
        self.hear(heard);
    }

    fn hear(&mut self, heard: Heard) {
        for happened in self.state.heard(heard) {
            self.happened(happened);
        }
        self.make();
    }

    fn happened(&mut self, happened: Happened) {
        let seed = self.seed;
        match happened {
            Happened::News(AgentNews { agent, entry }) => {
                assert!(!self.over.contains(&agent), "seed {seed}: {agent} is over");
                let have = self.have.entry(agent).or_default();
                assert_eq!(entry.seq, *have + 1, "seed {seed}: {agent}");
                *have = entry.seq;
                if let AgentEvent::Said { text } = &entry.event {
                    assert_eq!(text.get(), &entry.seq.to_string(), "seed {seed}");
                } else {
                    self.over.insert(agent);
                }
                self.seen.told += 1;
            }
            Happened::Lost { agent, until } => {
                assert!(!self.over.contains(&agent), "seed {seed}: {agent} is over");
                let have = self.have.insert(agent, until).unwrap_or_default();
                assert!(until > have, "seed {seed}: {agent} had {have}, lost up to {until}");
                let kept = self.agents.get(&agent);
                assert!(
                    kept.is_none_or(|kept| until < kept.first),
                    "seed {seed}: {until} of {agent} could still be read: {kept:?}"
                );
                self.seen.lost += 1;
            }
            Happened::Gone { agent } => {
                assert!(!self.agents.contains_key(&agent), "seed {seed}: {agent} is there");
                assert!(self.over.insert(agent), "seed {seed}: {agent} was over");
                self.seen.gone += 1;
            }
            Happened::Up | Happened::Away => panic!("seed {seed}: that is its keeper's to say"),
        }
    }

    /// The network gets well. Once all is quiet, nothing is missing.
    fn rest(mut self, draw: &mut Draw) -> Seen {
        self.cut();
        self.link();
        while !(self.there.is_empty() && self.back.is_empty()) {
            if draw.below(2) == 0 { self.settle(draw) } else { self.deliver() }
        }
        let seed = self.seed;
        for (agent, kept) in &self.agents {
            let have = self.have.get(agent).copied().unwrap_or_default();
            assert_eq!(have, kept.last, "seed {seed}: {agent}");
        }
        let mut left = self.have.keys().filter(|agent| !self.agents.contains_key(agent));
        assert!(left.all(|agent| self.over.contains(agent)), "seed {seed}: not said to be gone");
        let once = self.done.iter().filter(|number| !self.again.contains(number));
        assert!(once.is_sorted(), "seed {seed}: done out of order: {:?}", self.done);
        for (number, _, mut answer) in std::mem::take(&mut self.waiting) {
            self.answered(number, answer.try_recv().unwrap());
        }
        self.seen
    }
}

#[test]
fn every_entry_is_told_once_and_every_order_done_whatever_the_network_does() {
    let mut all = Seen::default();
    for seed in SEEDS {
        let mut draw = Draw(seed);
        let mut world = World { seed, ..World::default() };
        for _ in 0..STEPS {
            world.step(&mut draw);
        }
        let seen = world.rest(&mut draw);
        let Seen { told, lost, gone, cuts, late, answered, again, restarted } = seen;
        all.told += told;
        all.lost += lost;
        all.gone += gone;
        all.cuts += cuts;
        all.late += late;
        all.answered += answered;
        all.again += again;
        all.restarted += restarted;
    }
    let Seen { told, lost, gone, cuts, late, answered, again, restarted } = all;
    let each = [told, lost, gone, cuts, late, answered, again, restarted];
    assert!(each.iter().all(|times| *times > 1000), "{all:?}");
}

/// A connection that takes everything, and what was asked over it.
#[derive(Default)]
struct Wire(u64);

impl Wire {
    /// What goes out. That computer takes that the bypass mode is off, which goes unsaid here.
    fn made(&mut self, state: &mut State) -> Vec<(u64, String, Body)> {
        let mut made = Vec::new();
        state.make(|name, with| {
            self.0 += 1;
            made.push((self.0, name.to_owned(), with.clone()));
            Ok(self.0)
        });
        for (id, _, off) in made.extract_if(.., |(_, name, _)| name == name::MODE) {
            assert_eq!(state.heard(Heard::Answer { id, answer: Ok(off) }), []);
        }
        made
    }

    /// Links, and has the list answered.
    fn link(&mut self, state: &mut State, list: Result<Body, Refusal>) -> Vec<Happened> {
        assert_eq!(state.up(&run(1), Duration::ZERO), []);
        let made = self.made(state);
        assert_eq!(made[0].1, name::LIST, "it comes first");
        state.heard(Heard::Answer { id: made[0].0, answer: list })
    }
}

fn order(state: &mut State, name: &str) -> Receiver<Answer> {
    let (asker, answer) = channel();
    state.ask(name, Body::new(), asker, Duration::ZERO).unwrap();
    answer
}

const fn runs(last: u64) -> Kept {
    Kept { first: 1, last, ended: false }
}

#[test]
fn what_was_done_before_the_first_list_is_history() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    let _answer = order(&mut state, ORDER);
    state.up(&run(1), Duration::ZERO);
    let made = wire.made(&mut state);
    assert_eq!(made.len(), 1, "an agent started before it would be taken for an old one");
    let answer = Ok(listed([(id(1), runs(7))]));
    assert_eq!(state.heard(Heard::Answer { id: made[0].0, answer }), []);
    assert_eq!(wire.made(&mut state)[0].1, ORDER, "and nothing to read");
    assert_eq!(state.heard(runs(7).news(id(1))), []);
    assert_eq!(state.heard(runs(8).news(id(1))).len(), 1);
    // One that came while there was no connection is read from its start.
    assert_eq!(wire.link(&mut state, Ok(listed([(id(1), runs(8)), (id(2), runs(2))]))), []);
    let made = wire.made(&mut state);
    let wanted = ReadAgent { agent: id(2), after: 0, limit: MAX_ENTRIES };
    assert_eq!((made[0].1.as_str(), &made[0].2), (name::READ, &body(&wanted)));
}

#[test]
fn a_list_that_is_refused_holds_up_no_order() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    let _answer = order(&mut state, ORDER);
    let refused = Err(Refusal::new(NOT_SUPPORTED, "what list?"));
    assert_eq!(wire.link(&mut state, refused), []);
    assert_eq!(state.heard(runs(1).news(id(1))), [], "from where on is not known");
    let made = wire.made(&mut state);
    assert_eq!((made.len(), made[0].1.as_str()), (1, ORDER));
}

#[test]
fn a_run_that_forgot_what_it_was_asked_is_not_asked_it_again() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([(id(1), runs(7)), (id(2), Kept { ended: true, ..runs(3) })])));
    let mut made = [name::START, name::LIST, name::READ].map(|name| order(&mut state, name));
    assert_eq!(wire.made(&mut state).len(), 3);
    let mut waits = order(&mut state, name::TELL);

    let gone = Happened::Gone { agent: id(1) };
    assert_eq!(state.up(&run(2), Duration::ZERO), [gone], "and the other one ended before");
    let again = wire.made(&mut state);
    let names: Vec<_> = again.iter().map(|(_, name, _)| name.as_str()).collect();
    assert_eq!(names, [name::LIST, name::LIST, name::READ, name::TELL]);
    assert_eq!(made[0].try_recv().unwrap(), Err(MeshError::Restarted));
    for answer in made[1..].iter_mut().chain([&mut waits]) {
        assert!(answer.try_recv().is_err(), "it is on its way");
    }
    let answer = Ok(listed([(id(3), runs(2))]));
    assert_eq!(state.heard(Heard::Answer { id: again[0].0, answer }), []);
    let made = wire.made(&mut state);
    let page = Heard::Answer { id: made[0].0, answer: Ok(runs(2).page(id(3), 0, 10)) };
    assert_eq!(state.heard(page).len(), 2, "all of the entries of one it has now");
}

#[test]
fn an_agent_that_is_gone_is_never_followed_again() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    for number in 1..=3 {
        assert_eq!(state.heard(runs(1).news(id(number))).len(), 1);
    }
    let gone = |number| [Happened::Gone { agent: id(number) }];
    // Of the first a page is refused, the second is not on the next list, and the third was of a
    // run that is over.
    assert_eq!(state.heard(runs(3).news(id(1))), []);
    let page = wire.made(&mut state)[0].0;
    let refused = Err(Refusal::new(NO_AGENT, "it is not here"));
    assert_eq!(state.heard(Heard::Answer { id: page, answer: refused }), gone(1));
    assert_eq!(wire.link(&mut state, Ok(listed([(id(3), runs(1))]))), gone(2));
    assert_eq!(state.up(&run(2), Duration::ZERO), gone(3));

    let list = wire.made(&mut state)[0].0;
    let answer = Ok(listed((1..=3).map(|number| (id(number), runs(5)))));
    assert_eq!(state.heard(Heard::Answer { id: list, answer }), []);
    for number in 1..=3 {
        assert_eq!(state.heard(runs(1).news(id(number))), []);
    }
    assert!(wire.made(&mut state).is_empty(), "nothing is read of them");
}

#[test]
fn only_so_many_agents_that_are_gone_are_remembered() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    let last = MAX_LEFT as u128;
    for (restart, agents) in [(2, 0..last), (3, last..last + 1)] {
        for number in agents {
            state.heard(runs(1).news(id(number)));
        }
        state.up(&run(restart), Duration::ZERO);
    }
    assert_eq!(state.heard(runs(1).news(id(last))), []);
    assert_eq!(state.heard(runs(1).news(id(1))), []);
    assert_eq!(state.heard(runs(1).news(id(0))).len(), 1, "the oldest is the one forgotten");
}

#[test]
fn what_is_past_the_limits_of_the_contract_is_cut() {
    let mut wire = Wire::default();
    let (mut state, asked) = behind(&mut wire);
    let most = u64::from(MAX_ENTRIES);
    let page = Ok(runs(most + 9).page(id(1), 0, 1000));
    let told = state.heard(Heard::Answer { id: asked, answer: page });
    assert_eq!(told.len() as u64, most, "no more than were asked for");
    let next: ReadAgent = read(wire.made(&mut state)[0].2.clone()).unwrap();
    assert_eq!(next.after, most, "the rest comes with the next page");

    let said = |text: String| AgentEvent::Said { text: Untrusted::new(text) };
    let news =
        |event| AgentNews { agent: id(2), entry: AgentEntry { seq: 1, at: WallTime(0), event } };
    let long = body(&news(said("x".repeat(MAX_TEXT_BYTES + 1))));
    let told = state.heard(Heard::Event { name: name::ENTRY.to_owned(), with: long });
    let [Happened::News(told)] = told.as_slice() else { panic!("{told:?}") };
    let AgentEvent::Said { text } = &told.entry.event else { panic!("{told:?}") };
    assert!(text.get().len() <= MAX_TEXT_BYTES && text.get().contains(" characters left out "));
}

#[test]
fn what_an_earlier_run_was_asked_to_do_is_never_asked_of_a_later_one() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    let first = order(&mut state, ORDER);
    assert_eq!(wire.made(&mut state).len(), 1);
    // Whoever asked is gone, and asks the same again: once before the computer returns, and then
    // after it did.
    drop(first);
    let mut again = order(&mut state, ORDER);
    for restart in 2..5 {
        assert_eq!(state.up(&run(restart), Duration::ZERO), []);
        assert_eq!(wire.made(&mut state).len(), 1, "only the list");
        assert_eq!(again.try_recv().unwrap(), Err(MeshError::Restarted));
        again = order(&mut state, ORDER);
    }
}

#[test]
fn what_was_refused_may_be_asked_of_a_later_run() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    let refused = |id| Heard::Answer { id, answer: Err(Refusal::new(BUSY, "too many agents")) };
    let names = ["once", "late", "twice"];
    // Whoever asked for these is gone. The first of them may have been done.
    let gone = ["twice", "left"].map(|name| order(&mut state, name));
    let left = wire.made(&mut state)[1].0;
    drop(gone);
    let answers = names.map(|name| order(&mut state, name));
    let made = wire.made(&mut state);
    state.heard(refused(left));
    state.heard(refused(made[0].0));
    // This one too, before its answer was late.
    state.heard(Heard::Expired(made[1].0));
    state.heard(refused(made[2].0));
    let made = wire.made(&mut state);
    state.heard(refused(made[0].0));
    let [once, late, twice] = answers.map(|mut answer| answer.try_recv().unwrap());
    assert!(matches!(once, Err(MeshError::Refused(_))), "{once:?}");
    assert_eq!([late, twice], [const { Err(MeshError::NoAnswer) }; 2], "it may be busy to look");

    state.up(&run(2), Duration::ZERO);
    let mut answers = ["left", "once", "late", "twice"].map(|name| order(&mut state, name));
    let made = wire.made(&mut state);
    let made: Vec<_> = made.iter().map(|(_, name, _)| name.as_str()).collect();
    assert_eq!(made, [name::LIST, "left", "once"]);
    for answer in &mut answers[2..] {
        assert_eq!(answer.try_recv().unwrap(), Err(MeshError::Restarted));
    }
}

#[test]
fn only_so_many_requests_are_remembered() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    for restart in 2..4 {
        for number in 0..=REMEMBERED {
            let _answer = order(&mut state, &format!("{restart} {number}"));
            let made = wire.made(&mut state);
            state.heard(Heard::Answer { id: made.last().unwrap().0, answer: Ok(Body::new()) });
        }
        assert_eq!(state.asked.len(), REMEMBERED);
        state.up(&run(restart), Duration::ZERO);
        assert_eq!((state.asked.len(), state.asked_before.len()), (0, REMEMBERED));
    }
}

/// A home that has heard of entry 9 of an agent and has none before it.
fn behind(wire: &mut Wire) -> (State, u64) {
    let mut state = State::default();
    wire.link(&mut state, Ok(listed([])));
    assert_eq!(state.heard(runs(9).news(id(1))), []);
    let asked = wire.made(&mut state);
    assert_eq!((asked.len(), asked[0].1.as_str()), (1, name::READ));
    (state, asked[0].0)
}

#[test]
fn a_page_that_makes_no_sense_is_told_as_lost_and_not_asked_for_again() {
    let mut wire = Wire::default();
    let nothing = runs(9).page(id(1), 9, 10);
    let of_another = runs(9).page(id(2), 0, 10);
    let unreadable = json!({ "pages": 0 }).as_object().unwrap().clone();
    for page in [nothing, of_another, unreadable] {
        let (mut state, asked) = behind(&mut wire);
        let told = state.heard(Heard::Answer { id: asked, answer: Ok(page) });
        assert_eq!(told, [Happened::Lost { agent: id(1), until: 9 }]);
        assert!(wire.made(&mut state).is_empty(), "it would come again");
        assert_eq!(state.heard(runs(10).news(id(1))).len(), 1, "it goes on");
    }
}

#[test]
fn entries_that_a_page_skips_are_lost() {
    let mut wire = Wire::default();
    let (mut state, asked) = behind(&mut wire);
    let kept = Kept { first: 3, last: 9, ended: false };
    let mut page: AgentPage = read(kept.page(id(1), 0, 10)).unwrap();
    page.entries.retain(|entry| entry.seq != 5);
    // Twice, and one that is too old.
    page.entries.insert(1, kept.entry(3));
    let told = state.heard(Heard::Answer { id: asked, answer: Ok(body(&page)) });
    let (agent, news) =
        (id(1), |seq| Happened::News(AgentNews { agent: id(1), entry: kept.entry(seq) }));
    let before = [Happened::Lost { agent, until: 2 }, news(3), news(4)];
    let after = [Happened::Lost { agent, until: 5 }, news(6), news(7), news(8), news(9)];
    assert_eq!(told, [&before[..], &after[..]].concat());
}

#[test]
fn a_page_that_is_refused_waits_for_more_to_read() {
    let mut wire = Wire::default();
    let (mut state, asked) = behind(&mut wire);
    let answer = Err(Refusal::new(NOT_SUPPORTED, "not now"));
    assert_eq!(state.heard(Heard::Answer { id: asked, answer }), []);
    assert!(wire.made(&mut state).is_empty(), "it would be refused again");
    assert_eq!(state.heard(runs(10).news(id(1))), []);
    let asked = wire.made(&mut state);
    let answer = Ok(runs(10).page(id(1), 0, 10));
    assert_eq!(state.heard(Heard::Answer { id: asked[0].0, answer }).len(), 10);
}

#[test]
fn what_gets_no_answer_in_time_is_asked_again_over_the_same_connection() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    let mut answer = order(&mut state, ORDER);
    state.up(&run(1), Duration::ZERO);
    let mut late = |state: &mut State, name: &str| {
        for _ in 0..2 {
            let made = wire.made(state);
            assert_eq!((made.len(), made[0].1.as_str()), (1, name));
            assert!(wire.made(state).is_empty(), "it is on its way");
            assert_eq!(state.heard(Heard::Expired(made[0].0)), []);
        }
        wire.made(state)[0].0
    };
    let list = late(&mut state, name::LIST);
    assert_eq!(state.heard(Heard::Answer { id: list, answer: Ok(listed([])) }), []);
    let asked = late(&mut state, ORDER);
    assert_eq!(state.asked.len(), 1, "remembered once, however often it is made");
    assert_eq!(state.heard(Heard::Answer { id: asked, answer: Ok(Body::new()) }), []);
    assert_eq!(answer.try_recv().unwrap(), Ok(Body::new()));
    assert_eq!(state.heard(runs(2).news(id(1))), []);
    let page = late(&mut state, name::READ);
    let page = Heard::Answer { id: page, answer: Ok(runs(2).page(id(1), 0, 10)) };
    assert_eq!(state.heard(page).len(), 2);
}

#[test]
fn pages_are_read_a_few_at_a_time_and_each_agent_in_its_turn() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    let agents = 2 * MAX_READS as u128;
    for number in 0..agents {
        state.heard(runs(9).news(id(number)));
    }
    let _answer = order(&mut state, ORDER);
    let mut read_of = Vec::new();
    let mut made = VecDeque::from(wire.made(&mut state));
    assert_eq!(made.len(), MAX_READS + 1, "an order does not wait for all of them");
    while let Some((asked, name, with)) = made.pop_front() {
        if name == name::READ {
            let wanted: ReadAgent = read(with).unwrap();
            read_of.push(wanted.agent);
            let answer = Ok(runs(9).page(wanted.agent, wanted.after, 5));
            state.heard(Heard::Answer { id: asked, answer });
            made.extend(wire.made(&mut state));
        }
    }
    let once: Vec<_> = (0..agents).map(id).collect();
    assert_eq!(read_of, [once.clone(), once].concat());
}

#[test]
fn only_so_many_agents_are_followed() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    let many = MAX_FOLLOWED as u128 + 1;
    wire.link(&mut state, Ok(listed((1..=many).map(|number| (id(number), runs(1))))));
    assert_eq!(state.heard(runs(2).news(id(1))), [], "the oldest is not among them");
    assert_eq!(state.heard(runs(1).news(id(many + 1))), [], "and no place is free");
    let ends = Kept { first: 1, last: 2, ended: true };
    assert_eq!(state.heard(ends.news(id(5))).len(), 1);
    assert_eq!(state.heard(runs(1).news(id(many + 1))).len(), 1, "one that ended makes room");
    let all = (3..=many + 1).map(|number| (id(number), if number == 5 { ends } else { runs(1) }));
    wire.link(&mut state, Ok(listed(all)));
    assert!(wire.made(&mut state).is_empty(), "and is not read from its start again");
}

#[test]
fn a_request_that_never_can_be_made_is_refused_and_holds_up_no_other() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    let mut answers = ["no name", "too large", ORDER].map(|name| order(&mut state, name));
    let mut made = Vec::new();
    state.make(|name, _| match name {
        "no name" => Err(AskError::Name.into()),
        "too large" => Err(AskError::TooLarge(9).into()),
        _ => {
            made.push(name.to_owned());
            Ok(100)
        }
    });
    assert_eq!(made, [ORDER]);
    for (answer, code) in answers.iter_mut().zip([BAD_REQUEST, TOO_LARGE]) {
        let Err(MeshError::Refused(refusal)) = answer.try_recv().unwrap() else {
            panic!("it cannot have been answered")
        };
        assert_eq!(refusal.code, code);
    }
    assert!(answers[2].try_recv().is_err(), "this one is on its way");
}

#[test]
fn so_many_requests_wait_and_no_more() {
    let mut state = State::default();
    let mut answers: Vec<_> = (0..MAX_CARRIED).map(|_| order(&mut state, ORDER)).collect();
    let (asker, _answer) = channel();
    assert_eq!(state.ask(ORDER, Body::new(), asker, Duration::ZERO), None);
    answers.pop();
    order(&mut state, ORDER);
}
