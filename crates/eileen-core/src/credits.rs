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
//! while her question is the last thing that she said: a yes can be to something else then. While
//! other audio plays (`beside`) none counts aloud, since a video can say yes too. Typed
//! words and `eileen say` never count, since a program can send them. Her question leaves the HUD
//! `approvals.deadline_min` after the user's last one that waits for the answer, and nothing goes on
//! for it then. The next one for the brain brings it back.
//!
//! Jobs wait for the same yes (`jobs`), and go on by themselves once the limit has reset. A limit
//! that counts one model alone stops only what uses that model, so her question is about one model:
//! the brain's while the user's own questions wait, and else that of a job.

use eileen_contracts::bus::{
    ApprovalSource, BusEvent, HudOnlyReason, SpeakCause, TurnRoute, VoiceApproval,
};
use eileen_contracts::core_io::{ApprovalRow, Effect, Record};
use eileen_contracts::hud::HudApproval;
use eileen_contracts::ids::{ApprovalId, JobId, MonoTime, TraceCtx, TurnId, WallTime};
use eileen_contracts::jobs::{PaidCredits, PlanUsage, Tier, TurnSource};

use crate::route::{Routed, emit_routed};
use crate::speech::{AfterStop, Owner};
use crate::{Core, Cx, TimerKind, job_ctx, turn_ctx};

mod jobs;
mod words;

use self::words::Waits;
pub(crate) use self::words::{only_reacts, yes_or_no};

/// Two resets that are further apart than this are of two limits: the events of one limit can name
/// it by the second, or by the hour.
const SAME_RESET_US: i64 = 10 * 60 * 1_000_000;
/// How long a limit is taken to last after it was last told, when the vendor names no reset: the
/// shorter one of a plan lasts five hours.
const UNKNOWN_US: i64 = 5 * 60 * 60 * 1_000_000;
/// The most limits kept. The vendor has one of each of a few models beside the plan's.
const LIMITS_MAX: usize = 8;
/// The end of her question can still be in the room for this long, and is no answer to it.
const ECHO_NS: u64 = 300_000_000;
/// How long before the news that other audio is over the user can have paused it to answer her.
const DROPPED_NS: u64 = 3_000_000_000;
const NS_PER_S: u64 = 1_000_000_000;

/// What she says to a yes or a no that does not count: typed, or said too early or too late.
const AGAIN: &str =
    "Shall I go on with usage credits? Say yes or no once I have asked, or click it.";
/// What she adds to the question while other audio plays, whose yes could be taken for the user's.
/// "Pause it" would have the user ask her to, which waits for the yes too.
const NOT_BESIDE: &str = "I can't take an answer aloud while something else plays.";
/// What she says to a yes when no question waits for it.
const GOING_ON: &str = "Okay, I'll go on.";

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
    /// She has asked about it, or waits with that until somebody asks her something.
    asked: bool,
}

impl Limit {
    /// Whether it counts calls to `model`.
    fn counts(&self, model: &str) -> bool {
        self.model.as_deref().is_none_or(|only| only == model)
    }
}

/// Her question, while the user can answer it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Question {
    id: ApprovalId,
    /// The model whose calls wait for the answer.
    model: String,
    /// The job that asks, when the user's own questions do not wait.
    job: Option<JobId>,
    asked: WallTime,
    deadline: WallTime,
    summary: String,
    /// From when on an answer aloud counts, and until when it has to begin. None until she has
    /// asked aloud.
    voice: Option<(MonoTime, MonoTime)>,
    /// She said that no answer aloud counts, since other audio plays.
    beside: bool,
    /// The last answer aloud that was dropped for that, and when.
    dropped: Option<(TurnId, MonoTime)>,
}

impl Question {
    fn ctx(&self) -> TraceCtx {
        self.job.map_or_else(TraceCtx::default, job_ctx)
    }
}

