//! Paid usage credits (BUILD.md section 2.3, "When answers begin to cost extra"). Past a limit of
//! the plan that is used up, the vendor can go on answering and bill for it. Only an answer says
//! so, and the first of them is paid for by then. After it Eileen stops and asks, once for each
//! limit that runs out: until the user says yes, no question goes to the brain. A yes holds until
//! that limit resets, and so does a no.
//!
//! A question for the brain meanwhile gets the reason and hers in its place (`brain`'s `waiting`),
//! and the yes sends the newest one. So does the reset, when it comes before her question is over:
//! hours later nobody waits for that answer any more.
//!
//! Only the user says yes: with a click on the HUD, with the key, or aloud. Aloud it counts for
//! [`ECHO_NS`] after her question has ended and as long as `approvals.voice_window_s` from there,
//! by when the words began, only when they are nothing but a yes or a no ([`yes_or_no`]), and only
//! while her question is the last thing that she said: a yes can be to something else then. Typed
//! words and `eileen say` never count, since a program can send them. Her question leaves the HUD
//! `approvals.deadline_min` after the user's last one that waits for the answer, and nothing goes on
//! for it then. The next one for the brain brings it back.

use eileen_contracts::bus::{
    ApprovalSource, BusEvent, HudOnlyReason, SpeakCause, TurnRoute, VoiceApproval,
};
use eileen_contracts::core_io::{ApprovalRow, Effect, Record};
use eileen_contracts::hud::HudApproval;
use eileen_contracts::ids::{ApprovalId, MonoTime, TraceCtx, TurnId, WallTime};
use eileen_contracts::jobs::{PaidCredits, PlanUsage, Tier, TurnSource};

use crate::addressee::words;
use crate::clock::{LocalTime, spoken_end};
use crate::route::{Routed, emit_routed};
use crate::speech::{AfterStop, Owner};
use crate::{Core, Cx, TimerKind, turn_ctx};

/// Two resets that are further apart than this are of two limits: the events of one limit can name
/// it by the second, or by the hour.
const SAME_RESET_US: i64 = 10 * 60 * 1_000_000;
/// How long a limit is taken to last after it was last told, when the vendor names no reset: the
/// shorter one of a plan lasts five hours.
const UNKNOWN_US: i64 = 5 * 60 * 60 * 1_000_000;
/// The most limits kept. The vendor has two of a plan, told as one, and one for each of a few models.
const LIMITS_MAX: usize = 4;
/// The end of her question can still be in the room for this long, and is no answer to it.
const ECHO_NS: u64 = 300_000_000;
const NS_PER_S: u64 = 1_000_000_000;

/// What she says to a yes or a no that does not count: typed, or said too early or too late.
const AGAIN: &str =
    "Shall I go on with usage credits? Say yes or no once I have asked, or click it.";
/// What she says to a yes when no question waits for it.
const GOING_ON: &str = "Okay, I'll go on.";

/// Words that say yes to going on, words that say no, and words that say neither. "Okay" is among
/// the last: it is as often said to have heard something.
const YES: &[&[&str]] = &[
    &["yes"],
    &["yeah"],
    &["yep"],
    &["yup"],
    &["sure"],
    &["of", "course"],
    &["go", "on"],
    &["go", "ahead"],
    &["keep", "going"],
    &["continue"],
    &["do", "it"],
    &["please", "do"],
];
const NO: &[&[&str]] =
    &[&["no"], &["nope"], &["nah"], &["don't"], &["do", "not"], &["not", "now"], &["not", "yet"]];
const NEITHER: &[&[&str]] = &[
    &["okay"],
    &["ok"],
    &["alright"],
    &["all", "right"],
    &["right"],
    &["fine"],
    &["that's", "fine"],
    &["good"],
    &["great"],
    &["got", "it"],
    &["i", "see"],
    &["please"],
    &["thanks"],
    &["thank", "you"],
    &["with", "them"],
    &["with", "it"],
    &["with", "credits"],
    &["with", "the", "credits"],
    &["with", "usage", "credits"],
    &["with", "the", "usage", "credits"],
    &["for", "now"],
];

