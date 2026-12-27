//! Why a job failed for something outside it (BUILD.md section 2.3, "When the model gives no
//! answer"): the vendor's service, the user's account there, or its CLI on this computer. Others
//! are about to fail for the same, so it is told once for all of them.
//!
//! One of these causes can name a time, "tomorrow at 3:00 am", and what Eileen says can wait for
//! hours until the user hears it. So the words are put together only when they are said or shown.

use eileen_contracts::harness::{ServiceProblem, WorkerRefusal};
use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::Route;

use crate::clock::{LocalTime, spoken_end};
use crate::worker_policy::refusal;

/// A cause outside the job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cause {
    /// Whose worker the job had, which every sentence about the trouble names.
    pub(crate) route: Route,
    pub(crate) trouble: Trouble,
}

/// What the trouble is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// Its worker's calls to the model got no answer.
    Service(ServiceProblem),
    /// The CLI is missing or too old, or the vendor does not serve the account.
    Refused(WorkerRefusal),
    /// Nobody is signed in to the CLI.
    SignedOut,
}

impl Trouble {
    /// The two as one, if they are the same. Of a limit that was told with two times, the
    /// later one counts, and one that was told without any is no other limit.
    fn and(self, other: Self) -> Option<Self> {
        use ServiceProblem::LimitReached;
        match (self, other) {
            (
                Self::Service(LimitReached { model_only, resets_at: one }),
                Self::Service(LimitReached { model_only: also, resets_at: two }),
            ) => (model_only == also)
                .then(|| Self::Service(LimitReached { model_only, resets_at: one.max(two) })),
            _ => (self == other).then_some(self),
        }
    }
}

impl Cause {
    /// The two as one, if they are the same trouble with the same vendor.
    fn and(self, other: Self) -> Option<Self> {
        let trouble = self.trouble.and(other.trouble)?;
        (self.route == other.route).then_some(Self { trouble, ..self })
    }

    /// Why the job failed, as said at `now`, after "The report failed: ".
    pub(crate) fn why(self, now: WallTime, local: &LocalTime) -> String {
        let name = self.route.display_name();
        let problem = match self.trouble {
            Trouble::Service(problem) => problem,
            Trouble::Refused(reason) => return refusal(reason, self.route),
            Trouble::SignedOut => return format!("{name} is not signed in"),
        };
        let (model_only, resets_at) = match problem {
            ServiceProblem::LimitReached { model_only, resets_at } => (model_only, resets_at),
            ServiceProblem::Unreachable => return format!("{name} could not be reached"),
            ServiceProblem::Busy => return format!("{name} was having trouble"),
        };
        let of = if model_only { " for its model" } else { "" };
        let used_up = match resets_at {
            Some(at) if at > now => format!("is used up until {}", spoken_end(at, now, local)),
            Some(_) => "was used up".to_owned(),
            None => "is used up".to_owned(),
        };
        format!("your {name} plan's limit{of} {used_up}")
    }
}

/// Those that `failed`, by the cause of it, in the order in which each cause came first.
pub(crate) fn by_cause<T: Clone>(failed: &[(T, Cause)]) -> Vec<(Cause, Vec<T>)> {
    let mut groups: Vec<(Cause, Vec<T>)> = Vec::new();
    for (one, cause) in failed {
        let same =
            groups.iter_mut().find_map(|(so_far, them)| Some((so_far.and(*cause)?, so_far, them)));
        if let Some((both, so_far, them)) = same {
            *so_far = both;
            them.push(one.clone());
        } else {
            groups.push((*cause, vec![one.clone()]));
        }
    }
    groups
}

/// The cause that explains every one of several failures, if one does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Common {
    /// None has failed yet.
    #[default]
    Nothing,
    /// They failed for this.
    One(Cause),
    /// They failed for more than one cause, or one of them for something of its own.
    Several,
}

impl Common {
    /// One more failed, for `cause` if that lies outside it.
    pub(crate) fn add(&mut self, cause: Option<Cause>) {
        let one = match self {
            Self::Nothing => cause,
            Self::One(so_far) => cause.and_then(|cause| so_far.and(cause)),
            Self::Several => None,
        };
        *self = one.map_or(Self::Several, Self::One);
    }

    /// The one cause, if there is one.
    pub(crate) const fn one(self) -> Option<Cause> {
        match self {
            Self::One(cause) => Some(cause),
            Self::Nothing | Self::Several => None,
        }
    }
}
