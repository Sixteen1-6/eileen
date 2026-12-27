//! What a component's end means before a shutdown and after one. The run itself can see a component
//! end before the shutdown that ended it only when the two are on different threads, which no test
//! can bring about at will, so these ask [`after_end`].

use eileen_contracts::ids::Personal;
use eileen_contracts::ports::ComponentError;
use eileen_trace::names;
use eileen_trace::test_support::capture;

use super::after_end;
use crate::driver::{Flow, RunError};

fn failure() -> ComponentError {
    ComponentError { component: "voice", message: "the device went away".to_owned() }
}

#[test]
fn a_component_that_was_told_to_end_does_not_end_the_run_in_error() {
    for (end, logged) in [(Ok(Ok(())), 0), (Ok(Err(failure())), 1)] {
        let (flow, captured) = capture(|| after_end("voice", end, true));
        assert_eq!(flow, Ok(Flow::Stop), "it was asked to");
        assert_eq!(
            captured.events_named(names::COMPONENT_ENDED).len(),
            logged,
            "its own faults only"
        );
    }
}

#[test]
fn a_component_that_ends_by_itself_is_missed_or_ends_the_run() {
    let (flow, captured) = capture(|| after_end("voice", Ok(Ok(())), false));
    assert_eq!(flow, Ok(Flow::Continue), "the others go on");
    assert_eq!(captured.events_named(names::COMPONENT_ENDED).len(), 1, "but it is told");
    let message = Personal::new("the device went away".to_owned());
    let error = RunError::Component { component: "voice", message };
    assert_eq!(after_end("voice", Ok(Err(failure())), false), Err(error));
}
