//! The part of invariant 19 about paid usage credits (BUILD.md sections 2.3 and 4.7): once a
//! limit of the plan is used up and credits pay for answers in its place, no question is sent before
//! the user's yes, and whoever asks one is asked in turn.
//!
//! - The user is asked once for each limit that runs out, as soon as no question waits for its
//!   answer. A question that comes meanwhile is held back, and in the step that takes it, or once the
//!   device reported where Eileen's own speech stopped, she says why and asks: aloud or on the HUD.
//! - Her question is on the HUD from then on until it is answered or over, and never without a
//!   limit that holds.
//! - A yes is the user's: a press of the key, a click that no program made up, or a yes aloud that
//!   began after she had asked and within [`ANSWER_MS`]. It holds until the limit resets.
//! - Nothing is held back without a limit.
//!
//! A core that restarts knows the limit that it heard of last and not the user's yes, so it asks
//! once more, when a question comes.

use eileen_contracts::bus::{ApprovalSource, BusEvent, SpeakCause, TurnRoute};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, UserInput};
use eileen_contracts::harness::{BrainCmd, BrainEvent};
use eileen_contracts::hud::{HudInput, HudState};
use eileen_contracts::ids::{ApprovalId, Envelope, SpeakId, TurnId, WallTime};
use eileen_contracts::jobs::PaidCredits;
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};

use super::Violation;

/// The end of her question can still be in the room for so long, ms.
const ECHO_MS: u64 = 300;
/// How long after that an answer aloud can begin, ms: `approvals.voice_window_s`.
const ANSWER_MS: u64 = 20_000;
/// The longest that she waits to ask, ms: until the device reports where she stopped.
const ASKS_WITHIN_MS: u64 = 100;
/// How long a limit counts whose reset nobody knows, us.
const UNKNOWN_US: i64 = 5 * 60 * 60 * 1_000_000;
/// Two resets that are no further apart are of one limit, us.
const SAME_RESET_US: i64 = 10 * 60 * 1_000_000;

