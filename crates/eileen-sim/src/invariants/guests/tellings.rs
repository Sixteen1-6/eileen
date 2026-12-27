//! Agents that are told to stop, as the watch accounts for them: section 2.19, "Stop".

use std::collections::BTreeSet;

use eileen_contracts::jobs::Route;
use eileen_core::guest::{Act, Connection, Given, Told};

/// An agent that is being told to stop.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Telling {
    pub(super) agent: Route,
    /// The user named it.
    pub(super) named: bool,
    /// A stop that it is told of closed the tools to it.
    pub(super) news: bool,
    /// The connections it was told through.
    pub(super) through: BTreeSet<Connection>,
    /// Those of which nothing was heard yet.
    pub(super) waiting: Vec<Connection>,
    worst: Option<Told>,
    /// How long ago it was last told, ms.
    pub(super) age: u64,
}

impl Telling {
    pub(super) const fn new(agent: Route) -> Self {
        Self {
            agent,
            named: false,
            news: false,
            through: BTreeSet::new(),
            waiting: Vec::new(),
            worst: None,
            age: 0,
        }
    }

    /// It is told through these connections, but once through each. The acts for that.
    pub(super) fn through(&mut self, connections: impl Iterator<Item = Connection>) -> Vec<Act> {
        let new: Vec<Connection> = connections.filter(|by| self.through.insert(*by)).collect();
        if !new.is_empty() {
            self.age = 0;
        }
        self.waiting.extend(&new);
        new.into_iter().map(Act::Tell).collect()
    }

    /// This is what came of it through one of them.
    pub(super) fn heard(&mut self, connection: Connection, told: Told) {
        let Some(at) = self.waiting.iter().position(|waits| *waits == connection) else { return };
        self.waiting.remove(at);
        if self.worst.is_none_or(|worst| how_bad(told) > how_bad(worst)) {
            self.worst = Some(told);
        }
    }

    /// What the user is to be told of it now. An agent that is not `held` any more, because it is
    /// gone or its tools are open again, is nothing to speak up about unless they named it.
    pub(super) fn came_of(&self, held: bool) -> Act {
        let told = self.worst.filter(|_| self.waiting.is_empty()).unwrap_or(Told::NotReached);
        let aloud = self.named || (self.news && held && told == Told::NotReached);
        Act::CameOf { agent: self.agent, told, aloud }
    }
}

const fn how_bad(told: Told) -> u8 {
    match told {
        Told::Stopped => 0,
        Told::NotSeenToStop => 1,
        Told::NotReached => 2,
    }
}

/// Whether a stop that was given like this, and names no agent, is about the agents' own work.
pub(super) const fn tells(given: Given) -> bool {
    match given {
        Given::ByHand => true,
        Given::ShortMute => false,
        Given::Spoken { named, over_audio } => named || !over_audio,
    }
}
