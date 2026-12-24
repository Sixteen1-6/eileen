//! The agents a node runs, as other computers see them (BUILD.md sections 3.3.18 and 6.13, stage
//! S2). It reads no clock and starts nothing: [`Agents::ask`] settles a request and may give an
//! [`Order`] for the caller to carry out, and [`Agents::record`] takes what a session then did.
//!
//! - **Asking twice is asking once.** The asker makes the ids, so a request that comes again
//!   after a lost connection gets the same answer and no second order. One that comes again
//!   with other contents is refused ([`CONFLICT`]).
//! - **Every entry has a number**, one more than the last, and what is dropped to keep within
//!   [`KEPT_ENTRIES`] and [`KEPT_BYTES`] shows in [`AgentPage::first_kept`].
//! - **An answer needs its question open.** It is never kept for a later one, and nothing here
//!   answers a permission request.
//! - An order means "accepted", not "done": what comes of it arrives as entries. A session that
//!   fails to start is recorded as [`AgentEvent::Ended`].
//!
//! Whoever gets here may ask all of this: [`crate::host::Host`] lets only this computer's home
//! through.
//!
//! # Prior art
//!
//! Paseo's agent timeline (bc15df2): numbered rows, read by cursor. Better here: it is bounded,
//! and what was dropped is told to the reader.

mod entry;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};

use blake3::{Hash, Hasher};
use eileen_contracts::ids::{AgentId, AgentInputId, Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    Agent, AgentEntry, AgentEvent, AgentList, AgentPage, AgentState, AnswerAgent, MAX_ENTRIES,
    OneAgent, ReadAgent, RouteOffer, StartAgent, TellAgent, name,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use self::entry::Journal;
use crate::node::{BAD_REQUEST, BUSY, Body, NOT_SUPPORTED, Refusal, TOO_LARGE};

/// The requests this module settles: a node's [`crate::node::About::serves`].
pub const SERVES: &[&str] =
    &[name::LIST, name::START, name::TELL, name::ANSWER, name::READ, name::INTERRUPT, name::STOP];

/// The most agents that run at once.
pub const MAX_RUNNING: usize = 32;
/// The most agents kept, ended ones among them.
pub const MAX_AGENTS: usize = 128;
/// The most entries kept of one agent.
pub const KEPT_ENTRIES: usize = 4096;
/// The most bytes of entries kept of one agent.
pub const KEPT_BYTES: usize = 4 * 1024 * 1024;
/// The longest task, message or answer, in bytes.
pub const MAX_WORDS_BYTES: usize = 64 * 1024;
/// The longest label, folder or model name, in bytes. None holds a control character.
pub const MAX_LABEL_BYTES: usize = 1024;
/// How many of an agent's latest messages and answers, and of the ids of agents that are no longer
/// kept, are remembered.
const REMEMBERED: usize = 1024;

/// Refused: the id was used before, for something else.
pub const CONFLICT: &str = "conflict";
/// Refused: no such agent.
pub const NO_AGENT: &str = "no_agent";
/// Refused: the agent has ended.
pub const ENDED: &str = "ended";
/// Refused: this node cannot start that route.
pub const NO_ROUTE: &str = "no_route";
/// Refused: the question is not open, or has another number of parts.
pub const NOT_OPEN: &str = "not_open";
/// Refused: the agent waits for an answer, which other words are not.
pub const WAITING: &str = "waiting";

/// What the caller must now do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    /// Start a session and give it its task.
    Start(StartAgent),
    /// Give it one more message.
    Tell(TellAgent),
    /// Give it the answer to its question.
    Answer(AnswerAgent),
    /// End its turn.
    Interrupt(AgentId),
    /// End it. Record [`AgentEvent::Ended`] once it is gone.
    Stop(AgentId),
}

impl Order {
    /// The agent it is for.
    #[must_use]
    pub const fn agent(&self) -> AgentId {
        match self {
            Self::Start(start) => start.agent,
            Self::Tell(tell) => tell.agent,
            Self::Answer(answer) => answer.agent,
            Self::Interrupt(agent) | Self::Stop(agent) => *agent,
        }
    }
}

