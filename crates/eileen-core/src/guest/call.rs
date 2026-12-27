//! What an outside agent calls for, and what it is told (BUILD.md section 2.19, "Each call" and
//! "No call outlasts its client").

use std::fmt;

use eileen_contracts::ids::{CallId, ToolName};
use eileen_contracts::jobs::Tier;

use super::Connection;
use super::table::{Agent, Standing};

/// The most calls an agent has open: being looked into, waiting, running, or done and not yet
/// asked for.
pub const MAX_CALLS: usize = 8;

/// A call an agent made, as it came.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Call {
    /// Its own id, which no other call has.
    pub id: CallId,
    /// The connection it came by.
    pub connection: Connection,
    /// What it asks for.
    pub request: Request,
}

/// What a call asks for. Two calls ask for the same exactly when these are equal.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Request {
    /// The tool.
    pub tool: ToolName,
    /// Its op, as a `ToolSpec` names it: empty for a tool without ops.
    pub op: String,
    /// The arguments, written the same way whenever they say the same.
    pub args: String,
}

/// What the core found out about a call. It holds for that call alone: by the next one like it
/// another window can be in front.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Facts {
    /// What the call acts on: a window, a file, an address.
    pub target: String,
    /// Its tier (section 2.12), leaving aside whether the user allowed the agent what
    /// `standing` names.
    pub tier: Tier,
    /// What the user must have allowed this agent for the call to run without a question.
    pub standing: Option<Standing>,
    /// It needs the pointer or the keyboard, and so the input lock.
    pub input: bool,
}

impl Facts {
    /// What the user has to be asked before this runs for `agent`: nothing, if no yes could make
    /// it run. An action asked about each time is asked about once: its card shows the site or
    /// app, and the yes covers both.
    pub(super) fn needs(&self, agent: &Agent) -> Option<Need> {
        match self.tier {
            Tier::Blocked => None,
            Tier::Consequential => Some(Need::Yes),
            Tier::Reversible | Tier::Observe => {
                let standing = self.standing.as_ref().filter(|standing| !agent.may(standing));
                standing.cloned().map(Need::Standing)
            }
        }
    }
}

/// What a call needs of the user before it runs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Need {
    /// A yes to this one action, each time.
    Yes,
    /// To be allowed this from now on, or this once.
    Standing(Standing),
}

/// The answer to a call. Every one but a result comes as a sentence the agent can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reply {
    /// What came of the call with this id: this one, or an earlier one like it.
    Result(CallId),
    /// It is running, and the same call again gets its result.
    StillRunning,
    /// It has not run, and the same call again goes on waiting.
    NotYet(NotYet),
    /// It has not run and will not, or was stopped.
    Refused(Refusal),
}

/// What a call that has not run yet still waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NotYet {
    /// The core, to find out what it acts on.
    Facts,
    /// The user's answer.
    Answer,
    /// The pointer and the keyboard.
    Input,
    /// Nothing: a later call like it took its place.
    MadeAgain,
}

/// Why a call did not run, or did not run to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Refusal {
    /// The key it came with has ended.
    Ended,
    /// A stop closed the tools.
    Stopped,
    /// The agent's level does not have it, and the one above does.
    Level,
    /// No agent gets it: no level has the tool, or its tier is refused to all.
    Never,
    /// The user said no.
    Denied,
    /// Nobody answered the question about it in time.
    NoAnswer,
    /// It needs a question, and Eileen has asked enough for this agent.
    AskedEnough,
    /// It needs a question, and the agent has one open.
    Asking,
    /// The agent has [`MAX_CALLS`] open.
    Full,
    /// It ran for [`super::Waits::run`] and was stopped.
    TookTooLong,
    /// A stop, or the end of the agent's key, came while it ran and no call waited for it.
    CutOff,
}

impl fmt::Display for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Result(_) => "done",
            Self::StillRunning => "still running; make the same call again to get the result",
            Self::NotYet(NotYet::Facts) => {
                "not run yet; Eileen is still finding out what this acts on, make the same call \
                 again"
            }
            Self::NotYet(NotYet::Answer) => {
                "not run yet; Eileen is asking the user, make the same call again to go on waiting"
            }
            Self::NotYet(NotYet::Input) => {
                "not run yet; the pointer and the keyboard are taken, make the same call again to \
                 go on waiting"
            }
            Self::NotYet(NotYet::MadeAgain) => {
                "not run yet; you made the same call again, and that one took its place"
            }
            Self::Refused(refusal) => return refusal.fmt(f),
        })
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ended => "this connection has ended; ask the user to connect this agent again",
            Self::Stopped => "the user stopped this; do not try again until they say so",
            Self::Level => {
                "the user has not given this agent that tool; they can, by telling Eileen"
            }
            Self::Never => "Eileen does not do this for any agent",
            Self::Denied => "the user said no",
            Self::NoAnswer => "the user was asked and did not answer, which counts as a no",
            Self::AskedEnough => {
                "too many questions in a row got no yes; Eileen asks nothing more for this agent \
                 until the user opens its row in Eileen"
            }
            Self::Asking => {
                "busy; Eileen is asking the user about another of your calls, try again after that"
            }
            Self::Full => {
                "busy; too many of your calls are open, make one of them again to get its result"
            }
            Self::TookTooLong => "it ran for too long and was stopped",
            Self::CutOff => "it was stopped while it ran; the same call again starts it anew",
        })
    }
}
