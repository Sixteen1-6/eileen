//! Invariant 11, two speeds (BUILD.md sections 2.3 and 4.7), over the running core's inputs and
//! effects: what becomes of each deep answer the user asked for, against the fast reply of the
//! turn that dispatched it.
//!
//! A deep answer here is a `deep_answer` job whose first saved row, queued, has no parent and
//! is not anticipated (an anticipated one goes only to the cache and a HUD hint). It lands when
//! its `JobCompleted` carries text with a letter or a digit; any other result leaves the panel as
//! it was, with a hint.
//! Once it lands:
//!
//! - It goes to the HUD: at the end of that step the panel holds its text, or the head of it
//!   with the core's cut mark when it is longer than the panel.
//! - It replaces the fast reply: a fast reply of the dispatching turn that had not started
//!   when the answer landed never starts. One already playing goes on, and a pause and resume
//!   keep its utterance.
//! - The user never hears both in full: no utterance of the job holds more than two of the
//!   answer's pieces (its sentences, and the text after the last one), counting every clause
//!   the utterance is given, and the answer's text is said in at most one utterance. An answer
//!   of two pieces or fewer is its own brief, so only a longer one can break the first rule.
//! - An interruption sends it to the HUD: if it lands while the user talks, its text is never
//!   said. A short line that only points to the panel holds none of it and may still come.
//!
//! The user talks while a speech turn is open, as the core hears it: from a `SpeechStarted`
//! (or, during a call, a `Partial` or `SpeechEnded`) until that turn's own `EndOfTurn`, a
//! newer turn, a mute, or the speech process going down. A pause inside the turn
//! (`SpeechEnded`) keeps it open. As in the core, a closed turn stays closed: an ended turn,
//! one cut off, and one whose events came while muted, since those are recognition events
//! queued before capture stopped.

use std::collections::VecDeque;

use eileen_contracts::bus::{BusEvent, SpeakCause};
use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, Record};
use eileen_contracts::hud::HudPanel;
use eileen_contracts::ids::{Envelope, JobId, SpeakId, TraceCtx, TurnId};
use eileen_contracts::jobs::{Job, JobKind, JobStatus};
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};

use super::{Violation, says_something};

/// How many deep answers the watch follows; past this the oldest is let go. A landed answer
/// is kept so a stale fast reply of its turn is still caught.
const FOLLOWED: usize = 32;
/// How many of the latest turns whose fast reply started it remembers, so a deep answer
/// accepted after its turn's reply began knows that it did.
const RECENT: usize = 8;
/// How many closed speech turns it remembers. The core keeps 8, and remembering more only
/// leaves a late start uncounted, so the watch never calls the user talking where the core
/// could not hear them.
const CLOSED: usize = 32;
/// What the core puts at the end of a panel it cut to fit.
const CUT: &str = " ...";

/// One deep answer the user asked for.
#[derive(Debug, Clone)]
struct Deep {
    job: JobId,
    /// The turn that dispatched it, whose fast reply it may replace.
    turn: TurnId,
    /// Whether that turn's fast reply has started.
    fast_started: bool,
    /// Set when it lands.
    landed: Option<Landed>,
    /// How many utterances held its text.
    said: u8,
}

/// A deep answer as it landed.
#[derive(Debug, Clone)]
struct Landed {
    text: String,
    /// The user was talking.
    talking: bool,
    /// The fast reply had started.
    fast_started: bool,
}

/// The utterance on the floor, when a landed deep answer's job owns it.
#[derive(Debug, Clone)]
struct Utterance {
    speak: SpeakId,
    job: JobId,
    /// Its text as `Speaking` gave it.
    first: String,
    /// Every clause `Speak` has given it since, in order.
    clauses: String,
    /// Whether it was counted as saying the answer.
    counted: bool,
}

/// What invariant 11 keeps between steps.
#[derive(Debug, Default)]
pub(crate) struct SpeedsWatch {
    deep: VecDeque<Deep>,
    /// The latest turns whose fast reply started, newest last.
    replied: VecDeque<TurnId>,
    /// The open speech turn: while there is one, the user is talking.
    hearing: Option<TurnId>,
    /// Speech turns whose late events no longer count, newest last.
    closed: VecDeque<TurnId>,
    muted: bool,
    /// Another app uses the microphone.
    elsewhere: bool,
    /// The text the HUD's panel shows, from the latest HUD state.
    panel: Option<String>,
    utterance: Option<Utterance>,
}

