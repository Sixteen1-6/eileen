//! What can be said to an agent that wants something: how much a yes allows, whose an answer is, and
//! what Eileen answers by itself. And what became of an answer that failed.

use std::fmt;

use eileen_contracts::mesh::{Want, WantCovers, WantNeed};
use eileen_mesh::agents::{ENDED, NO_AGENT, NOT_OPEN, NOT_YOURS};
use eileen_mesh::backend::MeshError;

/// What a yes is for. The one that allows more comes last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Yes {
    /// This one call.
    Once,
    /// This call, and exactly the same again until the agent ends.
    Always,
}

impl Yes {
    /// The most that the person can say to whatever wants this.
    pub(super) fn most(want: &Want) -> Self {
        let each_time = want.needs.contains(&WantNeed::Finger);
        if want.covers == WantCovers::SameCall && !each_time { Self::Always } else { Self::Once }
    }

    /// What the person types for it.
    pub(super) const fn word(self) -> &'static str {
        match self {
            Self::Once => "yes",
            Self::Always => "always",
        }
    }
}

/// An answer, and whose it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Answer {
    /// The person passed the system's check for this very request.
    Yes(Yes),
    /// The person's no, with what they say to the agent.
    No(Option<String>),
    /// Eileen's own no.
    Rule(Rule),
}

/// What the person said. Of two answers that may both have got there, the one that allows more
/// counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Said {
    No,
    Yes(Yes),
}

impl fmt::Display for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::No => "no",
            Self::Yes(Yes::Once) => "yes",
            Self::Yes(Yes::Always) => "`always`",
        })
    }
}

/// Why Eileen says no by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    /// This Eileen is too old to show all of it.
    Unknown,
    /// Eileen blocks it.
    // FIXME(BUILD.md 2.20): the bypass mode lets it through.
    Blocked,
    /// The agent heard one no after another.
    Stopped,
    /// Nobody can type here any more.
    Nobody,
    /// The system cannot ask the person now, for this reason.
    NoCheck(&'static str),
    /// So many requests of its computer wait already that the person would not get to it.
    Crowd,
}

impl Rule {
    /// The one for whatever wants this, whoever could be asked. A request that names no need is one
    /// that no yes opens.
    pub(super) fn of(want: &Want) -> Option<Self> {
        if want.needs.is_empty() || want.needs.contains(&WantNeed::Other) {
            Some(Self::Unknown)
        } else {
            want.needs.contains(&WantNeed::Bypass).then_some(Self::Blocked)
        }
    }

    pub(super) fn for_the_agent(self) -> String {
        const GO_ON: &str = "Go on without this, and say in your result what you could not do.";
        match self {
            Self::Unknown => "The person's Eileen is older than yours and cannot show them all of \
                              this, so they were not asked."
                .to_owned(),
            Self::Blocked => "Eileen blocks this, and nobody there can allow it.".to_owned(),
            Self::Stopped => format!(
                "Your last three requests heard no or no answer, so the person is not asked any \
                 more. {GO_ON}"
            ),
            Self::Nobody => "Nobody is at the terminal there who could be asked.".to_owned(),
            Self::NoCheck(why) => format!(
                "The person's computer cannot check now that it is them ({why}), so they were not \
                 asked. {GO_ON}"
            ),
            Self::Crowd => format!(
                "So many requests from this computer wait for the person already that they were \
                 not asked. {GO_ON}"
            ),
        }
    }
}

/// Whether nothing waits for the answer any more that failed so.
pub(super) fn is_over(error: &MeshError) -> bool {
    match error {
        MeshError::NoMachine => true,
        MeshError::Refused(refusal) => {
            [ENDED, NO_AGENT, NOT_OPEN, NOT_YOURS].contains(&refusal.code.as_str())
        }
        MeshError::Away(_) | MeshError::NoAnswer | MeshError::Restarted | MeshError::Unreadable => {
            false
        }
    }
}

/// Whether the answer that failed so may count at its computer all the same.
pub(super) const fn may_have_got_there(error: &MeshError) -> bool {
    match error {
        MeshError::NoAnswer | MeshError::Restarted | MeshError::Unreadable => true,
        MeshError::NoMachine | MeshError::Away(_) | MeshError::Refused(_) => false,
    }
}
