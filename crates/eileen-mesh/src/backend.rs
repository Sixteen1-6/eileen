//! What everything above Mesh talks to (decision D96, BUILD.md section 6.13): [`MeshBackend`], the
//! person's other computers and the agents on them. The tools, the core's jobs and the HUD see
//! computers and agents, never how they are reached.
//!
//! - **A backend is replaceable**, one computer at a time. Eileen's own nodes are one
//!   ([`Carried`]), an `OpenHarness` daemon can be another. No type here is one vendor's own.
//! - **A request is safe to make again.** The asker makes the ids, so after [`MeshError::NoAnswer`]
//!   or a cut the same request again starts, tells or ends nothing twice, not even when the
//!   computer's Eileen started again meanwhile ([`MeshError::Restarted`]).
//! - **Nothing here answers a permission request.** Those go to the owner's core.
//! - All of an agent's words are another computer's, so they are untrusted.
//! - **An event is a hint, never the truth.** One can be missed, so whoever waits looks at the
//!   agent itself, and looks again now and then whatever it heard.
//!
//! [`Carry`] is the part that differs between Eileen's own ways to a node: over the link in the
//! process that holds it, or through that process from another one on this computer.

#[cfg(test)]
mod tests;
mod wait;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, Untrusted, WallTime};
use eileen_contracts::mesh::{
    Agent, AgentEntry, AgentList, AgentNews, AgentPage, AgentState, AnswerAgent, InterruptAgent,
    MAX_ENTRIES, OneAgent, QuestionPart, ReadAgent, StartAgent, TellAgent, name,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use thiserror::Error;
use tokio::sync::broadcast;

pub(crate) use self::wait::{needs_or_wants, turn_over, wants_since};
use crate::agents::within;
use crate::node::{BUSY, Body, MachineId, Refusal};

/// An answer on its way. Dropping it gives up the wait, not what was asked.
pub type Pending<'a, T> = Pin<Box<dyn Future<Output = Result<T, MeshError>> + Send + 'a>>;

/// One of the person's other computers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    /// Its id. `None` until it has greeted once after the pairing, when nothing can be asked of it.
    pub id: Option<MachineId>,
    /// What the person calls it.
    pub label: String,
    /// Whether it can be reached now.
    pub reach: Reach,
}

/// Whether a computer can be reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// It is there.
    Up {
        /// Since when.
        since: WallTime,
        /// Its Eileen's release, by its own word, for people to read.
        release: Untrusted<String>,
    },
    /// It is not.
    Away {
        /// Since when; `None` when it was not seen since this Eileen started.
        since: Option<WallTime>,
        /// Why, for people to read; `None` when nothing was tried yet.
        why: Option<String>,
    },
}

/// Something that happened on another computer, or to the way to it.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshEvent {
    /// The computer.
    pub machine: MachineId,
    /// What happened.
    pub what: Happened,
}

/// What happened.
#[derive(Debug, Clone, PartialEq)]
pub enum Happened {
    /// The computer can be reached, and asked something from now on. That an agent of its earlier
    /// run is [`Happened::Gone`] may be told first.
    Up,
    /// It cannot be reached any more.
    Away,
    /// An agent's next entry. An agent's entries come in the order of their numbers, each once,
    /// however often the connection was lost between them.
    News(AgentNews),
    /// Entries of an agent up to this number, and not told before, are gone: its computer no
    /// longer had them.
    Lost {
        /// The agent.
        agent: AgentId,
        /// The last number that is gone.
        until: u64,
    },
    /// Its computer no longer has this agent, and how it ended was not told. In most cases Eileen
    /// started again there. Nothing more comes of it.
    Gone {
        /// The agent.
        agent: AgentId,
    },
}

/// Why a request came to nothing.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MeshError {
    /// This computer is paired with no such computer.
    #[error("no such computer is paired with this one")]
    NoMachine,
    /// The computer is off, asleep or away, and was not asked. If it was asked the same before, it
    /// may have done it then.
    #[error("that computer cannot be reached: {0}")]
    Away(String),
    /// It gave no answer in time, or it was asked again and was too busy to say whether it did this
    /// before. It may have done it: ask the same again, with the same ids.
    #[error("that computer gave no answer in time")]
    NoAnswer,
    /// Its Eileen started again since it was asked this. It may have done it before, so it is not
    /// asked again: whoever wants it done all the same makes a new request, with a new id.
    #[error("that computer's Eileen started again; it may have done what it was asked")]
    Restarted,
    /// It answered no, and did nothing for this. Or too many requests wait for it already, so that
    /// it was not asked ([`BUSY`]).
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// Its answer is not one this Eileen can read.
    #[error("that computer's answer could not be read")]
    Unreadable,
}

