//! How components end: which of them did, what that means for the run, and stopping the rest.

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use eileen_contracts::ids::Personal;
use eileen_contracts::ports::ComponentError;
use eileen_trace::names;
use tokio::task::{JoinError, JoinHandle};
use tokio::time::Instant;

use super::{Flow, RunError};

/// How long an aborted component's task has to go once aborted.
const ABORT_WAIT: Duration = Duration::from_secs(1);

/// A running component's task.
pub(super) struct Task {
    pub(super) name: &'static str,
    pub(super) handle: JoinHandle<Result<(), ComponentError>>,
}

/// How a component's task ended.
pub(super) struct Ended {
    pub(super) index: usize,
    pub(super) name: &'static str,
    pub(super) result: End,
}

/// What a component's task came to.
pub(super) type End = Result<Result<(), ComponentError>, JoinError>;

/// What the end of the component `name` means for the run. Before shutdown an error or a panic ends
/// the run, and a component that returned early leaves its families unserved. A shutdown wakes
/// those who wait for it one after the other, so a component on another thread can end because it
/// was `told` to before the loop has heard of it, and then the run ends as it was asked to.
pub(super) fn after_end(name: &'static str, end: End, told: bool) -> Result<Flow, RunError> {
    if told {
        log_told(name, &end);
        return Ok(Flow::Stop);
    }
    match end {
        Ok(Ok(())) => {
            tracing::warn!(
                name: names::COMPONENT_ENDED,
                component = name,
                outcome = "returned",
                "a component returned before shutdown; its effects are now dropped",
            );
            Ok(Flow::Continue)
        }
        Ok(Err(error)) => {
            log_error(name, &error);
            Err(RunError::Component { component: name, message: Personal::new(error.message) })
        }
        Err(join) => {
            log_join(name, &join);
            Err(RunError::Panicked { component: name })
        }
    }
}

/// Logs the end of a component that was told to end, unless it ended well.
fn log_told(name: &'static str, end: &End) {
    match end {
        Ok(Ok(())) => {}
        Ok(Err(error)) => log_error(name, error),
        Err(join) => log_join(name, join),
    }
}

/// Waits for one component's task until `deadline`, then aborts it.
pub(super) async fn stop_task(task: &mut Task, deadline: Instant) {
    let name = task.name;
    if let Ok(end) = tokio::time::timeout_at(deadline, &mut task.handle).await {
        log_told(name, &end);
        return;
    }
    task.handle.abort();
    tracing::warn!(
        name: names::COMPONENT_ENDED,
        component = name,
        outcome = "aborted",
        "a component did not stop in time and was aborted",
    );
    if tokio::time::timeout(ABORT_WAIT, &mut task.handle).await.is_err() {
        tracing::warn!(
            name: names::COMPONENT_ENDED,
            component = name,
            outcome = "still_running",
            "an aborted component's task has not ended",
        );
    }
}

fn log_error(name: &'static str, error: &ComponentError) {
    tracing::error!(
        name: names::COMPONENT_ENDED,
        component = name,
        outcome = "error",
        "pii.message" = %error.message,
    );
}

fn log_join(name: &'static str, join: &JoinError) {
    let outcome = if join.is_panic() { "panicked" } else { "cancelled" };
    tracing::error!(name: names::COMPONENT_ENDED, component = name, outcome);
}

/// The first component task to end, taken out of `tasks`.
pub(super) fn first_ended(tasks: &mut [Option<Task>]) -> impl Future<Output = Ended> + '_ {
    poll_fn(move |cx| {
        for (index, slot) in tasks.iter_mut().enumerate() {
            let ready = match slot {
                Some(task) => Pin::new(&mut task.handle).poll(cx).map(|result| (task.name, result)),
                None => Poll::Pending,
            };
            if let Poll::Ready((name, result)) = ready {
                *slot = None;
                return Poll::Ready(Ended { index, name, result });
            }
        }
        Poll::Pending
    })
}

#[cfg(test)]
mod tests;
