//! Invariant 4 over the job rows, bus events and live sessions of successive steps.

use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{Effect, Record};
use eileen_contracts::ids::{Envelope, JobId, WorkerSessionId};
use eileen_contracts::jobs::{Job, JobKind, JobStatus};

use super::{HUNG_KILL_MS, Violation};

/// How long a simulated job may run from its acceptance, ms. The job contract gives a deadline
/// only to approvals, so the simulator sets its own: a minute is enough for the 30 s workers
/// and a steer of the parallel jobs tests, and fifty times a default worker's 1.2 s turn. No
/// simulated job waits on an approval yet; once one does, its wait must count from the
/// approval's own deadline instead.
pub const JOB_DEADLINE_MS: u64 = 60_000;
/// How long the supervisor may take to bring a job's worker down after the deadline, ms. The
/// core never kills a worker today, so the bound is borrowed from the sidecars: the 10 s the
/// core waits for an `Exited` after `HangDumpThenKill` (section 6.3).
pub const KILL_BOUND_MS: u64 = 10_000;

/// What invariant 4 keeps between steps: the jobs still open and how each one ended.
#[derive(Debug, Clone, Default)]
pub(crate) struct JobWatch {
    open: BTreeMap<JobId, OpenJob>,
    // A focus change can save a finished row again. Only its terminal state matters here.
    ended: BTreeMap<JobId, JobStatus>,
}

/// An accepted job that has not ended.
#[derive(Debug, Clone, Default)]
struct OpenJob {
    /// When it must have ended by: its deadline plus the kill bound.
    end_by_ms: u64,
    /// Whether its latest row says a worker runs it now.
    needs_worker: bool,
    /// The session its latest row names.
    session: Option<WorkerSessionId>,
    /// Since when it has needed a worker and its session was not live.
    missing_since_ms: Option<u64>,
}

fn fail(detail: String) -> Violation {
    Violation::new(4, "jobs_end_on_time", detail)
}

/// The event that ends a job and the state the core must save with it. Every other event is
/// named, so a new terminal event cannot slip past this invariant and invariant 6.
pub(super) const fn terminal(event: &BusEvent) -> Option<(JobId, JobStatus)> {
    match *event {
        BusEvent::JobCompleted { job, .. } => Some((job, JobStatus::Completed)),
        BusEvent::JobFailed { job, .. } => Some((job, JobStatus::Failed)),
        BusEvent::JobCancelled { job, .. } => Some((job, JobStatus::Cancelled)),
        BusEvent::JobInterrupted { job } => Some((job, JobStatus::Interrupted)),
        BusEvent::TurnStarted { .. }
        | BusEvent::Heard { .. }
        | BusEvent::TurnRouted { .. }
        | BusEvent::Speaking { .. }
        | BusEvent::SpeakingStopped { .. }
        | BusEvent::MuteChanged { .. }
        | BusEvent::ConversationWindow { .. }
        | BusEvent::BrainReady { .. }
        | BusEvent::JobAccepted { .. }
        | BusEvent::JobQueued { .. }
        | BusEvent::JobStarted { .. }
        | BusEvent::JobNarration { .. }
        | BusEvent::JobProgressed { .. }
        | BusEvent::JobBlocked { .. }
        | BusEvent::ApprovalRequested { .. }
        | BusEvent::ApprovalResolved { .. }
        | BusEvent::ApprovalExpired { .. }
        | BusEvent::DesktopIntent { .. }
        | BusEvent::InputLock { .. }
        | BusEvent::ForegroundLease { .. }
        | BusEvent::UserTookOver { .. }
        | BusEvent::DesktopJobsPaused { .. }
        | BusEvent::PlanUsage(_)
        | BusEvent::Learn(_)
        | BusEvent::UserError(_)
        | BusEvent::SettingChanged { .. }
        | BusEvent::FirstRun(_)
        | BusEvent::RecordingChanged { .. }
        | BusEvent::IncidentCaptured { .. }
        | BusEvent::SidecarRestarted { .. }
        | BusEvent::MachinePlanChanged { .. }
        | BusEvent::Lagged { .. } => None,
    }
}

