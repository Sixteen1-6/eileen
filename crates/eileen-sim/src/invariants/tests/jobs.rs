//! Hand-built job histories, including broken workers and contradictory endings.

use std::collections::BTreeMap;

use eileen_contracts::bus::{BusEvent, CancelSource};
use eileen_contracts::core_io::{Effect, Input, Record};
use eileen_contracts::harness::{BrainEvent, FailedCall, ServiceProblem, WorkerEvent};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, Untrusted, WallTime, WorkerSessionId};
use eileen_contracts::jobs::{
    Cost, Depth, FanoutMode, Job, JobKind, JobSpec, JobStatus, PaidCredits, PlanUsage, Route, Taint,
};

use super::{completed, job, turn};
use crate::invariants::service::job_cause;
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

/// A call to the model of a worker's got no answer, and its CLI waits `retry_in_ms`, if it does.
const fn no_answer(problem: ServiceProblem, retry_in_ms: Option<u32>) -> WorkerEvent {
    WorkerEvent::Service { failed: Some(FailedCall { problem, retry_in_ms, starts_over: false }) }
}

/// The turn of a worker's ends.
fn turn_ended(is_error: bool) -> WorkerEvent {
    let summary = Untrusted::new(String::new());
    WorkerEvent::TurnDone { cost: Cost::default(), is_error, summary }
}

#[test]
fn a_job_gets_the_time_that_its_cli_waits_between_failed_calls() {
    let row = report();
    let mut watch = JobWatch::default();
    let live = [worker(1), worker(2)];
    step(&mut watch, 0, &live, [accepted(&row), saved(&row, JobStatus::Running)]).unwrap();
    for (session, wait) in [(1, Some(500)), (1, Some(32_000)), (1, None), (2, Some(9_000))] {
        let told = no_answer(ServiceProblem::Busy, wait);
        watch.input(&Input::Worker(worker(session), told));
        step(&mut watch, 1, &live, []).unwrap();
    }
    let end_by = JOB_DEADLINE_MS + KILL_BOUND_MS + 32_500;
    step(&mut watch, end_by, &live, []).unwrap();
    let error = step(&mut watch, end_by + 1, &live, []).unwrap_err();
    assert!(error.detail.contains(&format!("did not end by {end_by} ms")), "{error}");
}

/// The report as a fan-out, and its agents, a session each, all at work in `watch`.
fn fan_out<const N: usize>(watch: &mut JobWatch) -> (Job, [Job; N]) {
    let mut parent = Job { session: None, ..report() };
    parent.spec.fanout = u8::try_from(N).unwrap();
    let mut n = 1;
    let agents = [(); N].map(|()| {
        n += 1;
        let mut agent = Job { id: job(n), session: Some(worker(n)), ..report() };
        agent.spec.parent = Some(parent.id);
        agent
    });
    let live: Vec<_> = agents.iter().filter_map(|agent| agent.session).collect();
    let rows = std::iter::once(&parent).chain(&agents);
    let begun = rows.flat_map(|row| [accepted(row), saved(row, JobStatus::Running)]);
    step(watch, 0, &live, begun).unwrap();
    (parent, agents)
}

#[test]
fn a_fan_out_gets_the_time_of_the_agent_whose_cli_waits_longest() {
    let mut watch = JobWatch::default();
    let (_, agents) = fan_out::<2>(&mut watch);
    for (session, wait) in [(2, 32_000), (3, 9_000), (3, 1_000)] {
        let told = no_answer(ServiceProblem::Busy, Some(wait));
        watch.input(&Input::Worker(worker(session), told));
    }
    let ended = agents.iter().flat_map(|row| {
        [Effect::Emit(completed(1, row.id).body), saved(row, JobStatus::Completed)]
    });
    step(&mut watch, 1, &[], ended).unwrap();
    let end_by = JOB_DEADLINE_MS + KILL_BOUND_MS + 32_000;
    step(&mut watch, end_by, &[], []).unwrap();
    let error = step(&mut watch, end_by + 1, &[], []).unwrap_err();
    assert!(error.detail.contains(&format!("did not end by {end_by} ms")), "{error}");
}