/// How each of her questions about it begins.
const ASKS: &str = "Shall I go on with";
/// The words of a yes that a run has.
const YES: &[&str] = &["eileen", "yes", "yeah", "go", "on", "ahead"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Limit {
    model_only: bool,
    resets_at: Option<WallTime>,
    until: WallTime,
    allowed: bool,
    asked: bool,
}

/// What the step under way did.
#[derive(Debug, Default)]
struct Step {
    /// A question was held back, or an answer that did not count was.
    held: bool,
    wrong: Option<String>,
}

/// What the check keeps between steps.
#[derive(Debug, Default)]
pub(crate) struct CreditsWatch {
    limits: Vec<Limit>,
    /// What was heard last, which a snapshot has.
    last: Option<PaidCredits>,
    /// Questions that the core still waits for: one on its way, and one that was sent.
    routed: Option<TurnId>,
    sent: Option<TurnId>,
    /// The question that she has open.
    open: Option<ApprovalId>,
    /// She asks aloud, and when she had asked.
    asking: Option<SpeakId>,
    asked_ms: Option<u64>,
    /// She is still to say why the turn is held back that came then.
    owes: Option<(TurnId, u64)>,
    /// The turn being heard, and when it began unless that is unknown.
    began: Option<(TurnId, Option<u64>)>,
    in_call: bool,
    input: Option<Input>,
    /// What the HUD shows.
    hud: Option<HudState>,
    step: Step,
}

impl CreditsWatch {
    const N: u8 = 19;
    /// Its name in [`super::CHECKED`].
    pub(crate) const NAME: &'static str = "paid_credits_wait_for_a_yes";

    /// The core restarted, from a snapshot that has the plan as it was last heard of.
    pub(crate) fn core_restarted(&mut self, at: WallTime) {
        let (in_call, last) = (self.in_call, self.last);
        let limits = last.map(|paid| Limit { asked: true, ..limit(paid, at) });
        *self = Self { limits: limits.into_iter().collect(), last, in_call, ..Self::default() };
    }

    /// Follows an input at `now_ms`, which is `at`, before the core steps on it.
    pub(crate) fn input(&mut self, now_ms: u64, at: WallTime, input: &Input) {
        self.step = Step::default();
        self.limits.retain(|limit| limit.until > at);
        match input {
            Input::Brain(BrainEvent::RateLimit(usage)) => {
                self.last = usage.on_credits;
                if let Some(paid) = usage.on_credits {
                    self.goes_on(paid, at);
                }
            }
            Input::Brain(BrainEvent::TurnDone { turn, .. }) => {
                self.sent.take_if(|sent| sent == turn);
            }
            Input::Brain(BrainEvent::Exited { .. }) => self.sent = None,
            Input::Activity(ActivityEvent::MicInUseElsewhere(on)) => self.in_call = *on,
            Input::Voice(VoiceEvent::SpeechStarted { turn, replayed, .. })
                if self.began.is_none_or(|(open, _)| open != *turn) =>
            {
                self.began = Some((*turn, (!replayed).then_some(now_ms)));
            }
            _ => {}
        }
        self.input = Some(input.clone());
    }

    /// `paid` go on: news, or a limit that is known.
    fn goes_on(&mut self, paid: PaidCredits, at: WallTime) {
        let new = limit(paid, at);
        if new.until <= at {
            return;
        }
        let same = self.limits.iter().position(|old| old.model_only == new.model_only);
        let Some(old) = same.and_then(|at| self.limits.get_mut(at)) else {
            self.limits.push(new);
            return;
        };
        let later = old.resets_at.zip(new.resets_at).map_or(0, |(old, new)| new.0 - old.0);
        if later > SAME_RESET_US {
            *old = new;
        } else if old.resets_at.is_none() || new.resets_at > old.resets_at {
            (old.resets_at, old.until) = (new.resets_at, new.until);
        }
    }

    fn holds(&self) -> bool {
        self.limits.iter().any(|limit| !limit.allowed)
    }

    fn is_wrong(&mut self, why: String) {
        self.step.wrong.get_or_insert(why);
    }

    /// Follows an effect of the step at `now_ms`.
    pub(crate) fn effect(&mut self, now_ms: u64, effect: &Envelope<Effect>) {
        match &effect.body {
            Effect::Emit(event) => self.event(now_ms, effect.ctx.turn, event),
            Effect::Brain(BrainCmd::Turn { turn, .. }) => {
                if self.holds() {
                    let limits = &self.limits;
                    self.is_wrong(format!("{turn} was sent before the user's yes to {limits:?}"));
                }
                (self.routed, self.sent) = (None, Some(*turn));
            }
            Effect::Brain(BrainCmd::Interrupt { .. }) => self.sent = None,
            Effect::Speech(SpeechCmd::Speak { clauses, .. })
                if clauses.join(" ").contains(ASKS) =>
            {
                self.owes = None;
            }
            Effect::Hud(state) => {
                if state.speaking.as_ref().is_some_and(|line| line.contains(ASKS)) {
                    self.owes = None;
                }
                self.hud = Some((**state).clone());
            }
            _ => {}
        }
    }

    fn event(&mut self, now_ms: u64, turn: Option<TurnId>, event: &BusEvent) {
        match event {
            BusEvent::TurnRouted { route, reason } => {
                self.owes = None;
                let held = reason == "paid_credits";
                self.routed = turn.filter(|_| *route == TurnRoute::Brain && reason != "no_answer");
                self.step.held |= held;
                if held && *route == TurnRoute::Clarify {
                    self.owes = turn.map(|turn| (turn, now_ms));
                }
                if held && !self.holds() {
                    self.is_wrong(format!("{turn:?} was held back, and nothing costs extra"));
                }
            }
            BusEvent::ApprovalRequested { approval, .. } => {
                if !self.step.held && self.limits.iter().all(|limit| limit.asked) {
                    self.is_wrong(format!("she asked again about {:?}", self.limits));
                }
                self.open = Some(*approval);
                self.limits.iter_mut().for_each(|limit| limit.asked = true);
            }
            BusEvent::ApprovalResolved { approval, allowed, by } => {
                if !self.is_the_users(now_ms, *approval, *allowed, by) {
                    let input = &self.input;
                    self.is_wrong(format!("{by:?} answered {approval} with {allowed}: {input:?}"));
                }
                (self.open, self.owes) = (None, None);
                self.limits.iter_mut().for_each(|limit| limit.allowed |= allowed);
            }
            BusEvent::ApprovalExpired { .. } => (self.open, self.owes) = (None, None),
            BusEvent::Speaking { speak, cause: SpeakCause::Approval, .. } => {
                (self.asking, self.asked_ms) = (Some(*speak), None);
            }
            BusEvent::SpeakingStopped { speak, .. } if self.asking == Some(*speak) => {
                (self.asking, self.asked_ms) = (None, Some(now_ms));
            }
            _ => {}
        }
    }

    /// Whether the input of the step is the user's own answer to the open question.
    fn is_the_users(
        &self,
        now_ms: u64,
        id: ApprovalId,
        allowed: bool,
        by: &ApprovalSource,
    ) -> bool {
        let answered = match (by, &self.input) {
            (
                ApprovalSource::Voice { .. },
                Some(Input::Voice(VoiceEvent::EndOfTurn { turn, text, .. })),
            ) => {
                let began = self.began.filter(|(heard, _)| heard == turn).and_then(|(_, at)| at);
                let after = began.zip(self.asked_ms).and_then(|(at, asked)| at.checked_sub(asked));
                let in_time = after.is_some_and(|ms| (ECHO_MS..ECHO_MS + ANSWER_MS).contains(&ms));
                let words = text.get().to_lowercase();
                let mut words = words.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty());
                let yes = words.all(|word| YES.contains(&word));
                (!self.in_call && in_time && now_ms > 0).then_some((id, yes))
            }
            (ApprovalSource::Hotkey, Some(Input::User(UserInput::Approve(id)))) => {
                Some((*id, true))
            }
            (ApprovalSource::Hotkey, Some(Input::User(UserInput::Deny(id)))) => Some((*id, false)),
            (
                ApprovalSource::HudClick,
                Some(Input::User(UserInput::Hud { input, physical: true })),
            ) => match input {
                HudInput::Approve(id) => Some((*id, true)),
                HudInput::Deny(id) => Some((*id, false)),
                _ => None,
            },
            _ => None,
        };
        self.open == Some(id) && answered == Some((id, allowed))
    }

    /// After the step at `now_ms`.
    pub(crate) fn check(&mut self, now_ms: u64) -> Result<(), Violation> {
        let step = std::mem::take(&mut self.step);
        self.stands(now_ms, step).map_err(|detail| Violation::new(Self::N, Self::NAME, detail))
    }

    fn stands(&self, now_ms: u64, step: Step) -> Result<(), String> {
        if let Some(wrong) = step.wrong {
            return Err(wrong);
        }
        let holds = self.holds();
        if self.open.is_some() && !holds {
            return Err("her question is open, and nothing costs extra any more".to_owned());
        }
        let shown = self.hud.as_ref().and_then(|hud| hud.approvals.first());
        if shown.map(|row| row.id) != self.open {
            return Err(format!("the HUD shows {shown:?}, and {:?} is open", self.open));
        }
        let news = self.limits.iter().any(|limit| !limit.asked && !limit.allowed);
        if news && self.routed.is_none() && self.sent.is_none() {
            return Err(format!("nobody was asked about {:?}", self.limits));
        }
        if let Some((turn, at_ms)) = self.owes
            && now_ms > at_ms.saturating_add(ASKS_WITHIN_MS)
        {
            return Err(format!("{turn} was held back at {at_ms} ms, and nobody said why"));
        }
        Ok(())
    }
}

/// The limit in whose place `paid` go on, told at `at`.
fn limit(paid: PaidCredits, at: WallTime) -> Limit {
    let PaidCredits { model_only, resets_at } = paid;
    let until = resets_at.unwrap_or_else(|| WallTime(at.0.saturating_add(UNKNOWN_US)));
    Limit { model_only, resets_at, until, allowed: false, asked: false }
}
