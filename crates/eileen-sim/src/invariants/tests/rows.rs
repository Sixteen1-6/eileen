//! Hand-built job rows and restarts: a row off the job graph, a restart that leaves a job
//! unfinished or interrupts one it should not, and an ID a restarted core mints again.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{Effect, TimerId};
use eileen_contracts::ids::{Envelope, MonoTime, SpeakId, TraceCtx, WallTime};
use eileen_contracts::jobs::{Job, JobStatus};
use eileen_contracts::speech::SpeechCmd;

use super::jobs::{accepted, report, saved};
use super::{job, speak};
use crate::invariants::{
    RowWatch, Violation, job_states_follow_the_graph, restarts_interrupt_jobs_and_repeat_no_id,
};

use JobStatus::{
    AwaitingApproval, Blocked, Cancelled, Completed, Failed, Interrupted, Queued, Running,
};

const ALL: [JobStatus; 8] =
    [Queued, Running, Blocked, AwaitingApproval, Completed, Failed, Cancelled, Interrupted];

/// Section 2.5's graph, written out here rather than taken from the core: every state a job
/// may move to from each state in one step.
fn edges(from: JobStatus) -> &'static [JobStatus] {
    match from {
        Queued | Blocked | AwaitingApproval => &[Running, Failed, Cancelled, Interrupted],
        Running => &[Blocked, AwaitingApproval, Completed, Failed, Cancelled, Interrupted],
        Completed | Failed | Cancelled | Interrupted => &[],
    }
}

/// The rows a job saves on its way to `status` along the graph, from `queued`.
fn path(status: JobStatus) -> Vec<JobStatus> {
    match status {
        Queued => vec![Queued],
        Running => vec![Queued, Running],
        Blocked | AwaitingApproval | Completed => vec![Queued, Running, status],
        Failed | Cancelled | Interrupted => vec![Queued, status],
    }
}

fn envelopes(effects: impl IntoIterator<Item = Effect>) -> Vec<Envelope<Effect>> {
    effects
        .into_iter()
        .map(|body| Envelope {
            seq: 1,
            at: WallTime(0),
            mono: MonoTime(0),
            ctx: TraceCtx::default(),
            body,
        })
        .collect()
}

/// One step through both invariants, the restart check first, as the world runs them.
fn step(watch: &mut RowWatch, effects: impl IntoIterator<Item = Effect>) -> Result<(), Violation> {
    let effects = envelopes(effects);
    let restarts = restarts_interrupt_jobs_and_repeat_no_id(watch, &effects);
    job_states_follow_the_graph(watch, &effects).and(restarts)
}

fn row(n: u64) -> Job {
    Job { id: job(n), ..report() }
}

fn interrupted(row: &Job) -> [Effect; 2] {
    [Effect::Emit(BusEvent::JobInterrupted { job: row.id }), saved(row, Interrupted)]
}

fn speak_cmd(speak: SpeakId) -> Effect {
    Effect::Speech(SpeechCmd::Speak {
        speak,
        voice: "default".to_owned(),
        clauses: vec!["Hello.".to_owned()],
        whole_line: "Hello.".to_owned(),
    })
}

fn timer(id: u64) -> Effect {
    Effect::SetTimer { id: TimerId(id), at: MonoTime(1) }
}

#[test]
fn a_job_is_first_saved_queued() {
    let row = report();
    for status in ALL {
        let result = step(&mut RowWatch::default(), [accepted(&row), saved(&row, status)]);
        assert_eq!(result.is_ok(), status == Queued, "first saved as {status:?}: {result:?}");
        if let Err(error) = result {
            assert_eq!(error.number, 5, "{error}");
            assert!(error.detail.contains(&row.id.to_string()), "{error}");
        }
    }
}

#[test]
fn each_later_row_keeps_its_state_or_takes_an_edge_of_the_graph() {
    let row = report();
    for from in ALL {
        let mut watch = RowWatch::default();
        for status in path(from) {
            step(&mut watch, [saved(&row, status)]).unwrap();
        }
        for to in ALL {
            let result = step(&mut watch.clone(), [saved(&row, to)]);
            let legal = to == from || edges(from).contains(&to);
            assert_eq!(result.is_ok(), legal, "{from:?} to {to:?}: {result:?}");
            if let Err(error) = result {
                assert_eq!(error.number, 5, "{error}");
                assert!(error.detail.contains(&format!("{to:?} after {from:?}")), "{error}");
            }
        }
    }
}

#[test]
fn rows_of_one_step_are_checked_in_order() {
    let row = report();
    let mut watch = RowWatch::default();
    step(&mut watch, [saved(&row, Queued)]).unwrap();
    step(&mut watch.clone(), [saved(&row, Running), saved(&row, Completed)]).unwrap();
    // The step's last row alone would be a legal move from queued.
    let error = step(&mut watch, [saved(&row, Completed), saved(&row, Running)]).unwrap_err();
    assert_eq!(error.number, 5, "queued straight to completed skips running: {error}");
    assert!(error.detail.contains("Completed after Queued"), "{error}");
}

