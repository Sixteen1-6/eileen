//! What a call takes to run, and what follows from that. This is a part of `eileen_core::tiers`, and
//! goes once this branch has that.

/// What it takes for a call to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Takes {
    /// The user's yes. The mode stands in for any but [`Yes::Finger`].
    Yes(Yes),
    /// The mode, for no yes will do. With `finger`, a yes with the finger as well, since it wipes.
    Mode {
        /// Whether it takes that yes too.
        finger: bool,
    },
}

/// Which yes counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Yes {
    /// Any, a spoken one too.
    Any,
    /// The system's check alone, passed with the finger.
    Finger,
}

/// What becomes of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    /// It runs.
    Run,
    /// It waits for this yes.
    Ask(Yes),
    /// It does not run, and nobody is asked.
    Refuse,
}

/// What becomes of a call that takes `takes`, `covered` by the mode or not.
pub(super) const fn decide(takes: Takes, covered: bool) -> Decision {
    match (takes, covered) {
        (Takes::Mode { finger: _ }, false) => Decision::Refuse,
        (Takes::Mode { finger: true }, true) | (Takes::Yes(Yes::Finger), _) => {
            Decision::Ask(Yes::Finger)
        }
        (Takes::Yes(yes), false) => Decision::Ask(yes),
        (Takes::Yes(Yes::Any) | Takes::Mode { finger: false }, true) => Decision::Run,
    }
}
