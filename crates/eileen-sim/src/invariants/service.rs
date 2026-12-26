//! Calls to the model that get no answer (BUILD.md section 2.3). For a question (invariant 19,
//! [`super::questions`]): how long it may go on, and which words tell the user of it. For a job
//! (invariant 4, [`super::jobs`]): which cause its failure names.

use eileen_contracts::harness::{FailedCall, ServiceProblem};

/// The longest that a question waits for a call that gets through, from the first that failed since
/// one did, ms.
const PATIENCE_MS: u64 = 10_000;
/// What a question has at least, from its own first call that failed, ms.
const LEAST_MS: u64 = 2_000;
/// The model may be reached again this long after the last call that failed, ms.
const FORGET_MS: u64 = 60_000;

/// No call to the model has got through since one failed, whichever question they were for.
#[derive(Debug, Clone, Copy)]
pub(super) struct Outage {
    since_ms: u64,
    last_ms: u64,
    /// The problem of each kind that she named last.
    told: [Option<ServiceProblem>; 3],
}

impl Outage {
    /// The outage after one more call that failed at `now_ms`.
    pub(super) fn after(before: Option<Self>, now_ms: u64) -> Self {
        let before = before.filter(|old| now_ms <= old.last_ms.saturating_add(FORGET_MS));
        before.map_or(Self { since_ms: now_ms, last_ms: now_ms, told: [None; 3] }, |old| Self {
            last_ms: now_ms,
            ..old
        })
    }

    /// She names `problem`.
    pub(super) const fn tells(&mut self, problem: ServiceProblem) {
        let [limit, unreachable, busy] = &mut self.told;
        let told = match problem {
            ServiceProblem::LimitReached { .. } => limit,
            ServiceProblem::Unreachable => unreachable,
            ServiceProblem::Busy => busy,
        };
        *told = Some(problem);
    }

    /// Whether she named `problem` already, so that only who asks hears it again.
    pub(super) fn is_known(&self, problem: ServiceProblem) -> bool {
        self.told.contains(&Some(problem))
    }
}

/// The calls of a question, while none gets an answer.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Calls {
    /// The last one that failed. A question that took another's place has none yet.
    failed: Option<Failed>,
    /// When the question has waited long enough.
    until_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
struct Failed {
    problem: ServiceProblem,
    /// When the first of the question failed since one got through.
    first_ms: u64,
    /// When the next try comes; none once the CLI gave up.
    next_ms: Option<u64>,
}

impl Calls {
    /// Those of a question that takes the place of the one with these: asking again does not put
    /// the reason off.
    pub(super) const fn replaced(self) -> Self {
        Self { failed: None, until_ms: self.until_ms }
    }

    /// One more of them `failed` at `now_ms`, in `outage`.
    pub(super) fn fail(&mut self, failed: FailedCall, now_ms: u64, outage: &Outage) {
        // The time that was left was another outage's.
        if outage.since_ms == now_ms {
            self.until_ms = None;
        }
        let patience = outage.since_ms.saturating_add(PATIENCE_MS);
        let until = patience.max(now_ms.saturating_add(LEAST_MS));
        self.until_ms.get_or_insert(until);
        let next_ms = failed.retry_in_ms.map(|wait| now_ms.saturating_add(u64::from(wait)));
        let first_ms = self.failed.map_or(now_ms, |failed| failed.first_ms);
        self.failed = Some(Failed { problem: failed.problem, first_ms, next_ms });
    }

    /// Why the last one failed.
    pub(super) fn problem(&self) -> Option<ServiceProblem> {
        self.failed.map(|failed| failed.problem)
    }

    /// Whether the CLI tries again.
    pub(super) fn go_on(&self) -> bool {
        self.failed.is_some_and(|failed| failed.next_ms.is_some())
    }

    /// Whether the CLI gave up.
    pub(super) fn are_given_up(&self) -> bool {
        self.failed.is_some_and(|failed| failed.next_ms.is_none())
    }

    /// Whether the question has waited long enough at `now_ms`: its time is over, or no try comes
    /// before that.
    pub(super) fn are_over(&self, now_ms: u64) -> bool {
        let (Some(failed), Some(until)) = (self.failed, self.until_ms) else { return false };
        now_ms >= until || failed.next_ms.is_none_or(|next| next >= until)
    }

    /// Whether they are past its time at `now_ms`, which cannot end it before one of them has failed.
    pub(super) fn are_late(&self, now_ms: u64) -> bool {
        let until = self.failed.zip(self.until_ms);
        let until = until.map(|(failed, until)| until.max(failed.first_ms));
        until.is_some_and(|until| now_ms > until)
    }

    /// Whether it still waits though that is over at `now_ms`, or waits for a try that comes only
    /// after its time.
    pub(super) fn last_too_long(&self, now_ms: u64) -> bool {
        self.are_late(now_ms) || (self.go_on() && self.are_over(now_ms))
    }
}

/// How she names the cause.
pub(super) const fn cause(problem: ServiceProblem) -> &'static str {
    match problem {
        ServiceProblem::LimitReached { model_only: false, .. } => "Your Claude plan's limit is",
        ServiceProblem::LimitReached { model_only: true, .. } => {
            "Your Claude plan's limit for the model I use is"
        }
        ServiceProblem::Unreachable => "I can't reach Claude",
        ServiceProblem::Busy => "Claude is having trouble right now",
    }
}

/// What the HUD's line says while the calls are tried again.
pub(super) const fn trying(problem: ServiceProblem) -> &'static str {
    match problem {
        ServiceProblem::LimitReached { .. } => "Your Claude plan's limit is used up, trying again",
        ServiceProblem::Unreachable => "Can't reach Claude, trying again",
        ServiceProblem::Busy => "Claude is having trouble, trying again",
    }
}

/// How the failure of a job names a call that was given up for `problem`.
pub(crate) const fn job_cause(problem: ServiceProblem) -> &'static str {
    match problem {
        ServiceProblem::LimitReached { model_only: false, .. } => "your Claude plan's limit",
        ServiceProblem::LimitReached { model_only: true, .. } => {
            "your Claude plan's limit for its model"
        }
        ServiceProblem::Unreachable => "Claude could not be reached",
        ServiceProblem::Busy => "Claude was having trouble",
    }
}

/// Whether `cause` is that a limit of the plan is used up.
pub(super) fn is_a_limit(cause: &str) -> bool {
    [true, false].into_iter().any(|model_only| {
        cause == job_cause(ServiceProblem::LimitReached { model_only, resets_at: None })
    })
}

/// The cause of that kind which `error` names, if any.
pub(super) fn cause_named(error: &str) -> Option<&'static str> {
    let limit = |model_only| ServiceProblem::LimitReached { model_only, resets_at: None };
    // The words for the model's limit begin with those for the plan's.
    let problems = [limit(true), limit(false), ServiceProblem::Unreachable, ServiceProblem::Busy];
    problems.map(job_cause).into_iter().find(|cause| error.contains(cause))
}