#[test]
fn a_restart_interrupts_every_unfinished_job_in_the_new_cores_first_step() {
    let (running, queued, done) = (row(1), row(2), row(3));
    let mut watch = RowWatch::default();
    step(&mut watch, [saved(&running, Queued), saved(&running, Running)]).unwrap();
    step(&mut watch, [saved(&queued, Queued)]).unwrap();
    step(&mut watch, [saved(&done, Queued), saved(&done, Failed)]).unwrap();
    watch.restart();
    let both = || interrupted(&running).into_iter().chain(interrupted(&queued));

    step(&mut watch.clone(), both()).unwrap();

    let only_one = step(&mut watch.clone(), interrupted(&running)).unwrap_err();
    assert_eq!(only_one.number, 12, "{only_one}");
    assert!(only_one.detail.contains(&queued.id.to_string()), "{only_one}");

    let no_row = [Effect::Emit(BusEvent::JobInterrupted { job: queued.id })];
    let error =
        step(&mut watch.clone(), interrupted(&running).into_iter().chain(no_row)).unwrap_err();
    assert_eq!(error.number, 12, "an event without its row: {error}");

    let no_event = [saved(&queued, Interrupted)];
    let error =
        step(&mut watch.clone(), interrupted(&running).into_iter().chain(no_event)).unwrap_err();
    assert_eq!(error.number, 12, "a row without its event: {error}");

    let finished_too = both().chain([Effect::Emit(BusEvent::JobInterrupted { job: done.id })]);
    let error = step(&mut watch.clone(), finished_too).unwrap_err();
    assert_eq!(error.number, 12, "a job that had ended is not interrupted: {error}");
    assert!(error.detail.contains(&done.id.to_string()), "{error}");

    let mut late = watch.clone();
    let error = step(&mut late, []).unwrap_err();
    assert_eq!(error.number, 12, "the first step after the restart, not a later one: {error}");
}

#[test]
fn two_restarts_before_a_step_still_need_every_interruption() {
    let running = row(1);
    let mut watch = RowWatch::default();
    step(&mut watch, [saved(&running, Queued), saved(&running, Running)]).unwrap();
    watch.restart();
    watch.restart();
    let error = step(&mut watch.clone(), []).unwrap_err();
    assert_eq!(error.number, 12, "{error}");
    step(&mut watch, interrupted(&running)).unwrap();
}

#[test]
fn a_job_is_interrupted_only_by_a_restart() {
    let running = row(1);
    let mut watch = RowWatch::default();
    step(&mut watch, [saved(&running, Queued), saved(&running, Running)]).unwrap();
    let error = step(&mut watch.clone(), interrupted(&running)).unwrap_err();
    assert_eq!(error.number, 12, "no restart: {error}");
    watch.restart();
    step(&mut watch, interrupted(&running)).unwrap();
    // The finished row saved again, as a focus change does, is no new interruption.
    step(&mut watch, [saved(&running, Interrupted)]).unwrap();
}

#[test]
fn no_id_a_core_minted_is_minted_by_a_core_after_a_restart() {
    let first = row(1);
    let mut watch = RowWatch::default();
    step(&mut watch, [accepted(&first), saved(&first, Queued), speak_cmd(speak(1)), timer(1)])
        .unwrap();
    // Within one core an utterance streams in several commands, and the contract lets a timer
    // be set again.
    step(&mut watch, [speak_cmd(speak(1)), timer(1)]).unwrap();
    step(&mut watch, [saved(&first, Failed)]).unwrap();
    watch.restart();
    step(&mut watch, []).unwrap();

    for (what, effect) in
        [("job", accepted(&first)), ("utterance", speak_cmd(speak(1))), ("timer", timer(1))]
    {
        let error = step(&mut watch.clone(), [effect]).unwrap_err();
        assert_eq!(error.number, 12, "{what}: {error}");
        assert!(error.detail.contains(what), "{what}: {error}");
    }
    let fresh = row(2);
    step(&mut watch, [accepted(&fresh), saved(&fresh, Queued), speak_cmd(speak(2)), timer(2)])
        .unwrap();
}

#[test]
fn a_job_id_is_never_minted_twice() {
    let first = row(1);
    let mut watch = RowWatch::default();
    step(&mut watch, [accepted(&first), saved(&first, Queued)]).unwrap();
    let error = step(&mut watch, [accepted(&first)]).unwrap_err();
    assert_eq!(error.number, 12, "{error}");
    assert!(error.detail.contains(&first.id.to_string()), "{error}");
}
