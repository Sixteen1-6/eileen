//! The `mesh_agents` target's oracle: what two computers say about agents, both ways. Each line of
//! the input is a word and what goes with it:
//!
//! - `agent.<name> {…}`: somebody asks for it. The book of a computer that runs agents settles it,
//!   and a home makes it of another computer. With `agent.mode` the user has the bypass mode on.
//! - `else agent.<name> {…}`: another computer than that home asks the book for it.
//! - `did {"agent": …, "event": …}`: an agent of that book did something.
//! - `shows`, `hides`: something there begins to show the bypass mode, or nothing does any more.
//!   `reads <at>`, `off <at>`: somebody there can read the one in this place, or ends it. `hears`:
//!   its homes hear what ended.
//! - `forgets`: that book's computer forgets the home, or with `else ` the other one.
//! - `up <run>`: the home has a new connection, to this run of the other computer. `anew`: it has
//!   forgotten that computer and is paired with it again.
//! - `entry {…}`: the other computer tells an entry. `ok <at> {…}`, `no <at> <code>` and `late <at>`:
//!   it answers the open request in this place, refuses it, or takes too long.
//! - `over {…}`: the other computer says that a bypass mode has ended there.
//! - `ends <at>`, `leaves <at>`: the time of the caller in this place is over, or it is gone.
//! - `waits <seconds>`: nothing happens at either for so long.

mod known;
mod modes;
mod seen;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEnd, AgentEntry, AgentEvent, AgentList, AgentNews, AgentPage, MAX_TEXT_BYTES, ModeEnded,
    ModeNow, OneAgent, PermitAgent, PermitAnswer, PermitBy, RouteOffer, Want, WantCovers, WantNeed,
    name,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::oneshot::{self, error::TryRecvError};

use self::known::Known;
use self::modes::{Here, There};
use self::seen::{Seen, Settled};
use crate::agents::{
    Agents, MAX_AGENTS, MAX_OPEN_WANTS, MAX_RUNNING, NO_MODE, NOT_YOURS, Order, is_within,
};
use crate::backend::{Happened, MeshError};
use crate::link::MAX_MESSAGE_BYTES;
use crate::mode::Taken;
use crate::node::{AskError, BUSY, Body, Heard, MAX_OPEN, MachineId, Refusal, RunId};
use crate::permit;
use crate::remote::{Answer, CARRY_DEADLINE, MAX_CARRIED, MAX_READS, MAX_WANTS, State};

/// Both computers forget the oldest of what they remember. The input ends before any of it is due.
const MAX_LINES: usize = 1000;

type Broken = &'static str;

pub(super) fn holds(data: &[u8]) -> Result<(), Broken> {
    let mut both = Both::default();
    data.split(|byte| *byte == b'\n').take(MAX_LINES).try_for_each(|line| both.takes(line))
}

/// The two computers.
#[derive(Default)]
struct Both {
    book: Book,
    home: Home,
    /// Every bypass mode that was named.
    named: BTreeSet<BypassId>,
}

impl Both {
    fn takes(&mut self, line: &[u8]) -> Result<(), Broken> {
        let Ok(line) = str::from_utf8(line) else { return Ok(()) };
        let (from, line) = line.strip_prefix("else ").map_or((HOME, line), |line| (ELSE, line));
        let (word, with) = line.split_once(' ').unwrap_or((line, ""));
        if word.starts_with("agent.") {
            let with: Body = serde_json::from_str(with).unwrap_or_default();
            if let Some(ModeNow { bypass }) = read(&with) {
                self.named.extend(bypass.iter().map(|one| one.id));
            }
            if self.named.len() > MAX_LINES {
                return Ok(());
            }
            self.book.asked(from, word, &with)?;
            return if from == HOME { self.home.asked(word, with) } else { Ok(()) };
        }
        match word {
            "did" => {
                let Ok(Did { agent, event }) = serde_json::from_str(with) else { return Ok(()) };
                self.book.did(agent, event)
            }
            "shows" | "hides" | "reads" | "off" | "hears" => {
                self.book.mode(word, with.parse().unwrap_or(0))
            }
            "forgets" => self.book.forgets(from),
            "waits" => {
                let time = Duration::from_secs(with.parse::<u32>().unwrap_or(0).into());
                self.book.now += time;
                self.home.now += time;
                self.book.mode(word, 0)?;
                self.home.takes(word, "")
            }
            _ => self.home.takes(word, with),
        }
    }
}

