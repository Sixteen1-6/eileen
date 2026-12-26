//! What is open here, against the real book of the other computer and a network that each seed
//! draws: connections are cut, news goes missing, pages come late, agents end, and Eileen starts
//! again on either side. A failure names its seed.

use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;
use std::time::Duration;

use eileen_contracts::mesh::{
    AgentEnd, AgentList, AgentNews, PermitAnswer, PermitBy, PermitEnd, RouteOffer, StartAgent,
    WantNeed, name,
};
use serde::Serialize;
use serde_json::Value;

use super::super::state::State;
use super::*;
use crate::agents::{Agents, KEPT_ENTRIES};
use crate::backend::Happened;
use crate::node::{Body, Heard, RunId};
use crate::permit::tests::{permit, want};

const SEEDS: Range<u64> = 0..300;
const STEPS: u32 = 400;
const NOW: WallTime = WallTime(5);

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

fn home() -> MachineId {
    MachineId::parse("desk").unwrap()
}

fn id(number: u128) -> AgentId {
    AgentId::from_parts(1, number)
}

fn body(request: &impl Serialize) -> Body {
    serde_json::to_value(request).unwrap().as_object().unwrap().clone()
}

fn said(text: &str) -> AgentEvent {
    AgentEvent::Said { text: Untrusted::new(text.to_owned()) }
}

/// A want that no other is like.
fn numbered(number: u64) -> Want {
    Want { tool: Untrusted::new(format!("tool {number}")), ..want(&[WantNeed::Yes]) }
}

/// The two computers and what is on its way between them.
struct World {
    seed: u64,
    /// The other computer.
    agents: Agents,
    run: u8,
    started: u128,
    /// How many wants there were.
    made: u64,
    /// This one.
    state: State,
    up: bool,
    asked: u64,
    open: BTreeSet<u64>,
    there: VecDeque<(u64, String, Body)>,
    back: VecDeque<Heard>,
}

impl World {
    fn new(seed: u64) -> Self {
        Self {
            seed,
            agents: Agents::default(),
            run: 1,
            started: 0,
            made: 0,
            state: State::default(),
            up: false,
            asked: 0,
            open: BTreeSet::new(),
            there: VecDeque::new(),
            back: VecDeque::new(),
        }
    }

    /// What the book there is asked by this computer.
    fn book(&mut self, asked: &str, with: Body) -> Heard {
        self.book_by(&home(), asked, with)
    }

    fn book_by(&mut self, from: &MachineId, asked: &str, with: Body) -> Heard {
        let offers = [RouteOffer { route: Route::CLAUDE, version: None }];
        let settled = self.agents.ask(Some(from), asked, with, &offers, NOW);
        let id = self.asked;
        match settled {
            Ok(settled) => {
                if let Some(order) = settled.order {
                    self.tell(order.agent(), settled.news, false);
                }
                Heard::Answer { id, answer: Ok(settled.answer) }
            }
            Err(refusal) => Heard::Answer { id, answer: Err(refusal) },
        }
    }

    fn start(&mut self) -> AgentId {
        self.start_for(&home())
    }

    fn start_for(&mut self, from: &MachineId) -> AgentId {
        self.started += 1;
        let agent = id(self.started);
        let start = StartAgent {
            agent,
            route: Route::CLAUDE,
            label: format!("agent {agent}"),
            folder: "~/work".to_owned(),
            model: None,
            task: "work".to_owned(),
        };
        self.book_by(from, name::START, body(&start));
        agent
    }

    /// The agent wants as much at once as it may.
    fn wants_much(&mut self, agent: AgentId) {
        for number in 1..=MAX_OPEN_WANTS {
            let number = u64::try_from(number).unwrap();
            self.did(agent, AgentEvent::Wants(numbered(number)), false);
        }
    }

    /// An agent does something, and the news of it may go missing.
    fn did(&mut self, agent: AgentId, event: AgentEvent, missing: bool) {
        let news = self.agents.record(agent, event, NOW);
        self.tell(agent, news, missing);
    }

    fn tell(&mut self, agent: AgentId, news: Vec<AgentEntry>, missing: bool) {
        for entry in news {
            if self.up && !missing {
                let with = body(&AgentNews { agent, entry });
                self.back.push_back(Heard::Event { name: name::ENTRY.to_owned(), with });
            }
        }
    }

