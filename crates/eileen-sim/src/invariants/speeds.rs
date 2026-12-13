//! Invariant 11, two speeds (BUILD.md sections 2.3 and 4.7), over the running core's inputs and
//! effects: what becomes of each deep answer the user asked for, against the fast reply of the
//! turn that dispatched it.
//!
//! A deep answer here is a `deep_answer` job saved with no parent and not anticipated (an
//! anticipated one goes only to the cache and a HUD hint). It lands when its `JobCompleted`
//! carries text; a blank result leaves the panel as it was, with a hint. Once it lands:
//!
//! - It goes to the HUD: the panel holds its text at the end of that step. The simulated
//!   workers' answers fit the panel, so the panel holds the whole text.
//! - It replaces the fast reply: a fast reply of the dispatching turn that had not started
//!   when the answer landed never starts. One already playing goes on, and a pause and resume
//!   keep its utterance.
//! - The user never hears both in full: nothing said for it holds more than two of its
//!   sentences, and its reply is said at most once. An answer of two sentences or fewer is its
//!   own brief, so only a longer one can break this.
//! - An interruption sends it to the HUD: one that lands while the user talks is never said.
//!   The user talks from a `SpeechStarted` until a `SpeechEnded` or `EndOfTurn`, a mute, or
//!   the speech process going down. As in the core, a start counts only for a turn still open:
//!   not one already ended, one cut off by a mute, by speech going down or by a newer turn, nor
//!   one whose events came while muted, since those are recognition events queued before
//!   capture stopped.

use std::collections::VecDeque;

use eileen_contracts::bus::{BusEvent, SpeakCause};
use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{Effect, Input, Record};
use eileen_contracts::hud::HudPanel;
use eileen_contracts::ids::{Envelope, JobId, TraceCtx, TurnId};
use eileen_contracts::jobs::{Job, JobKind, JobStatus};
use eileen_contracts::speech::VoiceEvent;

use super::Violation;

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
    /// How many utterances were said for it as a reply.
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

/// What invariant 11 keeps between steps.
#[derive(Debug, Default)]
pub(crate) struct SpeedsWatch {
    deep: VecDeque<Deep>,
    /// The latest turns whose fast reply started, newest last.
    replied: VecDeque<TurnId>,
    /// The speech turn last started and not closed since.
    hearing: Option<TurnId>,
    /// Speech turns whose late events no longer count, newest last.
    closed: VecDeque<TurnId>,
    talking: bool,
    muted: bool,
    /// The text the HUD's panel shows, from the latest HUD state.
    panel: Option<String>,
}

impl SpeedsWatch {
    const N: u8 = 11;
    pub(crate) const NAME: &'static str = "deep_answers_replace_or_go_to_the_hud";

    fn fail(detail: String) -> Result<(), Violation> {
        Err(Violation::new(Self::N, Self::NAME, detail))
    }

    /// The core restarted from a snapshot that holds `muted`. The jobs it followed ended with
    /// the old core, and the new one hears no turn yet. The closed turns stay closed.
    pub(crate) fn core_restarted(&mut self, muted: bool) {
        let closed = std::mem::take(&mut self.closed);
        *self = Self { closed, muted, ..Self::default() };
    }