#[derive(Deserialize)]
struct Did {
    agent: AgentId,
    event: AgentEvent,
}

/// The two computers that ask a book, by what their ids are made of.
const HOME: u8 = 1;
const ELSE: u8 = 2;

fn machine(from: u8) -> MachineId {
    MachineId::from_random([from; 16])
}

/// A computer that runs agents.
#[derive(Default)]
struct Book {
    agents: Agents,
    /// The requests that gave an order.
    ordered: BTreeSet<String>,
    /// The number of each agent's last entry, and whether that was its end.
    last: BTreeMap<AgentId, (u64, bool)>,
    /// Which computer started each agent.
    started: BTreeMap<AgentId, u8>,
    /// What each agent waits for, by the number of its entry.
    wants: BTreeMap<(AgentId, u64), Want>,
    /// A second for each request.
    now: Duration,
    /// Where its homes have the bypass mode on.
    modes: There,
    seen: Settled,
}

impl Book {
    /// Every request is asked twice in a row, as after a cut.
    fn asked(&mut self, from: u8, name: &str, with: &Body) -> Result<(), Broken> {
        self.now += Duration::from_secs(1);
        self.mode("waits", 0)?;
        if name == name::MODE {
            return self.said(from, with);
        }
        let offers = [RouteOffer { route: Route::CLAUDE, version: None }];
        let asker = machine(from);
        let mut ask = || self.agents.ask(Some(&asker), name, with.clone(), &offers, WallTime(0));
        let settled = match (ask(), ask()) {
            (Ok(first), Ok(again)) if again.order.is_none() && again.news.is_empty() => {
                if first.answer != again.answer {
                    return Err("the same request again got another answer");
                }
                first
            }
            (Err(first), Err(again)) if first == again => {
                self.seen.not_yours += u32::from(first.code == NOT_YOURS);
                if first.code != NO_MODE {
                    return Ok(());
                }
                self.seen.no_mode += 1;
                let covers = |permit: PermitAgent| self.modes.covers(from, permit.agent);
                let wrong = read(with).is_none_or(covers);
                return if wrong { Err("a yes by the mode was not taken") } else { Ok(()) };
            }
            _ => return Err("the same request again was settled in another way"),
        };
        let listed = read(&settled.answer).map_or_else(Vec::new, |list: AgentList| list.agents);
        if self.agents.running() > MAX_RUNNING
            || listed.len() > MAX_AGENTS
            || Value::Object(settled.answer).to_string().len() > MAX_MESSAGE_BYTES
        {
            return Err("too many agents, or an answer that no message carries");
        }
        if listed.iter().any(|agent| agent.wants != self.waits(agent.id).next()) {
            return Err("an agent is said to wait for something else than it does");
        }
        let Some(order) = settled.order else {
            let quiet = settled.news.is_empty();
            return if quiet { Ok(()) } else { Err("news of a request that asks nothing") };
        };
        let agent = order.agent();
        if read(with).is_none_or(|named: OneAgent| named.agent != agent) {
            return Err("an order for an agent that the request does not name");
        }
        let starts = matches!(order, Order::Start(_));
        if !self.ordered.insert(key(name, with)) || starts && self.last.contains_key(&agent) {
            return Err("the same was ordered twice");
        }
        if starts {
            self.started.insert(agent, from);
        }
        if let Order::Permit(permit) = &order {
            self.may_permit(from, permit)?;
        }
        self.recorded(agent, &settled.news)?;
        match order {
            Order::Start(_) => self.did(agent, AgentEvent::Started { model: None, folder: None }),
            Order::Stop(_) => self.did(agent, AgentEvent::Ended { reason: AgentEnd::Stopped }),
            Order::Tell(_) | Order::Answer(_) | Order::Permit(_) | Order::Interrupt(_) => Ok(()),
        }
    }