    /// What is open there: the agent, the number, and the want.
    fn truth(&mut self) -> Vec<(AgentId, u64, Want)> {
        let mut open = Vec::new();
        for agent in self.agents.unended() {
            let read = body(&eileen_contracts::mesh::ReadAgent { agent, after: 0, limit: 256 });
            let page = self.agents.ask(None, name::READ, read, &[], NOW).unwrap().answer;
            let page: eileen_contracts::mesh::AgentPage =
                serde_json::from_value(Value::Object(page)).unwrap();
            let mut wants = BTreeMap::new();
            for entry in page.entries {
                match entry.event {
                    AgentEvent::Wants(want) => drop(wants.insert(entry.seq, want)),
                    AgentEvent::Permitted { request, .. } => drop(wants.remove(&request)),
                    AgentEvent::Started { .. }
                    | AgentEvent::Told { .. }
                    | AgentEvent::Said { .. }
                    | AgentEvent::ToolUsed { .. }
                    | AgentEvent::ToolDone { .. }
                    | AgentEvent::Asked { .. }
                    | AgentEvent::Settled { .. }
                    | AgentEvent::TurnEnded { .. }
                    | AgentEvent::Ended { .. }
                    | AgentEvent::Other => {}
                }
            }
            open.extend(wants.into_iter().map(|(number, want)| (agent, number, want)));
        }
        open
    }

    fn step(&mut self, draw: &mut Draw) {
        let missing = draw.below(6) == 0;
        let agents = self.agents.unended();
        let count = u64::try_from(agents.len()).unwrap();
        let one = agents.get(usize::try_from(draw.below(count.max(1))).unwrap()).copied();
        match (draw.below(32), one) {
            (0, _) if count < 6 => drop(self.start()),
            (1..=5, Some(agent)) => {
                self.made += 1;
                self.did(agent, AgentEvent::Wants(numbered(self.made)), missing);
            }
            (6..=7, Some(agent)) => self.did(agent, said("x"), missing),
            (8..=11, Some(_)) => self.settle_one(draw, missing),
            (12, Some(agent)) => {
                let summary = Untrusted::new(String::new());
                self.did(agent, AgentEvent::TurnEnded { failed: false, summary }, missing);
            }
            (13, Some(agent)) if draw.below(4) == 0 => {
                self.did(agent, AgentEvent::Ended { reason: AgentEnd::Exited }, missing);
            }
            (14..=20, _) => self.answer(),
            (21..=28, _) => drop(self.deliver()),
            (29, _) if draw.below(4) == 0 => {
                // Eileen starts again: there, or here.
                self.cut();
                if draw.below(2) == 0 {
                    (self.agents, self.run) = (Agents::default(), self.run + 1);
                } else {
                    self.state = State::default();
                }
            }
            (30, _) if self.up && draw.below(3) == 0 => self.cut(),
            _ if !self.up => self.link(),
            _ => {}
        }
        self.look();
    }

    /// One of the open wants comes to its end: its time is over, or its home answered. Home hears
    /// of its own answer too, whatever becomes of the news.
    fn settle_one(&mut self, draw: &mut Draw, missing: bool) {
        let open = self.truth();
        let count = u64::try_from(open.len()).unwrap().max(1);
        let at = usize::try_from(draw.below(count)).unwrap();
        let Some((agent, request, want)) = open.into_iter().nth(at) else { return };
        if draw.below(2) == 0 {
            self.did(agent, AgentEvent::Permitted { request, how: PermitEnd::Expired }, missing);
            return;
        }
        let yes = permit(&want, PermitAnswer::AllowOnce, PermitBy::Person);
        let yes = eileen_contracts::mesh::PermitAgent { agent, request, ..yes };
        let Heard::Answer { answer, .. } = self.book(name::PERMIT, body(&yes)) else { return };
        assert!(answer.is_ok(), "seed {}: {answer:?}", self.seed);
        self.state.settled(agent, request);
    }

    /// Nothing is ever shown that no agent wanted, nor under another number or another name.
    fn look(&self) {
        for wanted in self.state.wants() {
            let made: u64 = wanted.want.tool.get().strip_prefix("tool ").unwrap().parse().unwrap();
            assert!((1..=self.made).contains(&made), "seed {}", self.seed);
            assert_eq!(wanted.want, numbered(made), "seed {}: nothing is left out", self.seed);
            let label = format!("agent {}", wanted.agent);
            let who =
                Who { label: Untrusted::new(label), route: Route::CLAUDE, home: Some(home()) };
            assert_eq!(wanted.who, who, "seed {}", self.seed);
        }
    }

