//! Both sides of the bypass mode against a network and people that each seed draws. Connections
//! are cut with requests and answers on their way, or too slow, and Eileen starts again on either
//! computer. The user turns the mode on and off, somebody at the other computer ends it, and
//! agents come and go. A failure names its seed.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Range;

use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{AgentEnd, RouteOffer, StartAgent, WantNeed};

use super::*;
use crate::agents::Agents;
use crate::conn::{ConnError, SILENT_AFTER};
use crate::mode::Covered;
use crate::mode::tests::after;
use crate::node::{ASK_DEADLINE, MachineId};
use crate::permit::tests::{permit, want};

const SEEDS: Range<u64> = 0..1000;
const STEPS: u32 = 300;
const AT: WallTime = WallTime(0);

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

    fn one<T: Copy>(&mut self, of: &[T]) -> Option<T> {
        let at = self.below((of.len() as u64).max(1));
        of.get(usize::try_from(at).unwrap()).copied()
    }
}

fn desk() -> MachineId {
    MachineId::parse("desk").unwrap()
}

/// Another home of the same computer, which has the mode on all the time.
fn laptop() -> MachineId {
    MachineId::parse("laptop").unwrap()
}

/// How often each thing happened, so that nothing passes because it never came up.
#[derive(Debug, Default, Clone, Copy)]
struct Seen {
    cuts: u32,
    restarts: u32,
    late: u32,
    ended: u32,
    /// Yeses by the mode that the other computer took, those it did not, and those that never went
    /// out.
    taken: u32,
    refused: u32,
    kept: u32,
}

/// One that the user has on.
struct On {
    covers: BypassCovers,
    until: Option<Duration>,
    /// The same as home said it last, in whole seconds from then on.
    said: Option<Duration>,
}

#[derive(Default)]
struct World {
    now: Duration,
    home: State,
    node: Agents,
    /// How often each started, and which run of home the node knows.
    runs: (u8, u8),
    greeted: u8,
    up: bool,
    id: u64,
    /// The requests on their way, and when each was made.
    there: VecDeque<(Duration, u64, String, Body)>,
    back: VecDeque<Heard>,
    /// The requests that wait for an answer: when each was made, and its name.
    open: BTreeMap<u64, (Duration, String)>,
    /// What was made first over this connection, of what is not the mode.
    first: Option<String>,
    /// What the user has on.
    on: BTreeMap<BypassId, On>,
    /// What the node has said over this connection that it shows.
    said: BTreeSet<BypassId>,
    /// What it shows, and what it did once and does no more.
    shown: BTreeSet<BypassId>,
    gone: BTreeSet<BypassId>,
    agents: Vec<AgentId>,
    /// The agents that home has heard of, and whether it ever had a list of them.
    known: BTreeSet<AgentId>,
    listed: bool,
    /// The yeses by the mode that have gone out.
    out: BTreeSet<(AgentId, u64)>,
    waits: Vec<Receiver<Answer>>,
    number: u128,
    seen: Seen,
}

impl World {
    fn new() -> Self {
        let mut world = Self::default();
        world.node_starts();
        world
    }

    fn next_number(&mut self) -> u128 {
        self.number += 1;
        self.number
    }

    fn node_starts(&mut self) {
        self.cut();
        (self.node, self.runs.1) = (Agents::default(), self.runs.1.wrapping_add(1));
        self.agents.clear();
        // Nobody has it on for an agent that home never heard of, and never will.
        let known =
            |covers| !matches!(covers, BypassCovers::One { agent } if !self.known.contains(&agent));
        let on = self.on.len();
        self.on.retain(|_, on| known(on.covers));
        if self.on.len() < on {
            self.turn();
        }
        assert!(self.node.modes.show());
        let its = body(&ModeNow { bypass: vec![all(0, None)] });
        self.node.ask(Some(&laptop()), name::MODE, its, &[], AT).unwrap();
    }

    fn cut(&mut self) {
        self.there.clear();
        self.back.clear();
        self.open.clear();
        self.said.clear();
        if std::mem::take(&mut self.up) {
            self.home.away();
            self.seen.cuts += 1;
        }
    }

    fn link(&mut self) {
        if std::mem::replace(&mut self.up, true) {
            return;
        }
        // As the host does when a home greets.
        if std::mem::replace(&mut self.greeted, self.runs.0) != self.runs.0 {
            self.node.modes.keep(|home| *home != desk());
        }
        self.home.up(&RunId::from_random([self.runs.1; 16]), START);
        self.first = None;
    }

