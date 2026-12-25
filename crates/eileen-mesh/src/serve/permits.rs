//! What the agents that this computer started elsewhere want a permission for, for the one part of
//! Eileen here that asks the person (BUILD.md sections 2.5 and 3.3.18, rule 4).
//!
//! - **Only [`Permits`] can answer.** A node gives one, once. What the tools hold carries every
//!   request but this one, so no model can say yes for the person, also none that another agent's
//!   words have turned.
//! - **It is a state, not a stream.** Whoever asks the person looks at all that is open
//!   ([`Permits::open`]) after each of the node's events
//!   ([`Carry::events`](crate::backend::Carry::events)), also after some that it missed. So it can
//!   miss nothing, and finds what was open before this computer's Eileen started again.
//!
//! # Prior art
//!
//! In Paseo (bc15df2) the agent that started another one answers what it wants by a tool. Happy
//! (ec72c10f) syncs what is open as a state too, and its phone answers by the request's id.

use eileen_contracts::ids::{AgentId, Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{Agent, PermitAgent, PermitAnswer, PermitBy, Want};

use super::Node;
use crate::backend::MeshError;
use crate::node::MachineId;
use crate::permit::digest;

/// Something an agent on another computer wants a permission for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The computer.
    pub machine: MachineId,
    /// What the person calls it.
    pub computer: String,
    /// The agent.
    pub agent: AgentId,
    /// Its name, which whoever started it chose.
    pub label: Untrusted<String>,
    /// Which AI it is.
    pub route: Route,
    /// The request's number. No other of this agent ever has it.
    pub number: u64,
    /// When it was made, by that computer's clock.
    pub asked: WallTime,
    /// What it wants. Show all of it, and say so when there is something in it that this Eileen
    /// does not know: a yes is taken only for the whole.
    pub want: Want,
}

/// The one thing that can answer what the agents on other computers want.
#[derive(Debug)]
pub struct Permits {
    node: Node,
}

impl Permits {
    pub(super) const fn new(node: Node) -> Self {
        Self { node }
    }

    /// What is open now, of the agents that this computer started: by computer and agent, the
    /// oldest first. One of a computer that is away stays here until that one returns and says
    /// otherwise, so count [`Want::waits_s`] here too.
    #[must_use]
    pub fn open(&self) -> Vec<Request> {
        let own = self.node.roster().machine().clone();
        let mut open = Vec::new();
        for (machine, computer, remote) in self.node.remotes() {
            let ours = remote.wants().into_iter().filter(|one| one.who.home.as_ref() == Some(&own));
            open.extend(ours.map(|one| Request {
                machine: machine.clone(),
                computer: computer.clone(),
                agent: one.agent,
                label: one.who.label,
                route: one.who.route,
                number: one.request,
                asked: one.asked,
                want: one.want,
            }));
        }
        open
    }

    /// Answers `request`, `by` whom, with what the agent is to hear beside it. It waits for a
    /// computer that is away as every request does, and may be asked again if that was too long.
    ///
    /// A yes is refused as [`NOT_SHOWN`](crate::agents::NOT_SHOWN) when the request holds something
    /// that this Eileen could not read. Say no then, so that the agent does not wait for nothing.
    /// One that lasts counts only where the request offers that, and only by the person. Words over
    /// [`MAX_LABEL_BYTES`](crate::agents::MAX_LABEL_BYTES) are refused, and the answer with them.
    pub async fn settle(
        &self,
        request: &Request,
        answer: PermitAnswer,
        by: PermitBy,
        words: Option<String>,
    ) -> Result<Agent, MeshError> {
        let permit = PermitAgent {
            agent: request.agent,
            request: request.number,
            // Without one a yes is refused, and a no needs none.
            shown: digest(&request.want).unwrap_or_default(),
            answer,
            by,
            words,
        };
        self.node.remote(&request.machine)?.permit(permit).await
    }
}
