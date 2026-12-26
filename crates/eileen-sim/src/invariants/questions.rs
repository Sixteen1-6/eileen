//! Invariant 19, every question to the brain ends (BUILD.md section 4.7), over the running core's
//! effects and the brain events the world delivers to it. A question is a turn the core routes to
//! the brain, and the user never waits for one in silence:
//!
//! - The step that routes it gives a sign that it was taken: the earcon, or the cue on the HUD's
//!   line ([`CUE`]) while Eileen is muted, in a call or without her speech process. Without a
//!   speaker the earcon is none, and an older line may stay for a question that may not be for
//!   Eileen.
//! - It is asked, in the step that routes it or, while the device still has to report where
//!   Eileen's own speech stopped, within [`ASKED_WITHIN_MS`]. A newer question or a command may
//!   take its place first. No words take the cue's place as it is asked: they would be older, such
//!   as the rest of the reply that was stopped, and pass for the answer. Only what no speaker took
//!   of her words does, when the question may not be for Eileen.
//! - The core waits for the question it sent last and for no other: that one has the only
//!   `brain.turn` span open, and none is open once it ended or was taken back.
//! - Its end is on its way from the moment it is sent: a `TurnDone` for it, or the `Exited` of the
//!   process it went to. The harness promises that, and the simulated brain keeps the promise, so
//!   the rules below are judged for every question of a run.
//! - Once its end came the user was told something: words for it went to her voice or came on the
//!   HUD. What the bus hears of counts for nothing. Words have a letter or a digit in them, since the
//!   voice is silent on the rest. A job it started or changed is no answer in itself: whoever asked
//!   for it still wants to hear so.
//! - She tries to say the answer aloud whenever she may speak, before the HUD's line has any of it:
//!   also when no speaker took what she said last, since one can be back with nothing to say so.
//! - What no speaker takes of her words is on the HUD ([`super::speaker`]).
//! - A question whose calls to the model get no answer ends within the plan's time
//!   ([`super::service`]): with the turn, or by the core, which takes it back. While they are tried
//!   again, and no longer, the HUD's line says so, unless it has words of hers. Once it ended she
//!   names the cause, and asks for nothing again that she did. She need not name it when the answer
//!   is all there, or when the user stopped it or closed it. Talk that may not be for Eileen has
//!   her name each cause once.
//! - When the model gives a message of an answer anew, nothing is left of the first one: what she had
//!   not said of it goes from the HUD and never goes to her voice, and the second one is told too. If
//!   she had said some of it she says that she starts again ([`super::anew`]).
//! - The core may be unsure whether it was for Eileen, and then tells the brain so ([`UNSURE`]). The
//!   HUD may show the user's own words greyed in place of an answer, unless the brain wrote one. And
//!   an older line stays there, which tells the answer if it has all its words.
//! - Otherwise it is taken back only for something else: a newer question, a command that does
//!   something, or its own deep answer, when that came before its reply. An empty one is no answer,
//!   and nobody waits for one that was anticipated. "Go on" does something when it plays what was
//!   left of a reply that was stopped: aloud, or on the HUD's line if that did not have it already
//!   and no answer to the question is coming there.
//!
//! The rules hold step by step, with no time limit on an answer: how long a brain may be silent is
//! the harness's own deadline. A core that restarts lets its question go, with its brain. Only the
//! primary slot answers questions so far. A core that moved a question to its fallback would need a
//! rule for that, since the move would count as taking the question back.

use eileen_contracts::bus::{BusEvent, SpeakCause, TurnRoute};
use eileen_contracts::core_io::{
    ActivityEvent, AudioCmd, Earcon, Effect, Input, Record, UserInput,
};
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainSlot, ServiceProblem};
use eileen_contracts::hud::{HudInput, HudPanel, HudState, MicState};
use eileen_contracts::ids::{Envelope, JobId, TraceCtx, TurnId};
use eileen_contracts::jobs::{CallOrigin, Job, JobKind, JobStatus};
use eileen_contracts::speech::SpeechCmd;

use super::anew::Messages;
use super::service::{Calls, Outage, cause, trying};
use super::speaker::{AFTER_A_CALL, Speaker};
use super::speeds::deep_answer_asked_for;
use super::{Violation, says_something};
use crate::parts::{Due, UNSURE};