impl MeshError {
    /// Whether the same request may succeed a little later.
    #[must_use]
    pub fn may_pass(&self) -> bool {
        match self {
            Self::Away(_) | Self::NoAnswer => true,
            Self::Refused(refusal) => refusal.code == BUSY,
            Self::NoMachine | Self::Restarted | Self::Unreadable => false,
        }
    }
}

/// An agent's open question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// Its number, which an [`AnswerAgent`] names.
    pub number: u64,
    /// When it was asked, by the agent's computer's clock.
    pub asked: WallTime,
    /// Its parts, answered together.
    pub parts: Vec<QuestionPart>,
}

/// Whether an agent does nothing more until whoever gave it work acts: its turn is over, it asks
/// something, or it is gone. One that waits for a permission is not among them. Only the person
/// gives that, at the owner's core, so whoever gave the agent work can do nothing for it.
#[must_use]
pub const fn needs_somebody(agent: &Agent) -> bool {
    match agent.state {
        AgentState::Waiting => agent.question.is_some(),
        AgentState::Idle | AgentState::Ended => true,
        AgentState::Starting | AgentState::Working | AgentState::Other => false,
    }
}

/// The person's other computers, and the agents on them. Each request ends by itself, with an
/// answer or an error: nobody waits for a computer that is off.
///
/// - A refusal's code is one of [`crate::agents`] wherever one of them says why, whatever the
///   backend is made of. By [`NO_AGENT`](crate::agents::NO_AGENT) a caller knows that an agent is
///   lost.
/// - An answer about an agent is about the one that was asked for. Its entries are the next ones, in
///   order, no more than were asked for and within the limits of the contract. No backend takes a
///   computer's word for that.
/// - There is no recap here, since every backend would make the same one: it is made above them, of
///   what [`Self::read`] gives.
pub trait MeshBackend: Send + Sync {
    /// Every paired computer that takes this one's orders. The others, its homes, are left out,
    /// since nothing here can be asked of them.
    fn machines(&self) -> Pending<'_, Vec<Machine>>;
    /// The routes a computer can start, and its agents.
    fn agents<'a>(&'a self, machine: &'a MachineId) -> Pending<'a, AgentList>;
    /// Starts an agent.
    fn start<'a>(&'a self, machine: &'a MachineId, start: StartAgent) -> Pending<'a, Agent>;
    /// Gives an agent one more message.
    fn tell<'a>(&'a self, machine: &'a MachineId, tell: TellAgent) -> Pending<'a, Agent>;
    /// Answers an agent's open question.
    fn answer<'a>(&'a self, machine: &'a MachineId, answer: AnswerAgent) -> Pending<'a, Agent>;
    /// Reads what an agent did. With `after` at [`u64::MAX`] it gives the agent alone.
    ///
    /// A page may bring fewer entries than were asked for, over a slow connection down to one: read
    /// on from its last while the agent's `last` is past it. Only a few pages come at once, so that
    /// orders are answered meanwhile. Others wait for their turn, and end as [`BUSY`] if it does
    /// not come in time.
    fn read<'a>(&'a self, machine: &'a MachineId, read: ReadAgent) -> Pending<'a, AgentPage>;
    /// Ends an agent's turn, not the agent, also when its first one is yet to begin. Asked again
    /// under its id, it ends nothing that the agent was given since.
    fn interrupt<'a>(
        &'a self,
        machine: &'a MachineId,
        interrupt: InterruptAgent,
    ) -> Pending<'a, Agent>;
    /// Ends an agent. Until it is gone it counts as working.
    fn stop<'a>(&'a self, machine: &'a MachineId, agent: AgentId) -> Pending<'a, Agent>;
    /// What happens from now on. A receiver that falls behind misses the oldest, and is told so.
    fn events(&self) -> broadcast::Receiver<MeshEvent>;

    /// Waits until an agent [needs somebody](needs_somebody), and gives it as it is then. Once
    /// `within` has passed, or a day, it gives what it saw last, so look at the state. It looks
    /// once in any case, for which it takes up to 5 s, however short `within` is.
    ///
    /// A computer that is away may return, so that ends the wait only with the time, and then as
    /// the error, whatever was seen before. A message just told is waited for: the agent counts as
    /// working from its answer.
    fn wait<'a>(
        &'a self,
        machine: &'a MachineId,
        agent: AgentId,
        within: Duration,
    ) -> Pending<'a, Agent> {
        Box::pin(wait::wait(self, machine, agent, within))
    }

    /// An agent's open question, the oldest if it has several.
    fn question<'a>(
        &'a self,
        machine: &'a MachineId,
        agent: AgentId,
    ) -> Pending<'a, Option<Question>> {
        Box::pin(wait::question(self, machine, agent))
    }
}

