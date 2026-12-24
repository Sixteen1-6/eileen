//! Why a call came to nothing, in words a model can act on: what is wrong, what was done, and what
//! to do next.

use eileen_contracts::ids::AgentId;
use thiserror::Error;

use super::fit::name;
use crate::agents::{NO_AGENT, NO_ROUTE, NOT_OPEN, WAITING};
use crate::backend::MeshError;
use crate::node::{BUSY, Refusal};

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
    #[error("The arguments are not what this tool takes: {}.", name(.0, WORDS_ROOM))]
    Arguments(String),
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
    #[error("Several computers are called {}. Give the id of one: {}.", quoted(.asked), .ids.join(", "))]
    Several { asked: String, ids: Vec<String> },
    #[error(
        "{} was never reached since it was paired, so nothing can be asked of it yet.",
        quoted(.0)
    )]
    NeverReached(String),
    #[error("{} can start no agent now.", quoted(.0))]
    NoRoutes(String),
    #[error("No computer has the agent {agent}.{} {GONE}", absent(.unasked))]
    NoAgent { agent: AgentId, unasked: Vec<String> },
    #[error(
        "Two computers say that they have the agent {0}, so nothing was asked of either. Tell the \
         person: one of them says what is not so."
    )]
    TwoHaveIt(AgentId),
    #[error("{} {}", problem(.machine, .error), advice(.error, *.of))]
    Asked { machine: String, of: Of, error: MeshError },
}

/// What was asked of a computer, for what to do when it came to nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Of {
    /// It changes nothing.
    Look,
    /// `mesh_start`.
    Start,
    /// `mesh_tell`.
    Tell,
    /// `mesh_answer`, `mesh_interrupt` or `mesh_stop`, which a node takes twice as once.
    Order,
}

const GONE: &str = "An agent ends with the Eileen that ran it, and is forgotten some time after its \
                    end.";

/// A name in quotes, with nothing in it that a terminal would act on.
fn quoted(words: &str) -> String {
    name(&format!("{words:?}"), NAME_ROOM)
}

fn listed(names: &[String]) -> String {
    let names: Vec<_> = names.iter().map(|name| quoted(name)).collect();
    name(&names.join(", "), NAMES_ROOM)
}

fn absent(unasked: &[String]) -> String {
    if unasked.is_empty() {
        String::new()
    } else {
        format!(" It may be on one that cannot be asked now: {}.", listed(unasked))
    }
}

fn problem(machine: &str, error: &MeshError) -> String {
    let machine = quoted(machine);
    match error {
        MeshError::NoMachine => format!("{machine} is not paired with this computer any more."),
        MeshError::Away(why) => {
            format!("{machine} cannot be reached now ({}).", name(why, WORDS_ROOM))
        }
        MeshError::NoAnswer => format!("{machine} gave no answer in time."),
        MeshError::Restarted => {
            format!("The Eileen on {machine} started again before it answered.")
        }
        MeshError::Refused(Refusal { text, .. }) => {
            format!("{machine} refused: {}.", name(text, WORDS_ROOM))
        }
        MeshError::Unreadable => format!(
            "{machine} gave an answer that this Eileen cannot read. One of the two may need an \
             update."
        ),
    }
}

fn advice(error: &MeshError, of: Of) -> &'static str {
    match (error, of) {
        (MeshError::Away(_), _) => "Nothing was asked of it.",
        (MeshError::NoAnswer, Of::Look) => "Try again.",
        (MeshError::Restarted, Of::Start) => {
            "If it had started the agent, that agent has ended. Call again to start one."
        }
        (MeshError::Restarted, Of::Look | Of::Tell | Of::Order) => GONE,
        (MeshError::NoAnswer, Of::Start) => {
            "It may have started the agent. Make this same call again within five minutes, word for \
             word: it takes this start up, and never starts a second agent."
        }
        (MeshError::NoAnswer, Of::Tell) => {
            "It may have given the agent the message. Make this same call again within five \
             minutes, word for word: the agent never hears it twice."
        }
        (MeshError::NoAnswer, Of::Order) => {
            "It may have done it. Make this same call again: it is never done twice."
        }
        (MeshError::Refused(refusal), _) => match refusal.code.as_str() {
            NO_AGENT => GONE,
            WAITING => "mesh_recap shows what the agent asks, and mesh_answer answers it.",
            NOT_OPEN => "mesh_recap shows what the agent asks now.",
            NO_ROUTE => "mesh_list shows what it can start.",
            BUSY => "Try again a little later.",
            _ => "",
        },
        (MeshError::NoMachine | MeshError::Unreadable, _) => "",
    }
}