/// What a request came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    /// The answer to send.
    pub answer: Body,
    /// What to do, unless there is nothing new to do.
    pub order: Option<Order>,
    /// Entries the request made, to tell every connected computer ([`name::ENTRY`]).
    pub news: Vec<AgentEntry>,
}

/// One agent, and what is remembered of it.
#[derive(Debug)]
struct Record {
    start: StartAgent,
    state: AgentState,
    since: WallTime,
    journal: Journal,
    /// The open questions, by entry number, with how many parts each has.
    open: BTreeMap<u64, usize>,
    /// The latest questions answered and their answers, for one that comes again.
    answered: VecDeque<(u64, Hash)>,
    /// The latest messages given.
    told: VecDeque<(AgentInputId, Hash)>,
    /// How many messages, its first task among them, still wait for their turn to end.
    owed: usize,
}

/// The agents of one node.
#[derive(Debug, Default)]
pub struct Agents {
    records: BTreeMap<AgentId, Record>,
    /// In the order they started, for dropping the oldest ended one.
    order: VecDeque<AgentId>,
    /// Agents that are no longer kept, so that a late request does not start one again.
    gone: VecDeque<AgentId>,
}

impl Agents {
    /// Settles one of [`SERVES`]. `offers` are the routes this node can start now.
    pub fn ask(
        &mut self,
        asked: &str,
        with: Body,
        offers: &[RouteOffer],
        now: WallTime,
    ) -> Result<Settled, Refusal> {
        match asked {
            name::LIST => settled(&AgentList {
                routes: offers.to_vec(),
                agents: self
                    .order
                    .iter()
                    .filter_map(|id| self.records.get(id).map(Record::agent))
                    .collect(),
            }),
            name::START => self.start(read(with)?, offers, now),
            name::TELL => self.tell(read(with)?, now),
            name::ANSWER => self.answer(read(with)?, now),
            name::READ => self.page(read(with)?),
            name::INTERRUPT => {
                let OneAgent { agent } = read(with)?;
                let record = self.record_of(agent)?;
                let works = matches!(record.state, AgentState::Working | AgentState::Waiting);
                // Nobody waits for an answer in a turn that is to end.
                let news = record.withdraw(now);
                record.settle(works.then_some(Order::Interrupt(agent)), news)
            }
            name::STOP => {
                let OneAgent { agent } = read(with)?;
                let record = self.record_of(agent)?;
                let runs = record.state != AgentState::Ended;
                record.settle(runs.then_some(Order::Stop(agent)), Vec::new())
            }
            _ => Err(Refusal::new(NOT_SUPPORTED, "this computer does not know that request")),
        }
    }

    fn start(
        &mut self,
        start: StartAgent,
        offers: &[RouteOffer],
        now: WallTime,
    ) -> Result<Settled, Refusal> {
        let agent = start.agent;
        if let Some(record) = self.records.get(&agent) {
            if record.start != start {
                return Err(Refusal::new(CONFLICT, "another agent has this id"));
            }
            return record.settle(None, Vec::new());
        }
        if self.gone.contains(&agent) {
            return Err(Refusal::new(ENDED, "this agent ended and is no longer kept"));
        }
        for text in [&start.label, &start.folder, start.model.as_ref().unwrap_or(&start.label)] {
            fits(text, MAX_LABEL_BYTES)?;
            // With one, a list of agents might not fit in a message, and a terminal might obey it.
            if text.contains(char::is_control) {
                return Err(Refusal::new(BAD_REQUEST, "a name holds a control character"));
            }
        }
        fits(&start.task, MAX_WORDS_BYTES)?;
        if !offers.iter().any(|offer| offer.route == start.route) {
            return Err(Refusal::new(NO_ROUTE, "this computer cannot start that kind of agent"));
        }
        if self.running() >= MAX_RUNNING {
            return Err(Refusal::new(BUSY, "too many agents run on this computer"));
        }
        self.make_room();
        let mut record = Record::new(start.clone(), now);
        let told = AgentEvent::Told { input: None, text: Untrusted::new(start.task.clone()) };
        let news = record.add(told, now);
        self.order.push_back(agent);
        let record = self.records.entry(agent).or_insert(record);
        record.settle(Some(Order::Start(start)), news)
    }

