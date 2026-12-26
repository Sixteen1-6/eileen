//! The agents a node runs, as other computers see them (BUILD.md sections 3.3.18 and 6.13, stage
//! S2). It reads no clock and starts nothing: [`Agents::ask`] settles a request and may give an
//! [`Order`] for the caller to carry out, and [`Agents::record`] takes what a session then did.
//!
//! - **Asking twice is asking once.** The asker makes the ids, so a request that comes again
//!   after a lost connection gets the same answer and no second order, for as long as this node
//!   runs ([`crate::node::RunId`]). One that comes again with other contents is refused
//!   ([`CONFLICT`]).
//! - **Every entry has a number**, one more than the last, and what is dropped to keep within
//!   [`KEPT_ENTRIES`] and [`KEPT_BYTES`] shows in [`AgentPage::first_kept`]. An open question or
//!   want is kept until it is settled, however much comes after it.
//! - **An answer needs its question open.** It is never kept for a later one.
//! - **What an agent wants is permitted by its home alone**, the computer that started it, and a
//!   yes counts only for what was shown there ([`crate::permit`]). One by the bypass mode counts
//!   only while that home has it on for this agent and something here shows it ([`NO_MODE`]).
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
mod modes;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};

use blake3::{Hash, Hasher};
use eileen_contracts::ids::{AgentId, AgentInputId, Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    Agent, AgentEntry, AgentEvent, AgentList, AgentPage, AgentState, AnswerAgent, Bypass,
    BypassCovers, InterruptAgent, MAX_ENTRIES, ModeNow, OneAgent, PermitAgent, PermitBy, PermitEnd,
    ReadAgent, RouteOffer, StartAgent, TellAgent, name,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use self::entry::Journal;
pub(crate) use self::entry::{is_within, within};
pub(crate) use self::modes::Modes;
use crate::mode::Covered;
use crate::node::{BAD_REQUEST, BUSY, Body, MachineId, NOT_SUPPORTED, Refusal, TOO_LARGE};
use crate::permit;

/// The requests this module settles: a node's [`crate::node::About::serves`].
pub const SERVES: &[&str] = &[
    name::LIST,
    name::START,
    name::TELL,
    name::ANSWER,
    name::PERMIT,
    name::MODE,
    name::READ,
    name::INTERRUPT,
    name::STOP,
];

/// The most agents that run at once.
pub const MAX_RUNNING: usize = 32;
/// The most agents kept, ended ones among them.
pub const MAX_AGENTS: usize = 128;
/// The most entries kept of one agent.
pub const KEPT_ENTRIES: usize = 4096;
/// The most bytes of entries kept of one agent.
pub const KEPT_BYTES: usize = 4 * 1024 * 1024;
/// The most questions of one agent that are open at once. One more is not asked.
pub const MAX_OPEN_QUESTIONS: usize = 16;
/// The most permissions one agent waits for at once. One more is refused.
pub const MAX_OPEN_WANTS: usize = 16;
/// The longest task or message, in bytes.
pub const MAX_WORDS_BYTES: usize = 64 * 1024;
/// The longest answer to one part of a question, in bytes, which is less: it reaches the agent as
/// the result of a tool, and `eileen_contracts::tools::ResultBudget` always has room for this much.
pub const MAX_ANSWER_BYTES: usize = 40_000;
/// The longest label, folder or model name, in bytes. None holds a control character.
pub const MAX_LABEL_BYTES: usize = 1024;
/// The most routes a list names.
pub const MAX_ROUTES: usize = 64;
/// The most of a program's version that a list gives, in bytes.
pub const MAX_VERSION_BYTES: usize = 64;
/// How many of an agent's latest messages, answers and interrupts, and of the ids of agents that
/// are no longer kept, are remembered.
const REMEMBERED: usize = 1024;

/// Refused: the id was used before, for something else.
pub const CONFLICT: &str = "conflict";
/// Refused: no such agent.
pub const NO_AGENT: &str = "no_agent";
/// Refused: the agent has ended, or is being ended.
pub const ENDED: &str = "ended";
/// Refused: this node cannot start that route.
pub const NO_ROUTE: &str = "no_route";
/// Refused: the question is not open.
pub const NOT_OPEN: &str = "not_open";
/// Refused: the agent waits for an answer, which other words are not.
pub const WAITING: &str = "waiting";
/// Refused: another computer started the agent, and only that one can permit it something.
pub const NOT_YOURS: &str = "not_yours";
/// Refused: the yes is not for all that the agent wants. The Eileen that shows it may be older, and
/// left out what it does not know.
pub const NOT_SHOWN: &str = "not_shown";
/// Refused: the yes is one by the bypass mode, which this computer does not show for that agent.
pub const NO_MODE: &str = "no_mode";

/// An agent, and what whoever started it calls it.
pub(crate) type Labelled = (AgentId, Untrusted<String>);

/// What the caller must now do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    /// Start a session and give it its task.
    Start(StartAgent),
    /// Give it one more message.
    Tell(TellAgent),
    /// Give it the answer to its question.
    Answer(AnswerAgent),
    /// Let the call that it wants run, or not: [`crate::permit`] has taken the answer.
    Permit(PermitAgent),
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
            Self::Permit(permit) => permit.agent,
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
    /// The computer that started it.
    home: Option<MachineId>,
    /// Where it works, by its own word once it gave it.
    folder: Untrusted<String>,
    state: AgentState,
    since: WallTime,
    journal: Journal,
    /// The open questions and wants by number, since the journal may drop theirs before the answer.
    open: BTreeMap<u64, AgentEntry>,
    /// The latest of both answered and their answers, for one that comes again.
    answered: VecDeque<(u64, Hash)>,
    /// The latest messages given.
    told: VecDeque<(AgentInputId, Hash)>,
    /// The latest interrupts, those that found nothing to end among them.
    interrupted: VecDeque<AgentInputId>,
    /// How many messages, its first task among them, still wait for their turn to end.
    owed: usize,
    /// It was told to end, and takes no more words.
    ending: bool,
}

