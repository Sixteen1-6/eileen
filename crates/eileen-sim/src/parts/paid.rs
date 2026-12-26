//! Paid usage credits that go on in the place of a used-up limit of the plan (the fault
//! [`crate::faults::BRAIN_PAID`] or, in a job, [`crate::faults::WORKER_PAID`]), told as the harness
//! tells them (BUILD.md section 3.3.8): with the answer that they pay for, which is the first that
//! anybody hears of it.

use eileen_contracts::core_io::Input;
use eileen_contracts::harness::{BrainEvent, WorkerEvent};
use eileen_contracts::ids::{WallTime, WorkerSessionId};
use eileen_contracts::jobs::{PaidCredits, PlanUsage};

/// When the limit resets, from the question whose answer tells of it, us: after the run, or while
/// it goes on, which is when she goes on by herself.
const LATER_US: i64 = 90 * 60 * 1_000_000;
const SOON_US: i64 = 20 * 1_000_000;

/// How many kinds a run draws from.
pub(crate) const KINDS: u64 = 4;

/// The kind `n` of paid credits, told at `now`.
pub(crate) const fn kind(n: u64, now: WallTime) -> PaidCredits {
    let (model_only, after) = match n {
        0 => (false, Some(LATER_US)),
        1 => (false, Some(SOON_US)),
        2 => (false, None),
        _ => (true, Some(LATER_US)),
    };
    let resets_at = match after {
        Some(us) => Some(WallTime(now.0.saturating_add(us))),
        None => None,
    };
    PaidCredits { model_only, resets_at }
}

/// How much of the plan is used once `paid` go on.
const fn usage(paid: PaidCredits) -> PlanUsage {
    PlanUsage {
        five_hour_pct: Some(100),
        seven_day_pct: None,
        resets_at: paid.resets_at,
        on_credits: Some(paid),
    }
}

/// What the brain tells of its plan once `paid` go on.
pub(super) const fn told(paid: PaidCredits) -> Input {
    Input::Brain(BrainEvent::RateLimit(usage(paid)))
}

/// What a worker session tells of it.
pub(super) const fn told_in(session: WorkerSessionId, paid: PaidCredits) -> Input {
    Input::Worker(session, WorkerEvent::RateLimit(usage(paid)))
}