/// What `said` answers to her question, when it is nothing but an answer. Whatever comes after a no
/// is what she is not to do ("no, don't go on"), and a yes that a no follows is neither.
pub(crate) fn yes_or_no(said: &str) -> Option<bool> {
    let mut answers = reactions(said)?.into_iter().flatten();
    let first = answers.next()?;
    (!first || answers.all(|yes| yes)).then_some(first)
}

/// Whether `said` is nothing but such words, so that there is nothing in it to ask the brain.
pub(crate) fn only_reacts(said: &str) -> bool {
    reactions(said).is_some_and(|said| !said.is_empty())
}

/// What each phrase of `said` answers, when there is nothing else in it.
fn reactions(said: &str) -> Option<Vec<Option<bool>>> {
    let said = words(&said.replace('\u{2019}', "'"));
    let mut rest = said.as_slice();
    let mut answers = Vec::new();
    while !rest.is_empty() {
        let begins = |phrases: &[&[&str]]| {
            let fits = phrases.iter().filter(|phrase| {
                rest.get(..phrase.len()).is_some_and(|start| start.iter().eq(phrase.iter()))
            });
            fits.map(|phrase| phrase.len()).max()
        };
        let (length, means) = match (begins(NO), begins(YES), begins(NEITHER)) {
            (Some(length), ..) => (length, Some(false)),
            (None, Some(length), _) => (length, Some(true)),
            (None, None, Some(length)) => (length, None),
            (None, None, None) => return None,
        };
        answers.push(means);
        rest = rest.get(length..).unwrap_or_default();
    }
    Some(answers)
}

/// A limit of the plan that is used up, with paid credits in its place.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Limit {
    /// The model whose calls alone it counts; none when it counts them all.
    model: Option<String>,
    /// When it resets, if the vendor said.
    resets_at: Option<WallTime>,
    /// When it counts as over.
    until: WallTime,
    /// The user said to go on until then.
    allowed: bool,
}

impl Limit {
    /// Whether it counts calls to `model`.
    fn counts(&self, model: &str) -> bool {
        self.model.as_deref().is_none_or(|only| only == model)
    }

    /// Her question about it, as said at `now`. `that_answer` is the one that told her of it, and
    /// the last thing that the user got from her.
    fn question(&self, that_answer: bool, now: WallTime, local: &LocalTime) -> String {
        let of = if self.model.is_some() { " for the model I use" } else { "" };
        let end = self.resets_at.map(|at| spoken_end(at, now, local));
        let until = end.as_ref().map(|end| format!(" until {end}")).unwrap_or_default();
        let cost = match (that_answer, end) {
            (true, _) => "that answer cost usage credits",
            (false, Some(_)) => "answers cost usage credits until then",
            (false, None) => "answers cost usage credits until it resets",
        };
        format!(
            "Your Claude plan's limit{of} is used up{until}, and {cost}. Shall I go on with them?"
        )
    }
}

/// Her question, while the user can answer it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Question {
    id: ApprovalId,
    asked: WallTime,
    deadline: WallTime,
    summary: String,
    /// From when on an answer aloud counts, and until when it has to begin. None until she has
    /// asked aloud.
    voice: Option<(MonoTime, MonoTime)>,
}

/// What stands between the user's questions and paid credits.
#[derive(Debug, Default)]
pub(crate) struct Credits {
    limits: Vec<Limit>,
    /// She has not asked about the newest limit yet.
    news: bool,
    /// The question to the brain whose answer told of it.
    told_in: Option<TurnId>,
    /// That answer is the last thing that the user got from her.
    that_answer: bool,
    open: Option<Question>,
    /// The turn being heard and when it began, unless that is unknown or it is heard late.
    began: Option<(TurnId, Option<MonoTime>)>,
}