    fn step(&mut self, draw: &mut Draw) {
        match draw.below(24) {
            0 | 1 if self.on.len() < 4 => {
                let agent = if draw.below(2) == 0 { None } else { draw.one(&self.agents) };
                let covers = agent.map_or(BypassCovers::All, |agent| BypassCovers::One { agent });
                let left = Duration::from_secs(1 + draw.below(90));
                let until = (draw.below(3) > 0).then(|| self.now + left);
                let id = mode(self.next_number());
                self.on.insert(id, On { covers, until, said: until });
                self.turn();
            }
            2 => {
                let on: Vec<_> = self.on.keys().copied().collect();
                if let Some(off) = draw.one(&on) {
                    self.on.remove(&off);
                    self.turn();
                }
            }
            3 => drop(self.look()),
            4 => {
                let shown: Vec<_> = self.shown.iter().copied().collect();
                if let Some(ends) = draw.one(&shown) {
                    self.seen.ended += u32::from(self.node.modes.end(|on| on.id == ends));
                }
            }
            5 | 6 => self.starts(),
            7 if draw.below(3) == 0 && !self.agents.is_empty() => {
                let agent = self.agents.remove(0);
                self.node.record(agent, AgentEvent::Ended { reason: AgentEnd::Exited }, AT);
            }
            8 if draw.below(3) == 0 => self.cut(),
            9 if draw.below(12) == 0 => {
                self.seen.restarts += 1;
                self.node_starts();
            }
            10 if draw.below(12) == 0 => {
                self.cut();
                (self.home, self.runs.0) = (State::default(), self.runs.0.wrapping_add(1));
                self.on.clear();
                self.known.clear();
                self.listed = false;
                self.waits.clear();
            }
            11 | 12 => self.passes(Duration::from_millis(draw.below(4000))),
            13 if draw.below(8) == 0 => self.passes(Duration::from_secs(draw.below(60))),
            14 | 15 => self.wants(draw),
            16 => self.link(),
            _ => {
                let room = draw.below(4);
                self.make(room);
                match draw.below(3) {
                    0 => _ = self.takes(),
                    1 => _ = self.hears(),
                    _ => _ = self.tells(),
                }
            }
        }
        self.check();
    }

    /// Home says what is on now.
    fn turn(&mut self) {
        self.home.at(self.now);
        let mut said = Vec::new();
        for (&id, on) in &mut self.on {
            let left = on.until.map(|until| until.saturating_sub(self.now).as_millis());
            let seconds = left.map(|left| u32::try_from(left.div_ceil(1000)).unwrap());
            on.said = seconds.map(|left| self.now + Duration::from_secs(left.into()));
            let ends = seconds.map_or(BypassEnds::TurnedOff, after);
            said.push(Bypass { id, covers: on.covers, ends });
        }
        self.home.mode(said);
    }

    /// Home takes back what is over there. Gives whether something was.
    fn look(&mut self) -> bool {
        self.home.at(self.now);
        let on = self.on.len();
        self.on.retain(|&id, _| self.home.shows(id) != Shows::No);
        let over = self.on.len() < on;
        if over {
            self.turn();
        }
        over
    }

    /// Home starts an agent, over whatever connection.
    fn starts(&mut self) {
        if self.agents.len() < 3 {
            let agent = agent(self.next_number());
            let (label, folder, task) = ("a".to_owned(), "~".to_owned(), "b".to_owned());
            let start =
                StartAgent { agent, route: Route::CLAUDE, label, folder, model: None, task };
            let offers = [RouteOffer { route: Route::CLAUDE, version: None }];
            self.node.ask(Some(&desk()), name::START, body(&start), &offers, AT).unwrap();
            self.agents.push(agent);
            let started = AgentEvent::Started { model: None, folder: None };
            for entry in self.node.record(agent, started, AT) {
                if self.up {
                    let with = body(&AgentNews { agent, entry });
                    self.back.push_back(Heard::Event { name: name::ENTRY.to_owned(), with });
                }
            }
        }
    }

    /// An agent wants what only the mode allows, and somebody at home says yes by it, whatever is
    /// known there of the mode.
    fn wants(&mut self, draw: &mut Draw) {
        let Some(agent) = draw.one(&self.agents) else { return };
        let want = want(&[WantNeed::Bypass]);
        let news = self.node.record(agent, AgentEvent::Wants(want.clone()), AT);
        let Some(request) = news.first().map(|entry| entry.seq) else { return };
        let yes = permit(&want, PermitAnswer::AllowOnce, PermitBy::Bypass);
        let (asker, answer) = channel();
        let yes = body(&PermitAgent { agent, request, ..yes });
        if self.home.ask(name::PERMIT, yes, asker, self.now).is_some() {
            self.waits.push(answer);
        }
    }

