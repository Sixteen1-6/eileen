//! What Eileen keeps of the agents the user connected (BUILD.md section 2.19, "Connecting"), in a
//! table of its own in `eileen.db`. None of it is a setting, so no edit of `eileen.toml`, no
//! profile and no "undo that" connects an agent, brings one back or allows it more.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::Route;

use super::Waits;
use super::level::Level;

/// The most agents connected at once.
pub const MAX_AGENTS: usize = 4;

/// The most ended keys remembered: the oldest is forgotten first. All that a remembered key
/// changes is that a program with an old entry is told to connect again and is not taken for a
/// break-in.
pub const MAX_ENDED: usize = 16;

/// The digest of an agent's key. The key itself is made, shown and checked outside the core.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyDigest(pub [u8; 32]);

impl fmt::Debug for KeyDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyDigest([hidden])")
    }
}

/// The last sign of life of an agent, which decides when its key lapses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Seen {
    /// None yet. The user connected it then.
    Never(WallTime),
    /// A program joined with its key. The user connected it then.
    Joined(WallTime),
}

/// One agent the user connected.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Agent {
    /// What it may call.
    pub level: Level,
    /// The digest of its key, once there is one.
    pub key: Option<KeyDigest>,
    /// Its last sign of life.
    pub seen: Seen,
}

impl Agent {
    /// An agent the user connected at `at`, at the first level.
    pub(super) const fn new(at: WallTime) -> Self {
        Self { level: Level::Actions, key: None, seen: Seen::Never(at) }
    }

    /// A program joined with its key.
    pub(super) const fn joined(&mut self) {
        if let Seen::Never(at) = self.seen {
            self.seen = Seen::Joined(at);
        }
    }

    /// Whether its key has lapsed by `now`. One that was never used is good for
    /// [`Waits::unused`] from when the user connected the agent, on either side of that, since
    /// the clock may have been set back. One that was used is good for [`Waits::silent`].
    pub(super) fn lapsed(&self, now: WallTime, waits: &Waits) -> bool {
        match self.seen {
            Seen::Never(at) => now.0.abs_diff(at.0) >= waits.unused / 1_000,
            Seen::Joined(at) => now >= later(at, waits.silent),
        }
    }
}

/// `ns` after `at`.
const fn later(at: WallTime, ns: u64) -> WallTime {
    WallTime(at.0.saturating_add_unsigned(ns / 1_000))
}

/// The agents the user connected, and what is kept beside them. Whoever holds the machine stores
/// this whenever a step changed it, and gives it to [`super::Guests::restore`] at the next start.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Table {
    /// The agents, at most [`MAX_AGENTS`], by the name the user gave each. The name follows the
    /// rule of a [`Route`], so "stop Codex" finds an agent and a worker by the same word.
    pub agents: BTreeMap<Route, Agent>,
    /// No program can ask to connect an agent, until the user says yes to one they asked for
    /// themselves. They said no to such a question or left it unanswered.
    pub barred: bool,
    /// The digests of keys that have ended, the newest last, at most [`MAX_ENDED`].
    pub ended: VecDeque<KeyDigest>,
}

impl Table {
    /// Remembers that this key has ended.
    pub(super) fn end(&mut self, key: KeyDigest) {
        while self.ended.len() >= MAX_ENDED {
            self.ended.pop_front();
        }
        self.ended.push_back(key);
    }
}