impl Credits {
    /// Paid credits go on in the place of a limit that resets at `resets_at`, of the calls to
    /// `model` alone if there is one. Whether that is news: a limit that was told before keeps what
    /// the user said to it. An event that names none ends nothing, since a session can tell of
    /// something older than another one did.
    fn begins(
        &mut self,
        model: Option<String>,
        resets_at: Option<WallTime>,
        now: WallTime,
    ) -> bool {
        if resets_at.is_some_and(|at| at <= now) {
            return false;
        }
        let until = resets_at.unwrap_or_else(|| WallTime(now.0.saturating_add(UNKNOWN_US)));
        let limit = Limit { model, resets_at, until, allowed: false };
        let Some(old) = self.limits.iter_mut().find(|old| old.model == limit.model) else {
            if self.limits.len() >= LIMITS_MAX {
                self.limits.remove(0);
            }
            self.limits.push(limit);
            return true;
        };
        if let (Some(was), Some(at)) = (old.resets_at, resets_at)
            && at.0.saturating_sub(was.0) > SAME_RESET_US
        {
            *old = limit;
            return true;
        }
        if old.resets_at.is_none() || resets_at > old.resets_at {
            (old.resets_at, old.until) = (resets_at, until);
        }
        false
    }

    /// The limit that calls to `model` wait for, the last one to reset.
    fn holds(&self, model: &str) -> Option<&Limit> {
        let held = self.limits.iter().filter(|limit| !limit.allowed && limit.counts(model));
        held.max_by_key(|limit| limit.until)
    }

    /// The user said to go on with calls to `model`.
    fn allow(&mut self, model: &str) {
        for limit in self.limits.iter_mut().filter(|limit| limit.counts(model)) {
            limit.allowed = true;
        }
    }

    /// Whether credits pay for anything now, allowed or not.
    pub(crate) const fn pay(&self) -> bool {
        !self.limits.is_empty()
    }

    /// Speech of `turn` begins, at `at` if that is known. A start after a pause is no new beginning.
    pub(crate) fn hears(&mut self, turn: TurnId, at: Option<MonoTime>) {
        if self.began.is_none_or(|(heard, _)| heard != turn) {
            self.began = Some((turn, at));
        }
    }

    /// Whether she listens for an answer to her question and says nothing else.
    pub(crate) fn listens(&self, now: MonoTime) -> bool {
        self.seconds_left(now).is_some()
    }

    /// The seconds in which an answer aloud can still begin.
    fn seconds_left(&self, now: MonoTime) -> Option<u64> {
        let (opens, closes) = self.open.as_ref()?.voice?;
        let from = now.max(opens);
        (from < closes).then(|| closes.0.saturating_sub(from.0).div_ceil(NS_PER_S))
    }

    /// She has asked aloud, and an answer aloud counts for `seconds`.
    pub(crate) fn asked_aloud(&mut self, now: MonoTime, seconds: u16) {
        let opens = MonoTime(now.0.saturating_add(ECHO_NS));
        let closes = opens.0.saturating_add(u64::from(seconds).saturating_mul(NS_PER_S));
        if let Some(open) = &mut self.open {
            open.voice = Some((opens, MonoTime(closes)));
        }
    }

    /// A yes from here on can be to what she says now, so she listens no longer for one to her
    /// question.
    pub(crate) fn says_something_else(&mut self, now: MonoTime) {
        if let Some((_, closes)) = self.open.as_mut().and_then(|open| open.voice.as_mut()) {
            *closes = now.min(*closes);
        }
    }

    /// The brain is done with `turn`, and `told` when the user got something of its answer.
    pub(crate) fn answered(&mut self, turn: TurnId, told: bool) {
        self.that_answer = told && self.told_in.take_if(|in_turn| *in_turn == turn).is_some();
    }

    /// The user turns to something else.
    pub(crate) const fn goes_on(&mut self) {
        self.that_answer = false;
    }
}

impl Core {
    /// The limit that a question for the brain waits for.
    fn brain_limit(&self) -> Option<&Limit> {
        self.credits.holds(self.model_id(&self.config.config.routing.brain.model))
    }

