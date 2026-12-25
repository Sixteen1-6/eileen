//! The `mesh_agents` target's oracle: what two computers say about agents, both ways. Each line of
//! the input is a word and what goes with it:
//!
//! - `agent.<name> {…}`: somebody asks for it. The book of a computer that runs agents settles it,
//!   and a home makes it of another computer.
//! - `did {"agent": …, "event": …}`: an agent of that book did something.
//! - `up <run>`: the home has a new connection, to this run of the other computer.
//! - `entry {…}`: the other computer tells an entry. `ok <at> {…}`, `no <at> <code>` and `late <at>`:
//!   it answers the open request in this place, refuses it, or takes too long.
//! - `ends <at>`, `leaves <at>`: the time of the caller in this place is over, or it is gone.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEnd, AgentEntry, AgentEvent, AgentList, AgentNews, AgentPage, MAX_TEXT_BYTES, OneAgent,
    RouteOffer, name,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::oneshot::{self, error::TryRecvError};

use crate::agents::{Agents, MAX_AGENTS, MAX_RUNNING, Order};
use crate::backend::{Happened, MeshError};
use crate::link::MAX_MESSAGE_BYTES;
use crate::node::{AskError, BUSY, Body, Heard, MAX_OPEN, Refusal, RunId};
use crate::remote::{Answer, CARRY_DEADLINE, MAX_CARRIED, MAX_LEFT, MAX_READS, State};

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
}

impl Both {
    fn takes(&mut self, line: &[u8]) -> Result<(), Broken> {
        let Ok(line) = str::from_utf8(line) else { return Ok(()) };
        let (word, with) = line.split_once(' ').unwrap_or((line, ""));
        if word.starts_with("agent.") {
            let with: Body = serde_json::from_str(with).unwrap_or_default();
            self.book.asked(word, &with)?;
            return self.home.asked(word, with);
        }
        if word != "did" {
            return self.home.takes(word, with);
        }
        let Ok(Did { agent, event }) = serde_json::from_str(with) else { return Ok(()) };
        self.book.did(agent, event)
    }
}

#[derive(Deserialize)]
struct Did {
    agent: AgentId,
    event: AgentEvent,
}

/// A computer that runs agents.
#[derive(Default)]
struct Book {
    agents: Agents,
    /// The requests that gave an order.
    ordered: BTreeSet<String>,
    /// The number of each agent's last entry, and whether that was its end.
    last: BTreeMap<AgentId, (u64, bool)>,
}