    /// Whether the agent may hear this answer: from its home alone, about what it waits for, and a
    /// yes only from whom that needs and to all of what the agent wants.
    fn may_permit(&mut self, from: u8, permit: &PermitAgent) -> Result<(), Broken> {
        if self.started.get(&permit.agent) != Some(&from) {
            return Err("an agent heard the answer of another computer than its home");
        }
        let Some(want) = self.wants.get(&(permit.agent, permit.request)) else {
            return Err("an agent heard an answer to nothing that it waits for");
        };
        if permit.answer == PermitAnswer::Deny {
            return Ok(());
        }
        let needs = |need| want.needs.contains(&need);
        let (yes, finger) = (needs(WantNeed::Yes), needs(WantNeed::Finger));
        let enough = match (permit.by, needs(WantNeed::Bypass)) {
            (PermitBy::Person, false) => yes || finger,
            (PermitBy::Bypass, false) => yes && !finger,
            (PermitBy::Bypass, true) => true,
            (PermitBy::Person, true) | (PermitBy::Rule | PermitBy::Other, _) => false,
        };
        let whole = permit::digest(want).is_some_and(|digest| digest == permit.shown);
        let offered = match permit.answer {
            PermitAnswer::AllowOnce => true,
            PermitAnswer::AllowSame => {
                permit.by == PermitBy::Person && !finger && want.covers == WantCovers::SameCall
            }
            PermitAnswer::Deny | PermitAnswer::Other => false,
        };
        if !offered || !enough || needs(WantNeed::Other) || !whole {
            return Err("an agent heard a yes that is none");
        }
        let by_mode = permit.by == PermitBy::Bypass;
        if by_mode && !self.modes.covers(from, permit.agent) {
            return Err("an agent heard a yes by a mode that is not on for it");
        }
        self.seen.allowed += 1;
        self.seen.by_mode += u32::from(by_mode);
        Ok(())
    }

    /// The numbers of what this agent waits for, the oldest first.
    fn waits(&self, agent: AgentId) -> impl Iterator<Item = u64> {
        self.wants.range((agent, 0)..=(agent, u64::MAX)).map(|((_, number), _)| *number)
    }

    fn did(&mut self, agent: AgentId, event: AgentEvent) -> Result<(), Broken> {
        let entries = self.agents.record(agent, event, WallTime(0));
        self.recorded(agent, &entries)
    }

    fn recorded(&mut self, agent: AgentId, entries: &[AgentEntry]) -> Result<(), Broken> {
        for AgentEntry { seq, event, .. } in entries {
            let (last, ended) = self.last.get(&agent).copied().unwrap_or_default();
            if ended || *seq != last + 1 || !fits(event) {
                return Err("an entry after the end, out of turn or past the limits was recorded");
            }
            let ends = matches!(event, AgentEvent::Ended { .. });
            self.last.insert(agent, (*seq, ends));
            if ends {
                self.modes.gone(agent);
            }
            self.waited(agent, *seq, event)?;
        }
        if self.waits(agent).count() > MAX_OPEN_WANTS {
            return Err("an agent waits for too many things at once");
        }
        Ok(())
    }

    /// Everything an agent waits for ends once, at the latest with its turn.
    fn waited(&mut self, agent: AgentId, seq: u64, event: &AgentEvent) -> Result<(), Broken> {
        if let AgentEvent::Wants(want) = event {
            self.wants.insert((agent, seq), want.clone());
        } else if let AgentEvent::Permitted { request, .. } = event {
            self.wants.remove(&(agent, *request)).ok_or("something ended that nobody waits for")?;
        } else if matches!(event, AgentEvent::TurnEnded { .. } | AgentEvent::Ended { .. })
            && self.waits(agent).next().is_some()
        {
            return Err("an agent still waits for something after its turn");
        }
        Ok(())
    }
}

/// Somebody who waits for an answer, and what they asked for.
struct Caller {
    key: String,
    page: bool,
    number: u64,
    answer: oneshot::Receiver<Answer>,
}

/// What became of a request, however many asked for the same.
#[derive(Default)]
struct Became {
    /// Whether it only reads. The home asks for the same by itself, and of any run.
    reads: bool,
    /// How many asked for it.
    asked: u32,
    /// How often it was made, ever and of this run, and how many of this run's were refused.
    made: u32,
    made_now: u32,
    refused_now: u32,
    /// Whether a run that is over may have done it.
    before: bool,
    /// Whether somebody gave it up on its way. A refusal that comes after that goes unheard.
    unsure: bool,
    /// Every answer there was.
    answers: Vec<Result<Body, Refusal>>,
    /// How many of this run's were not refused when the last of them came. It may have done one.
    not_refused: u32,
}

