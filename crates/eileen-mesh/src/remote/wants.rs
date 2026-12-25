//! What the agents of another computer want a permission for and nobody has settled, for whoever
//! asks the person. All of it is found here at any time, also after this computer's Eileen started
//! again.
//!
//! The entry that settles a want can be lost, when the computer keeps it no longer once the
//! connection is back. Whatever the computer says of an agent names the oldest one that is open
//! ([`Agent::wants`]), so all before that are settled. One after it stays here until that one is
//! settled too, or until somebody answers it and hears that it is not open.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use eileen_contracts::ids::{AgentId, Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{Agent, AgentEntry, AgentEvent, Want};

use crate::agents::{MAX_OPEN_WANTS, MAX_RUNNING, listed};
use crate::node::MachineId;

/// The most open wants kept of one computer: all that its agents may have open, also those that
/// other computers started. Nobody could settle one that was left out here.
pub(crate) const MAX_WANTS: usize = MAX_RUNNING * MAX_OPEN_WANTS;

/// Something an agent wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub(crate) agent: AgentId,
    pub(crate) who: Who,
    /// The number of its entry.
    pub(crate) request: u64,
    /// When it was made, by that computer's clock.
    pub(crate) asked: WallTime,
    pub(crate) want: Want,
}

/// What a person knows an agent by, which never changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Who {
    pub(crate) label: Untrusted<String>,
    pub(crate) route: Route,
    /// The computer that started it.
    pub(crate) home: Option<MachineId>,
}

impl Who {
    pub(super) fn of(agent: &Agent) -> Self {
        let home = agent.home.as_deref().and_then(MachineId::parse);
        Self { label: listed(&agent.label), route: agent.route, home }
    }

    /// Whether `home` started it.
    pub(crate) fn is_of(&self, home: &MachineId) -> bool {
        self.home.as_ref() == Some(home)
    }
}

/// The open wants of one computer's agents, by the numbers of their entries.
#[derive(Debug, Default)]
pub(super) struct Wants(BTreeMap<(AgentId, u64), (WallTime, Want)>);

impl Wants {
    /// Takes an entry of `agent` as it is told.
    pub(super) fn told(&mut self, agent: AgentId, entry: &AgentEntry) {
        match &entry.event {
            AgentEvent::Wants(want) => {
                if self.0.len() < MAX_WANTS {
                    self.0.insert((agent, entry.seq), (entry.at, want.clone()));
                }
            }
            AgentEvent::Permitted { request, .. } => self.settled(agent, *request),
            AgentEvent::Ended { .. } => self.leave(agent),
            AgentEvent::Started { .. }
            | AgentEvent::Told { .. }
            | AgentEvent::Said { .. }
            | AgentEvent::ToolUsed { .. }
            | AgentEvent::ToolDone { .. }
            | AgentEvent::Asked { .. }
            | AgentEvent::Settled { .. }
            | AgentEvent::TurnEnded { .. }
            | AgentEvent::Other => {}
        }
    }

    /// Takes what the computer says of an agent. That is never older than an entry that came before
    /// it.
    pub(super) fn seen(&mut self, agent: &Agent) {
        let oldest = agent.wants.unwrap_or_else(|| agent.last.saturating_add(1));
        self.0.retain(|(id, request), _| *id != agent.id || *request >= oldest);
    }

    /// This one is open no more.
    pub(super) fn settled(&mut self, agent: AgentId, request: u64) {
        self.0.remove(&(agent, request));
    }

    /// The agent is gone, and wants nothing.
    pub(super) fn leave(&mut self, agent: AgentId) {
        self.0.retain(|(id, _), _| *id != agent);
    }

    /// The open ones of the agents that `who` knows, by agent and then the oldest first.
    pub(super) fn open(&self, who: impl Fn(AgentId) -> Option<Who>) -> Vec<Wanted> {
        let wanted = |(&(agent, request), (asked, want)): (&(AgentId, u64), &(WallTime, Want))| {
            let (asked, want) = (*asked, want.clone());
            Some(Wanted { agent, who: who(agent)?, request, asked, want })
        };
        self.0.iter().filter_map(wanted).collect()
    }
}
