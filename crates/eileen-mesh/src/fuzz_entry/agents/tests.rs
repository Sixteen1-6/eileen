//! What two computers might say about agents, drawn from a seed. Most of it fits what was asked, so
//! that it gets far, and some of it is a lie. A failure names its seed.

use std::ops::Range;
use std::path::Path;

use eileen_contracts::ids::{AgentInputId, BypassId, Untrusted};
use eileen_contracts::mesh::{
    Agent, AgentState, AnswerAgent, Bypass, BypassCovers, BypassEnds, InterruptAgent, MAX_BYPASSES,
    PermitEnd, QuestionPart, ReadAgent, StartAgent, TellAgent,
};
use serde::Serialize;

use super::*;
use crate::agents::NO_AGENT;
use crate::permit::tests::{permit, want};

const SEEDS: Range<u64> = 0..48;

#[derive(Default)]
struct Draw {
    state: u64,
    /// How many agents were started.
    started: u64,
    /// Whether many are at once, so that all places are taken.
    crowds: bool,
    /// The other computer's run, and the newest entry of each of its agents.
    run: u64,
    last: BTreeMap<AgentId, u64>,
    /// Tells every answer from the others.
    answers: u64,
    /// Where the bypass mode is on, and how often it was turned on.
    on: Vec<Bypass>,
    turned_on: u64,
}

fn line(word: &str, with: &impl Serialize) -> String {
    format!("{word} {}", serde_json::to_string(with).unwrap())
}

