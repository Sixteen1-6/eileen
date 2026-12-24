//! Invariant 17 on hand-written runs of one handoff: one that keeps it, and one that breaks each
//! of its rules.

use eileen_core::handoff::{Act, End};

use crate::invariants::{HandoffWatch, Truth, Violation};

/// One step of a run.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// An act comes out, and the driver has nothing in hand.
    Out(Act),
    /// An act comes out while the driver acts on the task or still may.
    Acting(Act),
    /// An act comes out while the driver is at work on something of the user's own.
    Taken(Act),
    /// The user says stop, and this comes out for it.
    Stop(Option<Act>),
    /// So many milliseconds pass.
    Pass(u64),
    /// Another handoff starts on the desktop.
    Next,
}

fn run(steps: &[Step]) -> Result<(), Violation> {
    let done = Truth { taken: false, can_act: false };
    let mut watch = HandoffWatch::NONE.next()?;
    for step in steps {
        match *step {
            Step::Out(act) => watch.act(act, done)?,
            Step::Acting(act) => watch.act(act, Truth { can_act: true, ..done })?,
            Step::Taken(act) => watch.act(act, Truth { taken: true, ..done })?,
            Step::Stop(answer) => {
                watch.stop();
                if let Some(act) = answer {
                    watch.act(act, done)?;
                }
            }
            Step::Pass(ms) => watch.pass(ms),
            Step::Next => watch = watch.next()?,
        }
        watch.settled()?;
    }
    Ok(())
}

#[test]
fn a_handoff_that_stops_only_at_the_second_stop_keeps_invariant_17() {
    let steps = [
        Step::Taken(Act::Open),
        Step::Out(Act::GiveTask),
        Step::Acting(Act::NotBegun),
        Step::Stop(Some(Act::AskStop)),
        Step::Acting(Act::AskStop),
        Step::Pass(2_000),
        Step::Acting(Act::Kill),
        Step::Pass(3_000),
        Step::Acting(Act::NotStopped),
        Step::Pass(60_000),
        Step::Stop(Some(Act::Kill)),
        Step::Out(Act::Ended(End::Killed)),
        Step::Next,
    ];
    assert_eq!(run(&steps), Ok(()), "every rule holds");
}

#[test]
fn each_rule_of_invariant_17_can_be_broken() {
    let asked = Step::Stop(Some(Act::AskStop));
    let given = Step::Out(Act::GiveTask);
    let runs: [(&[Step], &str); 14] = [
        (&[given, Step::Stop(None)], "a stop did not reach it in its step"),
        (&[asked, Step::Pass(5_001)], "5001 ms after a stop it is neither over nor reported"),
        (&[given, Step::Out(Act::AskStop)], "it was asked with no stop"),
        (&[given, Step::Out(Act::Kill)], "its processes were ended with no stop"),
        (
            &[asked, Step::Pass(1_999), Step::Out(Act::Kill)],
            "its processes were ended 1999 ms after the stop",
        ),
        (
            &[given, Step::Out(Act::NotStopped)],
            "it was reported as not stopped with no stop under way",
        ),
        (&[given, given], "the task was given twice"),
        (&[asked, given], "the task was given after a stop"),
        (&[Step::Taken(Act::GiveTask)], "the task was given to a driver at work on something else"),
        (
            &[given, Step::Acting(Act::Ended(End::Idle))],
            "Idle was reported while the driver still acts",
        ),
        (&[Step::Out(Act::Ended(End::Withdrawn))], "Withdrawn was reported with no stop"),
        (&[asked, Step::Out(Act::Ended(End::Gone))], "Gone was reported after a stop"),
        (&[Step::Out(Act::Ended(End::NotReady)), given], "GiveTask after its end"),
        (&[given, Step::Next], "a second driver got the desktop"),
    ];
    for (steps, broke) in runs {
        let violation = run(steps).expect_err("the last step breaks a rule");
        assert_eq!(violation.detail, broke, "{steps:?}");
    }
}