    fn cut(&mut self) {
        self.up = false;
        self.open.clear();
        self.there.clear();
        self.back.clear();
    }

    fn link(&mut self) {
        self.up = true;
        drop(self.state.up(&RunId::from_random([self.run; 16]), Duration::ZERO));
        self.make();
    }

    fn make(&mut self) {
        let Self { state, asked, open, there, up: true, .. } = self else { return };
        state.make(|name, with| {
            *asked += 1;
            open.insert(*asked);
            there.push_back((*asked, name.to_owned(), with.clone()));
            Ok(*asked)
        });
    }

    /// The other computer answers the next request that reached it.
    fn answer(&mut self) {
        let Some((id, asked, with)) = self.there.pop_front() else { return };
        let Heard::Answer { answer, .. } = self.book(&asked, with) else { return };
        self.back.push_back(Heard::Answer { id, answer });
    }

    /// The next answer or event reaches this one.
    fn deliver(&mut self) -> Vec<Happened> {
        let Some(heard) = self.back.pop_front() else { return Vec::new() };
        if let Heard::Answer { id, .. } = &heard {
            assert!(self.open.remove(id));
        }
        let happened = self.state.heard(heard);
        self.make();
        happened
    }

    /// Until all is quiet.
    fn rest(&mut self) -> Vec<Happened> {
        let mut happened = Vec::new();
        while !(self.there.is_empty() && self.back.is_empty()) {
            self.answer();
            happened.extend(self.deliver());
        }
        happened
    }
}

#[test]
fn what_is_open_there_is_open_here_whatever_the_network_does() {
    let mut most = 0;
    for seed in SEEDS {
        let (mut world, mut draw) = (World::new(seed), Draw(seed));
        for _ in 0..STEPS {
            world.step(&mut draw);
        }
        world.cut();
        world.link();
        world.rest();
        let truth = world.truth();
        let here = world.state.wants();
        let here: Vec<_> = here.into_iter().map(|one| (one.agent, one.request, one.want)).collect();
        assert_eq!(here, truth, "seed {seed}");
        most = most.max(truth.len());
    }
    assert!(most > 10, "{most}");
}

#[test]
fn what_was_open_before_eileen_started_here_is_found_however_long_ago_it_was_asked() {
    let mut world = World::new(0);
    let agent = world.start();
    world.did(agent, AgentEvent::Wants(numbered(1)), false);
    for _ in 0..=KEPT_ENTRIES {
        world.did(agent, said("x"), false);
    }
    world.did(agent, AgentEvent::Wants(numbered(2)), false);
    world.link();
    let happened = world.rest();
    let here = world.state.wants();
    let tools: Vec<_> = here.iter().map(|one| one.want.tool.get().as_str()).collect();
    assert_eq!((tools, here[0].request, here[0].asked), (vec!["tool 1", "tool 2"], 2, NOW));
    // It is told too, and that what came next is gone.
    assert!(matches!(&happened[0], Happened::News(news) if news.entry.seq == 2), "{happened:?}");
    assert!(matches!(happened[1], Happened::Lost { .. }), "{:?}", happened[1]);
}

/// What makes no sense there must not hide here what the agent does next.
#[test]
fn a_want_that_is_named_ahead_of_its_time_hides_nothing() {
    let mut world = World::new(0);
    let agent = world.start();
    world.link();
    // That the bypass mode is off goes ahead.
    world.answer();
    let (id, asked, with) = world.there.pop_front().unwrap();
    let Heard::Answer { answer: Ok(list), .. } = world.book(&asked, with) else {
        panic!("{asked}")
    };
    let mut list: AgentList = serde_json::from_value(Value::Object(list)).unwrap();
    let newest = list.agents[0].last;
    list.agents[0].wants = Some(newest + 5);
    world.back.push_back(Heard::Answer { id, answer: Ok(body(&list)) });
    world.rest();
    world.did(agent, said("x"), false);
    let happened = world.rest();
    let next = |one: &Happened| matches!(one, Happened::News(news) if news.entry.seq == newest + 1);
    assert!(happened.iter().any(next), "{happened:?}");
}