    fn tell(&mut self, tell: TellAgent, now: WallTime) -> Result<Settled, Refusal> {
        let record = self.record_of(tell.agent)?;
        let words = blake3::hash(tell.text.as_bytes());
        if let Some((_, before)) = record.told.iter().find(|(input, _)| *input == tell.input) {
            if *before != words {
                return Err(Refusal::new(CONFLICT, "another message had this id"));
            }
            return record.settle(None, Vec::new());
        }
        fits(&tell.text, MAX_WORDS_BYTES)?;
        match record.state {
            AgentState::Ended => return Err(Refusal::new(ENDED, "this agent has ended")),
            AgentState::Waiting => {
                return Err(Refusal::new(WAITING, "this agent waits for an answer"));
            }
            AgentState::Starting | AgentState::Working | AgentState::Idle | AgentState::Other => {}
        }
        let input: AgentInputId = tell.input;
        remember(&mut record.told, (input, words));
        let text = Untrusted::new(tell.text.clone());
        let news = record.add(AgentEvent::Told { input: Some(input), text }, now);
        record.settle(Some(Order::Tell(tell)), news)
    }

    fn answer(&mut self, answer: AnswerAgent, now: WallTime) -> Result<Settled, Refusal> {
        let record = self.record_of(answer.agent)?;
        let mut words = Hasher::new();
        for text in &answer.answers {
            // Each on its own, so that no two lists of answers read as one text.
            words.update(blake3::hash(text.as_bytes()).as_bytes());
        }
        let given = (answer.question, words.finalize());
        if record.answered.contains(&given) {
            return record.settle(None, Vec::new());
        }
        if record.open.get(&answer.question) != Some(&answer.answers.len()) {
            return Err(Refusal::new(NOT_OPEN, "that question is not open"));
        }
        for text in &answer.answers {
            fits(text, MAX_WORDS_BYTES)?;
        }
        remember(&mut record.answered, given);
        let settles = AgentEvent::Settled { question: answer.question, answered: true };
        let news = record.add(settles, now);
        record.settle(Some(Order::Answer(answer)), news)
    }

    fn page(&mut self, wanted: ReadAgent) -> Result<Settled, Refusal> {
        let record = self.record_of(wanted.agent)?;
        let limit = usize::from(wanted.limit.clamp(1, MAX_ENTRIES));
        settled(&AgentPage {
            agent: record.agent(),
            first_kept: record.journal.first_kept(),
            entries: record.journal.after(wanted.after, limit),
        })
    }

    /// Takes what a session did, and gives the entries it made, to tell every connected computer.
    /// A long text becomes several entries. Nothing is recorded for an agent that has ended.
    pub fn record(&mut self, agent: AgentId, event: AgentEvent, now: WallTime) -> Vec<AgentEntry> {
        let Some(record) = self.records.get_mut(&agent) else { return Vec::new() };
        if record.state == AgentState::Ended { Vec::new() } else { record.add(event, now) }
    }

    /// How many agents have not ended.
    #[must_use]
    pub fn running(&self) -> usize {
        self.unended().len()
    }

    /// The agents that have not ended.
    #[must_use]
    pub fn unended(&self) -> Vec<AgentId> {
        let runs = |(_, record): &(_, &Record)| record.state != AgentState::Ended;
        self.records.iter().filter(runs).map(|(id, _)| *id).collect()
    }

    fn record_of(&mut self, agent: AgentId) -> Result<&mut Record, Refusal> {
        self.records
            .get_mut(&agent)
            .ok_or_else(|| Refusal::new(NO_AGENT, "this computer has no such agent"))
    }

    /// Drops the agent that ended first of those that started first, when all places are taken.
    /// There is one, since fewer than [`MAX_AGENTS`] run.
    fn make_room(&mut self) {
        if self.records.len() < MAX_AGENTS {
            return;
        }
        let ended = |id: &AgentId| {
            self.records.get(id).is_some_and(|record| record.state == AgentState::Ended)
        };
        if let Some(at) = self.order.iter().position(ended)
            && let Some(id) = self.order.remove(at)
        {
            self.records.remove(&id);
            remember(&mut self.gone, id);
        }
    }
}

