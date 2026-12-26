//! Invariant 4 over the job rows, bus events and live sessions of successive steps.

use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::bus::{BusEvent, QueueReason};
use eileen_contracts::core_io::{Effect, Input, Record};
use eileen_contracts::harness::{BrainEvent, FailedCall, WorkerEvent};
use eileen_contracts::ids::{Envelope, JobId, WorkerSessionId};
use eileen_contracts::jobs::{Job, JobKind, JobSpec, JobStatus};

use super::service::{cause_named, is_a_limit, job_cause};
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
    /// Credits have paid in the place of a limit of the plan in this run.
    paid: bool,
}

/// An accepted job that has not ended.
#[derive(Debug, Clone, Default)]
struct OpenJob {
    /// When it must have ended by: its deadline plus the kill bound, and what its worker's CLI
    /// waited between calls to the model that got no answer.
    end_by_ms: u64,
    /// It waits for the user's yes to paid credits, and no deadline of its own runs: that it waits
    /// for no longer is `super::credits`'s to check.
    waits: bool,
    /// Whether its latest row says a worker runs it now.
    needs_worker: bool,
    /// The session its latest row names.
    session: Option<WorkerSessionId>,
    /// Since when it has needed a worker and its session was not live.
    missing_since_ms: Option<u64>,
    /// The last call to the model of its worker's turn, if it got no answer.
    failed_call: Option<FailedCall>,
    /// Whether its worker's turn ended in an error in this step, if it ended.
    turn_failed: Option<bool>,
    /// The fan-out that it is an agent of.
    parent: Option<JobId>,
    /// A lookup that nobody asked for.
    anticipated: bool,
    /// Of a fan-out, why each of its agents failed that did: the cause that it had to name, or none
    /// when it failed for something of its own.
    agents_failed: Vec<Option<&'static str>>,
}

impl OpenJob {
    /// The cause that its failure has to name, if any. A job fails for a call to the model when its
    /// worker's turn does and the CLI gave the last call up, and a fan-out when each of its agents
    /// that failed did for the same.
    fn cause(&self) -> Option<&'static str> {
        if let Some((first, others)) = self.agents_failed.split_first() {
            return first.filter(|cause| others.iter().all(|other| *other == Some(*cause)));
        }
        let given_up = self
            .failed_call
            .filter(|call| self.turn_failed == Some(true) && call.retry_in_ms.is_none());
        given_up.map(|call| job_cause(call.problem))
    }

    /// It names its cause, and nothing else that ends a job is told as a call that got no answer, but
    /// that a lookup which nobody asked for does not wait for the yes once credits have `paid`.
    fn names_its_cause(&self, error: &str, paid: bool) -> Result<(), String> {
        let (named, cause) = (cause_named(error), self.cause());
        if named == cause || (self.anticipated && paid && named.is_some_and(is_a_limit)) {
            return Ok(());
        }
        Err(format!("failed for {cause:?} and is told as \"{error}\""))
    }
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
    /// Takes a step's input: what a job's session tells of its calls to the model and of its turn.
    pub(crate) fn input(&mut self, input: &Input) {
        if let Input::Brain(BrainEvent::RateLimit(usage))
        | Input::Worker(_, WorkerEvent::RateLimit(usage)) = input
        {
            self.paid |= usage.on_credits.is_some();
        }
        let Input::Worker(session, event) = input else { return };
        let Some(job) = self.open.values_mut().find(|job| job.session == Some(*session)) else {
            return;
        };
        if let WorkerEvent::Service { failed } = event {
            job.failed_call = *failed;
            let wait = failed.and_then(|call| call.retry_in_ms).unwrap_or(0);
            job.end_by_ms = job.end_by_ms.saturating_add(u64::from(wait));
            let (parent, end_by_ms) = (job.parent, job.end_by_ms);
            self.agent_ends_by(parent, end_by_ms);
        } else if let WorkerEvent::TurnDone { is_error, .. } = event {
            job.turn_failed = Some(*is_error);
        }
    }

    /// An agent of the fan-out `parent`, if it is of one, has until `end_by_ms`. A fan-out ends with the
    /// last of its agents.
    fn agent_ends_by(&mut self, parent: Option<JobId>, end_by_ms: u64) {
        if let Some(parent) = parent.and_then(|parent| self.open.get_mut(&parent)) {
            parent.end_by_ms = parent.end_by_ms.max(end_by_ms);
        }
    }

    /// Checks the time that passed since the last step before this step's effects count, so
    /// an end or a recovery on the first step after a long quiet spell is still late.
    fn elapsed(&self, now_ms: u64) -> Result<(), Violation> {
        for (id, job) in &self.open {
            let waits = job.waits
                || self.open.values().any(|agent| agent.parent == Some(*id) && agent.waits);
            if now_ms > job.end_by_ms && !waits {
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

    /// A job waits until it costs nothing extra to go on, or the user says yes, and then has all of its
    /// time anew.
    fn waits(&mut self, now_ms: u64, event: &BusEvent) {
        if let BusEvent::JobBlocked { job, .. }
        | BusEvent::JobQueued { job, reason: QueueReason::Plan } = event
            && let Some(job) = self.open.get_mut(job)
        {
            job.waits = true;
        } else if let BusEvent::JobProgressed { job, .. } = event
            && let Some(job) = self.open.get_mut(job).filter(|job| job.waits)
        {
            job.waits = false;
            job.end_by_ms = now_ms.saturating_add(JOB_DEADLINE_MS + KILL_BOUND_MS);
            let (parent, end_by_ms) = (job.parent, job.end_by_ms);
            self.agent_ends_by(parent, end_by_ms);
        }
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

/// What the job `id` was asked for, by the row that `effects` saves of it.
fn spec_of(id: JobId, effects: &[Envelope<Effect>]) -> Option<&JobSpec> {
    effects.iter().find_map(|effect| {
        let Effect::Persist(Record::JobUpsert(row)) = &effect.body else { return None };
        (row.id == id).then_some(&row.spec)
    })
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
            let spec = spec_of(*job, effects);
            let parent = spec.and_then(|spec| spec.parent);
            let anticipated = spec.is_some_and(|spec| spec.anticipated);
            let open = OpenJob { end_by_ms, parent, anticipated, ..OpenJob::default() };
            watch.open.insert(*job, open);
            watch.agent_ends_by(parent, end_by_ms);
        } else if let Some((id, status)) = terminal(event)
            && ends.insert(id, status).is_some()
        {
            return Err(fail(format!("job {id} had two terminal events")));
        }
        watch.waits(now_ms, event);
        if let BusEvent::JobFailed { job: id, error } = event
            && let Some(job) = watch.open.get(id)
        {
            job.names_its_cause(error, watch.paid)
                .map_err(|why| fail(format!("job {id} {why}")))?;
            let (parent, cause) = (job.parent, job.cause());
            if let Some(parent) = parent.and_then(|parent| watch.open.get_mut(&parent)) {
                parent.agents_failed.push(cause);
            }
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
        // The turn that a steer interrupted has ended, and the next one has made no call yet.
        if job.turn_failed.take().is_some() {
            job.failed_call = None;
        }
        if job.needs_worker && !job.session.is_some_and(|session| live.contains(&session)) {
            job.missing_since_ms.get_or_insert(now_ms);
        } else {
            job.missing_since_ms = None;
        }
    }
    Ok(())
}