/// Its end is not among the entries that are still kept once this computer reads on.
#[test]
fn what_ended_long_ago_while_nobody_heard_it_is_not_open_here() {
    for cut in [true, false] {
        let mut world = World::new(0);
        let agent = world.start();
        world.link();
        world.rest();
        for number in [1, 2] {
            world.did(agent, AgentEvent::Wants(numbered(number)), false);
        }
        world.rest();
        let open = |world: &World| -> Vec<_> {
            world.state.wants().into_iter().map(|one| one.request).collect()
        };
        let both = open(&world);
        let ends = |world: &mut World, request| {
            if cut {
                world.cut();
            }
            world.did(agent, AgentEvent::Permitted { request, how: PermitEnd::Expired }, true);
            for _ in 0..=KEPT_ENTRIES {
                world.did(agent, said("x"), true);
            }
            if cut {
                world.link();
            } else {
                world.did(agent, said("y"), false);
            }
            world.make();
            world.rest();
        };
        // The computer names the oldest one that is open, so of a later one nothing is known yet.
        ends(&mut world, both[1]);
        assert_eq!(open(&world), both, "cut: {cut}, it is shown until somebody answers it");
        ends(&mut world, both[0]);
        assert_eq!(open(&world), Vec::<u64>::new(), "cut: {cut}");
    }
}

/// The first list of a new connection says it, ahead of every entry.
#[test]
fn what_ended_while_there_was_no_link_is_not_open_once_the_agents_are_listed() {
    let mut world = World::new(0);
    let agent = world.start();
    world.link();
    world.rest();
    world.did(agent, AgentEvent::Wants(numbered(1)), false);
    world.rest();
    let request = world.state.wants()[0].request;
    world.cut();
    world.did(agent, AgentEvent::Permitted { request, how: PermitEnd::Expired }, true);
    world.link();
    assert_eq!(world.state.wants().len(), 1);
    world.answer();
    drop(world.deliver());
    assert_eq!(world.state.wants(), Vec::new());
}

#[test]
fn the_agents_of_another_computer_take_no_place_from_ours() {
    let mut world = World::new(0);
    let laptop = MachineId::parse("laptop").unwrap();
    for _ in 1..MAX_RUNNING {
        let theirs = world.start_for(&laptop);
        world.wants_much(theirs);
    }
    world.link();
    world.rest();
    let ours = world.start();
    world.wants_much(ours);
    world.rest();
    let open = |world: &World| {
        let open = world.state.wants();
        let ours = open.iter().filter(|one| one.who.home == Some(home())).count();
        (open.len(), ours)
    };
    assert_eq!(open(&world), (MAX_WANTS, MAX_OPEN_WANTS));

    // All of them are gone, and what they wanted with them.
    world.cut();
    (world.agents, world.run) = (Agents::default(), world.run + 1);
    let agent = world.start();
    world.wants_much(agent);
    world.link();
    world.rest();
    assert_eq!(open(&world), (MAX_OPEN_WANTS, MAX_OPEN_WANTS));
}

/// One that keeps to no limit of its own.
#[test]
fn only_so_many_are_kept_of_one_computer() {
    let mut wants = Wants::default();
    for seq in 1..=u64::try_from(MAX_WANTS).unwrap() + 1 {
        let event = AgentEvent::Wants(numbered(seq));
        wants.told(id(1), &AgentEntry { seq, at: NOW, event });
    }
    let who =
        |_| Some(Who { label: Untrusted::new(String::new()), route: Route::CLAUDE, home: None });
    assert_eq!(wants.open(who).len(), MAX_WANTS);
}

#[test]
fn a_want_says_who_asks_and_for_whom() {
    let agent = Agent {
        id: id(1),
        route: Route::CODEX,
        label: Untrusted::new("fix\u{1b}er".to_owned()),
        folder: Untrusted::new("~/work".to_owned()),
        state: eileen_contracts::mesh::AgentState::Waiting,
        since: None,
        question: None,
        wants: None,
        home: Some("desk".to_owned()),
        last: 1,
    };
    let who = Who::of(&agent);
    assert_eq!((who.label.get().as_str(), who.route), ("fix\u{fffd}er", Route::CODEX));
    assert_eq!(who.home, Some(home()));
    // One that says no name, or one that is none, is nobody's.
    for home in [None, Some(String::new()), Some("The desk!".to_owned())] {
        assert_eq!(Who::of(&Agent { home, ..agent.clone() }).home, None);
    }
}
