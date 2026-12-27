//! What the agents that this computer started elsewhere want a permission for, for the one part of
//! Eileen here that asks the person (BUILD.md sections 2.5 and 3.3.18, rules 4 and 5).
//!
//! - **Only [`Permits`] can answer, and turn the bypass mode on.** A node gives one, once. What the
//!   tools hold carries every request but these two, so no model can say yes for the person, also
//!   none that another agent's words have turned.
//! - **It is a state, not a stream.** Whoever asks the person looks at all that is open
//!   ([`Permits::open`]) after each of the node's events
//!   ([`Carry::events`](crate::backend::Carry::events)), also after some that it missed. So it can
//!   miss nothing, and finds what was open before this computer's Eileen started again.
//!
//! # Prior art
//!
//! In Paseo (bc15df2) the agent that started another one answers what it wants by a tool. Happy
//! (ec72c10f) syncs what is open as a state too, and its phone answers by the request's id.

use std::sync::{Mutex, PoisonError};

use eileen_contracts::ids::{AgentId, BypassId, Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{Agent, Bypass, PermitAgent, PermitAnswer, PermitBy, Want};

use super::Node;
use crate::backend::MeshError;
use crate::mode::Taken;
use crate::node::MachineId;
use crate::permit::digest;
use crate::remote::Shows;

/// An agent that this computer started on another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    /// The computer.
    pub machine: MachineId,
    /// What the person calls it.
    pub computer: String,
    /// The agent.
    pub agent: AgentId,
    /// Its name, which whoever started it chose. Another one may have the same.
    pub label: Untrusted<String>,
    /// Which AI it is.
    pub route: Route,
}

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
    /// The bypass modes that were on, for any computer.
    taken: Mutex<Taken>,
}

impl Permits {
    pub(super) fn new(node: Node) -> Self {
        Self { node, taken: Mutex::default() }
    }

    /// The agents that this computer started on others and that have not ended there, as far as
    /// those have said, by computer and agent, and at most 1,024 of each. One of a computer that is
    /// away stays here until that one returns and says otherwise. Nothing tells when they change,
    /// so look when you need them.
    #[must_use]
    pub fn agents(&self) -> Vec<Started> {
        let own = self.node.roster().machine().clone();
        let mut agents = Vec::new();
        for (machine, computer, remote) in self.node.remotes() {
            let ours = remote.running().into_iter().filter(|(_, who)| who.is_of(&own));
            agents.extend(ours.map(|(agent, who)| Started {
                machine: machine.clone(),
                computer: computer.clone(),
                agent,
                label: who.label,
                route: who.route,
            }));
        }
        agents
    }

    /// What is open now, of the agents that this computer started: by computer and agent, the
    /// oldest first. One of a computer that is away stays here until that one returns and says
    /// otherwise, so count [`Want::waits_s`] here too.
    #[must_use]
    pub fn open(&self) -> Vec<Request> {
        let own = self.node.roster().machine().clone();
        let mut open = Vec::new();
        for (machine, computer, remote) in self.node.remotes() {
            let ours = remote.wants().into_iter().filter(|one| one.who.is_of(&own));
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

    /// The bypass mode is on, from now on, for these agents that this computer started on
    /// `machine`, and for no others there. Say it each time that this changes, all of it. That
    /// computer hears it at once, ahead of what else it is asked, and again after each time it was
    /// away, with the seconds that are left by then. One for a single agent waits here until that
    /// agent is known to be there.
    ///
    /// Each time that the user turns the mode on for a computer takes a new id, and at most
    /// [`MAX_BYPASSES`](eileen_contracts::mesh::MAX_BYPASSES) count for one. An id is on once, for
    /// the same agents and until the same end all the time. More time, other agents and an end where
    /// there was none each take a new id: named again, the same one has no more time than before, and
    /// it is over when it is for others, or has an end where it had none or none where it had one. It
    /// is over too once it was left out here or its time was over, and so is every one of a computer
    /// that was forgotten here, also once that is paired again.
    pub fn mode(&self, machine: &MachineId, modes: Vec<Bypass>) {
        // One that was forgotten hears nothing from here, and no yes goes there. Once it is paired
        // again, that nothing is on is the first that it hears.
        if let Ok(remote) = self.node.remote(machine) {
            let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
            remote.mode(modes, &mut taken);
        }
    }

    /// Waits until [`Permits::shown`] may say something else for another reason than that a time is
    /// over, which no event of the node tells. One waiter is woken each time, so have only one.
    /// Dropping the future loses nothing.
    pub async fn turned(&self) {
        self.node.turned().await;
    }

    /// Whether `machine` shows this bypass mode to whoever sits there. One that [`Permits::mode`]
    /// did not name is [`Shows::No`]. Answer nothing by it there unless this is [`Shows::Yes`]; a
    /// yes that has to wait for a connection is looked at once more before it goes out, and refused
    /// as [`NO_MODE`](crate::agents::NO_MODE) if it is not.
    #[must_use]
    pub fn shown(&self, machine: &MachineId, id: BypassId) -> Shows {
        self.node.remote(machine).map_or(Shows::No, |remote| remote.shows(id))
    }
}
