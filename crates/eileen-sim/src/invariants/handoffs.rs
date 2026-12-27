//! Invariant 17 of section 4.7: handoffs to screen drivers (section 2.18) stop when the user says
//! so and end only when the driver is done.

use eileen_core::handoff::{Act, End};

use super::Violation;

const NUMBER: u8 = 17;
const NAME: &str = "handoffs_stop_and_end_truly";

/// The longest a handoff may be neither over nor reported as not stopped after a stop, ms.
pub const STOP_BOUND_MS: u64 = 5_000;
/// The shortest wait from the stop that asked a driver to the end of its processes, ms.
pub const ENDED_AFTER_MS: u64 = 2_000;

/// What is true of a driver when an act comes out, whatever the looks at it said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Truth {
    /// It is at work on something of the user's own.
    pub taken: bool,
    /// It acts on the task or still may: the task is on its way to it, it has yet to begin, or
    /// something started it again.
    pub can_act: bool,
}

/// Follows one handoff, from its start to its end: what the user and the machine say, beside
/// what the driver really does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct HandoffWatch {
    /// The driver got the task.
    given: bool,
    /// How long ago the user first said stop, ms, up to [`ENDED_AFTER_MS`].
    stopped: Option<u64>,
    /// How long ago the user said the stop that has led to no end and no report yet, ms.
    owed: Option<u64>,
    /// A stop came in this step and nothing answered it so far.
    unanswered: bool,
    over: bool,
}

impl HandoffWatch {
    /// The invariant's number and name.
    pub const CHECKED: (u8, &str) = (NUMBER, NAME);
    /// The watch of a desktop that nothing was handed off on yet.
    pub const NONE: Self =
        Self { given: false, stopped: None, owed: None, unanswered: false, over: true };

    /// The watch of a handoff that starts on the desktop this one had: two drivers never share
    /// one.
    pub fn next(&self) -> Result<Self, Violation> {
        if self.over { Ok(Self::default()) } else { broken("a second driver got the desktop") }
    }

    /// Whether the handoff has ended.
    #[must_use]
    pub const fn over(&self) -> bool {
        self.over
    }

    /// Whether the user was told that the driver did not stop, and has not said stop since.
    #[must_use]
    pub const fn reported(&self) -> bool {
        self.stopped.is_some() && self.owed.is_none() && !self.over
    }

    /// `ms` pass.
    pub fn pass(&mut self, ms: u64) {
        if let Some(age) = &mut self.stopped {
            *age = age.saturating_add(ms).min(ENDED_AFTER_MS);
        }
        if let Some(age) = &mut self.owed {
            *age = age.saturating_add(ms);
        }
    }

    /// The user says stop. What answers it must come out in the same step, unless an earlier
    /// stop is still under way.
    pub fn stop(&mut self) {
        if !self.over && self.owed.is_none() {
            self.stopped.get_or_insert(0);
            self.owed = Some(0);
            self.unanswered = true;
        }
    }

    /// An act came out for this handoff.
    pub fn act(&mut self, act: Act, truth: Truth) -> Result<(), Violation> {
        if self.over {
            return broken(format!("{act:?} after its end"));
        }
        match act {
            Act::Open | Act::NotBegun => {}
            Act::GiveTask if self.stopped.is_some() => {
                return broken("the task was given after a stop");
            }
            Act::GiveTask if self.given => return broken("the task was given twice"),
            Act::GiveTask if truth.taken => {
                return broken("the task was given to a driver at work on something else");
            }
            Act::GiveTask => self.given = true,
            Act::AskStop if self.stopped.is_none() => return broken("it was asked with no stop"),
            Act::AskStop => self.unanswered = false,
            Act::Kill => {
                let Some(age) = self.stopped else {
                    return broken("its processes were ended with no stop");
                };
                if age < ENDED_AFTER_MS {
                    return broken(format!("its processes were ended {age} ms after the stop"));
                }
                self.unanswered = false;
            }
            Act::NotStopped if self.owed.is_none() => {
                return broken("it was reported as not stopped with no stop under way");
            }
            Act::NotStopped => self.owed = None,
            Act::Ended(end) => {
                if truth.can_act {
                    return broken(format!("{end:?} was reported while the driver still acts"));
                }
                let by_stop = matches!(end, End::Withdrawn | End::Stopped | End::Killed);
                if by_stop != self.stopped.is_some() {
                    let stop = if by_stop { "with no stop" } else { "after a stop" };
                    return broken(format!("{end:?} was reported {stop}"));
                }
                self.over = true;
                self.owed = None;
                self.unanswered = false;
            }
        }
        Ok(())
    }

    /// The step is over.
    pub fn settled(&self) -> Result<(), Violation> {
        if self.unanswered {
            return broken("a stop did not reach it in its step");
        }
        match self.owed {
            Some(age) if age > STOP_BOUND_MS => {
                broken(format!("{age} ms after a stop it is neither over nor reported"))
            }
            Some(_) | None => Ok(()),
        }
    }

    /// The driver is done and every look has told the truth for longer than any wait of the
    /// machine's, and the handoff is still open.
    #[must_use]
    pub fn stuck(ms: u64) -> Violation {
        violation(format!("the driver was done for {ms} ms and its handoff stayed open"))
    }
}

fn violation(detail: impl Into<String>) -> Violation {
    Violation::new(NUMBER, NAME, detail)
}

fn broken<T>(detail: impl Into<String>) -> Result<T, Violation> {
    Err(violation(detail))
}
