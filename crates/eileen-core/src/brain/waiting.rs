//! The question that waits for the user's yes to paid credits (BUILD.md section 2.3, "When answers
//! begin to cost extra"): held back where it would go to the brain, and sent with that yes. Only the
//! newest one waits, whole, with the authority that it came with. Talk that may not be for Eileen
//! is greyed instead, words from a call are never kept, and a yes or a no that did not count takes
//! no question's place.

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::ids::TurnId;
use eileen_contracts::jobs::TurnAuthority;

use super::service::Calls;
use super::{Brain, Live, Transcript};
use crate::addressee::strip_name;
use crate::credits::yes_or_no;
use crate::{Core, Cx, turn_ctx};

/// Why a question that is for the brain does not go there.
pub(crate) const PAID: &str = "paid_credits";

impl Brain {
    /// Whether a turn is in flight.
    pub(crate) const fn is_asked(&self) -> bool {
        self.live.is_some()
    }

    /// The authority of the question that waits.
    pub(crate) fn waiting_authority(&self) -> Option<TurnAuthority> {
        self.waiting.as_ref().map(|waiting| waiting.authority)
    }

    /// Nobody wants the question that waits answered any more, or not at that price.
    pub(crate) fn forget_waiting(&mut self) {
        self.waiting = None;
    }
}

impl Core {
    /// `next` was on its way to the brain when the news came that its answer costs extra.
    pub(super) fn hold_late(&mut self, cx: &mut Cx<'_>, next: Live) {
        let route = if next.unsure() { TurnRoute::Ignored } else { TurnRoute::Clarify };
        cx.emit(turn_ctx(next.turn), BusEvent::TurnRouted { route, reason: PAID.to_owned() });
        self.turns.thought(next.turn);
        self.hold(cx, next);
    }

    /// `next` waits for the user's yes, and she says why.
    pub(super) fn hold(&mut self, cx: &mut Cx<'_>, mut next: Live) {
        let turn = next.turn;
        if next.unsure() {
            let words = next.take_words();
            self.grey_words(cx, turn, words);
            return;
        }
        let (call, answer) = match &next.transcript {
            Transcript::DuringCall { .. } => (true, false),
            Transcript::Words(words) => {
                let said = strip_name(words, &self.names(), false).rest;
                (false, yes_or_no(&said).is_some())
            }
        };
        if !call && !answer {
            self.brain.waiting = Some(Box::new(next));
        }
        self.why_it_waits(cx, turn, call, answer);
    }

    /// Sends the question that waited, as `turn`: the one in which the user said yes.
    pub(crate) fn send_waiting(&mut self, cx: &mut Cx<'_>, turn: TurnId) {
        let Some(mut next) = self.brain.waiting.take() else { return };
        next.turn = turn;
        next.calls = Calls::default();
        next.answers_at_start = self.hud.answers();
        self.hud.clear();
        self.send(cx, *next);
    }
}
