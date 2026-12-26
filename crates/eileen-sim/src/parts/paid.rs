//! Paid usage credits that go on in the place of a used-up limit of the plan (the fault
//! [`crate::faults::BRAIN_PAID`]), told as the harness tells them (BUILD.md section 3.3.8): with the
//! answer that they pay for, which is the first that anybody hears of it.

use eileen_contracts::core_io::Input;
use eileen_contracts::harness::BrainEvent;
use eileen_contracts::ids::WallTime;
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

/// What the brain tells of its plan once `paid` go on.
pub(super) const fn told(paid: PaidCredits) -> Input {
    Input::Brain(BrainEvent::RateLimit(PlanUsage {
        five_hour_pct: Some(100),
        seven_day_pct: None,
        resets_at: paid.resets_at,
        on_credits: Some(paid),
    }))
}