/// One agent waited for the user's yes until another took its place, with a time of its own.
#[test]
fn a_fan_out_gets_the_time_of_an_agent_that_comes_later() {
    let mut watch = JobWatch::default();
    let (_, [first, waits]) = fan_out::<2>(&mut watch);
    let blocked = BusEvent::JobBlocked { job: waits.id, reason: String::new() };
    let effects = [
        Effect::Emit(completed(1, first.id).body),
        saved(&first, JobStatus::Completed),
        Effect::Emit(blocked),
        saved(&waits, JobStatus::Blocked),
    ];
    step(&mut watch, 1, &[worker(3)], effects).unwrap();
    let later = 10 * JOB_DEADLINE_MS;
    let next = Job { id: job(9), session: Some(worker(9)), ..waits.clone() };
    let cancelled = BusEvent::JobCancelled { job: waits.id, by: CancelSource::Voice };
    let effects = [
        accepted(&next),
        saved(&next, JobStatus::Running),
        Effect::Emit(cancelled),
        saved(&waits, JobStatus::Cancelled),
    ];
    step(&mut watch, later, &[worker(9)], effects).unwrap();
    let end_by = later + JOB_DEADLINE_MS + KILL_BOUND_MS;
    step(&mut watch, end_by, &[worker(9)], []).unwrap();
    let error = step(&mut watch, end_by + 1, &[worker(9)], []).unwrap_err();
    assert!(error.detail.contains(&format!("did not end by {end_by} ms")), "{error}");
}

/// The agents of a fan-out end as `ends` says, given up for a problem or for something of their
/// own, and then it fails, told as `error`.
fn fan_out_fails_after(ends: [Option<ServiceProblem>; 3], error: &str) -> Result<(), Violation> {
    let failed = |row: &Job, error: &str| {
        let event = BusEvent::JobFailed { job: row.id, error: error.to_owned() };
        [Effect::Emit(event), saved(row, JobStatus::Failed)]
    };
    let mut watch = JobWatch::default();
    let (parent, agents) = fan_out::<3>(&mut watch);
    for (row, problem) in agents.iter().zip(ends) {
        let session = row.session.unwrap();
        if let Some(problem) = problem {
            watch.input(&Input::Worker(session, no_answer(problem, None)));
        }
        watch.input(&Input::Worker(session, turn_ended(true)));
        let own = "the worker reported an error";
        let live = [worker(2), worker(3), worker(4)];
        step(&mut watch, 1, &live, failed(row, problem.map_or(own, job_cause)))?;
    }
    step(&mut watch, 1, &[], failed(&parent, error))
}

#[test]
fn a_fan_out_names_the_cause_that_all_its_agents_failed_for_and_no_other() {
    use ServiceProblem::{Busy, Unreachable};
    let (busy, offline, other) =
        ("Claude was having trouble", "Claude could not be reached", "no agent finished");
    let plans = "your Claude plan's limit was used up";
    let limit = |model_only| Some(ServiceProblem::LimitReached { model_only, resets_at: None });
    for (ends, error, wrong) in [
        ([Some(Busy); 3], busy, [other, offline]),
        ([Some(Unreachable); 3], offline, [other, busy]),
        ([Some(Busy), Some(Busy), Some(Unreachable)], other, [busy, offline]),
        ([Some(Busy), None, Some(Busy)], other, [busy, offline]),
        ([None; 3], other, [busy, offline]),
        ([limit(true); 3], "your Claude plan's limit for its model is used up", [other, plans]),
        ([limit(false); 3], plans, [other, "your Claude plan's limit for its model was used up"]),
        ([limit(true), limit(true), limit(false)], other, [plans, busy]),
    ] {
        fan_out_fails_after(ends, error).unwrap();
        for wrong in wrong {
            let broken = fan_out_fails_after(ends, wrong).unwrap_err();
            assert!(broken.detail.contains(&format!("is told as \"{wrong}\"")), "{broken}");
        }
    }
}

