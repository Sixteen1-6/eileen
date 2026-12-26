//! A question whose calls to the model get no answer though the brain runs (BUILD.md section 2.3,
//! "When the model gives no answer"): the plan's limit is used up, the vendor can't be reached, or
//! its servers fail. The brain's CLI tries again for minutes, and nobody wants to wait that long in
//! silence. So the HUD says what is wrong from the first call that fails, and the question ends
//! with the reason once it has waited long enough: [`PATIENCE_NS`] after the first call that failed
//! since one got through, or as soon as the next try would come only after that.
//!
//! The brain's process is not at fault, so it is told to stop and stays: the next question needs no
//! cold start. That one has at least [`AGAIN_NS`], enough to see whether it works again. But one
//! that takes the place of a question that still waited has only that one's time left, or a user
//! who keeps asking would never hear why.
//!
//! The bus hears of each problem once until a call gets through, in the words that she says. So
//! does talk that may not have been for her, or she would say it again with each piece of it.
//!
//! A call can also fail in the middle of an answer. When the model goes on from there, so does
//! she. When it gives all of the message anew ([`Message`]), what came of the first one is no part
//! of the answer.

use std::mem::discriminant;

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::Effect;
use eileen_contracts::harness::{BrainCmd, BrainSlot, FailedCall, ServiceProblem};
use eileen_contracts::ids::{MonoTime, TurnId, WallTime};

use super::{Addressee, Brain, Live, NO_ANSWER, ScreenPart, Why};
use crate::clauses::Cutter;
use crate::speech::Owner;
use crate::user_error::{self, Got};
use crate::{Core, Cx, TimerKind, clock, turn_ctx};

/// How long a question waits when no call gets through: long enough for the CLI to try five times.
const PATIENCE_NS: u64 = 10_000_000_000;
/// The least that it waits, however long no call got through before it: three tries.
const AGAIN_NS: u64 = 2_000_000_000;
/// How long after its last failed call an outage is forgotten: the next one to fail may have
/// another cause, such as a laptop's network that comes up a moment after the laptop.
const FORGET_NS: u64 = 60_000_000_000;
/// What she says before an answer that the model gives anew, when part of the first one was heard.
const START_AGAIN: &str = "Let me start again.";

/// The message of the model that an answer is in. A turn has one more after each tool call, and one
/// that a failed call broke off comes anew.
#[derive(Debug, Default)]
pub(super) struct Message {
    /// What the answer had before it, which stands when it comes anew.
    before: Cutter,
    /// How many clauses were held back before it.
    held: usize,
    /// How many bytes of it were said or put on the HUD's line, with one more for each clause.
    given: usize,
    /// The model called a tool, so the next text is of another message.
    over: bool,
    /// What came of it counts for nothing once the model gives more.
    broken: bool,
    /// She has to say that she starts again before its next words, since part of what came of it
    /// first was heard.
    again: bool,
}

impl Message {
    /// Whether it broke off, and nothing has come in its place.
    pub(super) const fn is_broken(&self) -> bool {
        self.broken
    }

    /// Its next `clauses`, after what she says before the first when it came anew.
    pub(super) fn led_in(&mut self, mut clauses: Vec<String>) -> Vec<String> {
        if self.again && !clauses.is_empty() {
            self.again = false;
            clauses.insert(0, START_AGAIN.to_owned());
        }
        clauses
    }

    /// She says or shows `clauses` of it.
    pub(super) fn gives(&mut self, clauses: &[String]) {
        let bytes = clauses.iter().map(|clause| clause.len() + 1);
        self.given = bytes.fold(self.given, usize::saturating_add);
    }
}

/// The calls to the model of the turn in flight, since the first that got no answer.
#[derive(Debug, Default)]
pub(super) struct Calls {
    /// The last call, if it got none.
    failed: Option<FailedCall>,
    /// When the question has waited long enough.
    until: Option<MonoTime>,
}

impl Calls {
    /// Those of a question that takes the place of `old`.
    pub(super) fn after(old: Option<&Live>) -> Self {
        Self { failed: None, until: old.and_then(|old| old.calls.until) }
    }
}

/// No call has got through since one failed.
#[derive(Debug)]
pub(super) struct Outage {
    /// When that one did.
    since: MonoTime,
    /// When the last one did. The first clock can stand still while the computer sleeps.
    last: (MonoTime, WallTime),
    /// The problems that the user was told of, the last of each kind.
    told: Vec<ServiceProblem>,
}

impl Outage {
    /// Whether its last failed call was too long ago to say anything of one that fails now.
    fn forgotten(&self, now: MonoTime, at: WallTime) -> bool {
        let (mono, wall) = self.last;
        let wall_us = u64::try_from(at.0.saturating_sub(wall.0)).unwrap_or(0);
        now.0.saturating_sub(mono.0).max(wall_us.saturating_mul(1_000)) > FORGET_NS
    }

