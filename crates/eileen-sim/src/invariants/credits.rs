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
//!   began after she had asked, within [`ANSWER_MS`] and before she said anything else, with no
//!   video or music playing while it was heard. It holds until the limit resets.
//! - The yes or the reset sends a question that was held back, unless nobody answered hers in time.
//! - Nothing is held back without a limit.
//! - Jobs wait for the same yes: none starts or goes on whose model the limit counts, a turn at work
//!   is interrupted in the step that brings the news, and no job waits longer than it has to. A
//!   limit that counts one model alone holds only what uses that model, and each question is about
//!   the calls of one model: the brain's, or the one of the job that asks.
//!
//! A core that restarts knows one limit, the plan's own if it can, and not the user's yes, so it
//! asks once more, when a question comes.

use std::collections::BTreeMap;
use std::ops::Range;

use eileen_contracts::bus::{ApprovalSource, BusEvent, QueueReason, SpeakCause, TurnRoute};
use eileen_contracts::config::RoutingConfig;
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::harness::{BrainCmd, BrainEvent, WorkerCmd, WorkerEvent};
use eileen_contracts::hud::{HudApproval, HudInput, HudState};
use eileen_contracts::ids::{
    ApprovalId, Envelope, JobId, SpeakId, TurnId, WallTime, WorkerSessionId,
};
use eileen_contracts::jobs::PaidCredits;
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};

use super::Violation;
use super::jobs::terminal;

/// The end of her question can still be in the room for so long, ms.
const ECHO_MS: u64 = 300;
/// How long after that an answer aloud can begin, ms: `approvals.voice_window_s`.
const ANSWER_MS: u64 = 20_000;
/// The longest that she waits to ask, or to send a question, ms: until the device reports where she
/// stopped.
const WAITS_MS: u64 = 100;
/// How long a limit counts whose reset nobody knows, us.
const UNKNOWN_US: i64 = 5 * 60 * 60 * 1_000_000;
/// Two resets that are no further apart are of one limit, us.
const SAME_RESET_US: i64 = 10 * 60 * 1_000_000;

/// How each of her questions about it begins.
pub(super) const ASKS: &str = "Shall I go on with";
/// The words of a yes that a run has, and of a no.
const YES: &[&str] = &["eileen", "yes", "yeah", "go", "on", "ahead", "please"];
const NO: &[&str] = &["eileen", "no", "not", "now", "thanks"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct Limit {
    /// The model whose calls alone it counts.
    model: Option<String>,
    resets_at: Option<WallTime>,
    until: WallTime,
    allowed: bool,
    asked: bool,
}

impl Limit {
    fn counts(&self, model: &str) -> bool {
        self.model.as_deref().is_none_or(|only| only == model)
    }

    fn holds(&self, model: &str) -> bool {
        !self.allowed && self.counts(model)
    }
}

/// A job's worker session, from its start on.
#[derive(Debug, Default)]
struct Session {
    model: String,
    /// Its first turn has begun, so it takes an interrupt.
    begun: bool,
    /// The turns that are still to end, and whether the first of them was interrupted.
    turns: u8,
    stopped: bool,
}

/// What the step under way did.
#[derive(Debug, Default)]
struct Step {
    /// A question was held back, or an answer that did not count was.
    held: bool,
    /// The same, unless it may not have been for her.
    clarified: Option<TurnId>,
    /// Something had to wait for the yes before the step.
    holds: bool,
    /// The time for the answer to her question ran out before a limit that it is about.
    late: bool,
    wrong: Option<String>,
}

/// Whether a question of the user's waits for the yes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Waiting {
    #[default]
    No,
    Held,
    /// Nothing has held it since then, ms.
    Free(u64),
}

/// What the PC does beside the user now.
#[derive(Debug, Clone, Copy, Default)]
struct On {
    /// Another app uses the microphone.
    call: bool,
    /// Other audio plays.
    audio: bool,
}