/// The report runs, its session tells `told` a step each, and the last of them ends the job in a
/// failure told as `error`.
fn fails_after(told: &[WorkerEvent], error: &str) -> Result<(), Violation> {
    let row = report();
    let mut watch = JobWatch::default();
    step(&mut watch, 0, &[worker(1)], [accepted(&row), saved(&row, JobStatus::Running)])?;
    for (n, event) in told.iter().enumerate() {
        watch.input(&Input::Worker(worker(1), event.clone()));
        if n + 1 < told.len() {
            step(&mut watch, 1, &[worker(1)], [])?;
        }
    }
    let failed = BusEvent::JobFailed { job: row.id, error: error.to_owned() };
    step(&mut watch, 2, &[], [Effect::Emit(failed), saved(&row, JobStatus::Failed)])
}

#[test]
fn a_job_names_the_call_that_was_given_up_and_no_cause_that_was_not() {
    use ServiceProblem::{Busy, LimitReached, Unreachable};
    let failed = || turn_ended(true);
    let limit = LimitReached { model_only: false, resets_at: None };
    let (busy, offline, used_up, other) = (
        "Claude was having trouble",
        "Claude could not be reached",
        "your Claude plan's limit is used up until 3:45 pm",
        "the worker reported an error",
    );
    for (told, error, wrong) in [
        (vec![no_answer(Busy, None), failed()], busy, [other, offline]),
        (vec![no_answer(Unreachable, None), failed()], offline, [other, busy]),
        (vec![no_answer(limit, None), failed()], used_up, [other, busy]),
        // The turn before, which a steer ended, had another cause.
        (
            vec![no_answer(Busy, None), failed(), no_answer(Unreachable, None), failed()],
            offline,
            [other, busy],
        ),
        // It would be tried again, one got through since, or it was an earlier turn's.
        (vec![no_answer(Busy, Some(500)), failed()], other, [busy, offline]),
        (
            vec![no_answer(Busy, None), WorkerEvent::Service { failed: None }, failed()],
            other,
            [busy, offline],
        ),
        (vec![no_answer(Busy, None), failed(), failed()], other, [busy, offline]),
        (vec![no_answer(Busy, None), turn_ended(false), failed()], other, [busy, offline]),
        // Its session ended, and not its turn.
        (
            vec![no_answer(Busy, None), WorkerEvent::Exited { code: Some(1) }],
            other,
            [busy, used_up],
        ),
    ] {
        fails_after(&told, error).unwrap();
        for wrong in wrong {
            let broken = fails_after(&told, wrong).unwrap_err();
            assert_eq!(broken.number, 4, "{broken}");
            assert!(broken.detail.contains(&format!("is told as \"{wrong}\"")), "{broken}");
        }
    }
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

/// It is told as the limit in whose place credits would pay, though no call of its own failed.
#[test]
fn a_lookup_that_nobody_asked_for_ends_rather_than_wait_for_the_yes() {
    let paid = PaidCredits { model_only: false, resets_at: None };
    let paid = PlanUsage { on_credits: Some(paid), ..PlanUsage::default() };
    for (anticipated, plan, right) in
        [(true, paid, true), (true, PlanUsage::default(), false), (false, paid, false)]
    {
        let mut row = report();
        row.spec.anticipated = anticipated;
        let mut watch = JobWatch::default();
        let begun = [accepted(&row), saved(&row, JobStatus::Running)];
        step(&mut watch, 0, &[worker(1)], begun).unwrap();
        watch.input(&Input::Brain(BrainEvent::RateLimit(plan)));
        let error = "your Claude plan's limit is used up until 3:45 pm".to_owned();
        let failed = BusEvent::JobFailed { job: row.id, error };
        let ended =
            step(&mut watch, 1, &[], [Effect::Emit(failed), saved(&row, JobStatus::Failed)]);
        assert_eq!(ended.is_ok(), right, "{anticipated}, {plan:?}: {ended:?}");
    }
}