impl SpeedsWatch {
    const N: u8 = 11;
    pub(crate) const NAME: &'static str = "deep_answers_replace_or_go_to_the_hud";

    fn fail(detail: String) -> Result<(), Violation> {
        Err(Violation::new(Self::N, Self::NAME, detail))
    }

    /// The core restarted from a snapshot that holds `muted`. The jobs it followed ended with
    /// the old core, and the new one hears no turn yet and knows none it closed, since its
    /// snapshot keeps no turns. Whether another app holds the microphone is told to the new
    /// core again, and until then the watch takes it as free, which only leaves call speech
    /// unheard.
    pub(crate) fn core_restarted(&mut self, muted: bool) {
        *self = Self { muted, ..Self::default() };
    }

    /// Follows an input before the core steps on it: which speech turn is open.
    pub(crate) fn input(&mut self, input: &Input) {
        match input {
            Input::Sidecar(SidecarId::Speech, SidecarEvent::Exited { .. }) => self.cut_off(),
            Input::Activity(ActivityEvent::MicInUseElsewhere(taken)) => self.elsewhere = *taken,
            Input::Voice(event) => self.voice(event),
            Input::Sidecar(..)
            | Input::Activity(_)
            | Input::Playback(_)
            | Input::Brain(_)
            | Input::Worker(..)
            | Input::Hook(..)
            | Input::ToolCall(_)
            | Input::ToolResult(..)
            | Input::Learn(_)
            | Input::User(_)
            | Input::Memory(_)
            | Input::Settings(_)
            | Input::Store(_)
            | Input::Timer(_)
            | Input::Machine(_) => {}
        }
    }

    /// A speech process event, in the core's order: anything while muted closes its turn,
    /// nothing reopens a closed one, a start opens its turn, and so does any sign of speech
    /// during a call, when a start can be lost.
    fn voice(&mut self, event: &VoiceEvent) {
        match event {
            VoiceEvent::SpeechStarted { turn, .. }
            | VoiceEvent::Partial { turn, .. }
            | VoiceEvent::SpeechEnded { turn }
                if self.muted =>
            {
                self.close(*turn);
            }
            VoiceEvent::SpeechStarted { turn, .. }
            | VoiceEvent::Partial { turn, .. }
            | VoiceEvent::SpeechEnded { turn }
                if self.closed.contains(turn) => {}
            VoiceEvent::SpeechStarted { turn, .. } => self.hear(*turn),
            VoiceEvent::Partial { turn, .. } | VoiceEvent::SpeechEnded { turn }
                if self.elsewhere =>
            {
                self.hear(*turn);
            }
            VoiceEvent::EndOfTurn { turn, .. } => self.close(*turn),
            VoiceEvent::Partial { .. }
            | VoiceEvent::SpeechEnded { .. }
            | VoiceEvent::Calibration(_)
            | VoiceEvent::BargeInWindow { .. }
            | VoiceEvent::ClauseReady { .. }
            | VoiceEvent::SpeakDone { .. }
            | VoiceEvent::Embedding { .. }
            | VoiceEvent::CheckResult { .. }
            | VoiceEvent::SpeakerMatch { .. }
            | VoiceEvent::Health { .. }
            | VoiceEvent::VoiceLost { .. }
            | VoiceEvent::Judge(_)
            | VoiceEvent::Judged { .. }
            | VoiceEvent::MicElsewhereAt { .. } => {}
        }
    }

    /// `turn` is open; a different turn open before it is closed.
    fn hear(&mut self, turn: TurnId) {
        if let Some(open) = self.hearing.filter(|open| *open != turn) {
            self.close(open);
        }
        self.hearing = Some(turn);
    }

    /// Late events for `turn` no longer count.
    fn close(&mut self, turn: TurnId) {
        if self.hearing == Some(turn) {
            self.hearing = None;
        }
        if !self.closed.contains(&turn) {
            if self.closed.len() >= CLOSED {
                self.closed.pop_front();
            }
            self.closed.push_back(turn);
        }
    }

    /// A mute or the speech process going down cuts off the open turn.
    fn cut_off(&mut self) {
        if let Some(open) = self.hearing {
            self.close(open);
        }
    }

