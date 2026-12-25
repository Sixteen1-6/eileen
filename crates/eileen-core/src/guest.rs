//! Outside agents that use Eileen's tools (BUILD.md section 2.19, decision D105): who is
//! connected, and at which level.
//!
//! [`Guests`] is pure, cloneable and hashable, as [`crate::turn::Turns`] is. It is given the
//! time, what the user commands and answers, and which programs come with a key, and what it wants
//! done comes out as [`Act`]s. `Core::step` does not use it yet: slice S1 comes first (section
//! 6.17).
//!
//! An agent is a program Eileen did not start, so nothing it sends is believed:
//!
//! - It is known by its key. The name is the user's word for it, and no name, path or text the
//!   program gives changes what it may do.
//! - What only the user can do takes a [`User`]. An answer to a question has to come from where
//!   an approval can, and the core has checked it as section 2.5 says before it gets here.
//!
//! Every input first acts on the waits that are over, so an answer that comes after its deadline
//! finds it passed, however late the core's timer runs. So acts can come out of any input, of one
//! that is refused too, and each of them has to be carried out, in their order.

use std::collections::BTreeMap;
use std::fmt;

use eileen_contracts::ids::{MonoTime, WallTime};
use eileen_contracts::jobs::Route;

mod level;
mod table;
mod user;

pub use level::Level;
pub use table::{Agent, KeyDigest, MAX_AGENTS, MAX_ENDED, Seen, Table};
pub use user::User;

/// The most connections open at once, all agents together.
pub const MAX_CONNECTIONS: usize = 8;

/// How long the machine waits, ns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Waits {
    /// For the user to answer a question.
    pub question: u64,
    /// For a program to come with a new key, before that lapses.
    pub unused: u64,
    /// For a sign of life of the agent, before its key lapses.
    pub silent: u64,
}

impl Waits {
    /// The plan's.
    pub const PLAN: Self = Self {
        question: 30 * 60_000_000_000,
        unused: 24 * 3_600_000_000_000,
        silent: 90 * 24 * 3_600_000_000_000,
    };
}

impl Default for Waits {
    fn default() -> Self {
        Self::PLAN
    }
}

/// When an input came, on both clocks: waits are measured on the first, which nothing sets back,
/// and what outlives a restart on the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Now {
    /// Since the core started.
    pub mono: MonoTime,
    /// The time of day.
    pub wall: WallTime,
}

/// A running `eileen-shim` with an agent's key, by the number the dispatcher gave it, which no
/// other connection of this run has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Connection(pub u64);

/// A question to the user. It is known by all it says, so an answer is only ever to what the user
/// saw. One is open at a time.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Question {
    /// Whether to connect this agent, or to connect it anew, which starts it over.
    Connect {
        /// The agent.
        agent: Route,
        /// A program asked, not the user, and the question says so.
        program: bool,
    },
    /// Whether to raise this agent to [`Level::SeeAndControl`].
    Raise {
        /// The agent.
        agent: Route,
    },
}

/// The user's answer to a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Answer {
    /// No.
    No,
    /// Yes.
    Yes,
}

/// Why the user is not asked to connect an agent, or to give it more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NotAsked {
    /// The agent has the assistant's own name.
    OwnName,
    /// [`MAX_AGENTS`] agents are connected.
    Full,
    /// A program asked, and [`Table::barred`] is set.
    Barred,
    /// A program asked while another such question is open.
    Open,
    /// No agent of this name is connected.
    NoAgent,
    /// The agent sees and controls already.
    Raised,
}

impl fmt::Display for NotAsked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OwnName => f.write_str("that is the assistant's own name"),
            Self::Full => write!(f, "{MAX_AGENTS} agents are connected; disconnect one first"),
            Self::Barred => f.write_str("the user said no; only they can ask now"),
            Self::Open => f.write_str("the user is being asked about an agent already"),
            Self::NoAgent => f.write_str("no agent of that name is connected"),
            Self::Raised => f.write_str("that agent sees and controls already"),
        }
    }
}

impl std::error::Error for NotAsked {}