    /// Whether a question for the brain waits for the user's yes to paid credits.
    pub(crate) fn brain_waits(&self) -> bool {
        self.brain_limit().is_some()
    }

    /// The vendor's own name of a model.
    fn model_id<'m>(&'m self, name: &'m str) -> &'m str {
        self.config.config.routing.models.get(name).map_or(name, String::as_str)
    }

    /// How much of the plan is used, for the snapshot. It has room for one limit, and no name of a
    /// model, so it has one that the brain waits for or would wait for: the plan's own first.
    pub(crate) fn plan_to_keep(&self) -> PlanUsage {
        let brain = self.model_id(&self.config.config.routing.brain.model);
        let limits = self.credits.limits.iter().filter(|limit| limit.counts(brain));
        let limit = limits.min_by_key(|limit| limit.model.is_some());
        let on_credits = limit.map(|limit| PaidCredits {
            model_only: limit.model.is_some(),
            resets_at: limit.resets_at,
        });
        PlanUsage { on_credits, ..self.plan_usage }
    }

    /// A core that goes on from a snapshot asks again: whether the user said yes is not in it. She
    /// waits with that until somebody asks her something.
    pub(crate) fn resume_credits(&mut self, cx: &Cx<'_>) {
        let brain = self.config.config.routing.brain.model.clone();
        self.credit(self.plan_usage, &brain, cx.at);
    }

    fn credit(&mut self, usage: PlanUsage, model: &str, now: WallTime) -> bool {
        let Some(paid) = usage.on_credits else { return false };
        let model = paid.model_only.then(|| self.model_id(model).to_owned());
        self.credits.begins(model, paid.resets_at, now)
    }

    /// How much of the plan is used, as the brain heard with its answer to the question in flight.
    pub(crate) fn brain_used(&mut self, cx: &mut Cx<'_>, usage: PlanUsage) {
        let brain = self.config.config.routing.brain.model.clone();
        if self.plan_used(cx, usage, &brain) {
            self.credits.told_in = self.brain.live_turn().map(|(turn, _)| turn);
        }
    }

    /// How much of the plan is used, as a session with `model` heard, and whether she asks for that.
    /// What she asked about is not the whole of it once another limit runs out, so she asks anew.
    pub(crate) fn plan_used(&mut self, cx: &mut Cx<'_>, usage: PlanUsage, model: &str) -> bool {
        self.plan_usage = usage;
        let news = self.credit(usage, model, cx.at) && self.brain_waits();
        if news {
            self.credits.news = true;
            self.credits.told_in = None;
            self.close_question(cx, None, None);
        }
        news
    }

    /// Before every step: a limit has reset, or nobody answered in time.
    pub(crate) fn credits_due(&mut self, cx: &mut Cx<'_>) {
        let open = self.credits.open.as_ref().map(|open| open.deadline);
        // One that ends with its limit is not out of time.
        if let Some(deadline) = open.filter(|deadline| *deadline <= cx.at)
            && self.brain_limit().is_some_and(|limit| limit.until > deadline)
        {
            self.close_question(cx, Some(false), Some(ApprovalSource::Deadline));
            self.forget_waiting();
        }
        self.credits.limits.retain(|limit| limit.until > cx.at);
        if !self.brain_waits() {
            self.credits.news = false;
            self.close_question(cx, None, None);
            self.send_after_reset(cx);
        }
    }

    /// After every step: asks once the answer that told her of the limit is over, at the next pause,
    /// and brings the step that counts the seconds left on the HUD.
    pub(crate) fn ask_about_credits(&mut self, cx: &mut Cx<'_>) {
        let answering =
            self.brain.is_asked() || matches!(self.after_stop, Some(AfterStop::Brain(_)));
        if self.credits.news && !answering {
            self.credits.news = false;
            self.open_question(cx);
            self.announcements.ask(true);
        }
        let closes = self.credits.open.as_ref().and_then(|open| open.voice).map(|(_, at)| at);
        if let (Some(closes), Some(left)) = (closes, self.credits.seconds_left(cx.now)) {
            let next = closes.0.saturating_sub(left.saturating_sub(1).saturating_mul(NS_PER_S));
            self.timers.set(cx, TimerKind::Answer, MonoTime(next));
        } else {
            self.timers.cancel(cx, TimerKind::Answer);
        }
    }

