//! What everything above Mesh talks to (decision D96, BUILD.md section 6.13): [`MeshBackend`], the
//! person's other computers and the agents on them. The tools, the core's jobs and the HUD see
//! computers and agents, never how they are reached.
//!
//! - **A backend is replaceable**, one computer at a time. Eileen's own nodes are one
//!   ([`Carried`]), an `OpenHarness` daemon can be another. No type here is one vendor's own.
//! - **A request is safe to make again.** The asker makes the ids, so after [`MeshError::NoAnswer`]
//!   or a cut the same request again starts or tells nothing twice.
//! - **Nothing here answers a permission request.** Those go to the owner's core.
//! - All of an agent's words are another computer's, so they are untrusted.
//!
//! [`Carry`] is the part that differs between Eileen's own ways to a node: over the link in the
//! process that holds it, or through that process from another one on this computer.

use std::fmt;
use std::future::Future;
use std::pin::Pin;

use eileen_contracts::ids::{AgentId, WallTime};
use eileen_contracts::mesh::{
    Agent, AgentList, AgentNews, AgentPage, AnswerAgent, OneAgent, ReadAgent, StartAgent,
    TellAgent, name,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use thiserror::Error;
use tokio::sync::broadcast;

use crate::node::{Body, MachineId, Refusal};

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
        /// Its Eileen's release, for people to read.
        release: String,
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
    /// The computer can be reached.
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
    /// Its computer no longer has this agent, whose end was not told: Eileen started again there.
    /// Nothing more comes of it.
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
    /// The computer is off, asleep or away. Nothing was asked of it.
    #[error("that computer cannot be reached: {0}")]
    Away(String),
    /// It gave no answer in time. It may have done what it was asked: ask the same again.
    #[error("that computer gave no answer in time")]
    NoAnswer,
    /// It answered no.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// Its answer is not one this Eileen can read.
    #[error("that computer's answer could not be read")]
    Unreadable,
}

/// The person's other computers, and the agents on them. Each request ends by itself, with an
/// answer or an error: nobody waits for a computer that is off.
pub trait MeshBackend: Send + Sync {
    /// Every paired computer.
    fn machines(&self) -> Pending<'_, Vec<Machine>>;
    /// The routes a computer can start, and its agents.
    fn agents<'a>(&'a self, machine: &'a MachineId) -> Pending<'a, AgentList>;
    /// Starts an agent.
    fn start<'a>(&'a self, machine: &'a MachineId, start: StartAgent) -> Pending<'a, Agent>;
    /// Gives an agent one more message.
    fn tell<'a>(&'a self, machine: &'a MachineId, tell: TellAgent) -> Pending<'a, Agent>;
    /// Answers an agent's open question.
    fn answer<'a>(&'a self, machine: &'a MachineId, answer: AnswerAgent) -> Pending<'a, Agent>;
    /// Reads what an agent did.
    fn read<'a>(&'a self, machine: &'a MachineId, read: ReadAgent) -> Pending<'a, AgentPage>;
    /// Ends an agent's turn, not the agent.
    fn interrupt<'a>(&'a self, machine: &'a MachineId, agent: AgentId) -> Pending<'a, Agent>;
    /// Ends an agent.
    fn stop<'a>(&'a self, machine: &'a MachineId, agent: AgentId) -> Pending<'a, Agent>;
    /// What happens from now on. A receiver that falls behind misses the oldest, and is told so.
    fn events(&self) -> broadcast::Receiver<MeshEvent>;
}

/// Takes a node's requests to it, and brings its answers back.
pub trait Carry: Send + Sync {
    /// [`MeshBackend::machines`].
    fn machines(&self) -> Pending<'_, Vec<Machine>>;
    /// Makes the request `name` of a computer. When the connection is cut before the answer, it
    /// is made again once the computer returns.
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
        self.ask(machine, name::START, &start)
    }

    fn tell<'a>(&'a self, machine: &'a MachineId, tell: TellAgent) -> Pending<'a, Agent> {
        self.ask(machine, name::TELL, &tell)
    }

    fn answer<'a>(&'a self, machine: &'a MachineId, answer: AnswerAgent) -> Pending<'a, Agent> {
        self.ask(machine, name::ANSWER, &answer)
    }

    fn read<'a>(&'a self, machine: &'a MachineId, read: ReadAgent) -> Pending<'a, AgentPage> {
        self.ask(machine, name::READ, &read)
    }

    fn interrupt<'a>(&'a self, machine: &'a MachineId, agent: AgentId) -> Pending<'a, Agent> {
        self.ask(machine, name::INTERRUPT, &OneAgent { agent })
    }

    fn stop<'a>(&'a self, machine: &'a MachineId, agent: AgentId) -> Pending<'a, Agent> {
        self.ask(machine, name::STOP, &OneAgent { agent })
    }

    fn events(&self) -> broadcast::Receiver<MeshEvent> {
        self.0.events()
    }
}
