//! What a conformance case finds (docs/LINUX.md section 6). This file is the same in each crate
//! whose tests run a suite, `eileen-apps-linux`, `eileen-audio-linux` and `eileen-shell-linux`,
//! and a test in each of the first two checks that its copy matches the last one. It names nothing
//! but std, so it moves to `eileen-platform` with the suites, as one module they all use.

use std::fmt::Debug;

/// What the place a case runs in cannot show. A stage answers it for a step it lacks, naming what
/// it lacks, and the case ends there, unchecked from that step on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lacks(pub &'static str);

/// What a case found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The implementation kept the rule.
    Kept,
    /// It kept the rule up to a step its stage lacks, which the text names: the rest is
    /// unchecked.
    Unchecked(&'static str),
    /// It broke the rule, as the text says.
    Broken(String),
}

impl From<Lacks> for Verdict {
    fn from(Lacks(lacks): Lacks) -> Self {
        Self::Unchecked(lacks)
    }
}

/// The verdict of a case's steps: [`Verdict::Kept`] once they have all run, else the verdict of
/// the step that ended them.
#[must_use]
pub fn verdict(steps: impl FnOnce() -> Result<(), Verdict>) -> Verdict {
    steps().err().unwrap_or(Verdict::Kept)
}

/// A step that holds when `kept` is true, and otherwise breaks the rule as `seen` says.
pub fn check(kept: bool, seen: impl FnOnce() -> String) -> Result<(), Verdict> {
    if kept { Ok(()) } else { Err(Verdict::Broken(seen())) }
}

/// What the error of a call the rule needs to work means: the rule is broken, and the text names
/// the call and its error.
pub fn failed<E: Debug>(call: &'static str) -> impl FnOnce(E) -> Verdict {
    move |error| Verdict::Broken(format!("{call} answered {error:?}"))
}