    /// Her question, as said now.
    fn credits_question(&self, now: WallTime) -> Option<String> {
        let that_answer = self.credits.that_answer;
        Some(self.brain_limit()?.question(that_answer, now, &self.config.local_time))
    }

    /// The question is on the HUD from here on, for as long as nobody answers it.
    fn open_question(&mut self, cx: &mut Cx<'_>) {
        if self.credits.open.is_some() {
            return;
        }
        let Some(summary) = self.credits_question(cx.at) else { return };
        let Some(deadline) = self.question_deadline(cx.at) else { return };
        let id = ApprovalId::from_parts(cx.mint(), cx.random());
        let open = Question { id, asked: cx.at, deadline, summary, voice: None };
        cx.emit(
            TraceCtx::default(),
            BusEvent::ApprovalRequested {
                approval: id,
                job: None,
                tier: Tier::Reversible,
                summary: open.summary.clone(),
                voice: self.credits_by_voice(),
                deadline,
            },
        );
        persist(cx, &open, None, None, None);
        self.credits.open = Some(open);
        self.wait_for_deadline(cx, deadline);
    }

    /// Until when a question can be answered that is asked now.
    fn question_deadline(&self, now: WallTime) -> Option<WallTime> {
        let wait_us = i64::from(self.config.config.approvals.deadline_min) * 60_000_000;
        Some(self.brain_limit()?.until.min(WallTime(now.0.saturating_add(wait_us))))
    }

    /// The user asked something that waits for the answer to the open question, which is no older
    /// than that.
    pub(crate) fn renew_question(&mut self, cx: &mut Cx<'_>) {
        let deadline = self.question_deadline(cx.at);
        if let Some(open) = &mut self.credits.open
            && let Some(deadline) = deadline.filter(|deadline| *deadline != open.deadline)
        {
            open.deadline = deadline;
            self.wait_for_deadline(cx, deadline);
        }
    }

    /// The timer of the open question. A computer that slept is late for it, and the first step
    /// after that finds the question over.
    fn wait_for_deadline(&mut self, cx: &mut Cx<'_>, deadline: WallTime) {
        let left_us = u64::try_from(deadline.0.saturating_sub(cx.at.0)).unwrap_or(0).max(1_000);
        let at = MonoTime(cx.now.0.saturating_add(left_us.saturating_mul(1_000)));
        self.timers.set(cx, TimerKind::Question, at);
    }

    /// The timer of the open question fired. The wall clock, which counts, may have been set back.
    pub(crate) fn question_timer(&mut self, cx: &mut Cx<'_>) {
        if let Some(deadline) = self.credits.open.as_ref().map(|open| open.deadline) {
            self.wait_for_deadline(cx, deadline);
        }
    }

    /// The question is over: the user said yes or no, or it is `None` of them.
    fn close_question(
        &mut self,
        cx: &mut Cx<'_>,
        allowed: Option<bool>,
        by: Option<ApprovalSource>,
    ) {
        self.announcements.ask(false);
        let Some(open) = self.credits.open.take() else { return };
        self.timers.cancel(cx, TimerKind::Question);
        let event = match (allowed, &by) {
            (Some(allowed), Some(by)) if *by != ApprovalSource::Deadline => {
                BusEvent::ApprovalResolved { approval: open.id, allowed, by: by.clone() }
            }
            _ => BusEvent::ApprovalExpired { approval: open.id },
        };
        cx.emit(TraceCtx::default(), event);
        persist(cx, &open, allowed, by, Some(cx.at));
        if let Some(AfterStop::Say { cause: SpeakCause::Approval, turn, .. }) = self.after_stop {
            self.after_stop = None;
            self.spans.close_turn_if_done(turn);
        }
        if self.asks_aloud() {
            self.stop_speaking(cx, false);
        }
    }