/// Why a program that brought a key was not let in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NotJoined {
    /// The key has ended or lapsed: the program is told to have the user connect it again.
    Ended,
    /// No agent has or had this key, which is a security event.
    Unknown,
    /// [`MAX_CONNECTIONS`] are open.
    Full,
}

impl fmt::Display for NotJoined {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ended => {
                f.write_str("this key has ended; ask the user to connect this agent again")
            }
            Self::Unknown => f.write_str("no agent has this key"),
            Self::Full => write!(f, "{MAX_CONNECTIONS} connections are open"),
        }
    }
}

impl std::error::Error for NotJoined {}

/// What the machine asks the core to do.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Act {
    /// Ask the user this.
    Ask(Question),
    /// Take this question down: it is over without an answer.
    Withdraw(Question),
    /// Make this agent a key and show the user the entry to paste; the digest comes back in
    /// [`Guests::keyed`].
    MakeKey(Route),
    /// Tell this agent's connections that they have other tools now.
    ToolsChanged(Route),
    /// Close this connection: its key has ended.
    Close(Connection),
}

/// The outside agents and their connections.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Guests {
    waits: Waits,
    table: Table,
    /// The open question about an agent itself, and until when.
    asking: Option<(Question, MonoTime)>,
    connections: BTreeMap<Connection, Route>,
}

impl Guests {
    /// The agents that `table` holds, at a start of the core. None has a connection yet.
    #[must_use]
    pub fn restore(table: Table, waits: Waits) -> Self {
        Self { waits, table, ..Self::default() }
    }

    /// What is kept of the agents.
    #[must_use]
    pub const fn table(&self) -> &Table {
        &self.table
    }

    /// Asks the user whether to connect `agent`. `by` is the user, or `None` when a program
    /// asked, on the command line; `own_name` is the assistant's. The user's own request takes
    /// the place of a question that is open.
    pub fn connect(
        &mut self,
        agent: Route,
        by: Option<User>,
        own_name: &str,
        now: Now,
        out: &mut Vec<Act>,
    ) -> Result<(), NotAsked> {
        self.catch_up(now, out);
        if own_name.eq_ignore_ascii_case(agent.as_str()) {
            return Err(NotAsked::OwnName);
        }
        let entry = self.table.agents.get(&agent);
        if entry.is_none() && self.table.agents.len() >= MAX_AGENTS {
            return Err(NotAsked::Full);
        }
        if by.is_none() && self.table.barred {
            return Err(NotAsked::Barred);
        }
        if by.is_none() && self.asking.is_some() {
            return Err(NotAsked::Open);
        }
        self.ask(Question::Connect { agent, program: by.is_none() }, now, out);
        Ok(())
    }

    /// Asks the user whether `agent` may see and control. Only they can start this.
    pub fn raise(
        &mut self,
        agent: Route,
        _by: User,
        now: Now,
        out: &mut Vec<Act>,
    ) -> Result<(), NotAsked> {
        self.catch_up(now, out);
        let entry = self.table.agents.get(&agent).ok_or(NotAsked::NoAgent)?;
        if entry.level == Level::SeeAndControl {
            return Err(NotAsked::Raised);
        }
        self.ask(Question::Raise { agent }, now, out);
        Ok(())
    }

    /// The user answered a question. An answer to one that is not open any more does nothing, and
    /// neither does one that came a way that cannot approve, a No included.
    pub fn answer(
        &mut self,
        question: &Question,
        answer: Answer,
        by: User,
        now: Now,
        out: &mut Vec<Act>,
    ) {
        self.catch_up(now, out);
        if !by.approves {
            return;
        }
        if self.asking.take_if(|(open, _)| open == question).is_some() {
            self.settle(question, answer == Answer::Yes, now, out);
        }
    }

    /// The runtime made the key that [`Act::MakeKey`] asked for. If it was asked twice, the last
    /// one counts, as the entry the user saw last.
    pub fn keyed(&mut self, agent: Route, key: KeyDigest, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        let Some(entry) = self.table.agents.get_mut(&agent) else {
            self.table.end(key);
            return;
        };
        if let Some(earlier) = entry.key.replace(key) {
            self.table.end(earlier);
            self.close(agent, out);
        }
    }