/// The agents of one node.
#[derive(Debug, Default)]
pub struct Agents {
    records: BTreeMap<AgentId, Record>,
    /// In the order they started.
    order: VecDeque<AgentId>,
    /// Those that have ended, in the order they did.
    ended: VecDeque<AgentId>,
    /// Agents that are no longer kept, so that a late request does not start one again.
    gone: VecDeque<AgentId>,
    /// For which of them the bypass mode is on.
    pub(crate) modes: Modes,
}

impl Agents {
    /// Settles one of [`SERVES`] that the computer `from` asks. `offers` are the routes this node
    /// can start now.
    pub fn ask(
        &mut self,
        from: Option<&MachineId>,
        asked: &str,
        with: Body,
        offers: &[RouteOffer],
        now: WallTime,
    ) -> Result<Settled, Refusal> {
        match asked {
            name::LIST => settled(&AgentList {
                routes: offers.iter().take(MAX_ROUTES).map(shown).collect(),
                agents: self
                    .order
                    .iter()
                    .filter_map(|id| self.records.get(id).map(Record::agent))
                    .collect(),
            }),
            name::START => self.start(from, read(with)?, offers, now),
            name::TELL => self.tell(read(with)?, now),
            name::ANSWER => self.answer(read(with)?, now),
            name::PERMIT => self.permit(from, read(with)?, now),
            name::MODE => self.mode(from, read(with)?),
            name::READ => self.page(read(with)?),
            name::INTERRUPT => self.interrupt(read(with)?, now),
            name::STOP => {
                let OneAgent { agent } = read(with)?;
                let record = self.record_of(agent)?;
                let runs = record.takes_words().is_ok();
                record.ending = true;
                record.settle(runs.then_some(Order::Stop(agent)), Vec::new())
            }
            _ => Err(Refusal::new(NOT_SUPPORTED, "this computer does not know that request")),
        }
    }

