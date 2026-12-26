//! The question that waits for the user's yes to paid credits (BUILD.md section 2.3, "When answers
//! begin to cost extra"): held back where it would go to the brain, and sent with that yes, or once
//! the limit has reset. Only the newest one waits, whole, with the authority that it came with. Talk
//! that may not be for Eileen is greyed instead, words from a call are never kept, and neither a yes
//! or a no that did not count nor what a program asks takes the place of the user's question.

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::ids::TurnId;
use eileen_contracts::jobs::TurnAuthority;

use super::service::Calls;
use super::{Brain, Live, Transcript};
use crate::addressee::strip_name;
use crate::credits::only_reacts;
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
}

impl Core {
    /// Takes the question that waits, if it is one that `fits`.
    pub(super) fn take_waiting(
        &mut self,
        fits: impl FnOnce(&mut Box<Live>) -> bool,
    ) -> Option<Live> {
        let waited = self.brain.waiting.take_if(fits)?;
        self.spans.turn_waits(waited.turn, false);
        self.close_routed(waited.turn);
        Some(*waited)
    }

    /// Nobody wants the question that waits answered any more, or not at that price.
    pub(crate) fn forget_waiting(&mut self) {
        drop(self.take_waiting(|_| true));
    }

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
                (false, only_reacts(&said))
            }
        };
        let of_a_program = next.authority == TurnAuthority::Ambient;
        let users_waits = self.brain.waiting_authority() == Some(TurnAuthority::Addressed);
        // She does not talk over the answer that she listens for because of a program.
        let quietly = call || (of_a_program && self.credits.listens(cx.now));
        let gives_way = of_a_program && users_waits;
        let waits = !(call || answer || gives_way);
        if waits {
            self.forget_waiting();
            self.spans.turn_waits(turn, true);
            self.brain.waiting = Some(Box::new(next));
        }
        self.why_it_waits(cx, turn, quietly, answer);
        if waits {
            self.renew_question(cx);
        }
    }

    /// Sends the question that waited, as `turn`: the one in which the user said yes.
    pub(crate) fn send_waiting(&mut self, cx: &mut Cx<'_>, turn: TurnId) {
        let Some(next) = self.take_waiting(|_| true) else { return };
        self.send_late(cx, Live { turn, ..next });
    }

    /// The question that waited no longer has to, since the limit has reset.
    pub(crate) fn send_after_reset(&mut self, cx: &mut Cx<'_>) {
        if self.brain_waits() {
            return;
        }
        let Some(next) = self.brain.waiting.take().map(|next| *next) else { return };
        let turn = next.turn;
        let reason = "credits_reset".to_owned();
        cx.emit(turn_ctx(turn), BusEvent::TurnRouted { route: TurnRoute::Brain, reason });
        self.spans.router(turn, "brain", "the limit has reset");
        self.send_late(cx, next);
        self.spans.turn_waits(turn, false);
        self.close_routed(turn);
    }

    fn send_late(&mut self, cx: &mut Cx<'_>, next: Live) {
        let answers_at_start = self.hud.answers();
        let news_at_start = self.news_on_the_hud();
        self.hud.clear();
        let next = Live { calls: Calls::default(), answers_at_start, news_at_start, ..next };
        self.send(cx, next, false);
    }
}
