//! Why a call came to nothing, in words a model can act on: what is wrong, what was done, and what
//! to do next. What another computer says stands in quotes, on one line, so that nobody takes its
//! words for Eileen's.

use eileen_contracts::ids::AgentId;
use eileen_contracts::tools::mesh::WAIT_MOST_AGENTS;
use thiserror::Error;

use super::fit;
use crate::agents::{CONFLICT, ENDED, NO_AGENT, NO_ROUTE, NOT_OPEN, WAITING};
use crate::backend::MeshError;
use crate::node::{BAD_REQUEST, BUSY, NOT_SUPPORTED, Refusal, TOO_LARGE};
use crate::serve::NOT_ALLOWED;

/// The most room for what another computer says of itself.
const WORDS_ROOM: usize = 400;
/// The most room for a name, and for several.
const NAME_ROOM: usize = 300;
const NAMES_ROOM: usize = 1_600;

/// Why a call came to nothing.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(super) enum Trouble {
    #[error("There is no such tool.")]
    NoTool,
    #[error("This tool does not take {}. It takes {}.", listed(.given), .takes.join(", "))]
    Unknown { given: Vec<String>, takes: &'static [&'static str] },
    #[error("The arguments are not what this tool takes: {}.", said(.0))]
    Arguments(String),
    #[error("{} is not the id of an agent. mesh_list shows each agent with its id.", quoted(.0))]
    NotAnAgent(String),
    #[error("mesh_wait waits for 1 to {WAIT_MOST_AGENTS} agents at once. Name so many.")]
    HowMany,
    #[error("The {0} is empty, so there is nothing to give an agent.")]
    Empty(&'static str),
    #[error("The answer could not be written.")]
    Unwritten,
    #[error("The list of paired computers cannot be read now. Try again.")]
    NoMachines,
    #[error(
        "No other computer is paired with this one. The person pairs one: `eileen mesh pair` \
         here, and `eileen mesh join` on the other."
    )]
    NonePaired,
    #[error("No computer is called {}. There are: {}.", quoted(.asked), listed(.known))]
    NoMachine { asked: String, known: Vec<String> },
    #[error("Several computers are called {}. {}", quoted(.asked), one_of(.ids))]
    Several { asked: String, ids: Vec<String> },
    #[error(
        "{} was never reached since it was paired, so nothing can be asked of it yet.",
        quoted(.0)
    )]
    NeverReached(String),
    #[error(
        "{} can start no agent now: no AI program is ready there. Tell the person.",
        quoted(.0)
    )]
    NoRoutes(String),
    #[error("{}", lost(*.agent, .unasked))]
    NoAgent { agent: AgentId, unasked: Vec<String> },
    #[error(
        "Two computers say that they have the agent {agent}, {} and {}, so nothing was asked of \
         either. Tell the person: one of them says what is not so.",
        quoted(&.on.0),
        quoted(&.on.1)
    )]
    TwoHaveIt { agent: AgentId, on: (String, String) },
    #[error(
        "The call before this one started the agent {agent} on {}, and it has ended since. \
         mesh_recap shows what it did. Call again to start another.",
        quoted(.machine)
    )]
    EndedSince { agent: AgentId, machine: String },
    #[error("{}", came_of(.machine, *.of, .error))]
    Asked { machine: String, of: Of, error: MeshError },
}

/// What was asked of a computer, for what to say when it came to nothing. `again` says that an
/// earlier call asked it already, and may have been heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Of {
    /// Something that changes nothing.
    Look,
    Start {
        again: bool,
    },
    Tell {
        again: bool,
    },
    Answer,
    Interrupt {
        again: bool,
    },
    Stop,
}

impl Of {
    const fn again(self) -> bool {
        match self {
            Self::Start { again } | Self::Tell { again } | Self::Interrupt { again } => again,
            Self::Look | Self::Answer | Self::Stop => false,
        }
    }

    /// What nobody knows whether `who` did, and what to do then.
    fn maybe(self, who: &str) -> String {
        match self.did() {
            Some((did, next)) => format!("{who} may have {did}. {next}"),
            None => format!("{NOTHING} Try again."),
        }
    }

    /// What it does, and how to make sure of it.
    const fn did(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Look => None,
            Self::Start { .. } => Some((
                "started the agent",
                "Eileen remembers this call for five minutes: make it again word for word, and no \
                 second one starts. For a second one, give it another name. Later, look in \
                 mesh_list first.",
            )),
            Self::Tell { .. } => Some((
                "given the agent the message",
                "Eileen remembers this call for five minutes: make it again word for word, and the \
                 agent hears it once. To say it twice, word it otherwise. Later, look in mesh_recap \
                 first.",
            )),
            Self::Answer => Some((
                "given the agent the answer",
                "Make this same call again: a question takes one answer.",
            )),
            Self::Interrupt { .. } => Some((
                "interrupted the agent",
                "Eileen remembers this call for five minutes: make it again, and nothing is ended \
                 twice.",
            )),
            Self::Stop => Some(("stopped the agent", "Make this same call again to be sure.")),
        }
    }
}

