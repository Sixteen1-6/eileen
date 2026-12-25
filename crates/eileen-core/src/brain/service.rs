//! A question whose calls to the model get no answer though the brain runs (BUILD.md section 2.3,
//! "When the model gives no answer"): the plan's limit is used up, the vendor can't be reached, or
//! its servers fail. The brain's CLI tries again for minutes, and nobody wants to wait that long in
//! silence. So the HUD says what is wrong from the first call that fails, and the question ends
//! with the reason once it has waited long enough: [`PATIENCE_NS`] after that call, or as soon as
//! the next try would come only after that.
//!
//! The brain's process is not at fault, so it is told to stop and stays: the next question needs no
//! cold start. That one waits only [`AGAIN_NS`] if its calls fail too, since the user knows by then
//! and wants to hear whether it works again.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::Effect;
use eileen_contracts::harness::{BrainCmd, BrainSlot, FailedCall, ServiceProblem};
use eileen_contracts::ids::MonoTime;

use super::{Brain, NO_ANSWER, Why};
use crate::user_error::{self, NoAnswer};
use crate::{Core, Cx, TimerKind, clock, turn_ctx};

/// How long a question waits for a call to get through, from its first that failed: long enough
/// for the CLI to try five times.
const PATIENCE_NS: u64 = 10_000_000_000;
/// The same when the question before it ended for such a reason: three tries.
const AGAIN_NS: u64 = 2_000_000_000;

/// The calls to the model of the turn in flight, since the first that got no answer.
#[derive(Debug, Default)]
pub(super) struct Calls {
    /// The last call, if it got none.
    failed: Option<FailedCall>,
    /// When the question has waited long enough.
    until: Option<MonoTime>,
}

impl Brain {
    /// What the HUD says while the brain tries again to reach the model for the turn in flight,
    /// unless its answer was stopped.
    pub(crate) fn trying_again(&self) -> Option<&'static str> {
        let live = self.live.as_ref().filter(|live| !live.silenced)?;
        let call = live.calls.failed.filter(|call| call.retry_in_ms.is_some())?;
        Some(user_error::trying_again(call.problem))
    }
}

impl Core {
    /// The turn's last call to the model got no answer, or one got through.
    pub(super) fn brain_service(&mut self, cx: &mut Cx<'_>, failed: Option<FailedCall>) {
        let Some(live) = self.brain.live.as_mut() else { return };
        live.calls.failed = failed;
        let Some(FailedCall { problem, retry_in_ms }) = failed else {
            self.brain_served(cx);
            return;
        };
        // Given up: the turn's end comes next.
        let Some(wait_ms) = retry_in_ms else { return };
        let patience = if self.brain.failing.is_some() { AGAIN_NS } else { PATIENCE_NS };
        let over = MonoTime(cx.now.0.saturating_add(patience));
        let until = *live.calls.until.get_or_insert(over);
        let next_try = cx.now.0.saturating_add(u64::from(wait_ms).saturating_mul(1_000_000));
        if next_try < until.0 {
            self.timers.set(cx, TimerKind::Patience, until);
        } else {
            self.brain_gives_up(cx, problem);
        }
    }

    /// A call to the model got through.
    pub(super) fn brain_served(&mut self, cx: &mut Cx<'_>) {
        if let Some(live) = self.brain.live.as_mut() {
            live.calls = Calls::default();
        }
        self.brain.failing = None;
        self.timers.cancel(cx, TimerKind::Patience);
    }

    /// The question in flight has waited long enough for a call to get through.
    pub(crate) fn brain_patience_over(&mut self, cx: &mut Cx<'_>) {
        if let Some(call) = self.brain.live.as_ref().and_then(|live| live.calls.failed) {
            self.brain_gives_up(cx, call.problem);
        }
    }

    /// Ends the question in flight for `problem`, though the brain would still try.
    fn brain_gives_up(&mut self, cx: &mut Cx<'_>, problem: ServiceProblem) {
        let Some(turn) = self.brain.live.as_ref().map(|live| live.turn) else { return };
        let interrupt = BrainCmd::Interrupt { slot: BrainSlot::Primary };
        cx.push(turn_ctx(turn), Effect::Brain(interrupt));
        let why = self.no_answer(cx, problem);
        self.brain_done(cx, turn, Some(why));
    }

    /// Why the turn in flight failed, as far as its calls say it. Only one that was given up
    /// explains the end: one that would be tried again may have got through since.
    pub(super) fn why_failed(&mut self, cx: &mut Cx<'_>) -> Why {
        let last = self.brain.live.as_ref().and_then(|live| live.calls.failed);
        match last.filter(|call| call.retry_in_ms.is_none()) {
            Some(call) => self.no_answer(cx, call.problem),
            None => NO_ANSWER.into(),
        }
    }

    /// What she says of a question that ends for `problem`. The bus has it too, once until a call
    /// gets through or the problem is another one.
    fn no_answer(&mut self, cx: &mut Cx<'_>, problem: ServiceProblem) -> Why {
        let resets = match problem {
            // A time that is past would tell the user to ask again at once, in vain.
            ServiceProblem::LimitReached { resets_at, .. } => resets_at.filter(|at| *at > cx.at),
            ServiceProblem::Unreachable | ServiceProblem::Busy => None,
        };
        let resets = resets.map(|at| clock::spoken_end(at, cx.at, &self.config.local_time));
        let NoAnswer { error, broke_off } = user_error::no_answer(problem, resets.as_deref());
        let why = Why { none: error.sentence.clone(), part: Some(broke_off) };
        if self.brain.failing.replace(problem) != Some(problem) {
            let turn = self.brain.live.as_ref().map(|live| live.turn);
            cx.emit(turn.map(turn_ctx).unwrap_or_default(), BusEvent::UserError(error));
        }
        why
    }
}