/// The longest a question waits to be sent, ms: the core's own limit for the device's report of
/// where Eileen's speech stopped, which goes to the brain with the question.
const ASKED_WITHIN_MS: u64 = 100;

/// The HUD's line while a question waits for an answer that can not be spoken. It answers nothing.
const CUE: &str = "Thinking...";

/// The end of the HUD's line while its calls to the model fail. It answers nothing either.
const TRYING: &str = ", trying again";

/// How she asks the user to ask once more.
const AGAIN: &str = "ask me again";

/// What she says of an answer that is all on the HUD.
const ALL_THERE: &str = "still on the HUD";

/// The process that refuses a question sent to an empty slot.
const NOBODY: u32 = 0;

/// The line that ends what the brain wrote for her to say starts with this.
const MARK: &str = "---";

/// The line that comes before the part for the screen.
const SCREEN: &str = "---hud---";

/// The start of `---ignore---`, by which the brain says that a question was not for Eileen. It
/// counts wherever it stands before the part for the screen, and a reply may break off inside it.
const IGNORED: &str = "---i";

/// A question on its way to the brain.
#[derive(Debug, Clone, Copy)]
struct Routed {
    turn: TurnId,
    at_ms: u64,
    /// The cue is what said that it was taken.
    cued: bool,
    /// The calls of the question whose place it takes.
    calls: Calls,
}

/// A question the brain was asked.
#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts about one question")]
struct Asked {
    turn: TurnId,
    /// The process it went to.
    instance: u32,
    /// The core told the brain that it may not be for Eileen, and whether it knows by now that it
    /// is.
    unsure: bool,
    taken: bool,
    /// What the brain wrote so far.
    text: String,
    /// The messages of the answer, one of which may come anew.
    messages: Messages,
    /// Whether the user was told something for it.
    told: bool,
    /// Whether an answer to it is coming: some was said or shown, and nothing stopped it.
    coming: bool,
    /// What went to her voice for it, and whether that or the HUD's line has told of it.
    said: String,
    in_words: bool,
    /// The user closed the panel, which had all that there was of the answer.
    closed: bool,
    /// Whether she did something for it.
    acted: bool,
    /// Its calls to the model, while none gets an answer.
    calls: Calls,
}

impl Asked {
    /// Whether what process `instance` sends for `turn` is for this question.
    fn is_for(&self, instance: u32, turn: TurnId) -> bool {
        instance == self.instance && turn == self.turn
    }

    /// Whether `event` is its end.
    fn ended_by(&self, event: &BrainEvent) -> bool {
        match event {
            BrainEvent::TurnDone { instance, turn, .. } => self.is_for(*instance, *turn),
            BrainEvent::Exited { instance, .. } => *instance == self.instance,
            BrainEvent::Ready { .. }
            | BrainEvent::TextDelta { .. }
            | BrainEvent::RateLimit(_)
            | BrainEvent::Service { .. } => false,
        }
    }

    /// Whether `event` shows that a call to the model got through.
    fn is_served_by(&self, event: &BrainEvent) -> bool {
        if let BrainEvent::Service { instance, turn, failed: None }
        | BrainEvent::TextDelta { instance, turn, .. }
        | BrainEvent::TurnDone { instance, turn, is_error: false, .. } = event
        {
            self.is_for(*instance, *turn)
        } else {
            false
        }
    }

    /// Follows `event`, and tells whether it is part of the answer, its end included.
    fn answered_by(&mut self, event: &BrainEvent) -> bool {
        if let BrainEvent::TextDelta { instance, turn, text } = event
            && self.is_for(*instance, *turn)
        {
            self.goes_on();
            self.text.push_str(text.get());
            return true;
        }
        self.ended_by(event)
    }

    /// More of the answer comes, so what broke off of it is gone; whether any did.
    fn goes_on(&mut self) -> bool {
        let anew = self.messages.goes_on(&mut self.text, &self.said);
        if anew && !says_something(&self.text) {
            self.told &= self.is_stopped();
        }
        anew
    }

    /// Whether the user stopped the answer.
    const fn is_stopped(&self) -> bool {
        self.told && !self.coming
    }

