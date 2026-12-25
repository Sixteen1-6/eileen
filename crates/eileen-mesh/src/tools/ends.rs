//! What `mesh_interrupt` and `mesh_stop` say beside the agent when its state alone would mislead. A
//! model that sees only an agent at work makes the call again, and may end the work that comes next.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use eileen_contracts::mesh::{Agent, AgentState, InterruptAgent};

use super::trouble::{Of, quoted, said};
use crate::agents::NO_AGENT;
use crate::backend::MeshError;

/// An interrupt and which turn it ends. All that make the same call again share it.
#[derive(Debug, Clone)]
pub(super) struct Interrupt {
    pub(super) ask: InterruptAgent,
    /// The agent's last entry once its computer had heard it: the turn was not over then.
    since: Arc<AtomicU64>,
}

impl Interrupt {
    pub(super) fn new(ask: InterruptAgent) -> Self {
        Self { ask, since: Arc::new(AtomicU64::new(u64::MAX)) }
    }

    /// The entry after which the turn ends, now that its computer gave `agent` for an answer. That
    /// of a later call may be from after the end, so the earliest one says it.
    pub(super) fn since(&self, agent: &Agent) -> u64 {
        self.since.fetch_min(agent.last, Ordering::Relaxed).min(agent.last)
    }
}

/// What was seen of the end that was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum End {
    Seen,
    /// It did not come while the call could wait.
    NotYet,
    /// Nobody could look for it.
    Unseen(MeshError),
}

impl End {
    /// What it means that nobody could look for the end. When the agent is gone, nobody ever can, and
    /// that is what came of the call.
    pub(super) fn unseen(error: MeshError) -> Result<Self, MeshError> {
        let gone = match &error {
            MeshError::NoMachine | MeshError::Restarted => true,
            MeshError::Refused(refusal) => refusal.code == NO_AGENT,
            MeshError::Away(_) | MeshError::NoAnswer | MeshError::Unreadable => false,
        };
        if gone { Err(error) } else { Ok(Self::Unseen(error)) }
    }
}

/// What to say beside an agent on `machine` that an interrupt or a stop gives in this `state`.
pub(super) fn beside(machine: &str, of: Of, state: AgentState, end: &End) -> Option<String> {
    let seen = match end {
        End::Seen if matches!(state, AgentState::Idle | AgentState::Ended) => return None,
        End::Seen => {
            let next = "That turn is over. The agent is at its next message now, and another call \
                        would end that.";
            return Some(next.to_owned());
        }
        End::NotYet => "The end was not seen yet.".to_owned(),
        End::Unseen(error) => format!(
            "The end was not seen: asking {} came to nothing ({}), so this is the agent as it was \
             just before.",
            quoted(machine),
            said(&error.to_string())
        ),
    };
    let (told, next) = if let Of::Interrupt { again } = of {
        if again {
            (
                "This call and the one before count as one: the agent was told once to end its turn.",
                "The next call is a new one, and ends what the agent works on then.",
            )
        } else {
            (
                "The agent was told to end its turn.",
                "Call again within five minutes to ask about the same turn.",
            )
        }
    } else {
        ("The agent was told to end.", "Call again to see whether it has ended.")
    };
    Some(format!("{told} {seen} {next}"))
}