impl JobWatch {
    /// Checks the time that passed since the last step before this step's effects count, so
    /// an end or a recovery on the first step after a long quiet spell is still late.
    fn elapsed(&self, now_ms: u64) -> Result<(), Violation> {
        for (id, job) in &self.open {
            if now_ms > job.end_by_ms {
                return Err(fail(format!("job {id} did not end by {} ms", job.end_by_ms)));
            }
            if let Some(since) = job.missing_since_ms
                && now_ms.saturating_sub(since) > HUNG_KILL_MS
            {
                return Err(fail(format!(
                    "job {id} running without a live worker since {since} ms at {now_ms} ms"
                )));
            }
        }
        Ok(())
    }

    /// Takes a saved row: a terminal one closes its job and must match the step's terminal
    /// event for it, and a row saved again after the end must keep the terminal state.
    fn save(&mut self, row: &Job, ends: &mut BTreeMap<JobId, JobStatus>) -> Result<(), Violation> {
        let id = row.id;
        let status = row.status;
        if let Some(ended) = self.ended.get(&id) {
            if status != *ended {
                return Err(fail(format!(
                    "job {id} saved as {status:?} after ending as {ended:?}"
                )));
            }
            return Ok(());
        }
        let Some(job) = self.open.get_mut(&id) else {
            return Err(fail(format!("job {id} saved without acceptance")));
        };
        if status.is_terminal() {
            let event = ends.remove(&id);
            if event != Some(status) {
                return Err(fail(format!(
                    "job {id} saved as {status:?} with terminal event {event:?}"
                )));
            }
            self.open.remove(&id);
            self.ended.insert(id, status);
        } else {
            // A fan-out runs on its children's sessions. An app, the core and a recipe can
            // each do their own work without starting a worker.
            job.needs_worker = status == JobStatus::Running
                && row.spec.fanout == 1
                && !matches!(row.spec.kind, JobKind::AppTask | JobKind::Act | JobKind::Replay);
            job.session = row.session;
        }
        Ok(())
    }
}

/// Invariant 4 over one step's `effects` at `now_ms`, with the worker sessions `live` after
/// it. `watch` carries the jobs accepted in earlier steps.
pub(crate) fn jobs_end_on_time(
    watch: &mut JobWatch,
    now_ms: u64,
    effects: &[Envelope<Effect>],
    live: &BTreeSet<WorkerSessionId>,
) -> Result<(), Violation> {
    watch.elapsed(now_ms)?;
    // Pair events with rows within the step, regardless of which the core sends first.
    let mut ends = BTreeMap::new();
    for effect in effects {
        let Effect::Emit(event) = &effect.body else { continue };
        if let BusEvent::JobAccepted { job, .. } = event {
            if watch.open.contains_key(job) || watch.ended.contains_key(job) {
                return Err(fail(format!("job {job} accepted twice")));
            }
            let end_by_ms = now_ms.saturating_add(JOB_DEADLINE_MS + KILL_BOUND_MS);
            watch.open.insert(*job, OpenJob { end_by_ms, ..OpenJob::default() });
        } else if let Some((id, status)) = terminal(event)
            && ends.insert(id, status).is_some()
        {
            return Err(fail(format!("job {id} had two terminal events")));
        }
    }
    for effect in effects {
        if let Effect::Persist(Record::JobUpsert(row)) = &effect.body {
            watch.save(row, &mut ends)?;
        }
    }
    if let Some((id, status)) = ends.first_key_value() {
        return Err(fail(format!("job {id} emitted {status:?} without a new terminal state")));
    }
    for job in watch.open.values_mut() {
        if job.needs_worker && !job.session.is_some_and(|session| live.contains(&session)) {
            job.missing_since_ms.get_or_insert(now_ms);
        } else {
            job.missing_since_ms = None;
        }
    }
    Ok(())
}
