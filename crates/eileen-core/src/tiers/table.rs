//! What follows from what a call is (BUILD.md section 2.20): the one table that the bypass mode, in
//! which the user allows everything for a while, changes. The rules that sort calls never hear of
//! the mode.
//!
//! It has two halves, since a call that another computer asks about is sorted there and answered
//! here. [`takes`] says what a call takes to run, and goes over the link in a request's `needs`.
//! [`decide`] says what becomes of that, here, where it is known whether the mode covers the call.

use eileen_contracts::jobs::Tier;

use super::Verdict;

/// What it takes for a call to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// Nothing.
    Nothing,
    /// The user's yes. The mode stands in for any but [`Yes::Finger`].
    Yes(Yes),
    /// The mode, for no yes will do. With `finger`, a yes with the finger as well, since it wipes.
    Mode {
        /// Whether it takes that yes too.
        finger: bool,
    },
    /// What nobody can give: it reaches the switch or the record of the mode itself.
    Never,
}

/// Which yes counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Yes {
    /// Any, a spoken one too.
    Any,
    /// One given by hand beside the whole call: a click, or the system's own check of the person.
    ByHand,
    /// The system's check alone, passed with the finger where the computer has a sensor that
    /// works, because an agent may have been told the password.
    Finger,
}

/// What becomes of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// It runs.
    Run,
    /// It waits for this yes.
    Ask(Yes),
    /// It does not run, and nobody is asked.
    Refuse,
}

/// What the call of `verdict` takes.
#[must_use]
pub const fn takes(verdict: &Verdict) -> Takes {
    let finger = verdict.wipes.is_some();
    match verdict.tier {
        _ if verdict.reaches_eileen => Takes::Never,
        Tier::Blocked => Takes::Mode { finger },
        _ if finger => Takes::Yes(Yes::Finger),
        Tier::Consequential if verdict.by_hand => Takes::Yes(Yes::ByHand),
        Tier::Consequential => Takes::Yes(Yes::Any),
        Tier::Observe | Tier::Reversible => Takes::Nothing,
    }
}

/// What becomes of a call that takes `takes`, `covered` by the mode or not.
#[must_use]
pub const fn decide(takes: Takes, covered: bool) -> Decision {
    match (takes, covered) {
        (Takes::Never, _) | (Takes::Mode { finger: _ }, false) => Decision::Refuse,
        (Takes::Mode { finger: true }, true) | (Takes::Yes(Yes::Finger), _) => {
            Decision::Ask(Yes::Finger)
        }
        (Takes::Yes(yes), false) => Decision::Ask(yes),
        (Takes::Nothing, _)
        | (Takes::Yes(Yes::Any | Yes::ByHand) | Takes::Mode { finger: false }, true) => {
            Decision::Run
        }
    }
}