/// A request on its way.
struct Open {
    key: String,
    /// Whether it is for a page.
    page: bool,
    /// Whether somebody asked for it, and never the home for itself.
    order: bool,
}

/// A home whose computer says whatever the input says.
#[derive(Default)]
struct Home {
    state: State,
    /// A second for each line.
    now: Duration,
    run: Option<u8>,
    connected: bool,
    /// The home's own request for a list over this connection, and whether the other computer ever
    /// answered one. Nobody's request is made before.
    list: Option<u64>,
    listed: bool,
    /// The requests of this connection, by their ids.
    open: BTreeMap<u64, Open>,
    id: u64,
    callers: Vec<Caller>,
    became: BTreeMap<String, Became>,
    /// The agents of the other computer, and the entries it gave of each.
    known: Known,
    given: BTreeSet<(AgentId, u64)>,
    /// The last entry of each agent that was told, or told as lost.
    told: BTreeMap<AgentId, u64>,
    gone: BTreeSet<AgentId>,
    /// What was told that an agent wants, and not that it ended.
    wants: BTreeSet<(AgentId, u64)>,
    modes: Here,
    taken: Taken,
    seen: Seen,
}

impl Home {
    fn asked(&mut self, name: &str, with: Body) -> Result<(), Broken> {
        self.ticks();
        if name == name::MODE {
            // It is what the user has on, and no request that waits.
            if let Some(ModeNow { bypass }) = read(&with) {
                self.modes.set(&bypass, self.now);
                self.state.mode(bypass, &mut self.taken);
            }
            return self.goes_on(Vec::new());
        }
        let (key, reads, page) = (key(name, &with), reads(name), is_page(name, &with));
        let (asker, answer) = oneshot::channel();
        // One on its way keeps its place when its caller is gone.
        let full = self.callers.len() + self.open.len() >= MAX_CARRIED;
        match self.state.ask(name, with, asker, self.now) {
            Some(number) => {
                let became = self.became.entry(key.clone()).or_default();
                (became.reads, became.asked) = (reads, became.asked + 1);
                self.callers.push(Caller { key, page, number, answer });
            }
            None if full => self.seen.turned_away += 1,
            None => return Err("a request was refused though there was a place for it"),
        }
        self.goes_on(Vec::new())
    }

    fn ticks(&mut self) {
        self.now += Duration::from_secs(1);
        self.state.at(self.now);
    }

    /// One of the words that are not a request.
    fn takes(&mut self, word: &str, with: &str) -> Result<(), Broken> {
        self.ticks();
        let (first, rest) = with.split_once(' ').unwrap_or((with, ""));
        let at: usize = first.parse().unwrap_or(0);
        let place = self.open.keys().nth(at).copied();
        let happened = match (word, place) {
            ("up", _) => self.links(u8::try_from(at).unwrap_or(u8::MAX)),
            ("anew", _) => {
                self.forgets();
                Vec::new()
            }
            ("ends", _) if at < self.callers.len() => {
                let Caller { key, number, .. } = self.callers.remove(at);
                let made = self.state.give_up(number).ok_or("a request ended unheard")?;
                self.seen.given_up += 1;
                let away = || MeshError::Away(String::new());
                self.is_true_of(&key, &if made { MeshError::NoAnswer } else { away() })?;
                let became = self.became.entry(key).or_default();
                became.unsure |= made && !became.reads;
                Vec::new()
            }
            ("leaves", _) if at < self.callers.len() => {
                self.callers.remove(at);
                Vec::new()
            }
            ("entry", _) if self.connected => {
                let with: Body = serde_json::from_str(with).unwrap_or_default();
                if let Some(AgentNews { agent, entry }) = read(&with) {
                    self.known.names(agent);
                    self.given.insert((agent, entry.seq));
                }
                let happened =
                    self.state.heard(Heard::Event { name: name::ENTRY.to_owned(), with });
                self.asks_for(&happened)?;
                happened
            }
            ("over", _) if self.connected => {
                let with: Body = serde_json::from_str(with).unwrap_or_default();
                if let Some(ModeEnded { bypass }) = read(&with) {
                    self.modes.ended(bypass);
                }
                self.state.heard(Heard::Event { name: name::MODE_ENDED.to_owned(), with })
            }
            ("ok", Some(id)) => {
                self.answers(id, Ok(serde_json::from_str(rest).unwrap_or_default()))
            }
            ("no", Some(id)) => self.answers(id, Err(Refusal::new(rest, ""))),
            ("late", Some(id)) => {
                self.open.remove(&id);
                self.seen.overtaken += u32::from(self.modes.answered(id, None, self.now));
                self.state.heard(Heard::Expired(id))
            }
            _ => Vec::new(),
        };
        self.goes_on(happened)
    }

