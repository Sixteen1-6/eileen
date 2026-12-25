//! A worker's session under the user's bypass mode, as the stub plays the CLI's side of it
//! (BUILD.md section 2.20): it works in the CLI's own bypass from its job's first turn, goes back
//! to `dontAsk` when it is told that the mode is over, and one that did not start under the mode
//! never enters. The stub's `system/init` names the mode it is in, and the driver ends a session
//! whose init names another than it asked for, so every turn that begins here shows the mode.

use std::fs;
use std::path::Path;

use eileen_contracts::harness::{EnvPolicy, SessionSpec, WorkerCmd, WorkerEvent};
use eileen_contracts::jobs::{JobKind, Toolset};
use eileen_harness::{ClaudeWorker, DriverError, WorkerDriver as _};
use tokio::time::timeout;

use super::worker::{
    HANG, Scratch, bind, cancel, events_until, faults, refusals, script, spec, with_logs, worker,
};

/// Two turns, each an init and a narration line.
const HOLD: &str = "driver-hold.ndjson";

/// A worker whose session started under the mode or outside it, and is ready for its job.
async fn ready(dir: &Path, bypass: bool) -> ClaudeWorker {
    ready_with(dir, SessionSpec { bypass, ..spec() }).await
}

/// A worker whose session started with `spec`, and is ready for its job.
async fn ready_with(dir: &Path, spec: SessionSpec) -> ClaudeWorker {
    let mut worker = worker(dir, HOLD);
    let start = WorkerCmd::Start(Box::new(spec));
    timeout(HANG, worker.send(start)).await.unwrap().unwrap();
    let events =
        events_until(&mut worker, |event| matches!(event, WorkerEvent::Ready { .. })).await;
    assert_eq!(events.len(), 1, "ready, and nothing else to say: {events:?}");
    worker
}

/// The turn in progress goes on to its narration line. The driver checks the init of every turn
/// and passes on the one of the session's `first`.
async fn turn(worker: &mut ClaudeWorker, first: bool) {
    let events = events_until(worker, |event| matches!(event, WorkerEvent::Narration { .. })).await;
    let inits = events.iter().filter(|event| matches!(event, WorkerEvent::Init { .. })).count();
    assert_eq!((inits, events.len()), if first { (1, 2) } else { (0, 1) }, "{events:?}");
}

/// Tells the session of the mode, and gives what came of it.
async fn told(worker: &mut ClaudeWorker, on: bool) -> (Result<(), DriverError>, bool) {
    let sent = timeout(HANG, worker.send(WorkerCmd::SetBypass { on })).await.unwrap();
    let events = events_until(worker, |event| matches!(event, WorkerEvent::Bypass { .. })).await;
    let [WorkerEvent::Bypass { on }] = events[..] else { panic!("one answer: {events:?}") };
    (sent, on)
}

#[test]
fn a_session_under_the_mode_works_in_the_bypass_and_goes_back_when_the_mode_is_over() {
    let dir = Scratch::new();
    let ((), logs) = with_logs(async {
        let mut worker = ready(&dir, true).await;
        bind(&mut worker).await;
        turn(&mut worker, true).await;
        assert_eq!(told(&mut worker, false).await, (Ok(()), false), "back");
        let text = "And say hello in it".to_owned();
        timeout(HANG, worker.send(WorkerCmd::Prompt { text })).await.unwrap().unwrap();
        turn(&mut worker, false).await;
        assert_eq!(told(&mut worker, true).await, (Ok(()), true), "and in again");
        cancel(&mut worker).await;
    });
    assert!(refusals(&logs).is_empty(), "no init named another mode: {:?}", refusals(&logs));
    assert!(faults(&logs).is_empty(), "nor a fault: {:?}", faults(&logs));
}

#[tokio::test]
async fn a_mode_that_is_over_before_the_job_comes_is_over_for_its_first_turn() {
    let dir = Scratch::new();
    let mut worker = ready(&dir, true).await;
    assert_eq!(told(&mut worker, false).await, (Ok(()), false), "back before its job");
    bind(&mut worker).await;
    turn(&mut worker, true).await;
    cancel(&mut worker).await;
}

#[tokio::test]
async fn a_session_that_started_outside_the_mode_never_enters_the_bypass() {
    let dir = Scratch::new();
    let mut worker = ready(&dir, false).await;
    let cannot = (Err(DriverError::BypassNotAllowed), false);
    assert_eq!(told(&mut worker, true).await, cannot, "before its job");
    bind(&mut worker).await;
    turn(&mut worker, true).await;
    assert_eq!(told(&mut worker, true).await, cannot, "during it");
    assert_eq!(told(&mut worker, false).await, (Ok(()), false), "it was never in it");
    let text = "And say hello in it".to_owned();
    timeout(HANG, worker.send(WorkerCmd::Prompt { text })).await.unwrap().unwrap();
    turn(&mut worker, false).await;
    cancel(&mut worker).await;
}

/// It has no built-in tool, so its command line never allows the bypass, and the CLI refuses a
/// session that asks for it all the same. So this one is ready only because it did not ask.
#[tokio::test]
async fn a_librarian_starts_outside_the_mode_and_stays_there_whatever_its_spec_says() {
    let dir = Scratch::new();
    let spec = SessionSpec {
        kind: JobKind::Librarian,
        toolsets: vec![Toolset::Learn],
        env: EnvPolicy::ConstructedAllowlist,
        bypass: true,
        ..spec()
    };
    // Its environment names no script, so the stub takes the one in the session's own folder.
    let cwd = dir.join("data").join(&spec.cwd);
    fs::create_dir_all(&cwd).unwrap();
    fs::copy(script(HOLD), cwd.join("stub.ndjson")).unwrap();
    let mut worker = ready_with(&dir, spec).await;
    let cannot = (Err(DriverError::BypassNotAllowed), false);
    assert_eq!(told(&mut worker, true).await, cannot, "nor can it be told to");
    cancel(&mut worker).await;
}
