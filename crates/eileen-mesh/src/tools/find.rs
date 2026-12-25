//! Which computer a caller means, and which one an agent is on.

use std::collections::{BTreeMap, VecDeque};

use eileen_contracts::ids::AgentId;

use super::trouble::{Of, Trouble};
use crate::backend::{Machine, MeshError};
use crate::node::MachineId;

/// How many agents' computers are remembered.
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

/// Which computer each agent is on, as far as it was asked for since this Eileen started. An agent
/// stays where it was first found, so no other computer can take it over later by its id.
#[derive(Debug, Default)]
pub(super) struct Known {
    on: BTreeMap<AgentId, MachineId>,
    /// The oldest first.
    order: VecDeque<AgentId>,
}

impl Known {
    pub(super) fn of(&self, agent: AgentId) -> Option<MachineId> {
        self.on.get(&agent).cloned()
    }

    /// Remembers where an agent was found, and gives the computer it is held to: the first.
    pub(super) fn learn(&mut self, agent: AgentId, machine: &MachineId) -> MachineId {
        if let Some(first) = self.on.get(&agent) {
            return first.clone();
        }
        if self.order.len() >= REMEMBERED
            && let Some(oldest) = self.order.pop_front()
        {
            self.on.remove(&oldest);
        }
        self.on.insert(agent, machine.clone());
        self.order.push_back(agent);
        machine.clone()
    }
}
