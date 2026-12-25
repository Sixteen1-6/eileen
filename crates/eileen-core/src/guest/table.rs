//! What Eileen keeps of the agents the user connected (BUILD.md section 2.19, "Connecting"), in a
//! table of its own in `eileen.db`. None of it is a setting, so no edit of `eileen.toml`, no
//! profile and no "undo that" connects an agent, brings one back or allows it more.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::Route;

use super::call::{Need, Refusal, Request};
use super::job::Verdict;
use super::level::Level;
use super::{Answer, Waits};

/// The most agents connected at once.
pub const MAX_AGENTS: usize = 4;

/// After this many of an agent's questions in a row without a yes, Eileen asks nothing more for
/// it until the user opens its row.
pub const MAX_DENIALS: u8 = 3;

/// The most sites, link schemes and apps an agent is allowed from now on. A yes past this many
/// counts once.
pub const MAX_ALLOWED: usize = 256;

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

/// What the user can allow an agent from now on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Standing {
    /// To open pages on this site: one exact host, in lower case.
    Site(String),
    /// To open links of this scheme, which go to whichever app has registered it.
    Scheme(String),
    /// To act in this app (section 2.6), named by its process.
    App(String),
}

/// What opens an agent's tools again after a stop. The later one is the stronger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Closed {
    /// "Continue", after a stop that named no agent.
    UntilContinue,
    /// "Let Codex go on", after "stop Codex".
    UntilNamed,
}

/// The last sign of life of an agent, which decides when its key lapses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Seen {
    /// None yet. The user connected it then.
    Never(WallTime),
    /// A program joined with its key and called nothing yet. The user connected it then.
    Joined(WallTime),
    /// It called then, or up to [`Waits::noted`] later.
    Called(WallTime),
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
    /// What the user allowed it from now on.
    pub allowed: BTreeSet<Standing>,
    /// The user allowed it every site.
    pub every_site: bool,
    /// Its tools are closed by a stop.
    pub closed: Option<Closed>,
    /// How many of its questions in a row got no yes. At [`MAX_DENIALS`] nothing more is asked.
    pub denials: u8,
    /// Its job is open. This lasts over a restart, or a stop right after one would miss an agent
    /// that was at work.
    pub job_open: bool,
}

impl Agent {
    /// An agent the user connected at `at`: the first level, and nothing allowed.
    pub(super) const fn new(at: WallTime) -> Self {
        Self {
            level: Level::Actions,
            key: None,
            seen: Seen::Never(at),
            allowed: BTreeSet::new(),
            every_site: false,
            closed: None,
            denials: 0,
            job_open: false,
        }
    }

    /// Whether the user allowed it this from now on.
    pub(super) fn may(&self, standing: &Standing) -> bool {
        (self.every_site && matches!(standing, Standing::Site(_)))
            || self.allowed.contains(standing)
    }

    /// The user answered a question about one of its calls: what that is to the call. A yes for
    /// more than the question was about, or past [`MAX_ALLOWED`], counts for this once.
    pub(super) fn answered(&mut self, need: &Need, answer: Answer) -> Verdict {
        if answer == Answer::No {
            self.denied();
            return Verdict::No;
        }
        self.denials = 0;
        let Need::Standing(standing) = need else { return Verdict::Once };
        if answer == Answer::EverySite && matches!(standing, Standing::Site(_)) {
            self.every_site = true;
        }
        if answer == Answer::FromNowOn && self.allowed.len() < MAX_ALLOWED {
            self.allowed.insert(standing.clone());
        }
        if self.may(standing) { Verdict::FromNowOn } else { Verdict::Once }
    }

    /// Why nothing like this runs for it now, whatever it acts on and the user would answer.
    pub(super) fn refuses(&self, request: &Request) -> Option<Refusal> {
        if self.closed.is_some() {
            return Some(Refusal::Stopped);
        }
        let has = |level: Level| level.serves(request.tool.as_str(), &request.op);
        if has(self.level) {
            None
        } else if has(Level::SeeAndControl) {
            Some(Refusal::Level)
        } else {
            Some(Refusal::Never)
        }
    }

    /// A stop closes the tools to it. One that named it is not undone by "continue".
    pub(super) fn stopped(&mut self, named: bool) {
        let until = if named { Closed::UntilNamed } else { Closed::UntilContinue };
        self.closed = self.closed.max(Some(until));
    }

    /// Whether Eileen has asked enough for it.
    pub(super) const fn asked_enough(&self) -> bool {
        self.denials >= MAX_DENIALS
    }

    /// One of its questions got no yes.
    pub(super) const fn denied(&mut self) {
        self.denials = self.denials.saturating_add(1);
    }

    /// A program joined with its key.
    pub(super) const fn joined(&mut self) {
        if let Seen::Never(at) = self.seen {
            self.seen = Seen::Joined(at);
        }
    }

    /// It called at `at`. Whether that was the first call with its key. The time of day can be
    /// wrong, and what is written never goes back with it: once the clock is right again, the
    /// call would look older than it is, and the key might lapse for that. A call by a clock that
    /// is ahead keeps the key good for that much longer, which is the lesser harm.
    pub(super) fn called(&mut self, at: WallTime, waits: &Waits) -> bool {
        let (first, seen) = match self.seen {
            Seen::Never(seen) | Seen::Joined(seen) => (true, seen),
            Seen::Called(seen) => (false, seen),
        };
        if first || at >= later(seen, waits.noted) {
            self.seen = Seen::Called(seen.max(at));
        }
        first
    }

    /// Whether its key has lapsed by `now`. One that was never used is good for
    /// [`Waits::unused`] from when the user connected the agent, on either side of that, since
    /// the clock may have been set back. One that was used is good for [`Waits::silent`] from the
    /// last call, which can have come up to [`Waits::noted`] after the one written down.
    pub(super) fn lapsed(&self, now: WallTime, waits: &Waits) -> bool {
        match self.seen {
            Seen::Never(at) => now.0.abs_diff(at.0) >= waits.unused / 1_000,
            Seen::Joined(at) | Seen::Called(at) => {
                now >= later(later(at, waits.silent), waits.noted)
            }
        }
    }

    /// Moves its last sign of life back by `ns`, and not before zero.
    pub(super) fn earlier_by(&mut self, ns: u64) {
        let (Seen::Never(at) | Seen::Joined(at) | Seen::Called(at)) = &mut self.seen;
        at.0 = at.0.saturating_sub_unsigned(ns / 1_000).max(0);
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
    /// themselves. They said no to such a question, stopped the agent it was about or left it
    /// unanswered, or a program ended an agent that they had stopped.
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
