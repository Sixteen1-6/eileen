//! Which computer a caller means, and which one an agent is on.

use std::collections::{BTreeMap, VecDeque};

use eileen_contracts::ids::AgentId;

use super::list::Listed;
use super::trouble::{Of, Trouble};
use crate::backend::{Machine, MeshError};
use crate::node::MachineId;

/// How many agents of each computer are remembered.
const REMEMBERED: usize = 1024;

/// The paired computers, by the names the person gave them.
#[derive(Debug)]
pub(super) struct Machines(pub(super) Vec<Machine>);

impl Machines {
    /// The id of the computer that is [called](Self::called) `asked`.
    pub(super) fn named(&self, asked: &str) -> Result<&MachineId, Trouble> {
        let one = self.called(asked)?;
        one.id.as_ref().ok_or_else(|| Trouble::NeverReached(one.label.clone()))
    }

    /// The computer that is called `asked`, or else the one that has it as its id. A name need not
    /// be typed exactly: its case is passed over when that leaves one computer. It comes first
    /// because the person gives it: a computer draws its id itself, and could take another's name.
    pub(super) fn called(&self, asked: &str) -> Result<&Machine, Trouble> {
        let asked = asked.trim();
        let is_id = |one: &Machine| one.id.as_ref().is_some_and(|id| id.as_str() == asked);
        let fits: [&dyn Fn(&Machine) -> bool; 3] =
            [&|one| one.label == asked, &|one| same_name(&one.label, asked), &is_id];
        for fits in fits {
            let mut found = self.0.iter().filter(|one| fits(one));
            match (found.next(), found.next()) {
                (Some(one), None) => return Ok(one),
                (Some(_), Some(_)) => {
                    let ids = self.0.iter().filter(|one| fits(one));
                    let ids = ids.filter_map(|one| Some(one.id.as_ref()?.as_str().to_owned()));
                    return Err(Trouble::Several { asked: asked.to_owned(), ids: ids.collect() });
                }
                (None, _) => {}
            }
        }
        if self.0.is_empty() {
            return Err(Trouble::NonePaired);
        }
        let known = self.0.iter().map(|one| one.label.clone()).collect();
        Err(Trouble::NoMachine { asked: asked.to_owned(), known })
    }

    /// What to call a computer: its name, or its id when another one has that name too.
    pub(super) fn name_of(&self, id: &MachineId) -> String {
        let label = self.0.iter().find(|one| one.id.as_ref() == Some(id)).map(|one| &one.label);
        match label {
            Some(label)
                if self.0.iter().filter(|one| same_name(&one.label, label)).count() == 1 =>
            {
                label.clone()
            }
            Some(_) | None => id.as_str().to_owned(),
        }
    }

    /// Why a request of the computer `id` came to nothing.
    pub(super) fn trouble(&self, id: &MachineId, of: Of, error: MeshError) -> Trouble {
        Trouble::Asked { machine: self.name_of(id), of, error }
    }
}

fn same_name(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

/// Which computer each agent is on, as far as this Eileen knows for sure: it started the agent
/// there, or found it there when it asked every computer. An agent stays on the first one, so no
/// other can take it over later by its id.
#[derive(Debug, Default)]
pub(super) struct Known {
    on: BTreeMap<AgentId, MachineId>,
    /// The agents of each computer, the oldest first. So one that says it has thousands makes
    /// nobody forget those of another.
    order: BTreeMap<MachineId, VecDeque<AgentId>>,
}

impl Known {
    pub(super) fn of(&self, agent: AgentId) -> Option<MachineId> {
        self.on.get(&agent).cloned()
    }

    /// Whether an agent is on another computer than `machine`.
    pub(super) fn elsewhere(&self, agent: AgentId, machine: &MachineId) -> bool {
        self.on.get(&agent).is_some_and(|on| on != machine)
    }

    /// Remembers where an agent is, unless that is known.
    pub(super) fn learn(&mut self, agent: AgentId, machine: &MachineId) {
        if self.on.contains_key(&agent) {
            return;
        }
        let order = self.order.entry(machine.clone()).or_default();
        if order.len() >= REMEMBERED
            && let Some(oldest) = order.pop_front()
        {
            self.on.remove(&oldest);
        }
        order.push_back(agent);
        self.on.insert(agent, machine.clone());
    }

    /// Learns from what every paired computer said that it has. Nothing, if one of them could not
    /// be asked: it may have had an agent first that another now says is its own. An agent that two
    /// of them have is on neither for sure.
    pub(super) fn learn_from(&mut self, lists: &[(&Machine, Listed)]) {
        let mut on: BTreeMap<AgentId, Option<&MachineId>> = BTreeMap::new();
        for (one, list) in lists {
            // One that was never linked was given no agent.
            let Some(id) = &one.id else { continue };
            let Some(Ok(list)) = list else { return };
            for agent in &list.agents {
                let on = on.entry(agent.id).or_insert(Some(id));
                *on = on.filter(|first| *first == id);
            }
        }
        for (agent, machine) in on {
            if let Some(machine) = machine {
                self.learn(agent, machine);
            }
        }
    }
}