    /// Whether this request was settled before, so that [`Agents::ask`] has nothing new to order
    /// for it.
    pub(crate) fn did(&self, asked: &str, with: &Body) -> bool {
        let named = read(with.clone()).ok();
        let Some(record) = named.and_then(|named: OneAgent| self.records.get(&named.agent)) else {
            return false;
        };
        match asked {
            name::START => true,
            name::TELL => read(with.clone()).is_ok_and(|tell: TellAgent| {
                record.told.iter().any(|(input, _)| *input == tell.input)
            }),
            name::ANSWER => read(with.clone()).is_ok_and(|answer: AnswerAgent| {
                record.answered.iter().any(|(question, _)| *question == answer.question)
            }),
            name::PERMIT => read(with.clone()).is_ok_and(|permit: PermitAgent| {
                record.answered.iter().any(|(request, _)| *request == permit.request)
            }),
            name::INTERRUPT => read(with.clone())
                .is_ok_and(|asked: InterruptAgent| record.interrupted.contains(&asked.input)),
            name::STOP => record.takes_words().is_err(),
            _ => false,
        }
    }

    fn start(
        &mut self,
        from: Option<&MachineId>,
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
        let mut record = Record::new(start.clone(), from.cloned(), now);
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
        record.takes_words()?;
        if record.first_open(false).is_some() {
            return Err(Refusal::new(WAITING, "this agent waits for an answer"));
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
        let open = record.open.get(&answer.question).map(|asked| &asked.event);
        let Some(AgentEvent::Asked { parts }) = open else {
            return Err(Refusal::new(NOT_OPEN, "that question is not open"));
        };
        if parts.len() != answer.answers.len() {
            let text = format!("that question takes {} answers, one for each part", parts.len());
            return Err(Refusal::new(BAD_REQUEST, &text));
        }
        record.takes_words()?;
        for text in &answer.answers {
            fits(text, MAX_ANSWER_BYTES)?;
        }
        remember(&mut record.answered, given);
        let settles = AgentEvent::Settled { question: answer.question, answered: true };
        let news = record.add(settles, now);
        record.settle(Some(Order::Answer(answer)), news)
    }

    fn permit(
        &mut self,
        from: Option<&MachineId>,
        permit: PermitAgent,
        now: WallTime,
    ) -> Result<Settled, Refusal> {
        let covered = self.covered(permit.agent);
        let record = self.record_of(permit.agent)?;
        if from.is_none() || from != record.home.as_ref() {
            return Err(Refusal::new(NOT_YOURS, "another computer started this agent"));
        }
        // Of its every field, since the same answer comes again unchanged.
        let words = serde_json::to_vec(&permit).unwrap_or_default();
        let given = (permit.request, blake3::hash(&words));
        if record.answered.contains(&given) {
            return record.settle(None, Vec::new());
        }
        let open = record.open.get(&permit.request).map(|wanted| &wanted.event);
        let Some(AgentEvent::Wants(want)) = open else {
            return Err(Refusal::new(NOT_OPEN, "that request is not open"));
        };
        let allowed = permit::allows(want, &permit)?;
        // First, since no mode covers an agent that is being ended, whether it is on or not.
        record.takes_words()?;
        if allowed && permit.by == PermitBy::Bypass && covered == Covered::No {
            return Err(Refusal::new(NO_MODE, "the bypass mode is not on for that agent here"));
        }
        fits(permit.words.as_deref().unwrap_or_default(), MAX_LABEL_BYTES)?;
        remember(&mut record.answered, given);
        let how = if allowed { PermitEnd::Allowed } else { PermitEnd::Denied };
        let news = record.add(AgentEvent::Permitted { request: permit.request, how }, now);
        record.settle(Some(Order::Permit(permit)), news)
    }

    /// Takes back a yes to `request`, which `agent` did not hear in time, and says `how` that ended.
    /// Gives the entry with it. The one before it says that it was allowed.
    pub(crate) fn take_back(
        &mut self,
        agent: AgentId,
        request: u64,
        how: PermitEnd,
        now: WallTime,
    ) -> Vec<AgentEntry> {
        let record = self.records.get_mut(&agent);
        let Some(record) = record.filter(|record| record.state != AgentState::Ended) else {
            return Vec::new();
        };
        record.journal.add(AgentEvent::Permitted { request, how }, now)
    }

    /// The home `from` says for which of its agents the bypass mode is on. Nobody else has any. The
    /// answer has those that are shown now, and waits for the others ([`Modes::answer`]).
    fn mode(&mut self, from: Option<&MachineId>, said: ModeNow) -> Result<Settled, Refusal> {
        let its = |agent| self.records.get(&agent).filter(|record| record.home.as_ref() == from);
        let runs = |agent| its(agent).is_some_and(|record| record.state != AgentState::Ended);
        let bypass = match from {
            Some(home) => self.modes.say(home, said.bypass, runs)?,
            None => Vec::new(),
        };
        settled(&ModeNow { bypass })
    }

    /// The bypass modes that are to be shown here: whose each is, and its only agent.
    pub(crate) fn shown(&self) -> Vec<(MachineId, Bypass, Option<Labelled>)> {
        let only = |covers| match covers {
            BypassCovers::One { agent } => {
                let label = self.records.get(&agent)?.start.label.clone();
                Some((agent, Untrusted::new(label)))
            }
            BypassCovers::All | BypassCovers::Other => None,
        };
        let shown = |(home, mode): (&MachineId, Bypass)| (home.clone(), mode, only(mode.covers));
        self.modes.shown().map(shown).collect()
    }

    /// Whether the bypass mode covers `agent` now. It does not once the agent takes no words.
    pub(crate) fn covered(&self, agent: AgentId) -> Covered {
        let home = self.home(agent).ok().flatten();
        home.map_or(Covered::No, |home| self.modes.covers(home, agent))
    }

    fn interrupt(&mut self, asked: InterruptAgent, now: WallTime) -> Result<Settled, Refusal> {
        let InterruptAgent { agent, input } = asked;
        let record = self.record_of(agent)?;
        let again = record.interrupted.contains(&input);
        if !again {
            // Whatever it finds to end. When it comes again, the agent may have been given more.
            remember(&mut record.interrupted, input);
        }
        let idle = matches!(record.state, AgentState::Idle | AgentState::Ended);
        if again || idle || record.ending {
            return record.settle(None, Vec::new());
        }
        // Nobody waits for an answer in a turn that is to end.
        let news = record.withdraw(now);
        record.settle(Some(Order::Interrupt(agent)), news)
    }

    fn page(&mut self, wanted: ReadAgent) -> Result<Settled, Refusal> {
        let record = self.record_of(wanted.agent)?;
        let limit = usize::from(wanted.limit.clamp(1, MAX_ENTRIES));
        settled(&AgentPage {
            agent: record.agent(),
            first_kept: record.journal.first_kept(),
            entries: record.journal.after(wanted.after, limit, &record.open),
        })
    }

    /// Takes what a session did, and gives the entries it made, to tell every connected computer.
    /// A long text becomes several entries. Nothing is recorded for an agent that has ended, nor a
    /// question past [`MAX_OPEN_QUESTIONS`], a want past [`MAX_OPEN_WANTS`] or one that is too
    /// long.
    pub fn record(&mut self, agent: AgentId, event: AgentEvent, now: WallTime) -> Vec<AgentEntry> {
        let Some(record) = self.records.get_mut(&agent) else { return Vec::new() };
        let takes = match &event {
            AgentEvent::Asked { .. } => record.opened(false) < MAX_OPEN_QUESTIONS,
            AgentEvent::Wants(want) => record.opened(true) < MAX_OPEN_WANTS && is_within(want),
            AgentEvent::Started { .. }
            | AgentEvent::Told { .. }
            | AgentEvent::Said { .. }
            | AgentEvent::ToolUsed { .. }
            | AgentEvent::ToolDone { .. }
            | AgentEvent::Settled { .. }
            | AgentEvent::Permitted { .. }
            | AgentEvent::TurnEnded { .. }
            | AgentEvent::Ended { .. }
            | AgentEvent::Other => true,
        };
        if record.state == AgentState::Ended || !takes {
            return Vec::new();
        }
        let news = record.add(event, now);
        if record.state == AgentState::Ended {
            self.ended.push_back(agent);
            self.modes.end(|mode| mode.covers == BypassCovers::One { agent });
        }
        news
    }

    /// The computer that started `agent`, if that is known. An agent that takes no answers any more
    /// has none.
    pub(crate) fn home(&self, agent: AgentId) -> Result<Option<&MachineId>, Refusal> {
        let record = self.records.get(&agent).ok_or_else(no_agent)?;
        record.takes_words()?;
        Ok(record.home.as_ref())
    }

    /// The caller ends `agent` by itself, so it takes no more words.
    pub fn ends(&mut self, agent: AgentId) {
        if let Some(record) = self.records.get_mut(&agent) {
            record.ending = true;
        }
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
        self.records.get_mut(&agent).ok_or_else(no_agent)
    }

    /// Drops the agent that ended first, when all places are taken. There is one, since fewer than
    /// [`MAX_AGENTS`] run. At most [`MAX_RUNNING`] end while nobody starts others, so a home that
    /// was away still finds how each of its agents ended.
    fn make_room(&mut self) {
        if self.records.len() < MAX_AGENTS {
            return;
        }
        if let Some(id) = self.ended.pop_front() {
            self.records.remove(&id);
            self.order.retain(|kept| *kept != id);
            remember(&mut self.gone, id);
        }
    }
}

impl Record {
    fn new(start: StartAgent, home: Option<MachineId>, now: WallTime) -> Self {
        Self {
            folder: Untrusted::new(start.folder.clone()),
            start,
            home,
            state: AgentState::Starting,
            since: now,
            journal: Journal::default(),
            open: BTreeMap::new(),
            answered: VecDeque::new(),
            told: VecDeque::new(),
            interrupted: VecDeque::new(),
            owed: 0,
            ending: false,
        }
    }

