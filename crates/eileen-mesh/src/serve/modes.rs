//! The bypass modes that this computer's homes have turned on for their agents here, for the one
//! part of Eileen that shows them to whoever sits here (BUILD.md sections 2.20 and 3.3.18, rule 5).
//!
//! - **Only what is shown counts.** A node gives one [`Modes`], once. No mode is on here before that
//!   or after it was dropped. One that a home turns on allows nothing before [`Modes::stands`] says
//!   that it can be read here, and until then its home has no answer.
//! - **Whoever sits here has the last word.** One that was ended here ([`Modes::end`]) allows nothing
//!   here any more, whatever its home says, and whether that one can be reached or not.
//! - **It is a state, not a stream**, as [`Permits`](super::Permits) is.

use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId, Untrusted};
use eileen_contracts::mesh::BypassEnds;
use tokio::time::sleep;

use super::Node;
use crate::agents;
use crate::node::MachineId;

/// How often it is looked whether the time of one is over. After a sleep of this computer a timer
/// for that would ring late.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// One time that the bypass mode is on here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The home where the user turned it on.
    pub home: MachineId,
    /// What the person here calls that computer.
    pub computer: String,
    /// Its id.
    pub id: BypassId,
    /// The only agent it covers, and its name, which whoever started it chose; `None` for all that
    /// this home started here, later ones too.
    pub agent: Option<(AgentId, Untrusted<String>)>,
    /// How long it lasts yet, in whole seconds; `None` until somebody turns it off.
    pub left: Option<Duration>,
}

/// The one thing that shows the bypass mode here. Dropping it ends all that is on.
#[derive(Debug)]
pub struct Modes {
    node: Node,
    /// What was on when [`Modes::changed`] ended last.
    seen: Vec<(MachineId, BypassId)>,
}

impl Modes {
    /// `None` when `node` gave one before.
    pub(super) fn new(node: Node) -> Option<Self> {
        let first = node.host().modes(agents::Modes::show);
        first.then(|| Self { node, seen: Vec::new() })
    }

    /// What is on now, home by home, also what does not [stand](Modes::stands) here yet.
    #[must_use]
    pub fn now(&self) -> Vec<Shown> {
        let (shown, roster) = (self.node.host().shown(), self.node.roster());
        let shown = shown.into_iter().map(|(home, mode, agent)| {
            let paired = roster.paired().iter().find(|one| one.machine() == Some(&home));
            Shown {
                computer: paired.map(|paired| paired.label().to_owned()).unwrap_or_default(),
                home,
                id: mode.id,
                agent,
                left: match mode.ends {
                    BypassEnds::After { seconds } => Some(Duration::from_secs(seconds.into())),
                    BypassEnds::TurnedOff | BypassEnds::Other => None,
                },
            }
        });
        shown.collect()
    }

    /// Waits until something is on that was not when this ended last, or is no longer. The time
    /// that is left does not count for that. Wait for it all the time, since the agents hear only
    /// from here that a time is over. Dropping the future loses nothing.
    pub async fn changed(&mut self) {
        loop {
            // Made before the look, so that a change between the two is not missed.
            let changed = self.node.host().changed();
            let shown = self.node.host().shown();
            let ends = shown.iter().any(|(_, mode, _)| mode.ends != BypassEnds::TurnedOff);
            let now: Vec<_> = shown.into_iter().map(|(home, mode, _)| (home, mode.id)).collect();
            if now != self.seen {
                self.seen = now;
                return;
            }
            tokio::select! {
                () = changed => {}
                () = sleep(LOOK_EVERY), if ends => {}
            }
        }
    }

    /// This one can be read here from now on, by whoever sits here. Say so once it is on the screen,
    /// and [end](Modes::end) it when it does not come there in time: its home waits meanwhile. Only
    /// what stands here allows anything.
    pub fn stands(&self, id: BypassId) {
        self.node.host().modes(|modes| modes.stands(id));
    }

    /// Ends this one: it allows nothing here from now on. Its home hears so at once, or as soon as
    /// it is back.
    pub fn end(&self, id: BypassId) {
        self.node.host().modes(|modes| modes.end(|mode| mode.id == id));
    }
}

impl Drop for Modes {
    fn drop(&mut self) {
        self.node.host().modes(agents::Modes::hide);
    }
}