    /// Ends an agent at once: its key and its connections. Nothing but a new yes of the user brings
    /// it back.
    pub fn disconnect(&mut self, agent: Route, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        self.end(agent, out);
    }

    /// A shim that brought this key opened a connection: which agent it is. A key that has lapsed
    /// lets nobody in, and that is all: the agent stays in the table for the user to see, and
    /// nothing is lost if it was the clock that was wrong.
    pub fn joined(
        &mut self,
        connection: Connection,
        key: &KeyDigest,
        now: Now,
        out: &mut Vec<Act>,
    ) -> Result<Route, NotJoined> {
        self.catch_up(now, out);
        let mut agents = self.table.agents.iter_mut();
        let Some((agent, entry)) = agents.find(|(_, entry)| entry.key.as_ref() == Some(key)) else {
            let ended = self.table.ended.contains(key);
            return Err(if ended { NotJoined::Ended } else { NotJoined::Unknown });
        };
        if entry.lapsed(now.wall, &self.waits) {
            return Err(NotJoined::Ended);
        }
        if self.connections.len() >= MAX_CONNECTIONS {
            return Err(NotJoined::Full);
        }
        entry.joined();
        self.connections.insert(connection, *agent);
        Ok(*agent)
    }

    /// A connection closed.
    pub fn left(&mut self, connection: Connection, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        self.connections.remove(&connection);
    }

    /// Acts on every wait that is over, as every other input does first.
    pub fn tick(&mut self, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
    }

    /// The next instant at which [`Guests::tick`] has something to do, if no input comes first.
    #[must_use]
    pub fn next_deadline(&self) -> Option<MonoTime> {
        self.asking.as_ref().map(|(_, due)| *due)
    }

    fn catch_up(&mut self, now: Now, out: &mut Vec<Act>) {
        if let Some((question, _)) = self.asking.take_if(|(_, due)| *due <= now.mono) {
            out.push(Act::Withdraw(question.clone()));
            self.settle(&question, false, now, out);
        }
    }

    /// Opens a question about an agent itself, in the place of one that is open.
    fn ask(&mut self, question: Question, now: Now, out: &mut Vec<Act>) {
        let due = after(now.mono, self.waits.question);
        if let Some((open, _)) = self.asking.replace((question.clone(), due)) {
            out.push(Act::Withdraw(open));
        }
        out.push(Act::Ask(question));
    }

    /// A question about an agent itself is over: with a yes, or without.
    fn settle(&mut self, question: &Question, yes: bool, now: Now, out: &mut Vec<Act>) {
        match question {
            Question::Connect { agent, .. } if yes => {
                self.end(*agent, out);
                self.table.agents.insert(*agent, Agent::new(now.wall));
                self.table.barred = false;
                out.push(Act::MakeKey(*agent));
            }
            Question::Connect { .. } => self.table.barred = true,
            Question::Raise { agent } => {
                if let Some(entry) = self.table.agents.get_mut(agent).filter(|_| yes) {
                    entry.level = Level::SeeAndControl;
                    out.push(Act::ToolsChanged(*agent));
                }
            }
        }
    }

    /// Ends an agent, if it is connected.
    fn end(&mut self, agent: Route, out: &mut Vec<Act>) {
        self.close(agent, out);
        let Some(entry) = self.table.agents.remove(&agent) else { return };
        if let Some(key) = entry.key {
            self.table.end(key);
        }
        let about_it = Question::Raise { agent };
        if let Some((open, _)) = self.asking.take_if(|(open, _)| *open == about_it) {
            out.push(Act::Withdraw(open));
        }
    }

    /// Closes an agent's connections: the key they came with has ended.
    fn close(&mut self, agent: Route, out: &mut Vec<Act>) {
        self.connections.retain(|connection, of| {
            if *of == agent {
                out.push(Act::Close(*connection));
            }
            *of != agent
        });
    }
}

/// `ns` after `at`.
const fn after(at: MonoTime, ns: u64) -> MonoTime {
    MonoTime(at.0.saturating_add(ns))
}

#[cfg(test)]
mod tests;