/// What the check keeps between steps.
#[derive(Debug, Default)]
pub(crate) struct CreditsWatch {
    limits: Vec<Limit>,
    /// Questions that the core still waits for: one on its way, and one that was sent.
    routed: Option<TurnId>,
    sent: Option<TurnId>,
    /// The question that she has open, and the model that it is about.
    open: Option<(ApprovalId, String)>,
    /// The model of each job that has not ended, and whether it waits.
    jobs: BTreeMap<JobId, (String, bool)>,
    sessions: BTreeMap<WorkerSessionId, Session>,
    /// She asks aloud, and when an answer aloud to that has to begin, ms.
    asking: Option<SpeakId>,
    listens: Range<u64>,
    /// She is still to say why the turn is held back that came then.
    owes: Option<(TurnId, u64)>,
    /// The turn that was heard last, if it is a question that she keeps: no yes or no, and no part
    /// of a call.
    kept: Option<TurnId>,
    waiting: Waiting,
    /// The turn being heard, and when it began unless that is unknown.
    began: Option<(TurnId, Option<u64>)>,
    on: On,
    /// Whether a call went on when it began.
    began_in_call: bool,
    /// The last turn that was heard while other audio played.
    beside: Option<TurnId>,
    /// No speaker works.
    no_speaker: bool,
    input: Option<Input>,
    /// What the HUD shows.
    hud: Option<HudState>,
    step: Step,
}

impl CreditsWatch {
    const N: u8 = 19;
    /// Its name in [`super::CHECKED`].
    pub(crate) const NAME: &'static str = "paid_credits_wait_for_a_yes";

    /// The core restarted, from a snapshot that has room for one limit.
    pub(crate) fn core_restarted(&mut self, at: WallTime) {
        let brain = brain();
        let kept = self.limits.iter().filter(|limit| limit.counts(&brain));
        let kept = kept.min_by_key(|limit| limit.model.is_some()).map(|old| {
            let (model_only, resets_at) = (old.model.is_some(), old.resets_at);
            Limit { asked: true, ..limit(PaidCredits { model_only, resets_at }, &brain, at) }
        });
        let limits = kept.into_iter().filter(|limit| limit.until > at).collect();
        *self = Self { limits, on: self.on, ..Self::default() };
    }

    /// Follows an input at `now_ms`, which is `at`, before the core steps on it.
    pub(crate) fn input(&mut self, now_ms: u64, at: WallTime, input: &Input) {
        self.step = Step::default();
        let deadline = self.row().map(|row| row.deadline).filter(|deadline| *deadline <= at);
        if let Some(((_, model), deadline)) = self.open.as_ref().zip(deadline) {
            let mut holds = self.limits.iter().filter(|limit| limit.holds(model));
            self.step.late = holds.any(|limit| deadline < limit.until);
        }
        if self.step.late {
            self.waiting = Waiting::No;
        }
        for limit in self.limits.iter_mut().filter(|limit| limit.until <= at) {
            let mut waiting = self.jobs.values().filter(|(_, waits)| *waits);
            let guessed = limit.resets_at.is_none();
            if guessed && waiting.any(|(model, _)| limit.holds(model)) {
                (limit.until, limit.asked) = (WallTime(at.0.saturating_add(UNKNOWN_US)), false);
            }
        }
        self.limits.retain(|limit| limit.until > at);
        self.step.holds = self.holds(&brain());
        self.goes(now_ms);
        if let Input::Brain(BrainEvent::RateLimit(usage)) = input {
            if let Some(paid) = usage.on_credits {
                self.goes_on(limit(paid, &brain(), at), at);
            }
        } else if let Input::Worker(id, event) = input {
            self.worker(*id, event, at);
        } else if let Input::Brain(BrainEvent::TurnDone { turn, .. }) = input {
            self.sent.take_if(|sent| sent == turn);
        } else if let Input::Brain(BrainEvent::Exited { .. }) = input {
            self.sent = None;
        } else if let Input::Activity(ActivityEvent::MicInUseElsewhere(taken)) = input {
            self.on.call = *taken;
        } else if let Input::Activity(ActivityEvent::OtherAudio { playing }) = input {
            self.on.audio = *playing;
        } else if let Input::Voice(VoiceEvent::SpeechStarted { turn, replayed, .. }) = input
            && self.began.is_none_or(|(open, _)| open != *turn)
        {
            self.began = Some((*turn, (!replayed).then_some(now_ms)));
            self.began_in_call = self.on.call;
        } else if let Input::Playback(event) = input {
            self.no_speaker = match event {
                PlaybackEvent::Stalled => true,
                PlaybackEvent::Played { .. } | PlaybackEvent::DeviceChanged => false,
                PlaybackEvent::Paused { .. }
                | PlaybackEvent::Stopped { .. }
                | PlaybackEvent::Drained { .. } => self.no_speaker,
            };
        }
        if self.on.audio {
            self.beside = self.began.map(|(turn, _)| turn);
        }
        self.input = Some(input.clone());
    }

