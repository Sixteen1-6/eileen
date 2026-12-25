//! A question whose calls to the model get no answer, for invariant 19 ([`super::questions`]): how
//! long it may go on (BUILD.md section 2.3), and which words tell the user why it ended.

use eileen_contracts::harness::{FailedCall, ServiceProblem};

/// The longest a question waits for a call that gets through, from its first that failed, ms, and
/// the same when the question before it ended for such a reason and none got through since.
const PATIENCE_MS: u64 = 10_000;
const AGAIN_MS: u64 = 2_000;

/// The calls of a question, from the first that got no answer until one does.
#[derive(Debug, Clone, Copy)]
pub(super) struct Outage {
    problem: ServiceProblem,
    /// When the question has waited long enough.
    until_ms: u64,
    /// When the next try comes; none once the CLI gave up.
    next_ms: Option<u64>,
}

impl Outage {
    /// The outage after one more call that `failed` at `now_ms`. `again` when the question before
    /// ended for one.
    pub(super) fn after(
        before: Option<Self>,
        failed: FailedCall,
        now_ms: u64,
        again: bool,
    ) -> Self {
        let FailedCall { problem, retry_in_ms } = failed;
        let patience = if again { AGAIN_MS } else { PATIENCE_MS };
        let over_ms = now_ms.saturating_add(patience);
        let until_ms = before.map_or(over_ms, |outage| outage.until_ms);
        let next_ms = retry_in_ms.map(|wait| now_ms.saturating_add(u64::from(wait)));
        Self { problem, until_ms, next_ms }
    }

    /// Whether the CLI tries again.
    pub(super) const fn goes_on(&self) -> bool {
        self.next_ms.is_some()
    }

    /// Whether the question has waited long enough at `now_ms`: its time is over, or no try comes
    /// before that.
    pub(super) fn is_over(&self, now_ms: u64) -> bool {
        now_ms >= self.until_ms || self.next_ms.is_none_or(|next| next >= self.until_ms)
    }

    /// Whether it goes on for too long: past its time, or for a try that comes only after that.
    pub(super) fn lasts_too_long(&self, now_ms: u64) -> bool {
        now_ms > self.until_ms || self.next_ms.is_some_and(|next| next >= self.until_ms)
    }

    /// How she names the cause.
    pub(super) const fn cause(&self) -> &'static str {
        match self.problem {
            ServiceProblem::LimitReached { .. } => "Your Claude plan's limit",
            ServiceProblem::Unreachable => "I can't reach Claude",
            ServiceProblem::Busy => "Claude is having trouble right now",
        }
    }
}