    /// The words that the brain wrote for her to say.
    fn spoken(&self) -> String {
        to_say(&self.text)
    }

    /// The same without a sentence that broke off.
    fn whole_sentences(&self) -> String {
        let end = self.text.rfind(['.', '!', '?', '\n']);
        to_say(end.and_then(|end| self.text.get(..=end)).unwrap_or_default())
    }

    /// Whether the brain says that it was not for Eileen.
    fn is_ignored(&self) -> bool {
        let before = self.text.split_once(SCREEN).map_or(self.text.as_str(), |(before, _)| before);
        before.to_ascii_lowercase().contains(IGNORED)
    }

    /// Whether the brain wrote an answer, to be said or shown.
    fn has_an_answer(&self) -> bool {
        let screen = self.text.split_once(SCREEN).map_or("", |(_, screen)| screen);
        !self.is_ignored() && (!self.spoken().is_empty() || says_something(screen))
    }

    /// Whether `line` has all the words that the brain wrote for her to say.
    fn is_told_by(&self, line: &str) -> bool {
        let spoken = self.spoken();
        !spoken.is_empty() && words(line.lines()).contains(&spoken)
    }
}

/// The words of `text` that are for her to say.
fn to_say(text: &str) -> String {
    words(text.lines().take_while(|line| !line.trim_start().starts_with(MARK)))
}

/// The words of `lines` that say something. She leaves marks alone out of what she says and shows.
fn words<'t>(lines: impl Iterator<Item = &'t str>) -> String {
    let words = lines.flat_map(str::split_whitespace).filter(|word| says_something(word));
    words.collect::<Vec<_>>().join(" ")
}

/// What the step under way did.
#[expect(clippy::struct_excessive_bools, reason = "independent facts about one step")]
#[derive(Debug, Default)]
struct Step {
    /// The question whose end the step's input brought, and whether that was an error.
    ended: Option<Asked>,
    failed: bool,
    /// The input is part of the answer, so text new on the HUD is for the question. Or the question
    /// ends in this step though its brain goes on.
    answering: bool,
    /// The input is the brain asking for something in the question's turn.
    asks: bool,
    /// Whether the user was told something for the question before this step, and what in it.
    told_before: bool,
    words: String,
    /// The input is a timer. A reply stopped on one was stopped by the user's words, which leave its
    /// question with the brain; a mute or a call that stops one sends it on to the HUD.
    timer: bool,
    /// The question that was routed, whether it may not be for Eileen, and whether the earcon came.
    taken: Option<TurnId>,
    unsure: bool,
    earcon: bool,
    /// A question was sent, and in an earlier step the cue had said that it was taken.
    sent: bool,
    cued: bool,
    /// The question that was taken back, and its calls for the one that takes its place.
    taken_back: Option<Asked>,
    calls: Option<Calls>,
    /// A newer question came, or a command that does something, which may take its place.
    replaced: bool,
    /// "Go on" came, which does something if there is a rest to play.
    goes_on: bool,
    /// The HUD shows an answer that it did not show before, not even as a part of its line, or "go
    /// on" brought back what the jobs of a call came to.
    shown: bool,
    /// What is wrong with how she goes on with the answer to a question.
    wrong: Option<(&'static str, TurnId)>,
    /// The question whose answer came on the HUD's line while she could have said it.
    unspoken: Option<TurnId>,
    /// The job whose end the bus just heard of, the one that came to something, and the question of
    /// the deep answer that ended.
    over: Option<JobId>,
    found: Option<JobId>,
    deep_answer: Option<(JobId, TurnId)>,
}

impl Step {
    /// Whether something in this step takes the place of `asked`.
    fn replaces(&self, asked: &Asked) -> bool {
        let landed = |(job, turn)| self.found == Some(job) && turn == asked.turn;
        self.replaced
            || self.deep_answer.is_some_and(landed)
            || (self.goes_on && self.shown && !asked.coming)
    }

