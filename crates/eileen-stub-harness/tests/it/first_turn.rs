//! How long a worker's job may take to begin, as the stub plays it: a CLI that takes the job and
//! gives no init for it is ended at the init deadline, and the core is told why (section 3.3.8). A
//! session still waiting for its job has no such deadline, nor has a job that has begun. The clock
//! is moved on by hand, as in `brain`, and runs where the OS starts or ends a process.

use std::fs;
use std::time::Duration;

use eileen_contracts::harness::{WorkerCmd, WorkerEvent, WorkerRefusal};
use eileen_harness::stream::control::SendError;
use eileen_harness::{ClaudeWorker, DriverError, WorkerDriver as _};
use tokio::time::{self, timeout};

use super::signed_out::{BUSY, failed_turn};
use super::worker::{
    HANG, Scratch, assert_refused, bind, cancel, events_until, faults, refusals, rest, script,
    start, started, with_logs, worker,
};

/// A CLI that writes nothing for its job until a second user line comes.
const SILENT: &str = "driver-silent.ndjson";

/// Longer than any deadline.
const AGES: Duration = Duration::from_hours(24);

/// `time` passes.
async fn passes(time: Duration) {
    time::pause();
    time::advance(time).await;
    time::resume();
}

/// `time` passes and the worker says nothing. The read is dropped at its end, as the component
/// drops one when a command comes, so whether the session still runs shows only after it.
async fn says_nothing_for(worker: &mut ClaudeWorker, time: Duration) {
    tokio::select! {
        biased;
        event = worker.next_event() => panic!("nothing was due: {event:?}"),
        () = passes(time) => {}
    }
}

/// What an interrupt gives while the session runs and has no init yet. An ended one has no session.
const NOT_BEGUN: Result<(), DriverError> = Err(DriverError::Interrupt(SendError::NotBegun));

#[test]
fn a_worker_that_takes_its_job_and_writes_nothing_took_too_long_to_start() {
    let dir = Scratch::new();
    let (events, logs) = with_logs(async {
        let mut worker = started(&dir, SILENT).await;
        // A read that is dropped does not start the wait again.
        for _ in 0..3 {
            says_nothing_for(&mut worker, HANG / 4).await;
            assert_eq!(worker.send(WorkerCmd::Interrupt).await, NOT_BEGUN, "it has time left");
        }
        // Nor is the reason lost when the read that kills the session is dropped.
        says_nothing_for(&mut worker, HANG / 2).await;
        assert_eq!(worker.send(WorkerCmd::Interrupt).await, Err(DriverError::NoSession));
        rest(&mut worker).await
    });
    assert_refused(&events, WorkerRefusal::TimedOut);
    assert_eq!(faults(&logs), [DriverError::TurnDeadline.to_string()], "logged once");
    assert!(refusals(&logs).is_empty(), "the CLI reported nothing to refuse it for");
}

#[tokio::test]
async fn only_a_job_that_has_not_begun_has_a_deadline() {
    let dir = Scratch::new();
    let mut worker = worker(&dir, SILENT);
    start(&mut worker).await;
    // A session can be kept ready for a job that comes later.
    says_nothing_for(&mut worker, AGES).await;
    bind(&mut worker).await;
    says_nothing_for(&mut worker, HANG / 2).await;
    let text = "And say hello in it".to_owned();
    timeout(HANG, worker.send(WorkerCmd::Prompt { text })).await.unwrap().unwrap();
    events_until(&mut worker, |event| matches!(event, WorkerEvent::Narration { .. })).await;
    // A tool takes as long as its work does.
    says_nothing_for(&mut worker, AGES).await;
    assert_eq!(worker.send(WorkerCmd::Interrupt).await, Ok(()), "it runs");
    cancel(&mut worker).await;
}

/// The core ends a job at its last turn's `result`, so it still waits for a turn the user added.
#[tokio::test]
async fn a_first_turn_that_failed_with_no_init_leaves_the_next_its_deadline() {
    let dir = Scratch::new();
    let hold = fs::read_to_string(script("driver-hold.ndjson")).unwrap();
    let path = dir.join("failed-turn.ndjson");
    let (cause, text) = BUSY;
    fs::write(&path, failed_turn(&hold, false, cause, text)).unwrap();
    let mut worker = started(&dir, path.to_str().unwrap()).await;
    passes(HANG / 2).await;
    events_until(&mut worker, |event| matches!(event, WorkerEvent::TurnDone { .. })).await;
    let text = "And say hello in it".to_owned();
    timeout(HANG, worker.send(WorkerCmd::Prompt { text })).await.unwrap().unwrap();
    says_nothing_for(&mut worker, HANG / 4).await;
    assert_eq!(worker.send(WorkerCmd::Interrupt).await, NOT_BEGUN, "it has time left");
    // The job had half its time already: neither the failure nor the user's words start it again.
    says_nothing_for(&mut worker, HANG / 2).await;
    assert_eq!(worker.send(WorkerCmd::Interrupt).await, Err(DriverError::NoSession));
    assert_refused(&rest(&mut worker).await, WorkerRefusal::TimedOut);
}

#[tokio::test]
async fn a_deadline_that_one_session_missed_is_not_the_next_ones() {
    let dir = Scratch::new();
    let mut worker = started(&dir, SILENT).await;
    passes(HANG).await;
    assert_refused(&rest(&mut worker).await, WorkerRefusal::TimedOut);
    start(&mut worker).await;
    says_nothing_for(&mut worker, AGES).await;
    bind(&mut worker).await;
    assert_eq!(worker.send(WorkerCmd::Interrupt).await, NOT_BEGUN, "it runs, with time of its own");
    cancel(&mut worker).await;
}
