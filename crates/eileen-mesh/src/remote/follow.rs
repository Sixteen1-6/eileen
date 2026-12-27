//! Following the agents of another computer: every entry is told once, in the order of its number,
//! however many come late, come twice or never come. That computer may be broken or hostile, so
//! what it says is cut to the limits of the contract, and an agent that is gone stays gone.

use std::collections::{BTreeMap, VecDeque};

use eileen_contracts::ids::AgentId;
use eileen_contracts::mesh::{
    Agent, AgentEntry, AgentEvent, AgentNews, AgentPage, AgentState, MAX_ENTRIES, ReadAgent,
};

use super::wants::{Wanted, Wants, Who};
use crate::agents::within;
use crate::backend::Happened;

#[cfg(test)]
mod tests;

/// The most agents followed on one computer. One keeps [`crate::agents::MAX_AGENTS`] today.
pub(super) const MAX_FOLLOWED: usize = 1024;
/// How many of the latest agents that are followed no more are remembered.
pub(crate) const MAX_LEFT: usize = 1024;

/// One agent.
#[derive(Debug, Default)]
struct Followed {
    /// The last entry told, or told as lost.
    have: u64,
    /// The newest entry heard of.
    last: u64,
    /// The page on its way, by the number it starts after.
    reading: Option<u64>,
    /// When its last page was asked for, in turns.
    turn: u64,
    /// Whether its end was told.
    ended: bool,
    /// Whether the computer said in any way that it has ended.
    over: bool,
    /// Who it is, once the computer said so.
    who: Option<Who>,
}

impl Followed {
    /// The computer says this of the agent.
    fn is(&mut self, agent: &Agent) {
        self.over |= agent.state == AgentState::Ended;
        self.who.get_or_insert_with(|| Who::of(agent));
    }

    fn tell(&mut self, agent: AgentId, entry: AgentEntry, wants: &mut Wants) -> Happened {
        self.have = entry.seq;
        self.last = self.last.max(entry.seq);
        self.ended |= matches!(entry.event, AgentEvent::Ended { .. });
        self.over |= self.ended;
        let entry = AgentEntry { event: within(entry.event), ..entry };
        wants.told(agent, &entry);
        Happened::News(AgentNews { agent, entry })
    }

    /// The entries up to `until` that were not told never come.
    const fn lose(&mut self, agent: AgentId, until: u64) -> Option<Happened> {
        if until <= self.have {
            return None;
        }
        self.have = until;
        Some(Happened::Lost { agent, until })
    }
}

/// The agents of one computer.
#[derive(Debug, Default)]
pub(super) struct Follow {
    agents: BTreeMap<AgentId, Followed>,
    wants: Wants,
    /// The latest that are followed no more. No other agent ever gets their ids.
    left: VecDeque<AgentId>,
    listed: bool,
    turn: u64,
}

impl Follow {
    /// Whether the computer ever listed its agents. Nothing is followed before.
    pub(super) const fn listed(&self) -> bool {
        self.listed
    }

    /// Takes the list of its agents. Those of the first list are followed from now on, or from the
    /// oldest want that is open, and what they did before is history to read. One that a later list
    /// brings started meanwhile, so it is followed from its first entry. One that is not in it is
    /// gone.
    pub(super) fn list(&mut self, agents: &[Agent]) -> Vec<Happened> {
        let first = !std::mem::replace(&mut self.listed, true);
        let newest = agents.iter().rev().take(MAX_FOLLOWED);
        let there: BTreeMap<_, _> = newest.map(|agent| (agent.id, agent)).collect();
        let gone = self.agents.extract_if(.., |id, _| !there.contains_key(id)).collect();
        let told = self.leave(gone);
        for (id, agent) in there {
            if self.has_left(id) {
                continue;
            }
            let followed = self.agents.entry(id).or_default();
            if first {
                let wants = agent.wants.map_or(agent.last, |oldest| oldest.saturating_sub(1));
                followed.have = wants.min(agent.last);
                followed.ended = agent.state == AgentState::Ended;
            }
            followed.last = followed.last.max(agent.last);
            followed.is(agent);
            self.wants.seen(agent);
        }
        told
    }

    /// The computer started again, and has none of the agents it had.
    pub(super) fn start_over(&mut self) -> Vec<Happened> {
        let gone = std::mem::take(&mut self.agents);
        self.leave(gone)
    }

    /// Follows these no more, and gives what to tell of them.
    fn leave(&mut self, gone: BTreeMap<AgentId, Followed>) -> Vec<Happened> {
        let mut told = Vec::new();
        for (agent, followed) in gone {
            if self.left.len() >= MAX_LEFT {
                self.left.pop_front();
            }
            self.left.push_back(agent);
            self.wants.leave(agent);
            if !followed.ended {
                told.push(Happened::Gone { agent });
            }
        }
        told
    }

    /// Whether this agent was followed, and is no more.
    fn has_left(&self, agent: AgentId) -> bool {
        !self.agents.contains_key(&agent) && self.left.contains(&agent)
    }

    /// Whether this agent is on that computer, or was.
    pub(super) fn knows(&self, agent: AgentId) -> bool {
        self.agents.contains_key(&agent) || self.left.contains(&agent)
    }