    fn passes(&mut self, time: Duration) {
        self.now += time;
        self.home.at(self.now);
        if self.there.front().is_some_and(|(made, ..)| *made + SILENT_AFTER <= self.now) {
            return self.cut();
        }
        // Its answer may still come, and counts no more.
        let now = self.now;
        for (id, _) in self.open.extract_if(.., |_, (made, _)| *made + ASK_DEADLINE <= now) {
            self.home.heard(Heard::Expired(id));
            self.seen.late += 1;
        }
    }

    /// Home makes up to `room` requests.
    fn make(&mut self, mut room: u64) {
        if !self.up {
            return;
        }
        self.home.at(self.now);
        let mut made = Vec::new();
        self.home.make(|name, with| {
            if room == 0 {
                return Err(ConnError::Busy);
            }
            (room, self.id) = (room - 1, self.id + 1);
            made.push((self.id, name.to_owned(), with.clone()));
            Ok(self.id)
        });
        for (id, name, with) in made {
            self.open.insert(id, (self.now, name.clone()));
            if name == name::PERMIT {
                let yes: PermitAgent = read(with.clone()).unwrap();
                if self.out.insert((yes.agent, yes.request)) {
                    let is_for = |on: &On| match on.covers {
                        BypassCovers::All => true,
                        BypassCovers::One { agent } => agent == yes.agent,
                        BypassCovers::Other => false,
                    };
                    let covers = self.on.iter().any(|(id, on)| self.is_said(*id) && is_for(on));
                    assert!(covers, "a yes went out that nothing covers there");
                }
            }
            if name == name::MODE {
                self.names(&read::<ModeNow>(with.clone()).unwrap());
            } else {
                assert_eq!(self.first.get_or_insert_with(|| name.clone()), name::LIST);
                let unsaid = |(id, on): (&BypassId, &On)| {
                    self.home.shows(*id) == Shows::NotYet && !self.waits_for_its_agent(on)
                };
                let says = self.open.values().any(|(_, name)| name == name::MODE);
                assert!(says || !self.on.iter().any(unsaid), "{name} went ahead of the mode");
            }
            self.there.push_back((self.now, id, name, with));
        }
    }

    fn waits_for_its_agent(&self, on: &On) -> bool {
        matches!(on.covers, BypassCovers::One { agent } if !self.known.contains(&agent))
    }

    /// Home names these to the node.
    fn names(&self, now: &ModeNow) {
        for one in &now.bypass {
            let on = &self.on[&one.id];
            assert!(!self.waits_for_its_agent(on), "it names an agent of which it has not heard");
        }
    }

    /// The node settles a request.
    fn takes(&mut self) -> bool {
        let Some((_, id, name, with)) = self.there.pop_front() else { return false };
        self.node.modes.at(self.now);
        let yes = (name == name::PERMIT).then(|| read::<PermitAgent>(with.clone()).unwrap());
        let covered = yes.map(|yes| self.node.covered(yes.agent));
        let answer = self.node.ask(Some(&desk()), &name, with, &[], AT);
        if let Some(covered) = covered {
            match &answer {
                Ok(settled) if settled.order.is_some() => {
                    assert_ne!(covered, Covered::No, "a yes was taken that nothing covers");
                    self.seen.taken += 1;
                }
                Err(refusal) if refusal.code == NO_MODE => self.seen.refused += 1,
                Ok(_) | Err(_) => {}
            }
        }
        self.back.push_back(Heard::Answer { id, answer: answer.map(|settled| settled.answer) });
        true
    }

    /// The node tells home that one has ended there.
    fn tells(&mut self) -> bool {
        self.node.modes.at(self.now);
        let ended = if self.up { self.node.modes.unheard(&desk()) } else { None };
        let event = |bypass| Heard::Event {
            name: name::MODE_ENDED.to_owned(),
            with: body(&ModeEnded { bypass }),
        };
        self.back.extend(ended.map(event));
        ended.is_some()
    }