/// What stands between the user's questions and paid credits.
#[derive(Debug, Default)]
pub(crate) struct Credits {
    limits: Vec<Limit>,
    /// The question to the brain whose answer told of it.
    told_in: Option<TurnId>,
    /// That answer is the last thing that the user got from her.
    that_answer: bool,
    open: Option<Question>,
    /// The turn being heard and when it began, unless that is unknown or it is heard late.
    began: Option<(TurnId, Option<MonoTime>)>,
    /// The reset for which a timer is set, since a job waits for it.
    wakes: Option<WallTime>,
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
        let limit = Limit { model, resets_at, until, allowed: false, asked: false };
        let Some(old) = self.limits.iter_mut().find(|old| old.model == limit.model) else {
            if self.limits.len() >= LIMITS_MAX {
                // Without a limit that waits for the yes, the jobs that it holds would go on.
                let allowed = self.limits.iter().position(|limit| limit.allowed);
                self.limits.remove(allowed.unwrap_or(0));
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

    /// Whether calls to `model` wait for a limit that she has not asked about.
    fn is_news(&self, model: &str) -> bool {
        self.limits.iter().any(|limit| !limit.allowed && !limit.asked && limit.counts(model))
    }

    /// She has asked about the limits of `model`, or is to ask about them again.
    fn asked(&mut self, model: &str, asked: bool) {
        for limit in self.limits.iter_mut().filter(|limit| !limit.allowed && limit.counts(model)) {
            limit.asked = asked;
        }
    }

    /// Whether every call waits, whatever its model, and the user does not want to pay.
    fn declined_all(&self) -> bool {
        self.limits.iter().any(|limit| limit.model.is_none() && !limit.allowed && limit.asked)
    }

    /// Whether a yes to calls to `asked` is all that calls to `model` wait for.
    fn goes_on_with(&self, model: &str, asked: &str) -> bool {
        let mut held = self.limits.iter().filter(|limit| !limit.allowed && limit.counts(model));
        held.all(|limit| limit.counts(asked))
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

    /// Whether a question of hers waits for its answer.
    pub(crate) const fn asks(&self) -> bool {
        self.open.is_some()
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
    /// question, nor asks it again for one that was dropped.
    pub(crate) fn says_something_else(&mut self, now: MonoTime) {
        let Some(open) = &mut self.open else { return };
        open.dropped = None;
        if let Some((_, closes)) = &mut open.voice {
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
    /// Whether a question for the brain waits for the user's yes to paid credits.
    pub(crate) fn brain_waits(&self) -> bool {
        self.credits.holds(self.brain_model()).is_some()
    }

    /// The model whose calls answer the user.
    fn brain_model(&self) -> &str {
        self.model_id(&self.config.config.routing.brain.model)
    }

    /// A model as the vendor's limits count it: "opus", whether it is named in the settings ("strong"),
    /// by the vendor's short name, or as one version of it ("claude-opus-5-6[1m]").
    fn model_id<'m>(&'m self, name: &'m str) -> &'m str {
        let name = self.config.config.routing.models.get(name).map_or(name, String::as_str);
        let Some((_, version)) = name.split_once("claude") else {
            return name.split_once('[').map_or(name, |(short, _)| short);
        };
        let mut parts = version.split(|c: char| !c.is_ascii_alphanumeric());
        let family = |part: &&str| {
            !part.is_empty() && part.chars().all(|letter| letter.is_ascii_alphabetic())
        };
        parts.find(family).unwrap_or(name)
    }

    /// How much of the plan is used, for the snapshot. It has room for one limit, and no name of a
    /// model, so it has one that the brain waits for or would wait for: the plan's own first.
    pub(crate) fn plan_to_keep(&self) -> PlanUsage {
        let brain = self.brain_model();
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
        let brain = self.brain_model().to_owned();
        self.credit(self.plan_usage, &brain, cx.at);
        self.credits.asked(&brain, true);
    }

    fn credit(&mut self, usage: PlanUsage, model: &str, now: WallTime) -> bool {
        let Some(paid) = usage.on_credits else { return false };
        let model = paid.model_only.then(|| model.to_owned());
        self.credits.begins(model, paid.resets_at, now)
    }

    /// How much of the plan is used, as the brain heard with its answer to the question in flight.
    pub(crate) fn brain_used(&mut self, cx: &mut Cx<'_>, usage: PlanUsage) {
        let brain = self.brain_model().to_owned();
        if self.plan_used(cx, usage, &brain) {
            self.credits.told_in = self.brain.live_turn().map(|(turn, _)| turn);
        }
    }

    /// How much of the plan is used, as a session with `model` heard, and whether that is news of a
    /// limit. What she asked about is not the whole of it once another limit runs out for the same
    /// calls, so she asks anew.
    pub(crate) fn plan_used(&mut self, cx: &mut Cx<'_>, usage: PlanUsage, model: &str) -> bool {
        self.plan_usage = usage;
        let model = self.model_id(model).to_owned();
        let news = self.credit(usage, &model, cx.at);
        if news {
            self.credits.told_in = None;
            if self.credits.open.as_ref().is_some_and(|open| self.credits.is_news(&open.model)) {
                self.put_off(cx);
            }
        }
        news
    }

    /// Before every step: a limit has reset, or nobody answered in time.
    pub(crate) fn credits_due(&mut self, cx: &mut Cx<'_>) {
        let open = self.credits.open.as_ref().filter(|open| open.deadline <= cx.at);
        // One that ends with its limit is not out of time.
        let unanswered = open.filter(|open| {
            self.credits.holds(&open.model).is_some_and(|limit| limit.until > open.deadline)
        });
        if let Some(model) = unanswered.map(|open| open.model.clone()) {
            self.close_question(cx, Some(false), Some(ApprovalSource::Deadline));
            self.credits.asked(&model, true);
            self.forget_waiting();
        }
        self.outlast_guess(cx.at);
        self.credits.limits.retain(|limit| limit.until > cx.at);
        let open = self.credits.open.as_ref();
        if open
            .is_some_and(|open| open.deadline <= cx.at || self.credits.holds(&open.model).is_none())
        {
            self.close_question(cx, None, None);
        }
        self.send_after_reset(cx);
    }

    /// When nobody told when a limit resets, its end is a guess. A job that waits for it does not go
    /// on by itself at a guess: she asks again, and the limit lasts as long once more.
    fn outlast_guess(&mut self, now: WallTime) {
        let guessed =
            |limit: &Limit| limit.until <= now && limit.resets_at.is_none() && !limit.allowed;
        if !self.credits.limits.iter().any(guessed) {
            return;
        }
        let held: Vec<String> = self.held_models().map(str::to_owned).collect();
        for limit in self.credits.limits.iter_mut().filter(|limit| guessed(limit)) {
            if held.iter().any(|model| limit.counts(model)) {
                limit.until = WallTime(now.0.saturating_add(UNKNOWN_US));
                limit.asked = false;
            }
        }
    }

    /// The model that she is to ask about next: the brain's while the user's questions wait, or that
    /// of a job. After a no to a limit of every model a yes to one of them would change nothing, so
    /// she asks about that one once the other is over.
    fn to_ask(&self) -> Option<String> {
        let brain = self.brain_model();
        if self.credits.is_news(brain) {
            return Some(brain.to_owned());
        }
        if self.credits.declined_all() {
            return None;
        }
        self.held_models().find(|model| self.credits.is_news(model)).map(str::to_owned)
    }

    /// After every step: asks once the answer that told her of the limit is over, at the next pause,
    /// and brings the step that counts the seconds left on the HUD. A job that the question was for
    /// alone can have ended.
    pub(crate) fn ask_about_credits(&mut self, cx: &mut Cx<'_>) {
        let open = self.credits.open.as_ref().map(|open| open.model.as_str());
        if open.is_some_and(|model| {
            model != self.brain_model() && self.held_models().all(|held| held != model)
        }) {
            self.close_question(cx, None, None);
        }
        let answering =
            self.brain.is_asked() || matches!(self.after_stop, Some(AfterStop::Brain(_)));
        if !answering
            && self.credits.open.is_none()
            && let Some(model) = self.to_ask()
        {
            self.open_question(cx, model);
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

    /// Her question about calls to `model`, as said now.
    fn credits_question(&self, model: &str, now: WallTime) -> Option<String> {
        let limit = self.credits.holds(model)?;
        let waits = Waits { brain: model == self.brain_model(), jobs: self.jobs_that_wait(model) };
        let end = self.credits.end(model, now, &self.config.local_time);
        Some(limit.question(&waits, self.credits.that_answer, &end))
    }

    /// The same of the open question.
    fn open_words(&self, now: WallTime) -> Option<String> {
        self.credits_question(&self.credits.open.as_ref()?.model, now)
    }

    /// The question is on the HUD from here on, for as long as nobody answers it.
    fn open_question(&mut self, cx: &mut Cx<'_>, model: String) {
        let Some(summary) = self.credits_question(&model, cx.at) else { return };
        let Some(deadline) = self.question_deadline(&model, cx.at) else { return };
        self.credits.asked(&model, true);
        let id = ApprovalId::from_parts(cx.mint(), cx.random());
        let job = self.asking_job(&model);
        let asked = cx.at;
        let (voice, beside, dropped) = (None, false, None);
        let open = Question { id, model, job, asked, deadline, summary, voice, beside, dropped };
        cx.emit(
            open.ctx(),
            BusEvent::ApprovalRequested {
                approval: id,
                job,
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

    /// Another question comes first, and she asks this one anew after it.
    fn put_off(&mut self, cx: &mut Cx<'_>) {
        let model = self.credits.open.as_ref().map(|open| open.model.clone());
        self.close_question(cx, None, None);
        if let Some(model) = model {
            self.credits.asked(&model, false);
        }
    }

    /// Until when a question about calls to `model` can be answered that is asked now.
    fn question_deadline(&self, model: &str, now: WallTime) -> Option<WallTime> {
        let wait_us = i64::from(self.config.config.approvals.deadline_min) * 60_000_000;
        Some(self.credits.holds(model)?.until.min(WallTime(now.0.saturating_add(wait_us))))
    }

    /// The user asked something that waits for the answer to the open question, which is no older
    /// than that.
    pub(crate) fn renew_question(&mut self, cx: &mut Cx<'_>) {
        let model = self.credits.open.as_ref().map(|open| open.model.as_str());
        let deadline = model.and_then(|model| self.question_deadline(model, cx.at));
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
        let at = when(cx, deadline);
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
        cx.emit(open.ctx(), event);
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
        if let Some(words) = self.open_words(cx.at) {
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
            self.open_words(cx.at)
        };
        if let Some(words) = words {
            self.asks(cx, Owner::turn(turn), &words);
        }
    }

    fn asks(&mut self, cx: &mut Cx<'_>, owner: Owner, words: &str) {
        let beside = self.beside.playing();
        if let Some(open) = &mut self.credits.open {
            (open.voice, open.beside, open.dropped) = (None, beside, None);
        }
        if beside {
            self.say(cx, owner, SpeakCause::Approval, &format!("{words} {NOT_BESIDE}"));
        } else {
            self.say(cx, owner, SpeakCause::Approval, words);
        }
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
        self.credits.that_answer = false;
        let brain = self.brain_model().to_owned();
        let Some(words) = self.credits_question(&brain, cx.at) else { return };
        if self.credits.open.as_ref().is_some_and(|open| open.model != brain) {
            self.put_off(cx);
        }
        if self.credits.open.is_none() {
            self.open_question(cx, brain);
        }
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

    /// The user may have paused what played to answer her, and the news of that comes a moment after:
    /// she asks again after a yes or a no that was dropped just before. While she may not speak the
    /// HUD's line can have something newer, and nobody can answer her aloud.
    pub(crate) fn answers_can_count(&mut self, cx: &mut Cx<'_>) {
        let dropped = self.credits.open.as_mut().and_then(|open| open.dropped.take());
        if let Some((turn, at)) = dropped.filter(|_| self.can_speak())
            && cx.now.0.saturating_sub(at.0) < DROPPED_NS
        {
            self.ask_again_aloud(cx, turn, false);
        }
    }

    /// Takes `routed`, spoken words that are `said` without her name, as the answer to her question,
    /// and tells whether they are one. She asks again after one that began before she had asked, and
    /// after one beside other audio, but not each time that a video says yes: with no name (`named`)
    /// only once.
    pub(crate) fn answers_aloud(
        &mut self,
        cx: &mut Cx<'_>,
        routed: Routed<'_>,
        said: &str,
        named: bool,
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
        let beside = self.beside.during(turn);
        if beside
            && !named
            && self.beside.playing()
            && let Some(open) = self.credits.open.as_mut().filter(|open| open.beside)
        {
            open.dropped = Some((turn, cx.now));
            return false;
        }
        self.spans.addressee(turn, "question", "an answer to her question");
        cx.emit(turn_ctx(turn), BusEvent::TurnStarted { source: TurnSource::Voice, authority });
        self.engaged(cx.now, turn, authority);
        self.stop_speaking(cx, true);
        if began < opens || beside {
            let why = if beside { "beside other audio" } else { "before the question was over" };
            self.spans.router(turn, "clarify", &format!("an answer {why}"));
            let brain = self.brain_model();
            if self.credits.open.as_ref().is_some_and(|open| open.model == brain) {
                emit_routed(cx, routed, TurnRoute::Clarify, "paid_credits");
                self.why_it_waits(cx, turn, false, true);
            } else {
                emit_routed(cx, routed, TurnRoute::Clarify, "credits_again");
                self.asks(cx, Owner::turn(turn), AGAIN);
            }
            return true;
        }
        let sends = yes && self.brain.waiting_authority().is_some();
        let route = if sends { TurnRoute::Brain } else { TurnRoute::FastPath };
        emit_routed(cx, routed, route, if yes { "credits_yes" } else { "credits_no" });
        self.spans.router(turn, if sends { "brain" } else { "fast_path" }, "paid credits");
        let word = if yes { "yes" } else { "no" };
        let by = ApprovalSource::Voice { action_word: word.to_owned(), speaker_match: None };
        let open = self.credits.open.as_ref();
        let end = open.map(|open| self.credits.end(&open.model, cx.at, &self.config.local_time));
        self.credits_answered(cx, yes, by);
        if sends {
            self.send_waiting(cx, turn);
        } else {
            let words = match end {
                Some(end) if !yes => format!("Okay, I'll wait until {end}."),
                _ => GOING_ON.to_owned(),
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
        let Some(model) = self.credits.open.as_ref().map(|open| open.model.clone()) else { return };
        self.close_question(cx, Some(yes), Some(by));
        if yes {
            self.credits.allow(&model);
        } else {
            self.credits.asked(&model, true);
            self.forget_waiting();
        }
    }

    /// Whether the question can be answered aloud. No voice counts in a call, nor while other audio
    /// plays.
    fn credits_by_voice(&self) -> VoiceApproval {
        if self.turns.mic_in_use_elsewhere() {
            return VoiceApproval::HudOnly { reason: HudOnlyReason::MicInUse };
        }
        if self.beside.playing() {
            return VoiceApproval::HudOnly { reason: HudOnlyReason::OtherAudio };
        }
        VoiceApproval::ActionWord { word: "yes".to_owned(), speaker_match_required: false }
    }

    /// The open question as the HUD shows it.
    pub(crate) fn credits_row(&self, cx: &Cx<'_>) -> Option<HudApproval> {
        let open = self.credits.open.as_ref()?;
        let left = self.credits.seconds_left(cx.now);
        Some(HudApproval {
            id: open.id,
            summary: self.credits_question(&open.model, cx.at)?,
            tier: Tier::Reversible,
            seconds_left_voice: left.and_then(|left| u16::try_from(left).ok()),
            deadline: open.deadline,
            voice: self.credits_by_voice(),
        })
    }
}

/// When the wall clock will say `at`, or a moment from now when it does already.
fn when(cx: &Cx<'_>, at: WallTime) -> MonoTime {
    let left_us = u64::try_from(at.0.saturating_sub(cx.at.0)).unwrap_or(0).max(1_000);
    MonoTime(cx.now.0.saturating_add(left_us.saturating_mul(1_000)))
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
        job: question.job,
        tier: Tier::Reversible,
        summary: question.summary.clone(),
        allowed,
        by,
        asked: question.asked,
        resolved,
    };
    cx.push(question.ctx(), Effect::Persist(Record::ApprovalRow(row)));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without its limit, a job that waits for the user's yes would go on.
    #[test]
    fn a_limit_that_waits_for_the_yes_makes_no_room_for_another_while_an_allowed_one_can() {
        let mut credits = Credits::default();
        let model = |n: usize| format!("model{n}");
        for n in 0..LIMITS_MAX {
            assert!(credits.begins(Some(model(n)), None, WallTime(0)));
        }
        credits.allow(&model(1));
        assert!(credits.begins(Some("another".to_owned()), None, WallTime(0)));
        assert!(credits.holds(&model(0)).is_some() && credits.holds("another").is_some());
        assert_eq!(credits.limits.len(), LIMITS_MAX);
    }
}