    /// Follows an input before the core steps on it: whether the user is talking.
    pub(crate) fn input(&mut self, input: &Input) {
        if let Input::Sidecar(SidecarId::Speech, SidecarEvent::Exited { .. }) = input {
            self.cut_off();
        }
        let Input::Voice(event) = input else { return };
        match event {
            VoiceEvent::SpeechStarted { turn, .. }
            | VoiceEvent::Partial { turn, .. }
            | VoiceEvent::SpeechEnded { turn }
                if self.muted =>
            {
                self.close(*turn);
            }
            VoiceEvent::SpeechStarted { turn, .. } if !self.closed.contains(turn) => {
                if let Some(open) = self.hearing.filter(|open| open != turn) {
                    self.close(open);
                }
                self.hearing = Some(*turn);
                self.talking = true;
            }
            VoiceEvent::SpeechEnded { .. } => self.talking = false,
            VoiceEvent::EndOfTurn { turn, .. } => {
                self.close(*turn);
                self.talking = false;
            }
            VoiceEvent::SpeechStarted { .. }
            | VoiceEvent::Partial { .. }
            | VoiceEvent::Calibration(_)
            | VoiceEvent::BargeInWindow { .. }
            | VoiceEvent::ClauseReady { .. }
            | VoiceEvent::SpeakDone { .. }
            | VoiceEvent::Embedding { .. }
            | VoiceEvent::CheckResult { .. }
            | VoiceEvent::SpeakerMatch { .. }
            | VoiceEvent::Health { .. } => {}
        }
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

    /// A mute or the speech process going down cuts off the turn being heard.
    fn cut_off(&mut self) {
        if let Some(open) = self.hearing {
            self.close(open);
        }
        self.talking = false;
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
            if self.panel.as_deref() != Some(answer.text.as_str()) {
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
        } else if matches!(
            effect.body,
            Effect::Sidecar(SidecarId::Speech, SidecarCmd::HangDumpThenKill)
        ) {
            self.cut_off();
        } else if let Effect::Hud(state) = &effect.body {
            self.panel = None;
            if let Some(HudPanel::Markdown(text)) = &state.panel {
                self.panel = Some(text.get().clone());
            }
        }
        Ok(None)
    }

    /// A job's row: the first of a deep answer the user asked for starts following it.
    fn saved(&mut self, job: &Job) {
        let asked = job.spec.kind == JobKind::DeepAnswer
            && job.spec.parent.is_none()
            && !job.spec.anticipated;
        let followed = self.deep.iter().any(|deep| deep.job == job.id);
        if job.status != JobStatus::Queued || !asked || followed {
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
            let talking = self.talking;
            if let Some(deep) = self.deep.iter_mut().find(|deep| deep.job == *job)
                && deep.landed.is_none()
                && !summary.get().trim().is_empty()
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
        } else if let BusEvent::Speaking { cause, text, .. } = event {
            self.speaking(ctx.turn, ctx.job, *cause, text)?;
        } else if let BusEvent::MuteChanged { muted } = event {
            self.muted = *muted;
            if *muted {
                self.cut_off();
            }
        }
        Ok(None)
    }

    /// An utterance starts: a deep answer's own, or a turn's fast reply.
    fn speaking(
        &mut self,
        turn: Option<TurnId>,
        job: Option<JobId>,
        cause: SpeakCause,
        text: &str,
    ) -> Result<(), Violation> {
        if let Some(job) = job {
            let Some(deep) = self.deep.iter_mut().find(|deep| deep.job == job) else {
                return Ok(());
            };
            let Some(answer) = &deep.landed else { return Ok(()) };
            let heard = sentences_said(&answer.text, text);
            if heard > 2 {
                return Self::fail(format!(
                    "{heard} sentences of deep answer {job} were said, more than its two-sentence \
                     brief: {text:?}"
                ));
            }
            if cause != SpeakCause::Reply {
                return Ok(());
            }
            if answer.talking {
                return Self::fail(format!(
                    "deep answer {job} landed while the user was talking and was said anyway: \
                     {text:?}"
                ));
            }
            deep.said = deep.said.saturating_add(1);
            if deep.said > 1 {
                return Self::fail(format!("deep answer {job} was said {} times", deep.said));
            }
            return Ok(());
        }
        let Some(turn) = turn.filter(|_| cause == SpeakCause::Reply) else { return Ok(()) };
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
}

/// How many of `answer`'s sentences `said` holds, found in order. A sentence ends at a `.`,
/// `!` or `?` followed by white space or the end; text after the last end is no sentence.
fn sentences_said(answer: &str, said: &str) -> usize {
    let mut rest = said;
    let mut count = 0;
    for sentence in sentences(answer) {
        if let Some(at) = rest.find(sentence) {
            count += 1;
            rest = rest.get(at.saturating_add(sentence.len())..).unwrap_or_default();
        }
    }
    count
}

/// The sentences of `text`, trimmed, in order.
fn sentences(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let ends = matches!(c, '.' | '!' | '?')
            && chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if ends {
            let end = at.saturating_add(c.len_utf8());
            if let Some(sentence) = text.get(start..end).map(str::trim)
                && !sentence.is_empty()
            {
                found.push(sentence);
            }
            start = end;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{sentences, sentences_said};

    #[test]
    fn sentences_end_at_a_mark_before_white_space() {
        let answer = "The bar is open. It is 1.5 km away! Is it? [Menu](https://example.org/a.b)";
        assert_eq!(sentences(answer), ["The bar is open.", "It is 1.5 km away!", "Is it?"]);
        assert_eq!(sentences_said(answer, "Better answer: The bar is open. It is 1.5 km away!"), 2);
        assert_eq!(sentences_said("Yes. Yes. Yes.", "Better answer: Yes. Yes."), 2, "in order");
        assert_eq!(sentences_said(answer, answer), 3);
    }
}