    /// Invariant 11 over one step's effects, in order.
    pub(crate) fn step(&mut self, effects: &[Envelope<Effect>]) -> Result<(), Violation> {
        let mut landed = Vec::new();
        for effect in effects {
            if let Some(job) = self.see(effect)? {
                landed.push(job);
            }
        }
        for job in landed {
            let Some(deep) = self.deep.iter().find(|deep| deep.job == job) else { continue };
            let Some(answer) = &deep.landed else { continue };
            let shown = self.panel.as_deref().is_some_and(|panel| {
                panel == answer.text
                    || panel.strip_suffix(CUT).is_some_and(|head| answer.text.starts_with(head))
            });
            if !shown {
                return Self::fail(format!(
                    "deep answer {job} landed and the HUD's panel shows {:?}, not its text",
                    self.panel
                ));
            }
        }
        Ok(())
    }

    /// Follows one effect; returns the deep answer it lands, if it lands one.
    fn see(&mut self, effect: &Envelope<Effect>) -> Result<Option<JobId>, Violation> {
        if let Effect::Persist(Record::JobUpsert(job)) = &effect.body {
            self.saved(job);
        } else if let Effect::Emit(event) = &effect.body {
            return self.event(effect.ctx, event);
        } else if let Effect::Speech(SpeechCmd::Speak { speak, clauses, .. }) = &effect.body {
            if let Some(utterance) = self.utterance.as_mut().filter(|u| u.speak == *speak) {
                for clause in clauses {
                    utterance.clauses.push_str(clause);
                    utterance.clauses.push(' ');
                }
                self.judge()?;
            }
        } else if matches!(
            effect.body,
            Effect::Sidecar(SidecarId::Speech, SidecarCmd::HangDumpThenKill)
        ) {
            self.cut_off();
        } else if let Effect::Hud(state) = &effect.body {
            self.show(state.panel.as_ref());
        }
        Ok(None)
    }

    /// The HUD's panel now: its text when it is the Markdown panel a deep answer fills.
    fn show(&mut self, panel: Option<&HudPanel>) {
        let Some(HudPanel::Markdown(text)) = panel else {
            self.panel = None;
            return;
        };
        if self.panel.as_deref() != Some(text.get().as_str()) {
            self.panel = Some(text.get().clone());
        }
    }

    /// A job's row: the first of a deep answer the user asked for starts following it.
    fn saved(&mut self, job: &Job) {
        let followed = self.deep.iter().any(|deep| deep.job == job.id);
        if job.status != JobStatus::Queued || !deep_answer_asked_for(job) || followed {
            return;
        }
        let turn = job.spec.authorized_by;
        if self.deep.len() >= FOLLOWED {
            self.deep.pop_front();
        }
        let fast_started = self.replied.contains(&turn);
        self.deep.push_back(Deep { job: job.id, turn, fast_started, landed: None, said: 0 });
    }

    /// A bus event; returns the deep answer it lands, if it lands one.
    fn event(&mut self, ctx: TraceCtx, event: &BusEvent) -> Result<Option<JobId>, Violation> {
        if let BusEvent::JobCompleted { job, summary, .. } = event {
            let talking = self.hearing.is_some();
            if let Some(deep) = self.deep.iter_mut().find(|deep| deep.job == *job)
                && deep.landed.is_none()
                && says_something(summary.get())
            {
                let fast_started = deep.fast_started;
                deep.landed = Some(Landed { text: summary.get().clone(), talking, fast_started });
                return Ok(Some(*job));
            }
        } else if let BusEvent::JobFailed { job, .. }
        | BusEvent::JobCancelled { job, .. }
        | BusEvent::JobInterrupted { job, .. } = event
        {
            self.deep.retain(|deep| deep.job != *job || deep.landed.is_some());
        } else if let BusEvent::Speaking { speak, cause, text } = event {
            self.speaking(*speak, ctx, *cause, text)?;
        } else if let BusEvent::MuteChanged { muted } = event {
            self.muted = *muted;
            if *muted {
                self.cut_off();
            }
        }
        Ok(None)
    }