/// Takes a node's requests to it, and brings its answers back.
pub trait Carry: Send + Sync {
    /// [`MeshBackend::machines`].
    fn machines(&self) -> Pending<'_, Vec<Machine>>;
    /// Makes the request `name` of a computer. When the connection is cut before the answer, it
    /// is made again once the computer returns, if its Eileen has run on.
    fn carry<'a>(&'a self, machine: &'a MachineId, name: &'a str, with: Body) -> Pending<'a, Body>;
    /// [`MeshBackend::events`].
    fn events(&self) -> broadcast::Receiver<MeshEvent>;
}

/// Eileen's own nodes as a backend, however their requests are carried.
#[derive(Clone)]
pub struct Carried<C>(pub C);

impl<C> fmt::Debug for Carried<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Carried").finish_non_exhaustive()
    }
}

impl<C: Carry> Carried<C> {
    fn ask<'a, T: DeserializeOwned + Send + 'a>(
        &'a self,
        machine: &'a MachineId,
        name: &'static str,
        with: &impl Serialize,
    ) -> Pending<'a, T> {
        // A request is a struct of plain fields, so it always becomes an object.
        let with = serde_json::to_value(with).ok().and_then(|with| match with {
            Value::Object(with) => Some(with),
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_) => None,
        });
        Box::pin(async move {
            let with = with.ok_or(MeshError::Unreadable)?;
            let answer = self.0.carry(machine, name, with).await?;
            serde_json::from_value(Value::Object(answer)).map_err(|_| MeshError::Unreadable)
        })
    }
}

impl<C: Carry> MeshBackend for Carried<C> {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        self.0.machines()
    }

    fn agents<'a>(&'a self, machine: &'a MachineId) -> Pending<'a, AgentList> {
        self.ask(machine, name::LIST, &Body::new())
    }

    fn start<'a>(&'a self, machine: &'a MachineId, start: StartAgent) -> Pending<'a, Agent> {
        about(start.agent, self.ask(machine, name::START, &start))
    }

    fn tell<'a>(&'a self, machine: &'a MachineId, tell: TellAgent) -> Pending<'a, Agent> {
        about(tell.agent, self.ask(machine, name::TELL, &tell))
    }

    fn answer<'a>(&'a self, machine: &'a MachineId, answer: AnswerAgent) -> Pending<'a, Agent> {
        about(answer.agent, self.ask(machine, name::ANSWER, &answer))
    }

    fn read<'a>(&'a self, machine: &'a MachineId, read: ReadAgent) -> Pending<'a, AgentPage> {
        let page = about(read.agent, self.ask(machine, name::READ, &read));
        Box::pin(async move { Ok(bounded(page.await?, read)) })
    }

    fn interrupt<'a>(
        &'a self,
        machine: &'a MachineId,
        interrupt: InterruptAgent,
    ) -> Pending<'a, Agent> {
        about(interrupt.agent, self.ask(machine, name::INTERRUPT, &interrupt))
    }

    fn stop<'a>(&'a self, machine: &'a MachineId, agent: AgentId) -> Pending<'a, Agent> {
        about(agent, self.ask(machine, name::STOP, &OneAgent { agent }))
    }

    fn events(&self) -> broadcast::Receiver<MeshEvent> {
        self.0.events()
    }
}

/// An answer about one agent.
trait About {
    fn agent(&self) -> AgentId;
}

impl About for Agent {
    fn agent(&self) -> AgentId {
        self.id
    }
}

impl About for AgentPage {
    fn agent(&self) -> AgentId {
        self.agent.id
    }
}

/// What `read` asked for of a page, whatever its computer put there.
fn bounded(page: AgentPage, read: ReadAgent) -> AgentPage {
    let mut last = read.after;
    let next = page.entries.into_iter().filter(|entry| {
        let next = entry.seq > last;
        last = last.max(entry.seq);
        next
    });
    let entries = next
        .take(read.limit.clamp(1, MAX_ENTRIES).into())
        .map(|entry| AgentEntry { event: within(entry.event), ..entry })
        .collect();
    AgentPage { entries, ..page }
}

/// `answer`, unless it is about another agent than the one asked for. Its reader would take that
/// one's state, or its question, for this one's.
fn about<'a, T: About + 'a>(agent: AgentId, answer: Pending<'a, T>) -> Pending<'a, T> {
    Box::pin(async move {
        let answer = answer.await?;
        if answer.agent() == agent { Ok(answer) } else { Err(MeshError::Unreadable) }
    })
}