    /// The user is told of `problem`, and whether that is news.
    fn tells(&mut self, problem: ServiceProblem) -> bool {
        let news = !self.told.contains(&problem);
        if news {
            self.told.retain(|told| discriminant(told) != discriminant(&problem));
            self.told.push(problem);
        }
        news
    }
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
        let Some(call) = failed else {
            self.brain_served(cx);
            return;
        };
        let Some(live) = self.brain.live.as_mut() else { return };
        let outage = &mut self.brain.outage;
        if outage.as_ref().is_some_and(|outage| outage.forgotten(cx.now, cx.at)) {
            *outage = None;
            live.calls.until = None;
        }
        let last = (cx.now, cx.at);
        let outage = outage.get_or_insert(Outage { since: cx.now, last, told: Vec::new() });
        outage.last = last;
        let least = cx.now.0.saturating_add(AGAIN_NS);
        let over = MonoTime(outage.since.0.saturating_add(PATIENCE_NS).max(least));
        let until = *live.calls.until.get_or_insert(over);
        live.calls.failed = Some(call);
        if call.starts_over {
            live.message.broken = true;
        }
        // Given up: the turn's end comes next.
        let Some(wait_ms) = call.retry_in_ms else { return };
        let next_try = cx.now.0.saturating_add(u64::from(wait_ms).saturating_mul(1_000_000));
        if next_try < until.0 {
            self.timers.set(cx, TimerKind::Patience, until);
        } else {
            self.brain_gives_up(cx, call.problem);
        }
    }

    /// A call to the model got through.
    pub(super) fn brain_served(&mut self, cx: &mut Cx<'_>) {
        if let Some(live) = self.brain.live.as_mut() {
            live.calls = Calls::default();
        }
        self.brain.outage = None;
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
        self.brain_done(cx, turn, Some(Why::Service(problem)));
    }

    /// Why the turn in flight failed, as far as its calls say it. Only one that was given up
    /// explains the end: one that would be tried again may have got through since.
    pub(super) fn why_failed(&self) -> Why {
        let last = self.brain.live.as_ref().and_then(|live| live.calls.failed);
        match last.filter(|call| call.retry_in_ms.is_none()) {
            Some(call) => Why::Service(call.problem),
            None => Why::Words(NO_ANSWER),
        }
    }

    /// The model called a tool in `turn`: its call got through, and it goes on in another message.
    pub(crate) fn brain_called(&mut self, cx: &mut Cx<'_>, turn: TurnId) {
        if self.brain.live.as_ref().is_none_or(|live| live.turn != turn) {
            return;
        }
        self.brain_served(cx);
        self.message_anew();
        if let Some(live) = self.brain.live.as_mut() {
            live.message.over = true;
        }
        // What stands of the screen part, if the last message was taken back.
        self.show_screen(cx, ScreenPart::Lines);
    }

    /// Text of an answer has come.
    pub(super) fn message_goes_on(&mut self, cx: &mut Cx<'_>) {
        self.brain_served(cx);
        if let Some(live) = self.brain.live.as_mut().filter(|live| live.message.over) {
            // Only now, since what was held back is given out as the tool call is accepted.
            let held =
                if let Addressee::Unsure { held } = &live.addressee { held.len() } else { 0 };
            let Message { broken, again, .. } = live.message;
            live.message = Message {
                before: live.cutter.unshown(),
                held,
                broken,
                again,
                ..Message::default()
            };
        }
        self.message_anew();
    }

    /// The model gives the message anew that a failed call broke off. Nothing is left of the first
    /// one to go on from: the new one takes its place on the HUD, and she says it from its start.
    fn message_anew(&mut self) {
        let live = self.brain.live.as_mut().filter(|live| live.message.broken);
        let Some(live) = live else { return };
        let (turn, owner) = (live.turn, Owner::turn(live.turn));
        let message = &mut live.message;
        message.broken = false;
        live.cutter = message.before.clone();
        if let Addressee::Unsure { held } = &mut live.addressee {
            held.truncate(message.held);
        }
        let given = std::mem::take(&mut message.given);
        let heard = given > 0 && !(live.on_hud && self.hud.take_back_last(owner, given));
        message.again |= heard;
        if live.on_hud {
            if !self.hud.has_line_of(owner) {
                // It is as if nothing had come of it, so she says the new one if she can by now.
                live.on_hud = false;
                live.speak = None;
            }
        }
        // A panel that the user closed stays closed, and was the answer all the same.
        if !self.hud.closed_reply_of(turn) {
            live.panel_at = None;
            self.hud.take_back_reply(turn);
        }
    }

    /// What she says of the question in flight as it ends for `problem`, after `got` came of its
    /// answer. The bus has it too when that problem is news. When it is none, nothing for a turn
    /// that nobody knows was for her.
    pub(super) fn no_answer(
        &mut self,
        cx: &mut Cx<'_>,
        problem: ServiceProblem,
        got: Got,
    ) -> Option<String> {
        let live = self.brain.live.as_ref()?;
        let (turn, unsure) = (live.turn, live.unsure());
        let news = self.brain.outage.as_mut().is_some_and(|outage| outage.tells(problem));
        if unsure && !news {
            return None;
        }
        let resets = match problem {
            // A time that is past would tell the user to ask again at once, in vain.
            ServiceProblem::LimitReached { resets_at, .. } => resets_at.filter(|at| *at > cx.at),
            ServiceProblem::Unreachable | ServiceProblem::Busy => None,
        };
        let resets = resets.map(|at| clock::spoken_end(at, cx.at, &self.config.local_time));
        let error = user_error::no_answer(problem, resets.as_deref(), got);
        let words = error.sentence.clone();
        if news {
            cx.emit(turn_ctx(turn), BusEvent::UserError(error));
        }
        Some(words)
    }
}