    /// Whether it would still hear what it is told now.
    fn takes_words(&self) -> Result<(), Refusal> {
        if self.state == AgentState::Ended {
            Err(Refusal::new(ENDED, "this agent has ended"))
        } else if self.ending {
            Err(Refusal::new(ENDED, "this agent is being ended"))
        } else {
            Ok(())
        }
    }

    fn agent(&self) -> Agent {
        let route: Route = self.start.route;
        let mut agent = Agent {
            id: self.start.agent,
            route,
            label: Untrusted::new(self.start.label.clone()),
            folder: self.folder.clone(),
            state: self.state,
            since: Some(self.since),
            question: self.first_open(false),
            wants: self.first_open(true),
            home: self.home.as_ref().map(|home| home.as_str().to_owned()),
            last: self.journal.last(),
        };
        if self.ending && self.state != AgentState::Ended {
            // It takes no words and no answer any more, whatever it did last, so nobody is to take
            // it for one that waits for them.
            let (state, since) = (AgentState::Working, None);
            agent = Agent { state, since, question: None, wants: None, ..agent };
        }
        agent
    }

    /// The oldest open want, or the oldest open question.
    fn first_open(&self, wants: bool) -> Option<u64> {
        self.open.iter().find(|(_, open)| is_want(open) == wants).map(|(number, _)| *number)
    }

