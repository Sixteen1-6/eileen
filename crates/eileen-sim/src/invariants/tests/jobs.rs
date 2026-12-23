//! Hand-built job histories, including broken workers and contradictory endings.

use std::collections::BTreeMap;

use eileen_contracts::bus::{BusEvent, CancelSource};
use eileen_contracts::core_io::{Effect, Record};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime, WorkerSessionId};
use eileen_contracts::jobs::{
    Cost, Depth, FanoutMode, Job, JobKind, JobSpec, JobStatus, Route, Taint,
};

use super::{completed, job, turn};
use crate::invariants::{JOB_DEADLINE_MS, JobWatch, KILL_BOUND_MS, Violation, jobs_end_on_time};

fn worker(n: u64) -> WorkerSessionId {
    WorkerSessionId::from_parts(n, u128::from(n))
}

pub(super) fn report() -> Job {
    Job {
        id: job(1),
        name: "report".to_owned(),
        slug: "report".to_owned(),
        ordinal: Some(1),
        spec: JobSpec {
            kind: JobKind::General,
            task: "write the report".to_owned(),
            title_hint: None,
            depth: Depth::Considered,
            route: None,
            model: None,
            fanout: 1,
            mode: FanoutMode::Compete,
            subtasks: Vec::new(),
            subquestions: Vec::new(),
            repo: None,
            resume_session: None,
            skill: None,
            slots: BTreeMap::new(),
            topic: None,
            anticipated: false,
            authorized_by: turn(1),
            parent: None,
            chrome: false,
        },
        status: JobStatus::Queued,
        route: Route::CLAUDE,
        model: "mid".to_owned(),
        session: Some(worker(1)),
        created: WallTime(0),
        updated: WallTime(0),
        last_progress: None,
        progress_pct: None,
        salience_pct: 50,
        worktree: None,
        branch: None,
        snapshot_ref: None,
        cost: Cost::default(),
        grants: Vec::new(),
        taint: Taint::default(),
        focus: false,
        override_words: None,
        approval_deadline: None,
    }
}

pub(super) fn accepted(row: &Job) -> Effect {
    Effect::Emit(BusEvent::JobAccepted {
        job: row.id,
        name: row.name.clone(),
        ordinal: row.ordinal,
        kind: row.spec.kind,
        route: row.route,
        model: row.model.clone(),
        reason: String::new(),
    })
}

pub(super) fn saved(row: &Job, status: JobStatus) -> Effect {
    Effect::Persist(Record::JobUpsert(Box::new(Job { status, ..row.clone() })))
}

fn step(
    watch: &mut JobWatch,
    ms: u64,
    live: &[WorkerSessionId],
    effects: impl IntoIterator<Item = Effect>,
) -> Result<(), Violation> {
    let effects: Vec<_> = effects
        .into_iter()
        .map(|body| Envelope {
            seq: 1,
            at: WallTime(0),
            mono: MonoTime(ms * 1_000_000),
            ctx: TraceCtx::default(),
            body,
        })
        .collect();
    jobs_end_on_time(watch, ms, &effects, &live.iter().copied().collect())
}

#[test]
fn the_deadline_runs_from_acceptance_even_while_queued() {
    let row = report();
    let mut watch = JobWatch::default();
    let end_by = 100 + JOB_DEADLINE_MS + KILL_BOUND_MS;
    step(&mut watch, 100, &[], [accepted(&row), saved(&row, JobStatus::Queued)]).unwrap();
    step(&mut watch, 100 + JOB_DEADLINE_MS, &[], [saved(&row, JobStatus::Queued)]).unwrap();
    let end = || {
        [
            Effect::Emit(BusEvent::JobInterrupted { job: row.id }),
            saved(&row, JobStatus::Interrupted),
        ]
    };
    let mut on_time = watch.clone();
    step(&mut on_time, end_by, &[], end()).unwrap();
    step(&mut on_time, end_by + JOB_DEADLINE_MS, &[], []).unwrap();
    let error = step(&mut watch, end_by + 1, &[], end()).unwrap_err();
    assert_eq!(error.number, 4, "{error}");
    assert!(error.detail.contains(&format!("did not end by {end_by} ms")), "{error}");
}