    /// An utterance starts: one a landed deep answer's job owns, or a turn's fast reply.
    fn speaking(
        &mut self,
        speak: SpeakId,
        ctx: TraceCtx,
        cause: SpeakCause,
        text: &str,
    ) -> Result<(), Violation> {
        self.utterance = None;
        if let Some(job) = ctx.job {
            if self.deep.iter().any(|deep| deep.job == job && deep.landed.is_some()) {
                let first = text.to_owned();
                let clauses = String::new();
                self.utterance = Some(Utterance { speak, job, first, clauses, counted: false });
                return self.judge();
            }
            return Ok(());
        }
        let Some(turn) = ctx.turn.filter(|_| cause == SpeakCause::Reply) else { return Ok(()) };
        for deep in self.deep.iter_mut().filter(|deep| deep.turn == turn) {
            if let Some(answer) = &deep.landed
                && !answer.fast_started
            {
                return Self::fail(format!(
                    "turn {turn}'s fast reply started after deep answer {} replaced it: {text:?}",
                    deep.job
                ));
            }
            deep.fast_started = true;
        }
        if !self.replied.contains(&turn) {
            if self.replied.len() >= RECENT {
                self.replied.pop_front();
            }
            self.replied.push_back(turn);
        }
        Ok(())
    }

    /// What the utterance on the floor has said so far, against its job's answer.
    fn judge(&mut self) -> Result<(), Violation> {
        let Some(utterance) = self.utterance.as_mut() else { return Ok(()) };
        let job = utterance.job;
        let Some(deep) = self.deep.iter_mut().find(|deep| deep.job == job) else { return Ok(()) };
        let Some(answer) = &deep.landed else { return Ok(()) };
        let heard = pieces_said(&answer.text, &utterance.first)
            .max(pieces_said(&answer.text, &utterance.clauses));
        if heard > 2 {
            return Self::fail(format!(
                "one utterance said {heard} pieces of deep answer {job}, more than its \
                 two-sentence brief: {:?}",
                utterance.first
            ));
        }
        if heard == 0 || utterance.counted {
            return Ok(());
        }
        utterance.counted = true;
        if answer.talking {
            return Self::fail(format!(
                "deep answer {job} landed while the user was talking and was said anyway: {:?}",
                utterance.first
            ));
        }
        deep.said = deep.said.saturating_add(1);
        if deep.said > 1 {
            return Self::fail(format!("deep answer {job} was said in {} utterances", deep.said));
        }
        Ok(())
    }
}

/// Whether the job is a deep answer that the user waits for: a fan-out's child speaks through its
/// parent, and an anticipated one is only a hint.
pub(super) fn deep_answer_asked_for(job: &Job) -> bool {
    job.spec.kind == JobKind::DeepAnswer && job.spec.parent.is_none() && !job.spec.anticipated
}

/// How many of `answer`'s pieces `said` holds, found in order.
fn pieces_said(answer: &str, said: &str) -> usize {
    let mut rest = said;
    let mut count = 0;
    for piece in pieces(answer) {
        if let Some(at) = rest.find(piece) {
            count += 1;
            rest = rest.get(at.saturating_add(piece.len())..).unwrap_or_default();
        }
    }
    count
}

/// The pieces of `text`, trimmed, in order: each sentence, ending at a `.`, `!` or `?` followed
/// by white space or the end, then the text after the last one. The core ends a sentence at
/// each of these places and at more, so its two-sentence brief never holds three pieces.
fn pieces(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let ends = matches!(c, '.' | '!' | '?')
            && chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if ends {
            let end = at.saturating_add(c.len_utf8());
            found.extend(text.get(start..end).map(str::trim).filter(|piece| !piece.is_empty()));
            start = end;
        }
    }
    found.extend(text.get(start..).map(str::trim).filter(|piece| !piece.is_empty()));
    found
}

#[cfg(test)]
mod tests {
    use super::{pieces, pieces_said};

    #[test]
    fn pieces_are_the_sentences_then_the_rest() {
        let answer = "The bar is open. It is 1.5 km away! Is it? [Menu](https://example.org/a.b)";
        let all =
            ["The bar is open.", "It is 1.5 km away!", "Is it?", "[Menu](https://example.org/a.b)"];
        assert_eq!(pieces(answer), all);
        assert_eq!(pieces("Open until nine"), ["Open until nine"]);
        assert_eq!(pieces_said(answer, "Better answer: The bar is open. It is 1.5 km away!"), 2);
        assert_eq!(pieces_said("Yes. Yes. Yes.", "Better answer: Yes. Yes."), 2, "in order");
        assert_eq!(pieces_said(answer, answer), 4);
    }
}