    /// How many wants are open, or how many questions.
    fn opened(&self, wants: bool) -> usize {
        self.open.values().filter(|open| is_want(open) == wants).count()
    }

    /// What it does once nothing is open any more or a turn is over. One told meanwhile is next, so
    /// it is not idle yet.
    const fn goes_on(&self) -> AgentState {
        if self.owed == 0 { AgentState::Idle } else { AgentState::Working }
    }

    /// Takes a want, or a question, off what is open, and says whether it was there.
    fn close(&mut self, number: u64, wants: bool) -> bool {
        self.open.get(&number).is_some_and(|open| is_want(open) == wants)
            && self.open.remove(&number).is_some()
    }

    fn settle(&self, order: Option<Order>, news: Vec<AgentEntry>) -> Result<Settled, Refusal> {
        Ok(Settled { order, news, ..settled(&self.agent())? })
    }

    /// Settles every open question and want without an answer.
    fn withdraw(&mut self, now: WallTime) -> Vec<AgentEntry> {
        let mut news = Vec::new();
        // Each one settled is no longer open.
        while let Some((&number, open)) = self.open.first_key_value() {
            let settles = if is_want(open) {
                AgentEvent::Permitted { request: number, how: PermitEnd::Withdrawn }
            } else {
                AgentEvent::Settled { question: number, answered: false }
            };
            news.extend(self.add(settles, now));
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
            AgentEvent::Settled { question, .. } if !self.close(*question, false) => return news,
            AgentEvent::Permitted { request, .. } if !self.close(*request, true) => return news,
            AgentEvent::Settled { .. } | AgentEvent::Permitted { .. } if self.open.is_empty() => {
                self.state = self.goes_on();
            }
            AgentEvent::Told { .. } => {
                self.owed = self.owed.saturating_add(1);
                if self.state == AgentState::Idle {
                    self.state = AgentState::Working;
                }
            }
            // Its first task went with the start, so it works from the moment it is ready.
            AgentEvent::Started { folder, .. } => {
                self.state = AgentState::Working;
                if let Some(folder) = folder {
                    self.folder = listed(folder);
                }
            }
            AgentEvent::Asked { .. } | AgentEvent::Wants(_) => self.state = AgentState::Waiting,
            AgentEvent::TurnEnded { .. } => {
                self.owed = self.owed.saturating_sub(1);
                self.state = self.goes_on();
            }
            AgentEvent::Ended { .. } => self.state = AgentState::Ended,
            AgentEvent::Settled { .. }
            | AgentEvent::Said { .. }
            | AgentEvent::ToolUsed { .. }
            | AgentEvent::ToolDone { .. }
            | AgentEvent::Permitted { .. }
            | AgentEvent::Other => {}
        }
        if self.state != before {
            self.since = now;
        }
        news.extend(self.journal.add(event, now));
        // As the reader sees it, since that is what it answers.
        if let Some(asked) = news.last()
            && matches!(asked.event, AgentEvent::Asked { .. } | AgentEvent::Wants(_))
        {
            self.open.insert(asked.seq, asked.clone());
        }
        news
    }
}

/// Whether an open entry is a want, not a question.
const fn is_want(open: &AgentEntry) -> bool {
    matches!(open.event, AgentEvent::Wants(_))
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

/// A route as a list gives it. Its version is whatever the program behind it printed.
fn shown(offer: &RouteOffer) -> RouteOffer {
    let version = offer.version.as_ref().map(|version| {
        let version = version.get();
        let end = version.floor_char_boundary(MAX_VERSION_BYTES);
        Untrusted::new(version.get(..end).unwrap_or_default().to_owned())
    });
    RouteOffer { route: offer.route, version }
}

fn no_agent() -> Refusal {
    Refusal::new(NO_AGENT, "this computer has no such agent")
}

/// A folder or a label as a list gives it: within what a start may name. A path that had to be
/// changed for it names no folder, so nothing is started in another one by mistake.
pub(crate) fn listed(folder: &Untrusted<String>) -> Untrusted<String> {
    let mut path = folder.get().replace(char::is_control, "\u{fffd}");
    if path.len() > MAX_LABEL_BYTES {
        path.truncate(path.floor_char_boundary(MAX_LABEL_BYTES - '…'.len_utf8()));
        path.push('…');
    }
    Untrusted::new(path)
}

fn fits(text: &str, limit: usize) -> Result<(), Refusal> {
    let long = text.len();
    if long <= limit {
        return Ok(());
    }
    Err(Refusal::new(TOO_LARGE, &format!("a text has {long} bytes, and {limit} is the most")))
}

fn remember<T>(latest: &mut VecDeque<T>, item: T) {
    if latest.len() >= REMEMBERED {
        latest.pop_front();
    }
    latest.push_back(item);
}
