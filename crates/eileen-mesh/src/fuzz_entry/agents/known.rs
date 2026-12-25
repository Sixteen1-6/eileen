//! What the oracle knows of the agents that a home has heard of, by what the other computer said
//! alone.

use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::ids::AgentId;
use eileen_contracts::mesh::{Agent, AgentState};

use super::Broken;
use crate::remote::{MAX_LEFT, State};

#[derive(Default)]
pub(super) struct Known {
    /// Those that the other computer named in any way.
    named: BTreeSet<AgentId>,
    /// Those of which the home told something.
    told: BTreeSet<AgentId>,
    /// Those that the home was surely told who they are.
    met: BTreeSet<AgentId>,
    /// Those that have ended or are gone, and whether the home surely was told so.
    over: BTreeMap<AgentId, bool>,
}

impl Known {
    /// An entry is there of this agent.
    pub(super) fn names(&mut self, agent: AgentId) {
        self.named.insert(agent);
    }

    /// The other computer says this of an agent, in a place where the home `surely` takes it from.
    pub(super) fn is(&mut self, agent: &Agent, surely: bool) {
        self.named.insert(agent.id);
        if surely {
            self.met.insert(agent.id);
        }
        if agent.state == AgentState::Ended {
            *self.over.entry(agent.id).or_default() |= surely;
        }
    }

    /// The home tells something of this agent, perhaps that it has `ended` or is gone.
    pub(super) fn tells(&mut self, agent: AgentId, ended: bool) {
        self.told.insert(agent);
        if ended {
            self.over.insert(agent, true);
        }
    }

    /// Whether there were so few that the home remembers each, also once it is gone.
    pub(super) fn are_few(&self) -> bool {
        self.named.len() <= MAX_LEFT
    }

    /// Whether the home has heard of an agent; `None` where that is not certain, since what comes
    /// before the first list is passed over.
    pub(super) fn knows(&self, agent: AgentId) -> Option<bool> {
        if !self.named.contains(&agent) {
            return Some(false);
        }
        let must = self.told.contains(&agent) || self.met.contains(&agent);
        (must && self.are_few()).then_some(true)
    }

    /// Whether those that run there, as the home says, are all that it knows and that have not
    /// ended. Gives how many they are.
    pub(super) fn is_right(&self, state: &State) -> Result<u32, Broken> {
        let running: BTreeSet<_> = state.running().into_iter().map(|(agent, _)| agent).collect();
        if !running.is_subset(&self.named) {
            return Err("an agent runs on the other computer that this one never named");
        }
        if self.are_few() && running.iter().any(|agent| self.over.get(agent) == Some(&true)) {
            return Err("an agent runs on the other computer that has ended");
        }
        let missing = |agent: &AgentId| !running.contains(agent) && !self.over.contains_key(agent);
        if self.are_few() && self.met.iter().any(missing) {
            return Err("an agent that runs on the other computer is missing");
        }
        Ok(u32::try_from(running.len()).unwrap_or(u32::MAX))
    }
}