    /// What is wrong with what she says in this step of `asked`, which got no answer, or no more of
    /// one, for `problem`. `known` when she has named that already.
    fn misses(&self, asked: &Asked, problem: ServiceProblem, known: bool) -> Option<&'static str> {
        let names_it = self.words.contains(cause(problem));
        let stopped = self.told_before && asked.is_stopped();
        let closed = asked.closed && !asked.in_words;
        if stopped || closed || asked.is_ignored() || self.words.contains(ALL_THERE) {
            None
        } else if asked.unsure && !asked.taken && known {
            names_it.then_some("may not have been for her, and she says again")
        } else if !names_it {
            Some("got no answer, and she says only")
        } else {
            (asked.acted && self.words.contains(AGAIN)).then_some("was acted on, and she says")
        }
    }
}

/// What invariant 19 keeps between steps.
#[derive(Debug, Default)]
pub(crate) struct QuestionWatch {
    /// Routed to the brain and not sent yet.
    routed: Option<Routed>,
    asked: Option<Asked>,
    /// She may say the answer to the newest question, and has said none of it.
    aloud: bool,
    /// No call to the model got through since one failed.
    outage: Option<Outage>,
    /// Eileen's speech was stopped, and where is still to be reported.
    stopping: bool,
    speaker: Speaker,
    /// What the HUD shows.
    hud: Option<HudState>,
    step: Step,
}

/// The HUD's line without what the jobs of a call came to, which may stand after anything there and
/// answers nothing.
fn line_of(hud: &HudState) -> Option<&str> {
    let line = hud.speaking.as_deref()?;
    let line = line.split_once(AFTER_A_CALL).map_or(line, |(before, _)| before.trim_end());
    Some(line).filter(|line| !line.is_empty())
}

/// Whether `line` says no more than that an answer is waited for.
fn is_waiting(line: &str) -> bool {
    line == CUE || line.ends_with(TRYING)
}

/// Whether the line of `new` has an answer that `old` did not show. A job's notice that stood
/// beside the line and has taken it is none.
fn line_answers(new: &HudState, old: Option<&HudState>) -> bool {
    line_of(new).is_some_and(|line| {
        // Two jobs of one name have the same words.
        let beside = |state: &HudState| {
            let notices = state.jobs.iter().filter_map(|job| job.line.as_ref());
            notices.filter(|notice| notice.get() == line).count()
        };
        let known = old.is_some_and(|old| line_of(old) == Some(line) || beside(old) > beside(new));
        !is_waiting(line) && says_something(line) && !known
    })
}

/// Whether the panel of `new` has an answer that `old` did not show.
fn panel_answers(new: &HudState, old: Option<&HudState>) -> bool {
    matches!(&new.panel, Some(HudPanel::Markdown(text)) if says_something(text.get()))
        && old.is_none_or(|old| old.panel != new.panel)
}

/// Whether the line of `new` was on the HUD in `old`, by itself or as a part of the line there.
fn had_the_line(new: &HudState, old: Option<&HudState>) -> bool {
    let old = old.and_then(|old| old.speaking.as_deref());
    line_of(new).is_some_and(|line| old.is_some_and(|old| old.contains(line)))
}

/// Whether the line of `new` tells again what the jobs of a call came to. It answers nothing, but it
/// can be what "go on" had left to say or to show.
fn tells_of_a_call(new: &HudState, old: Option<&HudState>) -> bool {
    let old = old.and_then(|old| old.speaking.as_deref());
    new.speaking.as_deref().is_some_and(|line| {
        line.starts_with(AFTER_A_CALL) && !old.is_some_and(|old| old.contains(line))
    })
}

impl QuestionWatch {
    const N: u8 = 19;
    /// Its name in [`super::CHECKED`].
    pub(crate) const NAME: &'static str = "questions_to_the_brain_end";

    /// The core restarted: its question, its brain and what its HUD showed went with it.
    pub(crate) fn core_restarted(&mut self) {
        *self = Self::default();
    }