    /// Whether she is asking just now.
    fn asks_aloud(&self) -> bool {
        self.turns.speaking().is_some()
            && self.current.as_ref().is_some_and(|current| current.cause == SpeakCause::Approval)
    }

    /// She asks at a pause.
    pub(crate) fn ask_aloud(&mut self, cx: &mut Cx<'_>) {
        if let Some(words) = self.credits_question(cx.at) {
            self.asks(cx, Owner::default(), &words);
        }
    }

    /// The user says "go on" in `turn`, which is no answer now, with nothing else to go on with.
    pub(crate) fn ask_again_aloud(&mut self, cx: &mut Cx<'_>, turn: TurnId, during_call: bool) {
        let Some(open) = &self.credits.open else { return };
        if during_call || self.turns.speaking().is_some() || self.brain.is_asked() {
            return;
        }
        let words = if open.voice.is_some() {
            Some(AGAIN.to_owned())
        } else {
            self.credits.that_answer = false;
            self.credits_question(cx.at)
        };
        if let Some(words) = words {
            self.asks(cx, Owner::turn(turn), &words);
        }
    }

    fn asks(&mut self, cx: &mut Cx<'_>, owner: Owner, words: &str) {
        if let Some(open) = &mut self.credits.open {
            open.voice = None;
        }
        self.say(cx, owner, SpeakCause::Approval, words);
    }

    /// `turn` is for the brain and waits: she says why, and asks. Not again in full when it was only
    /// an `answer` that does not count. `quietly`, as in a call, that is on the HUD alone.
    pub(crate) fn why_it_waits(
        &mut self,
        cx: &mut Cx<'_>,
        turn: TurnId,
        quietly: bool,
        answer: bool,
    ) {
        self.credits.news = false;
        self.credits.that_answer = false;
        let Some(words) = self.credits_question(cx.at) else { return };
        self.open_question(cx);
        let words = if answer { AGAIN } else { words.as_str() };
        if quietly {
            self.hud.show(Owner::turn(turn), words);
        } else {
            self.announcements.ask(false);
            self.asks(cx, Owner::turn(turn), words);
        }
    }

    /// Whether `said`, in the middle of her question, only answers it. It began too early to count,
    /// so she goes on to the end, as after an "uh-huh".
    pub(crate) fn answers_too_early(&self, said: &str) -> bool {
        self.asks_aloud() && yes_or_no(said).is_some()
    }

    /// Takes `routed`, spoken words that are `said` without her name, as the answer to her question,
    /// and tells whether they are one. She asks again after one that began before she had asked.
    pub(crate) fn answers_aloud(
        &mut self,
        cx: &mut Cx<'_>,
        routed: Routed<'_>,
        said: &str,
    ) -> bool {
        let Routed { turn, authority, .. } = routed;
        let voice = self.credits.open.as_ref().and_then(|open| open.voice);
        let began = self.credits.began.filter(|(heard, _)| *heard == turn).and_then(|(_, at)| at);
        let (Some(yes), Some((opens, closes)), Some(began)) = (yes_or_no(said), voice, began)
        else {
            return false;
        };
        if began >= closes {
            return false;
        }
        self.spans.addressee(turn, "question", "an answer to her question");
        cx.emit(turn_ctx(turn), BusEvent::TurnStarted { source: TurnSource::Voice, authority });
        self.engaged(cx.now, turn, authority);
        self.stop_speaking(cx, true);
        if began < opens {
            emit_routed(cx, routed, TurnRoute::Clarify, "paid_credits");
            self.spans.router(turn, "clarify", "an answer before the question was over");
            self.why_it_waits(cx, turn, false, true);
            return true;
        }
        let sends = yes && self.brain.waiting_authority().is_some();
        let route = if sends { TurnRoute::Brain } else { TurnRoute::FastPath };
        emit_routed(cx, routed, route, if yes { "credits_yes" } else { "credits_no" });
        self.spans.router(turn, if sends { "brain" } else { "fast_path" }, "paid credits");
        let word = if yes { "yes" } else { "no" };
        let by = ApprovalSource::Voice { action_word: word.to_owned(), speaker_match: None };
        let until = self.brain_limit().and_then(|limit| limit.resets_at);
        self.credits_answered(cx, yes, by);
        if sends {
            self.send_waiting(cx, turn);
        } else {
            let words = match until.map(|at| spoken_end(at, cx.at, &self.config.local_time)) {
                _ if yes => GOING_ON.to_owned(),
                Some(end) => format!("Okay, I'll wait until {end}."),
                None => "Okay, I'll wait until it resets.".to_owned(),
            };
            self.say(cx, Owner::turn(turn), SpeakCause::Reply, &words);
        }
        true
    }