#[test]
fn one_terminal_event_must_match_one_terminal_state() {
    let mut row = report();
    let mut watch = JobWatch::default();
    step(&mut watch, 0, &[worker(1)], [accepted(&row), saved(&row, JobStatus::Running)]).unwrap();
    let done = Effect::Emit(completed(1, row.id).body);
    let end = saved(&row, JobStatus::Completed);
    let failed = saved(&row, JobStatus::Failed);
    for effects in [
        vec![done.clone()],
        vec![end.clone()],
        vec![done.clone(), failed.clone()],
        vec![done.clone(), done.clone(), end.clone()],
    ] {
        let error = step(&mut watch.clone(), 1, &[], effects).unwrap_err();
        assert_eq!(error.number, 4, "{error}");
    }
    step(&mut watch, 1, &[], [done.clone(), end]).unwrap();
    row.focus = true;
    step(&mut watch, 2, &[], [saved(&row, JobStatus::Completed)]).unwrap();
    for effect in [done, failed, saved(&row, JobStatus::Running)] {
        let error = step(&mut watch.clone(), 3, &[], [effect]).unwrap_err();
        assert_eq!(error.number, 4, "{error}");
    }
}

#[test]
fn a_running_job_can_lose_its_own_worker_for_one_timeout() {
    let row = report();
    let mut watch = JobWatch::default();
    let live = [worker(1), worker(2)];
    let other = [worker(2)];
    step(&mut watch, 0, &live, [accepted(&row), saved(&row, JobStatus::Running)]).unwrap();
    step(&mut watch, 10_000, &other, []).unwrap();
    step(&mut watch, 14_000, &other, [saved(&row, JobStatus::Running)]).unwrap();
    step(&mut watch, 15_000, &other, []).unwrap();
    let error = step(&mut watch.clone(), 15_001, &live, []).unwrap_err();
    assert_eq!(error.number, 4, "{error}");
    assert!(error.detail.contains(&row.id.to_string()), "{error}");
    step(&mut watch, 15_000, &live, []).unwrap();
    step(&mut watch, 20_000, &other, []).unwrap();
    let cancel = Effect::Emit(BusEvent::JobCancelled { job: row.id, by: CancelSource::Hud });
    step(&mut watch, 25_000, &other, [cancel, saved(&row, JobStatus::Cancelled)]).unwrap();
    step(&mut watch, 30_000, &other, []).unwrap();
}

#[test]
fn only_running_worker_jobs_need_a_session() {
    let mut row = report();
    row.session = None;
    for (kind, fanout, status, needs_worker) in [
        (JobKind::AppTask, 1, JobStatus::Running, false),
        (JobKind::Act, 1, JobStatus::Running, false),
        (JobKind::Replay, 1, JobStatus::Running, false),
        (JobKind::General, 3, JobStatus::Running, false),
        (JobKind::General, 1, JobStatus::Blocked, false),
        (JobKind::General, 1, JobStatus::AwaitingApproval, false),
        (JobKind::General, 1, JobStatus::Running, true),
    ] {
        row.spec.kind = kind;
        row.spec.fanout = fanout;
        let mut watch = JobWatch::default();
        step(&mut watch, 0, &[], [accepted(&row), saved(&row, status)]).unwrap();
        let result = step(&mut watch, 5_001, &[], []);
        assert_eq!(result.is_err(), needs_worker, "{kind:?}, {fanout}, {status:?}: {result:?}");
    }
}

#[test]
fn a_job_is_accepted_once_and_saved_only_after() {
    let row = report();
    let mut unknown = JobWatch::default();
    let error = step(&mut unknown, 0, &[], [saved(&row, JobStatus::Queued)]).unwrap_err();
    assert!(error.detail.contains("without acceptance"), "{error}");
    let mut watch = JobWatch::default();
    step(&mut watch, 0, &[], [accepted(&row), saved(&row, JobStatus::Queued)]).unwrap();
    let error = step(&mut watch, 1, &[], [accepted(&row)]).unwrap_err();
    assert_eq!(error.number, 4, "{error}");
    assert!(error.detail.contains("accepted twice"), "{error}");
}