    /// Follows an input at `now_ms`, before the core steps on it.
    pub(crate) fn input(&mut self, now_ms: u64, input: &Input) {
        self.step = Step { timer: matches!(input, Input::Timer(_)), ..Step::default() };
        if let Input::Playback(event) = input {
            self.speaker.reports(now_ms, event, self.stopping);
        } else if let Input::Activity(ActivityEvent::MicInUseElsewhere(on)) = input {
            self.speaker.call(*on);
            self.aloud &= !on;
        }
        let Some(asked) = &mut self.asked else { return };
        self.step.told_before = asked.told;
        if let Input::Brain(event) = input {
            let before = asked.messages.is_broken();
            self.step.answering = asked.answered_by(event);
            if before && !asked.messages.is_broken() {
                self.speaker.starts_over(asked.turn);
            }
            if asked.is_served_by(event) {
                asked.calls = Calls::default();
                self.outage = None;
            } else if let BrainEvent::Service { instance, turn, failed: Some(failed) } = event
                && asked.is_for(*instance, *turn)
            {
                let outage = Outage::after(self.outage, now_ms);
                asked.calls.fail(*failed, now_ms, &outage);
                if failed.starts_over {
                    asked.messages.breaks_off();
                }
                self.outage = Some(outage);
            }
            if asked.ended_by(event) {
                self.step.failed = matches!(event, BrainEvent::TurnDone { is_error: true, .. });
                self.step.ended = self.asked.take();
            }
        } else if let Input::ToolCall(call) = input {
            // The text of a question that may not be for Eileen is kept back until it clearly is.
            self.step.asks =
                matches!(call.origin, CallOrigin::Brain { turn, .. } if turn == asked.turn);
            self.step.answering = self.step.asks;
            if self.step.asks {
                // The call that asks for it got through, and the next one goes on in a new message.
                asked.calls = Calls::default();
                self.outage = None;
                if asked.goes_on() {
                    self.speaker.starts_over(asked.turn);
                }
                asked.messages.calls_a_tool(&asked.text);
            }
        } else if let Input::User(UserInput::Hud { input: HudInput::DismissPanel, .. }) = input {
            asked.closed |= asked.told && self.hud.as_ref().is_some_and(|hud| hud.panel.is_some());
        }
    }

    /// Follows an effect of the step at `at_ms`, before the world applies it, with the process the
    /// primary slot runs then.
    pub(crate) fn effect(&mut self, at_ms: u64, effect: &Envelope<Effect>, primary: Option<u32>) {
        let ctx = effect.ctx;
        match &effect.body {
            Effect::Emit(event) => self.event(at_ms, ctx, event),
            Effect::Hud(state) => self.shows(state),
            Effect::Audio(AudioCmd::Stop { .. }) => {
                self.stopping = true;
                if let Some(asked) = &mut self.asked {
                    asked.coming &= !(self.step.timer && ctx.turn == Some(asked.turn));
                    asked.messages.stops();
                }
            }
            Effect::Speech(SpeechCmd::Speak { speak, clauses, .. }) => {
                self.speaker.says(*speak, ctx, clauses);
                if clauses.iter().any(|clause| says_something(clause)) {
                    let words = clauses.join(" ");
                    let mut wrong = None;
                    for asked in self.questions().filter(|asked| ctx.turn == Some(asked.turn)) {
                        asked.said.extend([words.as_str(), " "]);
                        asked.in_words = true;
                        wrong = wrong.or(asked.messages.says(*speak, clauses));
                    }
                    self.step.wrong = self.step.wrong.or(wrong.zip(ctx.turn));
                    self.answered(ctx.turn, &words);
                    self.step.replaced |= self.step.goes_on;
                }
            }
            Effect::Audio(AudioCmd::Earcon(Earcon::Routed)) => {
                self.step.earcon = true;
                self.aloud = self.hud.as_ref().is_some_and(|hud| hud.mic == MicState::Listening);
            }
            Effect::Brain(BrainCmd::Turn { slot: BrainSlot::Primary, turn, message, .. }) => {
                let taken = self.routed.take_if(|routed| routed.turn == *turn);
                self.step.cued = taken.is_some_and(|routed| routed.cued);
                self.step.sent = true;
                let calls = self.step.calls.or_else(|| taken.map(|routed| routed.calls));
                self.asked = Some(Asked {
                    turn: *turn,
                    instance: primary.unwrap_or(NOBODY),
                    unsure: message.contains(UNSURE),
                    taken: false,
                    text: String::new(),
                    messages: Messages::default(),
                    told: false,
                    coming: false,
                    said: String::new(),
                    in_words: false,
                    closed: false,
                    acted: false,
                    calls: calls.unwrap_or_default(),
                });
            }
            Effect::Brain(BrainCmd::Interrupt { slot: BrainSlot::Primary }) => {
                self.step.taken_back = self.asked.take();
                let taken_back = self.step.taken_back.as_ref();
                self.step.calls = taken_back.map(|asked| asked.calls.replaced());
                // Text that is new on the HUD says why the core gave up on it, or is the rest of an
                // older reply that "go on" plays.
                let waited = taken_back.is_some_and(|asked| asked.calls.problem().is_some());
                self.step.answering |= waited && !self.step.goes_on;
            }
            Effect::ToolReply { result, .. } if self.step.asks && !result.is_error => {
                if let Some(asked) = &mut self.asked {
                    asked.acted = true;
                }
            }
            Effect::Persist(Record::JobUpsert(job)) => self.saved(job),
            Effect::Speech(_)
            | Effect::Audio(_)
            | Effect::Brain(_)
            | Effect::Worker(..)
            | Effect::Hook(..)
            | Effect::ToolForward { .. }
            | Effect::ToolReply { .. }
            | Effect::Sidecar(..)
            | Effect::Learn(_)
            | Effect::Settings(_)
            | Effect::Persist(_)
            | Effect::SetTimer { .. }
            | Effect::CancelTimer(_)
            | Effect::Incident(_)
            | Effect::Notify(_)
            | Effect::Machine(_) => {}
        }
    }