const NOTHING: &str = "Nothing was started or changed.";
const GONE: &str = "An agent ends with the Eileen that ran it, and is forgotten some time after \
                    its end. mesh_list shows those there are.";
const OLD: &str = "Tell the person: one of the two Eileens may need an update.";

/// What came of a request, and what to do next.
fn came_of(machine: &str, of: Of, error: &MeshError) -> String {
    let machine = quoted(machine);
    match error {
        MeshError::NoMachine => format!(
            "{machine} is not paired with this computer any more. mesh_list shows those that are."
        ),
        MeshError::Away(why) => {
            let next = if of.again() {
                of.maybe("The call before")
            } else {
                "Call again once mesh_list shows it up.".to_owned()
            };
            let why = said(why);
            format!("{machine} cannot be reached now ({why}), so this call did nothing. {next}")
        }
        MeshError::NoAnswer => {
            format!("{machine} gave no answer in time. {}", of.maybe("It"))
        }
        MeshError::Restarted => {
            let next = if matches!(of, Of::Start { .. }) {
                "If it had started the agent, that agent has ended. Call again to start one."
            } else {
                "An agent ends with the Eileen that ran it: mesh_start starts a new one."
            };
            format!("The Eileen on {machine} started again since it was asked this. {next}")
        }
        MeshError::Refused(Refusal { code, text }) => {
            let next = if of.again() && code == BUSY {
                of.maybe("The call before")
            } else {
                advice(code, of).to_owned()
            };
            // This Eileen refuses one too, while too many wait for that computer.
            let refused =
                format!("The request to {machine} was refused, in these words: {}.", said(text));
            if next.is_empty() { refused } else { format!("{refused} {next}") }
        }
        MeshError::Unreadable => {
            let did = of.did().map(|(did, _)| format!("It may have {did}."));
            let did = did.as_deref().unwrap_or(NOTHING);
            format!("{machine} gave an answer that this Eileen cannot read. {did} {OLD}")
        }
    }
}

/// What to do after a refusal. Only its code says so, never the words with it, which are another
/// computer's.
fn advice(code: &str, of: Of) -> &'static str {
    match (code, of) {
        (NO_AGENT, _) => GONE,
        (ENDED, _) => "mesh_start starts a new one.",
        (WAITING, _) => "mesh_recap shows what the agent asks, and mesh_answer answers it.",
        (NOT_OPEN, _) => "mesh_recap shows what the agent asks now.",
        (NO_ROUTE, _) => "mesh_list shows what it can start.",
        (BUSY, _) => "Try again a little later.",
        (TOO_LARGE, _) => "Make it shorter, or give it in parts.",
        (CONFLICT, _) => "Call again: it gets a new id.",
        (NOT_ALLOWED, _) => "Only the person can change that, on that computer.",
        (BAD_REQUEST, Of::Start { .. }) => "Give another name, folder or model.",
        (BAD_REQUEST, Of::Answer) => {
            "mesh_recap shows the parts of the question, each of which takes one answer."
        }
        (BAD_REQUEST | NOT_SUPPORTED, _) => OLD,
        _ => "",
    }
}

fn lost(agent: AgentId, unasked: &[String]) -> String {
    if unasked.is_empty() {
        return format!("No computer has the agent {agent}. {GONE}");
    }
    let unasked = listed(unasked);
    format!(
        "No computer that could be asked has the agent {agent}. It may be on one that could not: \
         {unasked}. mesh_list shows why. Call again when it can be asked."
    )
}

fn one_of(ids: &[String]) -> String {
    if ids.is_empty() {
        "None of them was reached since it was paired, so nothing can be asked of them yet.".into()
    } else {
        format!("Give the id of one: {}.", listed(ids))
    }
}

/// A name [in quotes](fit::quoted).
pub(super) fn quoted(name: &str) -> String {
    fit::quoted(name, NAME_ROOM)
}

/// Several names, each [in quotes](quoted).
fn listed(names: &[String]) -> String {
    let names: Vec<_> = names.iter().map(|name| quoted(name)).collect();
    fit::several(&names, NAMES_ROOM)
}

/// What another computer says, or what a reader says of arguments and quotes from them.
pub(super) fn said(words: &str) -> String {
    fit::quoted(words, WORDS_ROOM)
}

/// Why a computer did not say something, in at most `most`, for an answer that has little room for
/// it. What that computer says of itself stands in quotes here too.
pub(super) fn in_short(error: &MeshError, most: usize) -> String {
    const REFUSED: &str = "the request was refused, in these words: ";
    if let MeshError::Refused(Refusal { text, .. }) = error {
        return REFUSED.to_owned() + &fit::quoted(text, most.saturating_sub(REFUSED.len()));
    }
    fit::name(&error.to_string(), most)
}
