//! Invariant 19, every question to the brain ends (BUILD.md section 4.7), over the running core's
//! effects and the brain events the world delivers to it. A question is a turn the core routes to
//! the brain, and the user never waits for one in silence:
//!
//! - The step that routes it gives a sign that it was taken: the earcon, or the cue on the HUD's
//!   line ([`CUE`]) while Eileen is muted, in a call or without her speech process. Without a
//!   speaker the earcon is none, and an older line may stay for a question that may not be for
//!   Eileen. Words that the judge of unnamed speech was not sure of, or said nothing about in time,
//!   get no sign: she does not beep at a room that talks.
//! - It is asked, in the step that routes it or, while the device still has to report where
//!   Eileen's own speech stopped, within [`ASKED_WITHIN_MS`]. A newer question or a command may
//!   take its place first. No words take the cue's place as it is asked: they would be older, such
//!   as the rest of the reply that was stopped, and pass for the answer. When the question may not
//!   be for Eileen, what no speaker took of her words does, and the answer to a command that she
//!   had yet to say.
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
//!   and no answer to the question is coming there. Her name said alone does something when it stops
//!   her talking.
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
use eileen_contracts::ids::{Envelope, JobId, SpeakId, TraceCtx, TurnId};
use eileen_contracts::jobs::{CallOrigin, Job, JobKind, JobStatus};
use eileen_contracts::speech::{Judgement, SpeechCmd, VoiceEvent};

use super::anew::Messages;
use super::says_something;
use super::service::{Calls, Outage, cause, cause_named};
use super::speaker::{AFTER_A_CALL, Speaker};
use super::speeds::deep_answer_asked_for;
use crate::parts::UNSURE;