impl Draw {
    /// `SplitMix64`, so that a seed means the same on every OS.
    fn below(&mut self, limit: u64) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % limit
    }

    fn one_in(&mut self, limit: u64) -> bool {
        self.below(limit) == 0
    }

    /// `number`, or now and then any other.
    fn or_odd(&mut self, number: u64) -> u64 {
        match self.below(40) {
            0 => u64::MAX - self.below(2),
            1 => self.below(u64::MAX),
            2..=5 => self.below(30),
            _ => number,
        }
    }

    fn text(&mut self) -> Untrusted<String> {
        let length = if self.one_in(50) { MAX_TEXT_BYTES + 9 } else { 1 };
        Untrusted::new("x".repeat(length))
    }

    /// One of the last few agents that were started, or of all of them, or one that never was.
    fn agent(&mut self) -> AgentId {
        let far = if self.one_in(6) { self.started } else { self.started.min(4) };
        let back = self.below(far + 1);
        AgentId::from_parts(1, u128::from(self.started - back))
    }

    /// What needs one or two things, of all that there are.
    fn want(&mut self) -> Want {
        let all = [WantNeed::Yes, WantNeed::Finger, WantNeed::Bypass, WantNeed::Other];
        let needs = [all[self.pick(9) % 4], all[self.pick(9) % 4]];
        let covers = if self.one_in(2) { WantCovers::SameCall } else { WantCovers::ThisCall };
        let count = if self.one_in(3) { 2 } else { 1 };
        Want { covers, ..want(&needs[..count]) }
    }

    /// An answer to what an agent of `book` waits for, or now and then to anything.
    fn permit(&mut self, book: &Book) -> String {
        let open = self.pick(book.wants.len().clamp(1, 4) as u64);
        let ((agent, request), asked) = match book.wants.iter().nth(open) {
            Some((at, want)) if !self.one_in(8) => (*at, want.clone()),
            _ => ((self.agent(), self.below(9)), self.want()),
        };
        let answer = match self.below(8) {
            0 | 1 => PermitAnswer::Deny,
            2 | 3 => PermitAnswer::AllowSame,
            _ => PermitAnswer::AllowOnce,
        };
        let by = match self.below(8) {
            0 => PermitBy::Rule,
            1 => PermitBy::Person,
            2..=4 => PermitBy::Bypass,
            _ if asked.needs.contains(&WantNeed::Bypass) => PermitBy::Bypass,
            _ => PermitBy::Person,
        };
        let line =
            line(name::PERMIT, &PermitAgent { agent, request, ..permit(&asked, answer, by) });
        if self.one_in(4) { format!("else {line}") } else { line }
    }

    /// Where a home has the bypass mode on: mostly one more or one less than before.
    fn mode(&mut self) -> String {
        if self.turned_on == 0 && self.one_in(2) {
            self.turned_on = 1;
            return "shows".to_owned();
        }
        if self.on.len() > 3 || (self.one_in(3) && !self.on.is_empty()) {
            let off = self.pick(self.on.len() as u64);
            self.on.remove(off);
        } else {
            let many = if self.one_in(60) { MAX_BYPASSES } else { 1 };
            for _ in 0..many {
                self.turned_on += 1;
                let back = if self.one_in(8) { self.below(self.turned_on.min(4)) } else { 0 };
                let id = BypassId::from_parts(1, u128::from(self.turned_on - back));
                let covers = match self.below(12) {
                    0 => BypassCovers::Other,
                    1..=5 => BypassCovers::One { agent: self.agent() },
                    _ => BypassCovers::All,
                };
                let seconds = u32::try_from(self.below(600)).unwrap();
                let ends = match self.below(12) {
                    0 => BypassEnds::Other,
                    1..=7 => BypassEnds::After { seconds },
                    _ => BypassEnds::TurnedOff,
                };
                self.on.push(Bypass { id, covers, ends });
            }
        }
        let line = line(name::MODE, &ModeNow { bypass: self.on.clone() });
        let line = if self.one_in(5) { format!("else {line}") } else { line };
        // Mostly somebody can read there what is on.
        let reads = (0..self.below(4)).map(|_| format!("\nreads {}", self.below(5)));
        let reads: String = reads.collect();
        line + &reads
    }

    /// Something else happens with it, at either computer.
    fn around_the_mode(&mut self) -> String {
        match self.below(14) {
            0 | 1 => "shows".to_owned(),
            2 if self.one_in(20) => "hides".to_owned(),
            3 | 4 => format!("off {}", self.below(4)),
            5 | 6 => "hears".to_owned(),
            7 => format!("waits {}", self.below(40)),
            8 | 9 => format!("reads {}", self.below(5)),
            10 => if self.one_in(2) { "forgets" } else { "else forgets" }.to_owned(),
            11 if self.one_in(3) => format!("anew\nup {}", self.run),
            _ => {
                let number = self.turned_on - self.below(self.turned_on.min(4) + 1);
                let bypass = BypassId::from_parts(1, u128::from(number));
                line("over", &ModeEnded { bypass })
            }
        }
    }

    fn pick(&mut self, limit: u64) -> usize {
        usize::try_from(self.below(limit)).unwrap()
    }

    fn event(&mut self) -> AgentEvent {
        let text = self.text();
        match self.below(16) {
            0 => AgentEvent::Ended { reason: AgentEnd::Exited },
            1 => AgentEvent::Started { model: None, folder: Some(text) },
            2 => AgentEvent::TurnEnded { failed: false, summary: text },
            3 => AgentEvent::Asked { parts: vec![QuestionPart { text, choices: Vec::new() }] },
            4 => AgentEvent::Settled { question: self.below(6), answered: false },
            5 => AgentEvent::Permitted { request: self.below(9), how: PermitEnd::Expired },
            6..=9 => AgentEvent::Wants(self.want()),
            10 => {
                let input = Untrusted::new(json!({ "in": text.get() }));
                AgentEvent::ToolUsed { id: text.clone(), tool: text, input }
            }
            _ => AgentEvent::Said { text },
        }
    }

    fn request(&mut self, book: &Book) -> String {
        let agent = self.agent();
        let input = AgentInputId::from_parts(1, u128::from(self.below(3)));
        match self.below(16) {
            0..=2 => {
                // Most of a crowd end at once, since only so many may run.
                let (many, stay) = if self.crowds && self.one_in(3) { (60, 12) } else { (1, 2) };
                let started = (0..many).map(|_| {
                    self.started += 1;
                    let agent = AgentId::from_parts(1, u128::from(self.started));
                    let started = line(name::START, &start(agent));
                    let stopped = line(name::STOP, &OneAgent { agent });
                    if self.one_in(stay) { started } else { format!("{started}\n{stopped}") }
                });
                started.collect::<Vec<_>>().join("\n")
            }
            3 => line(name::START, &start(agent)),
            4 | 5 => line(name::TELL, &TellAgent { agent, input, text: "more".to_owned() }),
            6 => {
                let (question, answers) = (self.below(6), vec!["yes".to_owned()]);
                line(name::ANSWER, &AnswerAgent { agent, question, answers })
            }
            7 => line(name::READ, &ReadAgent { agent, after: self.or_odd(0), limit: 3 }),
            8 | 9 => line(name::INTERRUPT, &InterruptAgent { agent, input }),
            10 => line(name::STOP, &OneAgent { agent }),
            11..=14 => self.permit(book),
            _ => format!("{} {{}}", name::LIST),
        }
    }

    /// An entry of `agent`'s, the one with this number or another.
    fn entry(&mut self, seq: u64) -> AgentEntry {
        AgentEntry { seq: self.or_odd(seq), at: WallTime(0), event: self.event() }
    }

    fn seen(&mut self, id: AgentId) -> Agent {
        let last = self.last.get(&id).copied().unwrap_or_default();
        // Mostly one that leaves open what was told.
        let wants = (!self.one_in(4)).then(|| self.or_odd(1));
        Agent {
            id,
            route: Route::CLAUDE,
            label: Untrusted::new(String::new()),
            folder: Untrusted::new(String::new()),
            state: if self.one_in(6) { AgentState::Ended } else { AgentState::Working },
            since: None,
            question: None,
            wants,
            home: None,
            last: self.or_odd(last),
        }
    }

    /// The other computer's answer to `asked`, or to something else.
    fn answer(&mut self, asked: &Open) -> String {
        let (name, with): (String, Body) = serde_json::from_str(&asked.key).unwrap();
        if self.one_in(8) {
            return "{}".to_owned();
        }
        if let Some(ReadAgent { agent, after, .. }) = read(&with) {
            let agent = if self.one_in(8) { self.agent() } else { agent };
            let last = self.last.get(&agent).copied().unwrap_or_default();
            let many = if self.one_in(30) { 300 } else { last.saturating_sub(after).min(4) };
            let entries = (1..=many).map(|more| self.entry(after.saturating_add(more))).collect();
            let page = AgentPage { agent: self.seen(agent), first_kept: 1, entries };
            return serde_json::to_string(&page).unwrap();
        }
        if name == name::LIST {
            let ids: Vec<_> = (0..self.below(8)).map(|_| self.agent()).collect();
            let agents = ids.into_iter().map(|id| self.seen(id)).collect();
            return serde_json::to_string(&AgentList { routes: Vec::new(), agents }).unwrap();
        }
        if name == name::MODE {
            let mut now: ModeNow = read(&with).unwrap();
            if self.one_in(4) {
                now.bypass.pop();
            }
            if let Some(one) = now.bypass.first_mut().filter(|_| self.one_in(8)) {
                *one = match self.below(3) {
                    0 => Bypass { covers: BypassCovers::Other, ..*one },
                    1 => Bypass { ends: BypassEnds::Other, ..*one },
                    _ => Bypass { covers: BypassCovers::One { agent: self.agent() }, ..*one },
                };
            }
            return serde_json::to_string(&now).unwrap();
        }
        self.answers += 1;
        let answer = json!({ "answer": self.answers });
        let agent = with.get("agent").and_then(|agent| serde_json::from_value(agent.clone()).ok());
        match agent.filter(|_| !self.one_in(3)) {
            Some(agent) => {
                let agent = if self.one_in(8) { self.agent() } else { agent };
                let label = Untrusted::new(answer.to_string());
                serde_json::to_string(&Agent { label, ..self.seen(agent) }).unwrap()
            }
            None => answer.to_string(),
        }
    }

    fn line(&mut self, Both { book, home, .. }: &Both) -> String {
        let at = self.below(3);
        let asked = usize::try_from(at).ok().and_then(|at| home.open.values().nth(at));
        match (self.below(24), asked) {
            (0..=2, _) => self.request(book),
            (3 | 4, _) => line("did", &json!({ "agent": self.agent(), "event": self.event() })),
            (5..=8, _) => {
                let agent = self.agent();
                let last = self.last.entry(agent).or_default();
                *last += 1;
                let last = *last;
                line("entry", &AgentNews { agent, entry: self.entry(last) })
            }
            (9..=14, Some(asked)) => format!("ok {at} {}", self.answer(asked)),
            (15, _) => format!("no {at} {}", if self.one_in(2) { NO_AGENT } else { BUSY }),
            (16, _) => format!("late {at}"),
            (17, _) if self.one_in(3) || home.run.is_none() => {
                if self.one_in(3) {
                    self.run += 1;
                    self.last.clear();
                }
                format!("up {}", self.run)
            }
            (18, _) => format!("ends {at}"),
            (19, _) => format!("leaves {at}"),
            (20 | 21, _) => self.mode(),
            (22, _) => self.around_the_mode(),
            (23, _) => self.permit(book),
            _ => String::new(),
        }
    }
}