impl Record {
    fn new(start: StartAgent, now: WallTime) -> Self {
        Self {
            start,
            state: AgentState::Starting,
            since: now,
            journal: Journal::default(),
            open: BTreeMap::new(),
            answered: VecDeque::new(),
            told: VecDeque::new(),
            owed: 0,
        }
    }

    fn agent(&self) -> Agent {
        let route: Route = self.start.route;
        Agent {
            id: self.start.agent,
            route,
            label: Untrusted::new(self.start.label.clone()),
            folder: Untrusted::new(self.start.folder.clone()),
            state: self.state,
            since: Some(self.since),
            question: self.open.keys().next().copied(),
            last: self.journal.last(),
        }
    }

    fn settle(&self, order: Option<Order>, news: Vec<AgentEntry>) -> Result<Settled, Refusal> {
        Ok(Settled { order, news, ..settled(&self.agent())? })
    }

    /// Settles every open question without an answer.
    fn withdraw(&mut self, now: WallTime) -> Vec<AgentEntry> {
        let mut news = Vec::new();
        // Each one settled is no longer open.
        while let Some(question) = self.open.keys().next().copied() {
            news.extend(self.add(AgentEvent::Settled { question, answered: false }, now));
        }
        news
    }

    /// Adds an event, and moves the agent's state with it.
    fn add(&mut self, event: AgentEvent, now: WallTime) -> Vec<AgentEntry> {
        // Whoever reads the entries must not find a question open that nobody can answer.
        let over = matches!(event, AgentEvent::TurnEnded { .. } | AgentEvent::Ended { .. });
        let mut news = if over { self.withdraw(now) } else { Vec::new() };
        let before = self.state;
        match &event {
            AgentEvent::Settled { question, .. } if self.open.remove(question).is_none() => {
                return news;
            }
            AgentEvent::Settled { .. } if self.open.is_empty() => {
                self.state = AgentState::Working;
            }
            AgentEvent::Told { .. } => {
                self.owed = self.owed.saturating_add(1);
                if self.state == AgentState::Idle {
                    self.state = AgentState::Working;
                }
            }
            // Its first task went with the start, so it works from the moment it is ready.
            AgentEvent::Started { .. } => self.state = AgentState::Working,
            AgentEvent::Asked { .. } => self.state = AgentState::Waiting,
            AgentEvent::TurnEnded { .. } => {
                // One told meanwhile is next, so it is not idle yet.
                self.owed = self.owed.saturating_sub(1);
                self.state = if self.owed == 0 { AgentState::Idle } else { AgentState::Working };
            }
            AgentEvent::Ended { .. } => self.state = AgentState::Ended,
            AgentEvent::Settled { .. }
            | AgentEvent::Said { .. }
            | AgentEvent::ToolUsed { .. }
            | AgentEvent::ToolDone { .. }
            | AgentEvent::Other => {}
        }
        if self.state != before {
            self.since = now;
        }
        news.extend(self.journal.add(event, now));
        // Counted as the reader sees them, since that is what it answers.
        if let Some(AgentEntry { seq, event: AgentEvent::Asked { parts }, .. }) = news.last() {
            self.open.insert(*seq, parts.len());
        }
        news
    }
}

/// Reads a request's body.
fn read<T: DeserializeOwned>(with: Body) -> Result<T, Refusal> {
    serde_json::from_value(Value::Object(with))
        .map_err(|_| Refusal::new(BAD_REQUEST, "a field is missing or is not what it should be"))
}

/// An answer with nothing to do.
fn settled(answer: &impl Serialize) -> Result<Settled, Refusal> {
    match serde_json::to_value(answer) {
        Ok(Value::Object(answer)) => Ok(Settled { answer, order: None, news: Vec::new() }),
        Ok(_) | Err(_) => Err(Refusal::new("failed", "the answer could not be written")),
    }
}

fn fits(text: &str, limit: usize) -> Result<(), Refusal> {
    if text.len() <= limit { Ok(()) } else { Err(Refusal::new(TOO_LARGE, "a text is too long")) }
}

fn remember<T>(latest: &mut VecDeque<T>, item: T) {
    if latest.len() >= REMEMBERED {
        latest.pop_front();
    }
    latest.push_back(item);
}