    /// Follows an event about `ctx`.
    fn event(&mut self, at_ms: u64, ctx: TraceCtx, event: &BusEvent) {
        if let BusEvent::TurnRouted { route: TurnRoute::Brain, reason } = event {
            // A turn that the core was unsure of is routed again when it ends with no answer.
            if reason != "no_answer" {
                let calls = self.routed.map(|older| older.calls).unwrap_or_default();
                self.routed = ctx.turn.map(|turn| Routed { turn, at_ms, cued: false, calls });
                self.aloud = false;
                self.step.taken = ctx.turn;
                self.step.unsure = reason == "addressee_unsure";
                self.step.replaced = true;
                self.speaker.asked();
                if !self.step.unsure {
                    self.speaker.gives_way();
                }
            }
        } else if let BusEvent::Heard { .. } = event {
            // The core now takes a question that it was unsure of as meant for Eileen.
            let asked = self.asked.as_mut().filter(|asked| ctx.turn == Some(asked.turn));
            if let Some(asked) = asked.filter(|asked| asked.unsure) {
                asked.taken = true;
                self.speaker.asked();
                self.speaker.gives_way();
            }
        } else if let BusEvent::TurnRouted { route: TurnRoute::FastPath, reason } = event {
            self.speaker.asked();
            match reason.as_str() {
                // These leave a question alone; the last two were refused.
                "unmute" | "unmute_by_hand" | "cancel_by_user_only" => {}
                "go_on" if !self.stopping => self.step.goes_on = true,
                reason => {
                    self.routed = None;
                    self.step.replaced = true;
                    // "Go on" asks for what is left.
                    if reason != "go_on" {
                        self.speaker.gives_way();
                    }
                }
            }
        } else if let BusEvent::Speaking { speak, cause, .. } = event {
            self.speaker.begins(*speak, ctx, *cause == SpeakCause::Announcement);
        } else if let BusEvent::SpeakingStopped { speak, heard_chars, .. } = event {
            self.stopping = false;
            self.speaker.stopped(*speak, *heard_chars);
        } else if let BusEvent::JobCompleted { job, summary, .. } = event {
            self.step.over = Some(*job);
            if says_something(summary.get()) {
                self.step.found = Some(*job);
            }
        } else if let BusEvent::JobFailed { job, .. } = event {
            self.step.over = Some(*job);
        }
    }

    /// Follows a row of `job`. The one of its end comes right after the event of it.
    fn saved(&mut self, job: &Job) {
        let completed = job.status == JobStatus::Completed;
        let deep_answer = completed && deep_answer_asked_for(job);
        if deep_answer {
            self.step.deep_answer = Some((job.id, job.spec.authorized_by));
        }
        if self.step.over.take_if(|over| *over == job.id).is_none() {
            return;
        }
        // A fan-out tells of its agents that completed in one, and looks things up in silence.
        let news = if completed {
            job.spec.kind != JobKind::DeepAnswer && job.spec.parent.is_none()
        } else {
            !job.spec.anticipated
        };
        if news || (deep_answer && self.step.found == Some(job.id)) {
            self.speaker.job_ended(job.id, &job.name, deep_answer);
        }
    }