fn start(agent: AgentId) -> StartAgent {
    StartAgent {
        agent,
        route: Route::CLAUDE,
        label: "fixer".to_owned(),
        folder: "~/work".to_owned(),
        model: None,
        task: "fix it".to_owned(),
    }
}

/// How often each thing happened: what is counted in [`Seen`] in its order, but that somebody was
/// turned away last, and before that what is counted in [`Settled`].
fn add(all: &mut [u32; 22], Both { book, home, .. }: &Both) {
    let Seen { news, wants, settled, lost, gone, .. } = home.seen;
    let Seen { answered, refused, restarted, given_up, turned_away, .. } = home.seen;
    let Seen { shown, early, kept_back, overtaken, anew, running, .. } = home.seen;
    let seen = [news, wants, settled, lost, gone, answered, refused, restarted, given_up];
    let seen = seen.into_iter().chain([shown, early, kept_back, overtaken, anew, running]);
    let Settled { allowed, by_mode, no_mode, not_yours, again, forgot } = book.seen;
    let seen = seen.chain([allowed, by_mode, no_mode, not_yours, again, forgot, turned_away]);
    all.iter_mut().zip(seen).for_each(|(all, more)| *all += more);
}

#[test]
fn whatever_two_computers_say_about_agents_every_rule_holds() {
    let (mut all, mut most) = ([0; 22], 0);
    for seed in SEEDS {
        let mut draw = Draw { state: seed, crowds: seed % 4 == 0, ..Draw::default() };
        let mut both = Both::default();
        let mut lines = 0;
        while lines < MAX_LINES {
            for line in draw.line(&both).lines().take(MAX_LINES - lines) {
                let held = both.takes(line.as_bytes());
                held.unwrap_or_else(|broken| panic!("seed {seed}, line {lines}: {broken}: {line}"));
                lines += 1;
            }
        }
        add(&mut all, &both);
        most = most.max(both.book.last.len());
    }
    assert!(all.iter().all(|times| *times > 15), "{all:?}");
    assert!(most > MAX_AGENTS, "a book that was full made room: {most}");
}

#[test]
fn the_seeds_of_the_target_get_far() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/mesh_agents");
    let mut all = [0; 22];
    for seed in std::fs::read_dir(corpus).unwrap() {
        let mut both = Both::default();
        for line in std::fs::read(seed.unwrap().path()).unwrap().split(|byte| *byte == b'\n') {
            both.takes(line).unwrap();
        }
        add(&mut all, &both);
    }
    // None is long enough for somebody to be turned away.
    assert!(all[..21].iter().all(|times| *times > 0), "{all:?}");
}