    fn links(&mut self, run: u8) -> Vec<Happened> {
        self.open.clear();
        (self.id, self.list, self.connected) = (0, None, true);
        let other_run = self.run.replace(run).is_some_and(|before| before != run);
        self.modes.up(other_run, self.now);
        if other_run {
            for became in self.became.values_mut() {
                became.before |= became.made_now > became.refused_now;
                (became.made_now, became.refused_now) = (0, 0);
            }
        }
        let since = self.now.saturating_sub(CARRY_DEADLINE);
        self.state.up(&RunId::from_random([run; 16]), since)
    }

    fn answers(&mut self, id: u64, answer: Result<Body, Refusal>) -> Vec<Happened> {
        let open = self.open.remove(&id);
        if let Ok(answer) = &answer {
            if let Some(AgentList { agents, .. }) = read(answer) {
                let own = self.list == Some(id);
                // Of one that is in it twice, what comes first counts.
                let agents = agents.iter().rev().map(|agent| (agent.id, agent));
                for agent in agents.collect::<BTreeMap<_, _>>().values() {
                    self.known.is(agent, own);
                }
                self.listed |= own;
            }
            if let Some(AgentPage { agent, entries, .. }) = read(answer) {
                self.known.is(&agent, false);
                self.given.extend(entries.iter().map(|entry| (agent.id, entry.seq)));
            }
            if let Some(agent) = read(answer) {
                let order = open.as_ref().is_some_and(|open| open.order);
                self.known.is(&agent, order && self.listed);
            }
        }
        self.seen.overtaken += u32::from(self.modes.answered(id, Some(&answer), self.now));
        if let Some(Open { key, .. }) = open {
            let became = self.became.entry(key).or_default();
            became.refused_now += u32::from(answer.is_err());
            became.not_refused = became.made_now.saturating_sub(became.refused_now);
            became.answers.push(answer.clone());
        }
        self.state.heard(Heard::Answer { id, answer })
    }

    /// Checks what was told, has everything made that is wanted now, and hears the callers out.
    fn goes_on(&mut self, happened: Vec<Happened>) -> Result<(), Broken> {
        for what in happened {
            self.wanted(&what);
            self.is_told(what)?;
        }
        if self.connected {
            self.make()?;
        }
        for mut caller in std::mem::take(&mut self.callers) {
            match caller.answer.try_recv() {
                Ok(answer) => self.hears(&caller.key, answer)?,
                Err(TryRecvError::Empty) => self.callers.push(caller),
                Err(TryRecvError::Closed) => return Err("somebody waits for a forgotten request"),
            }
        }
        let full = self.pages() >= MAX_READS;
        let made = |caller: &Caller| {
            (caller.page && full)
                || self.open.values().any(|open| open.key == caller.key)
                || (self.modes.waits() && by_mode(&caller.key).is_some())
        };
        if self.listed && self.open.len() < MAX_OPEN && !self.callers.iter().all(made) {
            return Err("somebody waits for a request that is not on its way");
        }
        let can = self.connected && self.open.len() < MAX_OPEN;
        let knows = |agent| self.known.knows(agent);
        let (shown, early) = self.modes.is_right(&self.state, self.now, can, knows)?;
        self.seen.shown += shown;
        self.seen.early += early;
        self.seen.running += self.known.is_right(&self.state)?;
        self.asks_for_what_is_open()
    }

    /// Keeps what the agents want, by what was told of them alone.
    fn wanted(&mut self, what: &Happened) {
        let (agent, ended) = match what {
            Happened::News(AgentNews { agent, entry }) => {
                if matches!(entry.event, AgentEvent::Wants(_)) {
                    self.wants.insert((*agent, entry.seq));
                } else if let AgentEvent::Permitted { request, .. } = entry.event {
                    self.wants.remove(&(*agent, request));
                }
                (agent, matches!(entry.event, AgentEvent::Ended { .. }))
            }
            Happened::Gone { agent } => (agent, true),
            Happened::Lost { agent, .. } => (agent, false),
            Happened::Up | Happened::Away => return,
        };
        self.known.tells(*agent, ended);
        self.wants.retain(|(wants, _)| !ended || wants != agent);
    }