    /// Follows what the HUD shows now.
    fn shows(&mut self, state: &HudState) {
        let old = self.hud.as_ref();
        self.aloud &= state.mic == MicState::Listening;
        let line = line_answers(state, old);
        self.step.shown |= self.step.goes_on && tells_of_a_call(state, old);
        if line || panel_answers(state, old) {
            self.step.shown |= !had_the_line(state, old);
            if self.step.answering {
                let turn = self.questions().next().map(|asked| asked.turn);
                self.step.unspoken = turn.filter(|_| line && self.aloud);
                for asked in self.questions().take(1) {
                    asked.in_words |= line;
                }
                self.answered(turn, state.speaking.as_deref().unwrap_or_default());
            }
        }
        let greyed = state.heard.as_ref().filter(|heard| heard.addressed == Some(false));
        let greyed = greyed.map(|heard| heard.turn);
        let mut taken_back = None;
        for asked in self.questions().filter(|asked| greyed == Some(asked.turn)) {
            if asked.unsure && !asked.has_an_answer() {
                (asked.told, asked.coming) = (true, false);
                taken_back = greyed;
            }
        }
        if let Some(turn) = taken_back {
            self.speaker.takes_back(turn);
        }
        self.hud = Some(state.clone());
    }

    /// The question the brain has, and the one that is over with this step.
    fn questions(&mut self) -> impl Iterator<Item = &mut Asked> {
        let Self { asked, step: Step { ended, taken_back, .. }, .. } = self;
        [asked, ended, taken_back].into_iter().flatten()
    }

    /// Some of the answer to `turn` was said or shown: `words`, if they are on the HUD's line or
    /// went to her voice.
    fn answered(&mut self, turn: Option<TurnId>, words: &str) {
        let mut told = None;
        for asked in self.questions().filter(|asked| turn == Some(asked.turn)) {
            (asked.told, asked.coming) = (true, true);
            told = turn;
        }
        if let Some(turn) = told {
            self.aloud = false;
            self.speaker.answered(turn);
            self.step.words.push_str(words);
        }
    }