impl Book {
    /// Every request is asked twice in a row, as after a cut.
    fn asked(&mut self, name: &str, with: &Body) -> Result<(), Broken> {
        let offers = [RouteOffer { route: Route::CLAUDE, version: None }];
        let mut ask = || self.agents.ask(None, name, with.clone(), &offers, WallTime(0));
        let settled = match (ask(), ask()) {
            (Ok(first), Ok(again)) if again.order.is_none() && again.news.is_empty() => {
                if first.answer != again.answer {
                    return Err("the same request again got another answer");
                }
                first
            }
            (Err(first), Err(again)) if first == again => return Ok(()),
            _ => return Err("the same request again was settled in another way"),
        };
        let listed: Option<AgentList> = read(&settled.answer);
        if self.agents.running() > MAX_RUNNING
            || listed.is_some_and(|list| list.agents.len() > MAX_AGENTS)
            || Value::Object(settled.answer).to_string().len() > MAX_MESSAGE_BYTES
        {
            return Err("too many agents, or an answer that no message carries");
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
        self.recorded(agent, &settled.news)?;
        match order {
            Order::Start(_) => self.did(agent, AgentEvent::Started { model: None, folder: None }),
            Order::Stop(_) => self.did(agent, AgentEvent::Ended { reason: AgentEnd::Stopped }),
            Order::Tell(_) | Order::Answer(_) | Order::Permit(_) | Order::Interrupt(_) => Ok(()),
        }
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
            self.last.insert(agent, (*seq, matches!(event, AgentEvent::Ended { .. })));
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
}

/// A home whose computer says whatever the input says.
#[derive(Default)]
struct Home {
    state: State,
    /// A second for each line.
    now: Duration,
    run: Option<u8>,
    connected: bool,
    /// Whether the other computer ever listed its agents. Nobody's request is made before.
    listed: bool,
    /// The requests of this connection, by their ids.
    open: BTreeMap<u64, Open>,
    id: u64,
    callers: Vec<Caller>,
    became: BTreeMap<String, Became>,
    /// The agents that the other computer named, and the entries it gave of each.
    named: BTreeSet<AgentId>,
    given: BTreeSet<(AgentId, u64)>,
    /// The last entry of each agent that was told, or told as lost.
    told: BTreeMap<AgentId, u64>,
    gone: BTreeSet<AgentId>,
    seen: Seen,
}

/// How often each thing happened.
#[derive(Default)]
struct Seen {
    news: u32,
    lost: u32,
    gone: u32,
    answered: u32,
    refused: u32,
    restarted: u32,
    given_up: u32,
    turned_away: u32,
}

impl Home {
    fn asked(&mut self, name: &str, with: Body) -> Result<(), Broken> {
        self.ticks();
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
                    self.named.insert(agent);
                    self.given.insert((agent, entry.seq));
                }
                self.state.heard(Heard::Event { name: name::ENTRY.to_owned(), with })
            }
            ("ok", Some(id)) => {
                self.answers(id, Ok(serde_json::from_str(rest).unwrap_or_default()))
            }
            ("no", Some(id)) => self.answers(id, Err(Refusal::new(rest, ""))),
            ("late", Some(id)) => {
                self.open.remove(&id);
                self.state.heard(Heard::Expired(id))
            }
            _ => Vec::new(),
        };
        self.goes_on(happened)
    }

    fn links(&mut self, run: u8) -> Vec<Happened> {
        self.open.clear();
        (self.id, self.connected) = (0, true);
        if self.run.replace(run).is_some_and(|before| before != run) {
            for became in self.became.values_mut() {
                became.before |= became.made_now > became.refused_now;
                (became.made_now, became.refused_now) = (0, 0);
            }
        }
        let since = self.now.saturating_sub(CARRY_DEADLINE);
        self.state.up(&RunId::from_random([run; 16]), since)
    }

    fn answers(&mut self, id: u64, answer: Result<Body, Refusal>) -> Vec<Happened> {
        if let Ok(answer) = &answer {
            if let Some(AgentList { agents, .. }) = read(answer) {
                self.named.extend(agents.iter().map(|agent| agent.id));
                // The first request of a connection.
                self.listed |= id == 1;
            }
            if let Some(AgentPage { agent, entries, .. }) = read(answer) {
                self.named.insert(agent.id);
                self.given.extend(entries.iter().map(|entry| (agent.id, entry.seq)));
            }
        }
        if let Some(Open { key, .. }) = self.open.remove(&id) {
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
            (caller.page && full) || self.open.values().any(|open| open.key == caller.key)
        };
        if self.listed && self.open.len() < MAX_OPEN && !self.callers.iter().all(made) {
            return Err("somebody waits for a request that is not on its way");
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
        if self.named.len() > MAX_LEFT {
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
        for (id, name, with) in made {
            let key = key(&name, &with);
            let wanted = self.callers.iter().any(|caller| caller.key == key);
            if id == 1 && name != name::LIST {
                return Err("a connection that does not start with the list");
            }
            if !wanted && !reads(&name) {
                return Err("a request was made that nobody waits for");
            }
            if wanted {
                let became = self.became.entry(key.clone()).or_default();
                if became.before {
                    return Err("what an earlier run may have done was asked of a later one");
                }
                became.made += 1;
                became.made_now += u32::from(!became.reads);
            }
            self.open.insert(id, Open { key, page: is_page(&name, &with) });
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
        let given = self.became.get(key).filter(|became| became.answers.contains(&answer));
        let Some(became) = given else { return Err("somebody got the answer to another request") };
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