    fn hears(&mut self) -> bool {
        let Some(heard) = self.back.pop_front() else { return false };
        match &heard {
            Heard::Answer { id, answer } => {
                let Some((_, name)) = self.open.remove(id) else { return true };
                if name == name::MODE {
                    let now: ModeNow = read(answer.clone().unwrap()).unwrap();
                    self.said = now.bypass.iter().map(|one| one.id).collect();
                } else if name == name::LIST {
                    let list: AgentList = read(answer.clone().unwrap()).unwrap();
                    self.known.extend(list.agents.iter().map(|agent| agent.id));
                    self.listed = true;
                }
            }
            Heard::Event { with, .. } => {
                if let Some(ended) = read::<ModeEnded>(with.clone()) {
                    self.said.remove(&ended.bypass);
                } else if self.listed {
                    self.known.insert(read::<AgentNews>(with.clone()).unwrap().agent);
                }
            }
            Heard::Expired(_) | Heard::Greeted(_) | Heard::Ask { .. } => panic!("{heard:?}"),
        }
        self.home.at(self.now);
        self.home.heard(heard);
        true
    }

    /// Whether the node has said over this connection that it shows this one, whose time is not
    /// over at home.
    fn is_said(&self, id: BypassId) -> bool {
        let lasts = |on: &On| on.said.is_none_or(|until| until > self.now);
        self.said.contains(&id) && self.on.get(&id).is_some_and(lasts)
    }

    fn check(&mut self) {
        self.node.modes.at(self.now);
        let shown = self.node.shown();
        let (its, others): (Vec<_>, Vec<_>) = shown.iter().partition(|(home, ..)| *home == desk());
        assert_eq!(others, [&(laptop(), all(0, None), None)], "another home's changed");
        let shown = its.iter().map(|(_, one, _)| one.id).collect();
        self.gone.extend(self.shown.difference(&shown));
        assert!(self.gone.is_disjoint(&shown), "one came back");
        self.shown = shown;
        for (_, one, _) in its {
            // Both began to count within the time that a request can take, in whole seconds.
            if let Some(until) = self.on.get(&one.id).and_then(|on| on.until) {
                let BypassEnds::After { seconds } = one.ends else { panic!("{one:?}") };
                let ends = self.now + Duration::from_secs(seconds.into());
                assert!(ends <= until + SILENT_AFTER + 3 * SECOND);
            }
        }
        self.home.at(self.now);
        for id in self.on.keys() {
            assert_eq!(self.home.shows(*id) == Shows::Yes, self.is_said(*id), "{id:?}");
        }
        self.waits.retain_mut(|answer| match answer.try_recv() {
            Ok(Err(MeshError::Refused(refusal))) if refusal.code == NO_MODE => {
                self.seen.kept += 1;
                false
            }
            Ok(_) => false,
            Err(_) => true,
        });
    }

    /// Nobody does anything more, and the connection holds.
    fn settle(&mut self) {
        self.link();
        loop {
            self.make(u64::MAX);
            // All of them, each time.
            let moved = [self.takes(), self.tells(), self.hears(), self.look()];
            self.check();
            if moved == [false; 4] && self.open.is_empty() {
                break;
            }
        }
        let on: BTreeSet<_> = self.on.keys().copied().collect();
        assert!(on.iter().all(|id| self.home.shows(*id) == Shows::Yes));
        assert!(on.is_subset(&self.shown), "home has more on than is shown there");
        assert!(self.shown.is_subset(&on), "home has turned off what is shown there");
        assert!(self.waits.is_empty(), "somebody waits for an answer in vain");
        assert_eq!(self.node.modes.unheard(&desk()), None);
        // Once every time is over, only those without one are left.
        self.now += Duration::from_secs(1000);
        self.check();
        let ends = |id: &BypassId| self.on[id].until.is_some();
        assert!(!self.shown.iter().any(ends));
    }
}

#[test]
fn the_two_sides_agree_once_all_is_quiet_whatever_happened_before() {
    let mut all = Seen::default();
    for seed in SEEDS {
        let run = std::panic::catch_unwind(|| {
            let (mut world, mut draw) = (World::new(), Draw(seed));
            for _ in 0..STEPS {
                world.step(&mut draw);
            }
            world.settle();
            world.seen
        });
        let Ok(seen) = run else { panic!("seed {seed}") };
        let Seen { cuts, restarts, late, ended, taken, refused, kept } = seen;
        all.cuts += cuts;
        all.restarts += restarts;
        all.late += late;
        all.ended += ended;
        all.taken += taken;
        all.refused += refused;
        all.kept += kept;
    }
    let Seen { cuts, restarts, late, ended, taken, refused, kept } = all;
    let each = [cuts, restarts, late, ended, taken, refused, kept];
    assert!(each.iter().all(|times| *times > 100), "{all:?}");
}