mod check;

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
    /// What the panel shows since the question was asked, and its own answer may say again.
    panel_before: Option<String>,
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

    /// Whether `panel` is still as it was when the question was asked: an older answer's.
    fn is_older(&self, panel: &str) -> bool {
        self.panel_before.as_deref() == Some(panel)
    }

    /// Whether an older answer on `panel` has all of this one, which is for the screen alone.
    fn is_shown_by_older(&self, panel: &str) -> bool {
        let screen = self.text.split_once(SCREEN).map_or("", |(_, screen)| screen).trim();
        let all = self.spoken().is_empty() && says_something(screen) && panel.contains(screen);
        all && self.is_older(panel)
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
    /// The judge of unnamed speech said yes in this step.
    yes: bool,
    /// The question that was routed, whether it may not be for Eileen, and whether the earcon came.
    taken: Option<TurnId>,
    unsure: bool,
    /// The judge was not sure of it either, or was late, so it gets no sign.
    silent: bool,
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
    /// Her name was said alone, which does something if it stops her talking.
    called: bool,
    /// The HUD shows an answer that it did not show before, not even as a part of its line, or "go
    /// on" brought back what the jobs of a call came to.
    shown: bool,
    /// She had yet to say the answer to a command.
    unsaid: bool,
    /// What is wrong with how she goes on with the answer to a question.
    wrong: Option<(&'static str, TurnId)>,
    /// The question whose answer came on the HUD's line while she could have said it.
    unspoken: Option<TurnId>,
    /// The job whose end the bus just heard of, the one that came to something, the one that failed
    /// for a cause outside it, and the question of the deep answer that ended.
    over: Option<JobId>,
    found: Option<JobId>,
    unserved: Option<JobId>,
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
    /// The turn that the judge of unnamed speech was asked about last.
    judged: Option<TurnId>,
    /// She may say the answer to the newest question, and has said none of it.
    aloud: bool,
    /// No call to the model got through since one failed.
    outage: Option<Outage>,
    /// Eileen's speech was stopped, and where is still to be reported.
    stopping: bool,
    /// A command came since, so its answer waits for that.
    commanded: bool,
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

/// What the panel shows, if it is open.
fn panel_of(hud: &HudState) -> Option<&str> {
    if let Some(HudPanel::Markdown(text)) = &hud.panel { Some(text.get()) } else { None }
}

/// Whether the panel of `new` has an answer that `old` did not show.
fn panel_answers(new: &HudState, old: Option<&HudState>) -> bool {
    panel_of(new).is_some_and(says_something) && old.is_none_or(|old| old.panel != new.panel)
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
        let yes = matches!(input, Input::Voice(VoiceEvent::Judged { verdict: Judgement::Yes, .. }));
        self.step = Step { timer: matches!(input, Input::Timer(_)), yes, ..Step::default() };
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
                self.step.replaced |= self.step.called;
                if let Some(asked) = &mut self.asked {
                    asked.coming &= !(self.step.timer && ctx.turn == Some(asked.turn));
                    asked.messages.stops();
                }
            }
            Effect::Speech(SpeechCmd::Speak { speak, clauses, .. }) => {
                self.speaks(ctx, *speak, clauses);
            }
            Effect::Speech(SpeechCmd::Judge { turn, .. }) => self.judged = Some(*turn),
            Effect::Audio(AudioCmd::Earcon(Earcon::Routed)) => {
                self.step.earcon = true;
                // The one for her name said alone tells nothing of the question she works on, whose
                // answer may be on the HUD's line since a mute.
                if self.routed.is_some() {
                    self.aloud = self.listens();
                }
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
                    panel_before: None,
                    acted: false,
                    calls: calls.unwrap_or_default(),
                });
            }
            Effect::Brain(BrainCmd::Interrupt { slot: BrainSlot::Primary }) => {
                self.step.taken_back = self.asked.take();
                let taken_back = self.step.taken_back.as_ref();
                self.step.calls = taken_back.map(|asked| asked.calls.replaced());
                // Text that is new on the HUD says why the core gave up on it, or is about what
                // took its place: the rest of an older reply, say, that "go on" plays.
                let waited = taken_back.is_some_and(|asked| asked.calls.problem().is_some());
                self.step.answering |= waited && !self.step.goes_on && !self.step.replaced;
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

    /// `clauses` go to her voice, for `ctx`.
    fn speaks(&mut self, ctx: TraceCtx, speak: SpeakId, clauses: &[String]) {
        let words = clauses.join(" ");
        if self.step.goes_on {
            self.speaker.goes_on_with(&words);
        }
        self.speaker.says(speak, ctx, clauses);
        if !clauses.iter().any(|clause| says_something(clause)) {
            return;
        }
        let mut wrong = None;
        for asked in self.questions().filter(|asked| ctx.turn == Some(asked.turn)) {
            asked.said.extend([words.as_str(), " "]);
            asked.in_words = true;
            wrong = wrong.or_else(|| asked.messages.says(speak, clauses));
        }
        if self.step.wrong.is_none() {
            self.step.wrong = wrong.zip(ctx.turn);
        }
        self.answered(ctx.turn, &words);
        self.step.replaced |= self.step.goes_on;
    }

    /// Follows an event about `ctx`.
    fn event(&mut self, at_ms: u64, ctx: TraceCtx, event: &BusEvent) {
        if let BusEvent::TurnRouted { route: TurnRoute::Brain, reason } = event {
            // A turn that the core was unsure of is routed again when it ends with no answer.
            if reason != "no_answer" {
                let calls = self.routed.map(|older| older.calls).unwrap_or_default();
                self.routed = ctx.turn.map(|turn| Routed { turn, at_ms, cued: false, calls });
                self.step.taken = ctx.turn;
                self.step.unsure = reason == "addressee_unsure";
                self.step.silent = self.step.unsure && !self.step.yes && ctx.turn == self.judged;
                self.aloud = self.step.silent && self.listens();
                self.step.replaced = true;
                self.step.unsaid = std::mem::take(&mut self.commanded);
                self.speaker.asked();
                if !self.step.unsure {
                    self.speaker.gives_way();
                }
            }
        } else if let BusEvent::TurnRouted { route: TurnRoute::Clarify, .. } = event {
            // It waits for the user's yes to paid credits ([`super::credits`]), in the place of an
            // older one.
            self.routed = None;
            self.step.replaced = true;
            self.speaker.asked();
            self.speaker.gives_way();
        } else if let BusEvent::Heard { .. } = event {
            // The core now takes a question that it was unsure of as meant for Eileen.
            let asked = self.asked.as_mut().filter(|asked| ctx.turn == Some(asked.turn));
            if let Some(asked) = asked.filter(|asked| asked.unsure) {
                asked.taken = true;
                self.speaker.gives_way();
            }
        } else if let BusEvent::TurnRouted { route: TurnRoute::FastPath, reason } = event {
            self.speaker.asked();
            self.commanded = self.stopping;
            match reason.as_str() {
                // These leave a question alone; the last two were refused.
                "unmute" | "unmute_by_hand" | "cancel_by_user_only" => {}
                "called" if !self.stopping => self.step.called = true,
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
            (self.stopping, self.commanded) = (false, false);
            self.speaker.stopped(*speak, *heard_chars);
        } else if let BusEvent::JobCompleted { job, summary, .. } = event {
            self.step.over = Some(*job);
            if says_something(summary.get()) {
                self.step.found = Some(*job);
            }
        } else if let BusEvent::JobFailed { job, error } = event {
            self.step.over = Some(*job);
            self.step.unserved = cause_named(error).map(|_| *job);
        }
    }

    fn listens(&self) -> bool {
        self.hud.as_ref().is_some_and(|hud| hud.mic == MicState::Listening)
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
        // A fan-out tells of its agents that completed in one, and of those that failed for a cause
        // outside them. What nobody asked to look up fails in silence.
        let own = job.spec.parent.is_none();
        let news = if completed {
            job.spec.kind != JobKind::DeepAnswer && own
        } else {
            !job.spec.anticipated && (own || self.step.unserved != Some(job.id))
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
}