    /// What the session `id` tells: of a limit, or of its turns.
    fn worker(&mut self, id: WorkerSessionId, event: &WorkerEvent, at: WallTime) {
        let Some(session) = self.sessions.get_mut(&id) else { return };
        if let WorkerEvent::RateLimit(usage) = event {
            if let Some(paid) = usage.on_credits {
                let new = limit(paid, &session.model, at);
                self.goes_on(new, at);
            }
        } else if let WorkerEvent::Init { .. } = event {
            session.begun = true;
        } else if let WorkerEvent::TurnDone { .. } = event {
            (session.turns, session.stopped) = (session.turns.saturating_sub(1), false);
        } else if let WorkerEvent::Exited { .. } = event {
            self.sessions.remove(&id);
        }
    }

    /// The question on the HUD.
    fn row(&self) -> Option<&HudApproval> {
        self.hud.as_ref()?.approvals.first()
    }

    /// A question that waits goes to the brain once nothing holds it.
    fn goes(&mut self, now_ms: u64) {
        if self.waiting == Waiting::Held && !self.holds(&brain()) {
            self.waiting = Waiting::Free(now_ms);
        }
    }

    /// Paid credits go on for `new`: news, or a limit that is known.
    fn goes_on(&mut self, new: Limit, at: WallTime) {
        if new.until <= at {
            return;
        }
        let same = self.limits.iter().position(|old| old.model == new.model);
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

    fn holds(&self, model: &str) -> bool {
        self.limits.iter().any(|limit| limit.holds(model))
    }

    /// Whether the user is still to be asked about calls to `model`.
    fn is_news(&self, model: &str) -> bool {
        self.limits.iter().any(|limit| limit.holds(model) && !limit.asked)
    }

    fn asked(&mut self, model: &str, asked: bool) {
        self.limits.iter_mut().filter(|limit| limit.holds(model)).for_each(|limit| {
            limit.asked = asked;
        });
    }

    /// The open question is over, without a yes when `declined`, or since another one comes first.
    fn over(&mut self, declined: bool) {
        self.owes = None;
        if let Some((_, model)) = self.open.take() {
            self.asked(&model, declined);
        }
    }

    /// Whether the user wants to pay for nothing. A yes to the model of a job would change nothing
    /// then, so she does not ask about one.
    fn declined_all(&self) -> bool {
        self.limits.iter().any(|limit| limit.model.is_none() && !limit.allowed && limit.asked)
    }

    /// Whether a yes to calls to `asked` is all that calls to `model` wait for.
    fn goes_on_with(&self, model: &str, asked: &str) -> bool {
        self.limits.iter().filter(|limit| limit.holds(model)).all(|limit| limit.counts(asked))
    }

    fn is_wrong(&mut self, why: String) {
        self.step.wrong.get_or_insert(why);
    }

    /// Follows an effect of the step at `now_ms`.
    pub(crate) fn effect(&mut self, now_ms: u64, effect: &Envelope<Effect>) {
        if let Effect::Emit(event) = &effect.body {
            self.event(now_ms, effect.ctx.turn, event);
        } else if let Effect::Brain(BrainCmd::Turn { turn, .. }) = &effect.body {
            if self.step.holds && self.holds(&brain()) {
                let limits = &self.limits;
                self.is_wrong(format!("{turn} was sent before the user's yes to {limits:?}"));
            }
            (self.routed, self.sent, self.waiting) = (None, Some(*turn), Waiting::No);
        } else if let Effect::Brain(BrainCmd::Interrupt { .. }) = &effect.body {
            self.sent = None;
        } else if let Effect::Worker(id, cmd) = &effect.body {
            self.worker_cmd(*id, cmd);
        } else if let Effect::Speech(SpeechCmd::Speak { clauses, .. }) = &effect.body {
            self.owes.take_if(|_| clauses.join(" ").contains(ASKS));
        } else if let Effect::Hud(state) = &effect.body {
            self.hud = Some((**state).clone());
        }
    }

    /// What the core has the session `id` do: work that the model answers only while nothing holds it.
    fn worker_cmd(&mut self, id: WorkerSessionId, cmd: &WorkerCmd) {
        if let WorkerCmd::Start(spec) = cmd {
            let session = Session { model: named(&spec.model), ..Session::default() };
            self.sessions.insert(id, session);
        }
        let Some(session) = self.sessions.get_mut(&id) else { return };
        let works = matches!(cmd, WorkerCmd::Bind(_) | WorkerCmd::Prompt { .. });
        if works {
            session.turns = session.turns.saturating_add(1);
        }
        session.stopped |= matches!(cmd, WorkerCmd::Interrupt);
        let model = session.model.clone();
        if (works || matches!(cmd, WorkerCmd::Start(_))) && self.holds(&model) {
            let limits = &self.limits;
            self.is_wrong(format!("{id} was put to work before the user's yes to {limits:?}"));
        }
        if matches!(cmd, WorkerCmd::Cancel) {
            self.sessions.remove(&id);
        }
    }

    /// Follows which jobs wait. One that comes while its model is held brings the question back.
    fn job_event(&mut self, event: &BusEvent) {
        if let BusEvent::JobAccepted { job, model, .. } = event {
            self.jobs.insert(*job, (named(model), false));
        } else if let BusEvent::JobQueued { job, reason: QueueReason::Plan } = event {
            let Some((model, waits)) = self.jobs.get_mut(job) else { return };
            *waits = true;
            let model = model.clone();
            if self.open.as_ref().is_none_or(|(_, about)| !self.goes_on_with(&model, about)) {
                self.asked(&model, false);
            }
        } else if let BusEvent::JobBlocked { job, .. } = event
            && let Some((_, waits)) = self.jobs.get_mut(job)
        {
            *waits = true;
        } else if let BusEvent::JobProgressed { job, .. } = event
            && let Some((_, waits)) = self.jobs.get_mut(job)
        {
            *waits = false;
        } else if let Some((job, _)) = terminal(event) {
            self.jobs.remove(&job);
        }
    }

    fn event(&mut self, now_ms: u64, turn: Option<TurnId>, event: &BusEvent) {
        if let BusEvent::TurnRouted { route, reason } = event {
            let held = reason == "paid_credits";
            self.step.held |= held;
            self.step.clarified = turn.filter(|_| held && *route == TurnRoute::Clarify);
            self.owes = self.step.clarified.map(|turn| (turn, now_ms));
            // Whatever comes after the yes takes the question's place, or merges with it.
            if matches!(self.waiting, Waiting::Free(_)) && !reason.starts_with("credits_") {
                self.waiting = Waiting::No;
            }
            self.routed = turn.filter(|_| *route == TurnRoute::Brain && reason != "no_answer");
            if held && !self.holds(&brain()) {
                self.is_wrong(format!("{turn:?} was held back, and nothing costs extra"));
            }
        } else if let BusEvent::ApprovalRequested { approval, job, .. } = event {
            let of_job = job.and_then(|job| self.jobs.get(&job)).map(|(model, _)| model.clone());
            let model = of_job.unwrap_or_else(brain);
            let idle = job.is_some() && self.declined_all();
            if !self.step.held && (idle || !self.is_news(&model)) {
                self.is_wrong(format!("she asked again about {:?}", self.limits));
            }
            self.asked(&model, true);
            (self.open, self.listens) = (Some((*approval, model)), 0..0);
        } else if let BusEvent::ApprovalResolved { approval, allowed, by } = event {
            if !self.is_the_users(*approval, *allowed, by) {
                let input = &self.input;
                self.is_wrong(format!("{by:?} answered {approval} with {allowed}: {input:?}"));
            }
            if let Some((_, model)) = self.open.take_if(|_| *allowed) {
                self.owes = None;
                self.limits.iter_mut().filter(|limit| limit.holds(&model)).for_each(|limit| {
                    limit.allowed = true;
                });
            }
            self.over(true);
            if !allowed {
                self.waiting = Waiting::No;
            }
            self.goes(now_ms);
        } else if let BusEvent::ApprovalExpired { .. } = event {
            self.over(self.step.late);
        } else if let BusEvent::Speaking { speak, cause: SpeakCause::Approval, .. } = event {
            (self.asking, self.listens) = (Some(*speak), 0..0);
        } else if let BusEvent::Speaking { .. } = event {
            self.listens.end = self.listens.end.min(now_ms);
        } else if let BusEvent::SpeakingStopped { speak, interrupted, .. } = event
            && self.asking == Some(*speak)
        {
            // What no speaker plays is on the HUD, to read.
            let asked = !interrupted || self.no_speaker;
            let from = now_ms.saturating_add(ECHO_MS);
            let until = from.saturating_add(ANSWER_MS);
            (self.asking, self.listens) = (None, if asked { from..until } else { 0..0 });
        } else if let BusEvent::Heard { text } = event {
            let answers = are(text.get(), YES) || are(text.get(), NO);
            let calls = self.on.call || self.began_in_call;
            self.kept = turn.filter(|_| !answers && !calls);
        } else {
            self.job_event(event);
        }
    }

    /// Whether the input of the step is the user's own answer to the open question.
    fn is_the_users(&self, id: ApprovalId, allowed: bool, by: &ApprovalSource) -> bool {
        let answered = match (by, &self.input) {
            (
                ApprovalSource::Voice { .. },
                Some(Input::Voice(VoiceEvent::EndOfTurn { turn, text, .. })),
            ) => {
                let began = self.began.filter(|(heard, _)| heard == turn).and_then(|(_, at)| at);
                let in_time = began.is_some_and(|at| self.listens.contains(&at));
                let quiet = !self.on.call && self.beside != Some(*turn);
                (quiet && in_time).then_some((id, are(text.get(), YES)))
            }
            (ApprovalSource::Hotkey, Some(Input::User(UserInput::Approve(id)))) => {
                Some((*id, true))
            }
            (ApprovalSource::Hotkey, Some(Input::User(UserInput::Deny(id)))) => Some((*id, false)),
            (
                ApprovalSource::HudClick,
                Some(Input::User(UserInput::Hud { input, physical: true })),
            ) => {
                if let HudInput::Approve(id) = input {
                    Some((*id, true))
                } else if let HudInput::Deny(id) = input {
                    Some((*id, false))
                } else {
                    None
                }
            }
            _ => None,
        };
        self.open.as_ref().is_some_and(|(open, ..)| *open == id) && answered == Some((id, allowed))
    }

    /// After the step at `now_ms`.
    pub(crate) fn check(&mut self, now_ms: u64) -> Result<(), Violation> {
        let step = std::mem::take(&mut self.step);
        // The line can have said it already, for the question before.
        let line = self.hud.as_ref().and_then(|hud| hud.speaking.as_deref()).unwrap_or_default();
        self.owes.take_if(|_| line.contains(ASKS));
        if step.clarified.is_some() && step.clarified == self.kept {
            self.waiting = Waiting::Held;
        }
        self.stands(now_ms, step).map_err(|detail| Violation::new(Self::N, Self::NAME, detail))
    }

    fn stands(&self, now_ms: u64, step: Step) -> Result<(), String> {
        if let Some(wrong) = step.wrong {
            return Err(wrong);
        }
        let open = self.open.as_ref();
        if open.is_some_and(|(_, model)| !self.holds(model)) {
            return Err("her question is open, and nothing costs extra any more".to_owned());
        }
        let shown = self.row();
        if shown.map(|row| row.id) != open.map(|(id, ..)| *id) {
            return Err(format!("the HUD shows {shown:?}, and {open:?} is open"));
        }
        let mut waiting = self.jobs.values().filter(|(_, waits)| *waits).map(|(model, _)| model);
        let of_jobs = !self.declined_all() && waiting.any(|model| self.is_news(model));
        let news = self.is_news(&brain()) || of_jobs;
        if news && open.is_none() && self.routed.is_none() && self.sent.is_none() {
            return Err(format!("nobody was asked about {:?}", self.limits));
        }
        self.jobs_stand()?;
        if let Some((turn, at_ms)) = self.owes
            && now_ms > at_ms.saturating_add(WAITS_MS)
        {
            return Err(format!("{turn} was held back at {at_ms} ms, and nobody said why"));
        }
        if let Waiting::Free(free_ms) = self.waiting
            && now_ms > free_ms.saturating_add(WAITS_MS)
        {
            return Err(format!("a question was free to go at {free_ms} ms, and was not sent"));
        }
        Ok(())
    }

    /// No turn of a job that is held goes on, and none waits that is not.
    fn jobs_stand(&self) -> Result<(), String> {
        for (id, session) in &self.sessions {
            let at_work = session.begun && session.turns > 0 && !session.stopped;
            if at_work && self.holds(&session.model) {
                return Err(format!("{id} goes on, and nobody said yes to {:?}", self.limits));
            }
        }
        for (id, (model, waits)) in &self.jobs {
            if *waits && !self.holds(model) {
                return Err(format!("{id} waits, and its work costs nothing extra"));
            }
        }
        Ok(())
    }
}

/// Whether all of `said` is among `words`.
fn are(said: &str, words: &[&str]) -> bool {
    let said = said.to_lowercase();
    let mut said = said.split(|c: char| !c.is_alphabetic()).filter(|word| !word.is_empty());
    said.all(|word| words.contains(&word))
}

/// The limit in whose place `paid` go on, told at `at` by a session with `model`.
fn limit(paid: PaidCredits, model: &str, at: WallTime) -> Limit {
    let PaidCredits { model_only, resets_at } = paid;
    let until = resets_at.unwrap_or_else(|| WallTime(at.0.saturating_add(UNKNOWN_US)));
    let model = model_only.then(|| model.to_owned());
    Limit { model, resets_at, until, allowed: false, asked: false }
}

/// The model that `name` is of, as the limits count it, with the names that the settings give to them.
fn named(name: &str) -> String {
    let given = RoutingConfig::default().models.get(name).cloned();
    let name = given.unwrap_or_else(|| name.to_owned());
    let known = ["opus", "sonnet", "haiku"].into_iter().find(|model| name.contains(model));
    known.map_or(name, str::to_owned)
}

/// The model that answers the user's questions.
fn brain() -> String {
    named(&RoutingConfig::default().brain.model)
}
