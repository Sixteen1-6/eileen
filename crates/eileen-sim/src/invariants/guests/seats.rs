//! The agents the user connected, as the watch accounts for them: section 2.19, "Connecting",
//! "Levels" and "Limits".

use std::collections::BTreeSet;

use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::Tier;
use eileen_core::guest::{
    Agent, Answer, Closed, Facts, KeyDigest, Level, Need, Refusal, Request, Seen, Standing,
};

use super::Limits;

/// The noes in a row after which nothing more is asked.
const NOES: u8 = 3;
/// The most an agent is allowed from now on.
const ALLOWED: usize = 256;

/// An agent the user connected.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Seat {
    /// The digest of the key it was given last.
    pub(super) key: Option<KeyDigest>,
    /// It sees and controls.
    pub(super) raised: bool,
    pub(super) allowed: BTreeSet<Standing>,
    pub(super) every_site: bool,
    pub(super) stopped: Option<Closed>,
    /// Its questions in a row that got no yes.
    pub(super) noes: u8,
    pub(super) sign: Sign,
    /// How long ago its last sign of life was written down.
    pub(super) age: u64,
}

/// The last sign of life of an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Sign {
    /// The user connected it.
    Connected,
    /// A program joined with its key.
    Joined,
    /// It called.
    Called,
}

impl Seat {
    pub(super) const fn new() -> Self {
        Self {
            key: None,
            raised: false,
            allowed: BTreeSet::new(),
            every_site: false,
            stopped: None,
            noes: 0,
            sign: Sign::Connected,
            age: 0,
        }
    }

    /// How long after its last sign of life its key lapses. The last call can have come a day
    /// after the one written down, and the agent has all of its ninety after that.
    pub(super) const fn lapses(&self, limits: &Limits) -> u64 {
        match self.sign {
            Sign::Connected => limits.unused,
            Sign::Joined | Sign::Called => limits.silent.saturating_add(limits.noted),
        }
    }

    /// It called: whether for the first time. The time is written down once a day.
    pub(super) const fn called(&mut self, limits: &Limits) -> bool {
        let first = !matches!(self.sign, Sign::Called);
        if first || self.age >= limits.noted {
            self.sign = Sign::Called;
            self.age = 0;
        }
        first
    }

    /// Why `request` is refused, whatever it is about: the tools are closed, no level has that
    /// one, or this agent's does not. The table of section 2.19 names the tools of the first
    /// level; of Resolve's ops, only the two of it that simulated agents use are here, and the
    /// unit tests of the levels hold the rest.
    pub(super) fn refuses(&self, request: &Request) -> Option<Refusal> {
        let tool = request.tool.as_str();
        let first = match tool {
            "desktop_windows" | "desktop_launch_app" | "desktop_window" | "desktop_volume"
            | "apps_open_url" | "apps_open_uri" | "apps_open_path" | "apps_media" => true,
            "apps_resolve" => matches!(request.op.as_str(), "goto" | "render_start"),
            _ => false,
        };
        let second = tool.starts_with("desktop_") || tool.starts_with("apps_");
        if self.stopped.is_some() {
            Some(Refusal::Stopped)
        } else if !second {
            Some(Refusal::Never)
        } else if !first && !self.raised {
            Some(Refusal::Level)
        } else {
            None
        }
    }

    /// What a call that is about this needs of the user: a yes each time at tier 2, below that one
    /// for its site, link scheme or app, and nothing for what they cannot allow.
    pub(super) fn needs(&self, facts: &Facts) -> Option<Need> {
        if facts.tier == Tier::Blocked {
            return None;
        }
        if facts.tier == Tier::Consequential {
            return Some(Need::Yes);
        }
        let standing = facts.standing.as_ref()?;
        let site = matches!(standing, Standing::Site(_));
        let allowed = self.allowed.contains(standing) || (site && self.every_site);
        (!allowed).then(|| Need::Standing(standing.clone()))
    }

    /// The user said yes to a question about `need`: whether that holds from now on.
    pub(super) fn yes(&mut self, need: &Need, answer: Answer) -> bool {
        self.noes = 0;
        let Need::Standing(standing) = need else { return false };
        match (answer, standing) {
            (Answer::EverySite, Standing::Site(_)) => self.every_site = true,
            (Answer::FromNowOn, _) if self.allowed.len() < ALLOWED => {
                self.allowed.insert(standing.clone());
            }
            _ => return false,
        }
        true
    }

    /// Whether nothing more is asked for it.
    pub(super) const fn asked_enough(&self) -> bool {
        self.noes >= NOES
    }

    /// One of its questions got no yes.
    pub(super) const fn no(&mut self) {
        self.noes += 1;
    }

    /// Whether the machine keeps the same of it, with a job that is open or not. A field that is
    /// new to the table has to be named here.
    pub(super) fn is(
        &self,
        kept: &Agent,
        has_a_job: bool,
        limits: &Limits,
        wall: WallTime,
    ) -> bool {
        let Agent { level, key, seen, allowed, every_site, closed, denials, job_open } = kept;
        let (sign, at) = match *seen {
            Seen::Never(at) => (Sign::Connected, at),
            Seen::Joined(at) => (Sign::Joined, at),
            Seen::Called(at) => (Sign::Called, at),
        };
        let age = u64::try_from(wall.0.saturating_sub(at.0) / 1_000).unwrap_or(0);
        // Past its end the watch counts no further.
        let aged = self.age == age.min(self.lapses(limits));
        let its_level = if self.raised { Level::SeeAndControl } else { Level::Actions };
        aged && (its_level, self.key, self.sign) == (*level, *key, sign)
            && (&self.allowed, self.every_site) == (allowed, *every_site)
            && (self.stopped, self.noes, has_a_job) == (*closed, *denials, *job_open)
    }
}