    /// Somebody is asked for what an agent has just come to want, unless too much is open.
    fn asks_for(&self, happened: &[Happened]) -> Result<(), Broken> {
        let open = self.state.wants();
        for what in happened {
            if let Happened::News(AgentNews { agent, entry }) = what
                && matches!(entry.event, AgentEvent::Wants(_))
                && open.len() < MAX_WANTS
                && !open.iter().any(|open| (open.agent, open.request) == (*agent, entry.seq))
            {
                return Err("nobody is asked for what an agent wants");
            }
        }
        Ok(())
    }

    /// Nobody is asked for what no agent wants any more, or never wanted.
    fn asks_for_what_is_open(&self) -> Result<(), Broken> {
        let open = self.state.wants();
        let told = open.iter().all(|open| self.wants.contains(&(open.agent, open.request)));
        if !told || open.len() > MAX_WANTS || !open.iter().all(|open| is_within(&open.want)) {
            return Err("somebody is asked for what no agent wants");
        }
        Ok(())
    }

    fn pages(&self) -> usize {
        self.open.values().filter(|open| open.page).count()
    }

    fn is_told(&mut self, what: Happened) -> Result<(), Broken> {
        let (agent, until) = match what {
            Happened::News(AgentNews { agent, entry }) => {
                self.seen.news += 1;
                self.seen.wants += u32::from(matches!(entry.event, AgentEvent::Wants(_)));
                if !self.given.contains(&(agent, entry.seq)) {
                    return Err("an entry was told that nobody gave for this agent");
                }
                if !fits(&entry.event) {
                    return Err("an entry past the limits was told");
                }
                (agent, Some(entry.seq))
            }
            Happened::Lost { agent, until } => {
                self.seen.lost += 1;
                (agent, Some(until))
            }
            Happened::Gone { agent } => {
                self.seen.gone += 1;
                (agent, None)
            }
            Happened::Up | Happened::Away => return Err("that is for its keeper to say"),
        };
        if !self.known.are_few() {
            // The home may have forgotten some that are gone.
            return Ok(());
        }
        if self.gone.contains(&agent) {
            return Err("something was told of an agent that is gone");
        }
        let in_order = match until {
            None => self.gone.insert(agent),
            Some(until) => self.told.insert(agent, until).unwrap_or(0) < until,
        };
        if in_order { Ok(()) } else { Err("an entry was told twice or out of order") }
    }

    fn make(&mut self) -> Result<(), Broken> {
        let (open, id) = (self.open.len(), &mut self.id);
        let mut made = Vec::new();
        self.state.make(|name, with| {
            if open + made.len() >= MAX_OPEN {
                return Err(AskError::Full.into());
            }
            *id += 1;
            made.push((*id, name.to_owned(), with.clone()));
            Ok(*id)
        });
        let knows = |agent| self.known.knows(agent);
        for (id, name, with) in made {
            let key = key(&name, &with);
            let wanted = self.callers.iter().any(|caller| caller.key == key);
            if name == name::MODE {
                self.modes.made(id, &with, self.now, knows)?;
                self.open.insert(id, Open { key, page: false, order: false });
                continue;
            }
            if self.modes.goes_first(self.now, knows) {
                return Err("something was asked before the bypass mode was said");
            }
            if name != name::LIST && self.list.is_none() {
                return Err("something was asked before the list");
            }
            self.list.get_or_insert(id);
            if !wanted && !reads(&name) {
                return Err("a request was made that nobody waits for");
            }
            if wanted {
                let became = self.became.entry(key.clone()).or_default();
                if became.before {
                    return Err("what an earlier run may have done was asked of a later one");
                }
                // One that was made before may have been taken, and is asked again for its answer.
                let covers = |agent| self.modes.covers(agent, self.now);
                if became.made == 0 && !by_mode(&key).is_none_or(covers) {
                    return Err("a yes went out by a mode that is not shown for that agent");
                }
                became.made += 1;
                became.made_now += u32::from(!became.reads);
            }
            let (page, order) = (is_page(&name, &with), !reads(&name));
            self.open.insert(id, Open { key, page, order });
        }
        if self.pages() > MAX_READS {
            return Err("too many pages at once");
        }
        Ok(())
    }

