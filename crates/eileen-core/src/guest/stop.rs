//! The user's stop, as it reaches outside agents (BUILD.md section 2.19, "Stop"): which agents
//! it tells to stop, and what comes of that.
//!
//! A stop closes Eileen's tools to an agent, which needs nothing of the agent. Then Eileen tells
//! the agent itself, the way the user would: its Stop button, or "stop" in its chat. That touches
//! another program's window, so it takes the user's own stop ([`User`]), happens once for each
//! connection and stop, and what came of it is told within [`super::Waits::tell`].

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use eileen_contracts::ids::MonoTime;
use eileen_contracts::jobs::Route;

use super::{Act, Connection, User};

/// How the user gave a stop that names no agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Given {
    /// By saying "stop" or "silence".
    Spoken {
        /// They also said Eileen's name.
        named: bool,
        /// Other audio was playing, which may be what said it.
        over_audio: bool,
    },
    /// By hand: typed, clicked, hands-off, a long press of the mute key, or on the phone.
    ByHand,
    /// By a short press of the mute key, which says that Eileen should not listen or act, and
    /// nothing about an agent's own work.
    ShortMute,
}

/// A stop the user gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stop {
    /// The agent it names, or every agent whose job is open.
    pub(super) agent: Option<Route>,
    /// Whether it tells the agents it reaches to stop, or only closes the tools to them.
    pub(super) tells: bool,
}

impl Stop {
    /// A stop of everything that acts for the user. Words that may have come from a video close
    /// the tools like any, and touch no other program's window.
    #[must_use]
    pub const fn everything(_: User, given: Given) -> Self {
        let tells = match given {
            Given::Spoken { named, over_audio } => named || !over_audio,
            Given::ByHand => true,
            Given::ShortMute => false,
        };
        Self { agent: None, tells }
    }

    /// "Stop Codex", or the button in the agent's row on the HUD.
    #[must_use]
    pub const fn agent(_: User, agent: Route) -> Self {
        Self { agent: Some(agent), tells: true }
    }

    /// The agent it names, if it names one.
    #[must_use]
    pub const fn named(&self) -> Option<Route> {
        self.agent
    }
}

/// What came of telling an agent to stop, from the best to the worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Told {
    /// It was told, and was seen to stop.
    Stopped,
    /// It was told, and was not seen to stop.
    NotSeenToStop,
    /// It could not be told: no window of its program was there, or none of the ways to tell it
    /// was sure.
    NotReached,
}

/// Whether the user hears what came of telling an agent, and does not only see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Aloud {
    No,
    /// Only that it was not reached, while it is still there and its tools are closed.
    IfNotReached,
    Always,
}

/// An agent being told to stop.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Telling {
    aloud: Aloud,
    /// The connections it is told through, with what came of each that was heard of.
    through: BTreeMap<Connection, Option<Told>>,
    /// When the user is told, whatever was heard by then.
    due: MonoTime,
}

/// The agents being told to stop.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct Tellings(BTreeMap<Route, Telling>);

impl Tellings {
    /// Tells an agent through each of its connections. One that is being told already is not told
    /// twice, but for the connections it opened since.
    pub(super) fn tell(
        &mut self,
        (agent, aloud): (Route, Aloud),
        connections: &BTreeMap<Connection, Route>,
        due: MonoTime,
        out: &mut Vec<Act>,
    ) {
        let telling =
            self.0.entry(agent).or_insert(Telling { aloud, through: BTreeMap::new(), due });
        telling.aloud = telling.aloud.max(aloud);
        for (&connection, _) in connections.iter().filter(|(_, of)| **of == agent) {
            if let Entry::Vacant(new) = telling.through.entry(connection) {
                new.insert(None);
                telling.due = due;
                out.push(Act::Tell(connection));
            }
        }
    }

    /// This is what came of telling an agent through `connection`.
    pub(super) fn told(&mut self, connection: Connection, told: Told) {
        for telling in self.0.values_mut() {
            if let Some(came) = telling.through.get_mut(&connection) {
                came.get_or_insert(told);
            }
        }
    }

    /// Tells the user of the agents that all was heard of, or that had long enough. What counts
    /// is the worst of an agent's connections, since the window that was not reached may be the
    /// one still at work; and a connection nothing was heard of was not reached, for all Eileen
    /// knows. `closed` says whether an agent is still there, with its tools closed.
    pub(super) fn tick(
        &mut self,
        now: MonoTime,
        closed: impl Fn(Route) -> bool,
        out: &mut Vec<Act>,
    ) {
        self.0.retain(|&agent, telling| {
            let came = telling.through.values();
            if now < telling.due && came.clone().any(Option::is_none) {
                return true;
            }
            let worst = came.map(|told| told.unwrap_or(Told::NotReached)).max();
            let told = worst.unwrap_or(Told::NotReached);
            let aloud = match telling.aloud {
                Aloud::No => false,
                Aloud::IfNotReached => told == Told::NotReached && closed(agent),
                Aloud::Always => true,
            };
            out.push(Act::CameOf { agent, told, aloud });
            false
        });
    }

    pub(super) fn next_deadline(&self) -> Option<MonoTime> {
        self.0.values().map(|telling| telling.due).min()
    }

    /// Every instant they hold.
    pub(super) fn instants(&mut self) -> impl Iterator<Item = &mut MonoTime> {
        self.0.values_mut().map(|telling| &mut telling.due)
    }
}