    /// The user answered the question `id` with a click or a key. One that is no longer open is
    /// answered already, or over.
    pub(crate) fn answers_by_hand(
        &mut self,
        cx: &mut Cx<'_>,
        id: ApprovalId,
        yes: bool,
        source: TurnSource,
    ) {
        if self.credits.open.as_ref().is_none_or(|open| open.id != id) {
            return;
        }
        let key = matches!(source, TurnSource::Hotkey);
        self.credits_answered(
            cx,
            yes,
            if key { ApprovalSource::Hotkey } else { ApprovalSource::HudClick },
        );
        if yes && let Some(authority) = self.brain.waiting_authority() {
            let turn = TurnId::from_parts(cx.mint(), cx.random());
            self.spans.open_turn(turn, &source);
            let ctx = turn_ctx(turn);
            cx.emit(ctx, BusEvent::TurnStarted { source, authority });
            let reason = "credits_yes".to_owned();
            cx.emit(ctx, BusEvent::TurnRouted { route: TurnRoute::Brain, reason });
            self.spans.router(turn, "brain", "paid credits");
            self.engaged(cx.now, turn, authority);
            self.send_waiting(cx, turn);
        }
    }

    fn credits_answered(&mut self, cx: &mut Cx<'_>, yes: bool, by: ApprovalSource) {
        self.close_question(cx, Some(yes), Some(by));
        if yes {
            let brain = self.model_id(&self.config.config.routing.brain.model).to_owned();
            self.credits.allow(&brain);
        } else {
            self.forget_waiting();
        }
    }

    /// Whether the question can be answered aloud. No voice counts in a call.
    fn credits_by_voice(&self) -> VoiceApproval {
        if self.turns.mic_in_use_elsewhere() {
            return VoiceApproval::HudOnly { reason: HudOnlyReason::MicInUse };
        }
        VoiceApproval::ActionWord { word: "yes".to_owned(), speaker_match_required: false }
    }

    /// The open question as the HUD shows it.
    pub(crate) fn credits_row(&self, cx: &Cx<'_>) -> Option<HudApproval> {
        let open = self.credits.open.as_ref()?;
        let left = self.credits.seconds_left(cx.now);
        Some(HudApproval {
            id: open.id,
            summary: self.credits_question(cx.at)?,
            tier: Tier::Reversible,
            seconds_left_voice: left.and_then(|left| u16::try_from(left).ok()),
            deadline: open.deadline,
            voice: self.credits_by_voice(),
        })
    }
}

/// The question's row in the approvals table, while it is open or once it is `resolved`.
fn persist(
    cx: &mut Cx<'_>,
    question: &Question,
    allowed: Option<bool>,
    by: Option<ApprovalSource>,
    resolved: Option<WallTime>,
) {
    let row = ApprovalRow {
        approval: question.id,
        job: None,
        tier: Tier::Reversible,
        summary: question.summary.clone(),
        allowed,
        by,
        asked: question.asked,
        resolved,
    };
    cx.push(TraceCtx::default(), Effect::Persist(Record::ApprovalRow(row)));
}