    /// Takes an entry that came by itself. One that is further on than the next is told once those
    /// before it were read. So is one of an agent that wants something and of which nothing else is
    /// known: who it is comes with the page.
    pub(super) fn news(&mut self, AgentNews { agent, entry }: AgentNews) -> Option<Happened> {
        if !self.has_place(agent) {
            return None;
        }
        let followed = self.agents.entry(agent).or_default();
        followed.last = followed.last.max(entry.seq);
        let known = followed.who.is_some() || !matches!(entry.event, AgentEvent::Wants(_));
        let next = known && followed.have.checked_add(1) == Some(entry.seq);
        next.then(|| followed.tell(agent, entry, &mut self.wants))
    }

    /// Takes what the computer answers of an agent, so that one it has just started is known by its
    /// name. Its entries come by themselves, so none of them is missing yet.
    pub(super) fn is(&mut self, agent: &Agent) {
        if self.has_place(agent.id) {
            self.agents.entry(agent.id).or_default().is(agent);
        }
    }

    /// The agents that have not ended, and who each is.
    pub(super) fn running(&self) -> Vec<(AgentId, Who)> {
        let running = self.agents.iter().filter(|(_, followed)| !followed.over);
        running.filter_map(|(id, followed)| Some((*id, followed.who.clone()?))).collect()
    }

    /// What the agents want.
    pub(super) fn wants(&self) -> Vec<Wanted> {
        self.wants.open(|agent| self.agents.get(&agent)?.who.clone())
    }

    /// Whoever asked for it settled this want.
    pub(super) fn settled(&mut self, agent: AgentId, request: u64) {
        self.wants.settled(agent, request);
    }

    /// The next page to read, if one is missing. Call [`Follow::reads`] once it is on its way.
    pub(super) fn next(&self) -> Option<ReadAgent> {
        // Each in its turn, so that one that never stops does not keep the others waiting.
        let behind = |agent: &Followed| agent.reading.is_none() && agent.have < agent.last;
        let behind = self.agents.iter().filter(|(_, agent)| behind(agent));
        let (id, agent) = behind.min_by_key(|(_, agent)| agent.turn)?;
        Some(ReadAgent { agent: *id, after: agent.have, limit: MAX_ENTRIES })
    }

    /// `read` was asked for.
    pub(super) fn reads(&mut self, read: ReadAgent) {
        self.turn = self.turn.saturating_add(1);
        if let Some(agent) = self.agents.get_mut(&read.agent) {
            (agent.reading, agent.turn) = (Some(read.after), self.turn);
        }
    }

    /// Takes the page of `agent` that was on its way; `None` for one that makes no sense.
    pub(super) fn page(&mut self, agent: AgentId, page: Option<AgentPage>) -> Vec<Happened> {
        let Some(followed) = self.agents.get_mut(&agent) else { return Vec::new() };
        let after = followed.reading.take().unwrap_or(followed.have);
        let mut told = Vec::new();
        // Another agent's entries must not be told as this one's.
        if let Some(page) = page.filter(|page| page.agent.id == agent) {
            followed.last = followed.last.max(page.agent.last);
            followed.is(&page.agent);
            // Any more than were asked for come with the next page.
            for entry in page.entries.into_iter().take(usize::from(MAX_ENTRIES)) {
                if entry.seq > followed.have {
                    // Those the page skips are not on that computer, or not any more.
                    told.extend(followed.lose(agent, entry.seq.saturating_sub(1)));
                    told.push(followed.tell(agent, entry, &mut self.wants));
                }
            }
            // Last, since it is as the agent was when all of these were made.
            self.wants.seen(&page.agent);
        }
        if followed.have <= after {
            // It gave nothing of what it says there is. Asking on would never end.
            told.extend(followed.lose(agent, followed.last));
        }
        told
    }

    /// The page of `agent` was refused.
    pub(super) fn refused(&mut self, agent: AgentId, gone: bool) -> Option<Happened> {
        if gone {
            let followed = self.agents.remove(&agent)?;
            return self.leave(BTreeMap::from([(agent, followed)])).pop();
        }
        if let Some(followed) = self.agents.get_mut(&agent) {
            // Not asked for again before there is more to read or a new list.
            (followed.reading, followed.last) = (None, followed.have);
        }
        None
    }

    /// The page of `agent` did not come.
    pub(super) fn missed(&mut self, agent: AgentId) {
        if let Some(followed) = self.agents.get_mut(&agent) {
            followed.reading = None;
        }
    }

    /// The connection was lost, and every page on its way with it.
    pub(super) fn again(&mut self) {
        for followed in self.agents.values_mut() {
            followed.reading = None;
        }
    }

    /// Whether this agent is followed, or can be from now on: not before the first list, nor once it
    /// has left. If need be it gets the place of the oldest that ended.
    fn has_place(&mut self, agent: AgentId) -> bool {
        if !self.listed || self.has_left(agent) {
            return false;
        }
        if self.agents.contains_key(&agent) || self.agents.len() < MAX_FOLLOWED {
            return true;
        }
        let ended = self.agents.iter().find_map(|(id, agent)| agent.ended.then_some(*id));
        let Some((id, followed)) = ended.and_then(|id| self.agents.remove_entry(&id)) else {
            return false;
        };
        // Its end was told, so there is nothing to say.
        self.leave(BTreeMap::from([(id, followed)]));
        true
    }
}
