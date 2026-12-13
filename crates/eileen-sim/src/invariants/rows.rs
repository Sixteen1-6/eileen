//! Invariants 5 and 12 over the job rows the core saves and the IDs it mints, across the
//! world's core restarts.

use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{Effect, Record};
use eileen_contracts::harness::WorkerCmd;
use eileen_contracts::ids::{Envelope, JobId, SpeakId, WorkerSessionId};
use eileen_contracts::jobs::JobStatus;
use eileen_contracts::speech::SpeechCmd;
use eileen_core::lifecycle;

use super::Violation;

/// The name of invariant 5's function.
const GRAPH: &str = "job_states_follow_the_graph";
/// The name of invariant 12's function.
const RESTARTS: &str = "restarts_interrupt_jobs_and_repeat_no_id";

/// The IDs a core's effects show it minting: a job when it is accepted, a worker session when
/// it is started, an utterance when it is spoken and a timer when it is set. A turn the core
/// mints for typed text and a call ID it fills in are not told apart from the IDs that reach
/// it, so they are not counted.
#[derive(Debug, Clone, Default)]
struct Minted {
    jobs: BTreeSet<JobId>,
    sessions: BTreeSet<WorkerSessionId>,
    utterances: BTreeSet<SpeakId>,
    timers: BTreeSet<u64>,
}

impl Minted {
    fn extend(&mut self, other: Self) {
        self.jobs.extend(other.jobs);
        self.sessions.extend(other.sessions);
        self.utterances.extend(other.utterances);
        self.timers.extend(other.timers);
    }
}

/// What invariants 5 and 12 keep between steps.
#[derive(Debug, Clone, Default)]
pub(crate) struct RowWatch {
    /// Each job's state as its latest saved row has it.
    states: BTreeMap<JobId, JobStatus>,
    /// The IDs the cores before the running one minted.
    earlier: Minted,
    /// The IDs the running core has minted.
    current: Minted,
    /// From a restart to the new core's first step: the jobs whose latest row was
    /// unfinished, which that step must interrupt.
    unfinished: Option<BTreeSet<JobId>>,
}

impl RowWatch {
    /// The core restarts: its first step must interrupt every job saved unfinished, and no
    /// ID it mints may be one an earlier core minted. A second restart before that step
    /// keeps the same jobs to interrupt, since the core between took no step.
    pub(crate) fn restart(&mut self) {
        let unfinished = self.states.iter().filter(|(_, status)| !status.is_terminal());
        let mut jobs: BTreeSet<JobId> = unfinished.map(|(id, _)| *id).collect();
        jobs.extend(self.unfinished.take().unwrap_or_default());
        self.unfinished = Some(jobs);
        let current = std::mem::take(&mut self.current);
        self.earlier.extend(current);
    }

    /// Takes an ID the effect mints. A job or session is minted once in the whole run; an
    /// utterance, which one core streams in several commands, and a timer, which the contract
    /// lets one core set again, only by one core.
    fn mint(&mut self, effect: &Effect) -> Result<(), Violation> {
        let repeated = if let Effect::Emit(BusEvent::JobAccepted { job, .. }) = effect {
            let again = self.earlier.jobs.contains(job) || !self.current.jobs.insert(*job);
            again.then(|| format!("job {job}"))
        } else if let Effect::Worker(session, WorkerCmd::Start(_)) = effect {
            let again =
                self.earlier.sessions.contains(session) || !self.current.sessions.insert(*session);
            again.then(|| format!("worker session {session}"))
        } else if let Effect::Speech(SpeechCmd::Speak { speak, .. }) = effect {
            self.current.utterances.insert(*speak);
            self.earlier.utterances.contains(speak).then(|| format!("utterance {speak}"))
        } else if let Effect::SetTimer { id, .. } = effect {
            self.current.timers.insert(id.0);
            self.earlier.timers.contains(&id.0).then(|| format!("timer {}", id.0))
        } else {
            None
        };
        match repeated {
            Some(what) => Err(Violation::new(12, RESTARTS, format!("{what} was minted again"))),
            None => Ok(()),
        }
    }
}

/// Invariant 5 over one step's effects: a job is first saved `queued`, and each later row
/// keeps its state or takes one edge of the job graph (`eileen_core::lifecycle::legal`), in
/// the order the step saved them.
pub(crate) fn job_states_follow_the_graph(
    watch: &mut RowWatch,
    effects: &[Envelope<Effect>],
) -> Result<(), Violation> {
    for effect in effects {
        let Effect::Persist(Record::JobUpsert(row)) = &effect.body else { continue };
        let (id, to) = (row.id, row.status);
        let broken = match watch.states.insert(id, to) {
            None if to != JobStatus::Queued => Some(format!("job {id} first saved as {to:?}")),
            Some(from) if from != to && !lifecycle::legal(from, to) => {
                Some(format!("job {id} saved as {to:?} after {from:?}"))
            }
            None | Some(_) => None,
        };
        if let Some(detail) = broken {
            return Err(Violation::new(5, GRAPH, detail));
        }
    }
    Ok(())
}

/// Invariant 12 over one step's effects: the first step after a restart interrupts every job
/// saved unfinished before it, each with its event and a saved `interrupted` row; no other
/// step interrupts a job, nor that step a job that had ended; and no ID a core mints repeats
/// one an earlier core minted. Run it before [`job_states_follow_the_graph`] records the
/// step's rows, though it reads only the step.
pub(crate) fn restarts_interrupt_jobs_and_repeat_no_id(
    watch: &mut RowWatch,
    effects: &[Envelope<Effect>],
) -> Result<(), Violation> {
    let fail = |detail: String| Err(Violation::new(12, RESTARTS, detail));
    let unfinished = watch.unfinished.take();
    let mut events = BTreeSet::new();
    let mut rows = BTreeSet::new();
    // A job left running says more than an ID repeated in the same step, so it is told first.
    let mut minted = Ok(());
    for effect in effects {
        minted = minted.and_then(|()| watch.mint(&effect.body));
        if let Effect::Emit(BusEvent::JobInterrupted { job }) = &effect.body {
            events.insert(*job);
        } else if let Effect::Persist(Record::JobUpsert(row)) = &effect.body
            && row.status == JobStatus::Interrupted
        {
            rows.insert(row.id);
        }
    }
    let Some(unfinished) = unfinished else {
        return match events.first() {
            Some(job) => fail(format!("job {job} was interrupted with no restart")),
            None => minted,
        };
    };
    for job in &unfinished {
        let missing = match (events.contains(job), rows.contains(job)) {
            (true, true) => continue,
            (false, true) => "its `JobInterrupted`",
            (true, false) => "its interrupted row",
            (false, false) => "its `JobInterrupted` or its interrupted row",
        };
        return fail(format!(
            "job {job} was unfinished at the restart, and the first step after it gave not \
             {missing}"
        ));
    }
    match events.difference(&unfinished).next() {
        Some(job) => fail(format!("job {job} was interrupted, but it was not unfinished")),
        None => minted,
    }
}