    fn hears(&mut self, key: &str, answer: Answer) -> Result<(), Broken> {
        let answer = match answer {
            Ok(answer) => Ok(answer),
            Err(MeshError::Refused(refusal)) => Err(refusal),
            Err(error) => return self.is_true_of(key, &error),
        };
        self.seen.answered += u32::from(answer.is_ok());
        self.seen.refused += u32::from(answer.is_err());
        if let (Ok(_), Some(PermitAgent { agent, request, .. })) = (&answer, permitted(key)) {
            // As [`crate::remote::Remote::permit`] does.
            self.state.settled(agent, request);
            self.wants.remove(&(agent, request));
            self.seen.settled += 1;
        }
        let given = self.became.get(key).filter(|became| became.answers.contains(&answer));
        let Some(became) = given else {
            let kept_back = answer.is_err_and(|refusal| refusal.code == NO_MODE);
            let covers = |agent| self.modes.waits() || self.modes.covers(agent, self.now);
            if !kept_back || by_mode(key).is_none_or(covers) {
                return Err("somebody got the answer to another request");
            }
            self.seen.kept_back += 1;
            return Ok(());
        };
        // A computer that is closing refuses like this before it looks what it did.
        let unlooked = answer.is_err_and(|refusal| refusal.code == BUSY);
        if unlooked && became.not_refused > 0 {
            return Err("somebody was told no of what may have been done");
        }
        Ok(())
    }

    /// Whether a request may end like this.
    fn is_true_of(&mut self, key: &str, error: &MeshError) -> Result<(), Broken> {
        let became = self.became.entry(key.to_owned()).or_default();
        let is_true = match error {
            MeshError::Restarted => {
                self.seen.restarted += 1;
                became.before || became.unsure
            }
            MeshError::NoAnswer => became.made > 0,
            // Another who asked for the same may have had it made, or the home for itself.
            MeshError::Away(_) => became.made == 0 || became.asked > 1 || became.reads,
            MeshError::NoMachine | MeshError::Refused(_) | MeshError::Unreadable => false,
        };
        if is_true { Ok(()) } else { Err("a request ended with an error that is not true") }
    }
}

/// Tells a request from every other. How much a page brings is up to the home.
fn key(name: &str, with: &Body) -> String {
    let mut with = with.clone();
    if is_page(name, &with)
        && let Some(limit) = with.get_mut("limit")
    {
        *limit = json!(0);
    }
    json!([name, with]).to_string()
}

/// The answer to what an agent wants, if that is what this request gave.
fn permitted(key: &str) -> Option<PermitAgent> {
    let (asked, with): (String, Body) = serde_json::from_str(key).ok()?;
    if asked == name::PERMIT { read(&with) } else { None }
}

/// The agent, if this request is a yes by the bypass mode.
fn by_mode(key: &str) -> Option<AgentId> {
    let permit = permitted(key)?;
    let by_mode = permit.by == PermitBy::Bypass && permit.answer != PermitAnswer::Deny;
    by_mode.then_some(permit.agent)
}

/// Whether a request is for entries, and not for an agent alone.
fn is_page(name: &str, with: &Body) -> bool {
    name == name::READ && with.get("after").and_then(Value::as_u64) != Some(u64::MAX)
}

fn reads(name: &str) -> bool {
    matches!(name, name::LIST | name::READ)
}

fn read<T: DeserializeOwned>(body: &Body) -> Option<T> {
    serde_json::from_value(Value::Object(body.clone())).ok()
}

/// Whether an event is within the limits of the contract.
fn fits(event: &AgentEvent) -> bool {
    fn short(value: &Value) -> bool {
        match value {
            Value::String(text) => text.len() <= MAX_TEXT_BYTES,
            Value::Array(items) => items.iter().all(short),
            Value::Object(fields) => fields.values().all(short),
            Value::Null | Value::Bool(_) | Value::Number(_) => true,
        }
    }
    if let AgentEvent::ToolUsed { input, .. } = event
        && !input.get().is_string()
        && input.get().to_string().len() > MAX_TEXT_BYTES
    {
        return false;
    }
    serde_json::to_value(event).is_ok_and(|event| short(&event))
}