    /// Invariant 19 after the step at `now_ms`: `waiting` lists the turns whose `brain.turn` span
    /// is open, and `due` holds what the simulated parts have still to send.
    pub(crate) fn check(
        &mut self,
        now_ms: u64,
        waiting: &[String],
        due: &Due,
    ) -> Result<(), Violation> {
        let fail = |detail: String| Err(Violation::new(Self::N, Self::NAME, detail));
        let step = std::mem::take(&mut self.step);
        let line = self.hud.as_ref().and_then(line_of);
        // Taken back for no other question or command: the core gave up on it.
        let given_up = step.taken_back.as_ref().filter(|asked| !step.replaces(asked));
        if let Some(Asked { turn, calls, .. }) = given_up
            && !calls.are_over(now_ms)
        {
            return fail(format!(
                "{turn} was taken back from the brain for nothing else at {now_ms} ms: {calls:?}"
            ));
        }
        if let Some(ended) = step.ended.as_ref().or(given_up) {
            let turn = ended.turn;
            let there = ended.unsure && line.is_some_and(|line| ended.is_told_by(line));
            // The first answer was, and the second had nothing to tell.
            let first_only = ended.messages.any_lost() && !ended.has_an_answer();
            if !ended.told && !there && !first_only {
                return fail(format!(
                    "the brain is done with {turn} and the user was told nothing"
                ));
            }
            if ended.calls.are_late(now_ms) {
                return fail(format!("{turn} still waited at {now_ms} ms: {:?}", ended.calls));
            }
            let gave_up = given_up.is_some() || (step.failed && ended.calls.are_given_up());
            let problem = ended.calls.problem().filter(|_| gave_up);
            let spoken = if gave_up { ended.whole_sentences() } else { ended.spoken() };
            if let Some(said) = self.speaker.cut_off(turn)
                && let Some(more) = spoken.strip_prefix(&words(said.lines()))
                && !words(line.unwrap_or_default().lines()).contains(more.trim())
            {
                return fail(format!(
                    "no speaker took the answer to {turn}, and {more:?} did not follow on the line"
                ));
            }
            if let Some(problem) = problem {
                let known = self.outage.is_some_and(|outage| outage.is_known(problem));
                if let Some(wrong) = step.misses(ended, problem, known) {
                    return fail(format!("{turn} {wrong} {:?}", step.words));
                }
                if let Some(outage) = self.outage.as_mut()
                    && step.words.contains(cause(problem))
                {
                    outage.tells(problem);
                }
            }
        }
        if let Some((wrong, turn)) = step.wrong {
            return fail(format!("the answer to {turn} {wrong}: {:?}", step.words));
        }
        let panel = self.hud.as_ref().and_then(|hud| hud.panel.as_ref());
        let panel = if let Some(HudPanel::Markdown(text)) = panel { text.get() } else { "" };
        for asked in self.asked.iter().chain(&step.ended).filter(|asked| !asked.is_stopped()) {
            let shown = [step.words.as_str(), line.unwrap_or_default(), panel];
            if let Some(left) =
                shown.into_iter().find_map(|shown| asked.messages.left_in(&asked.text, shown))
            {
                let turn = asked.turn;
                return fail(format!("the answer to {turn} came anew, and {left:?} is still told"));
            }
        }
        if let Some(turn) = step.unspoken {
            return fail(format!("the HUD's line has an answer to {turn} that she did not say"));
        }
        if let Some(turn) = step.taken
            && (self.speaker.gone() || !step.earcon)
        {
            let cued = line == Some(CUE);
            let older_stays = step.unsure && step.earcon && line.is_some() && !step.shown;
            if !cued && !older_stays {
                return fail(format!("{turn} was taken for the brain and nothing said so"));
            }
            if let Some(routed) = &mut self.routed {
                routed.cued = cued;
            }
        }
        if let (Some(routed), Some(_), Some(calls)) = (&mut self.routed, step.taken, step.calls) {
            routed.calls = calls;
        }
        if let Err(detail) = self.speaker.check(now_ms, self.hud.as_ref()) {
            return fail(detail);
        }
        // For talk that may not be for Eileen, the words that nobody heard are worth more.
        let may_give_way = self.asked.as_ref().is_some_and(|asked| asked.unsure);
        let gives_way = may_give_way && self.speaker.left_words();
        if step.cued && !gives_way && line.is_some_and(|line| line != CUE) {
            return fail(format!("a question is asked with {line:?} in place of the cue"));
        }
        let asked = self.asked.as_ref().map(|asked| asked.turn.to_string());
        if !waiting.iter().eq(asked.iter()) {
            return fail(format!(
                "the core waits for {waiting:?}, and the brain was asked {asked:?}"
            ));
        }
        if step.sent
            && let Some(asked) = &self.asked
            && !due.any(|input| matches!(input, Input::Brain(event) if asked.ended_by(event)))
        {
            let Asked { turn, instance, .. } = asked;
            return fail(format!("{turn} went to brain process {instance}, which never ends it"));
        }
        let mut trying_again = None;
        if let Some(asked @ Asked { turn, calls, .. }) = &self.asked {
            if calls.last_too_long(now_ms) {
                return fail(format!("{turn} still waits for an answer at {now_ms} ms: {calls:?}"));
            }
            let tries = calls.go_on() && !asked.is_stopped();
            trying_again = calls.problem().filter(|_| tries).map(trying);
            // Her own words are worth more, and may be older for talk that is not for Eileen.
            let words = asked.in_words || asked.unsure;
            let has_words = line.is_some_and(|line| words && !is_waiting(line));
            if trying_again.is_some() && line != trying_again && !has_words {
                return fail(format!(
                    "{line:?} does not say that {turn} is tried again: {calls:?}"
                ));
            }
        }
        if line.is_some_and(|line| line.ends_with(TRYING)) && line != trying_again {
            return fail(format!("the HUD says {line:?}, and nothing is tried again for that"));
        }
        match self.routed {
            Some(Routed { turn, at_ms, .. }) if now_ms > at_ms.saturating_add(ASKED_WITHIN_MS) => {
                fail(format!("{turn} was for the brain at {at_ms} ms and not asked by {now_ms} ms"))
            }
            Some(_) | None => Ok(()),
        }
    }
}
