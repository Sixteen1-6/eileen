//! The stand-in for the speech models (`--stub FILE`, BUILD.md section 4.7), for tests and for a
//! PC without the models. The audio decides when someone speaks, the file decides what they say,
//! and Eileen's voice is a tone.
//!
//! The file holds one turn a line, taken in the order the turns open; a blank line is skipped. A
//! turn is sound louder than [`SPEECH_WITHIN_DB`], so the same file works with a recorded WAV and
//! with a real microphone. Everything from there on is the real process: the stub only stands in
//! for the engines behind [`Listening`], so the turns, the partials, the pipe and its heartbeat
//! are the ones the models will run under.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;
use std::{fs, io};

use eileen_contracts::ids::{SpeakId, TraceCtx, TurnId};
use eileen_contracts::speech::{
    AUDIO_FRAME_SAMPLES, LanguageSupport, PcmHeader, SpeechCheck, SpeechCmd, SpeechCommandFrame,
    SpeechEventFrame, VoiceEvent,
};

use crate::listen::{Heard, MintTurn, Recognizer, VoiceActivity, level_below_full_scale};
use crate::pipe::{AudioIn, Replies, ReplyError, Stages};
use crate::stages::{Engines, Listening};
use crate::turn::{TurnDetector, Vote};

/// A window this near full scale, in dB, is speech: quieter than a person at a desk, louder than
/// the room.
const SPEECH_WITHIN_DB: u8 = 45;

/// A word of the turn's line is heard every this many windows, about five a second.
const WINDOWS_PER_WORD: u32 = 6;

/// How sure the stub is of every turn, percent.
const SURE_PCT: u8 = 95;

/// The rate playback takes.
const SAMPLE_RATE: u32 = 24_000;

/// The tone's samples for a character: 15 characters a second, as people speak.
const SAMPLES_PER_CHAR: usize = 1_600;

/// The longest clause, 20 s, which still fits one PCM frame.
const CLAUSE_MAX: usize = 20 * 24_000;

/// What the next turns say, shared by every source's recognizer.
#[derive(Debug, Clone, Default)]
pub(crate) struct Script(Rc<RefCell<VecDeque<String>>>);

impl Script {
    /// Reads the lines of the file at `path`.
    ///
    /// # Errors
    ///
    /// When it cannot be read or is not UTF-8.
    pub(crate) fn load(path: &Path) -> io::Result<Self> {
        Ok(Self::new(&fs::read_to_string(path)?))
    }

    fn new(text: &str) -> Self {
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        Self(Rc::new(RefCell::new(lines.map(str::to_owned).collect())))
    }

    fn next(&self) -> String {
        self.0.borrow_mut().pop_front().unwrap_or_else(|| {
            tracing::warn!("the stub's file has no line left, so this turn says nothing");
            String::new()
        })
    }

    /// Gives back the line of a turn that was lost, for the turn that comes instead.
    fn give_back(&self, line: String) {
        self.0.borrow_mut().push_front(line);
    }
}

/// Speech wherever there is sound.
#[derive(Debug)]
pub(crate) struct Loud;

impl VoiceActivity for Loud {
    fn speech_probability(&mut self, window: &[i16; AUDIO_FRAME_SAMPLES]) -> f32 {
        if level_below_full_scale(window) <= SPEECH_WITHIN_DB { 1.0 } else { 0.0 }
    }

    fn reset(&mut self) {}

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

/// Hears the script's next line in each turn, word by word while the sound lasts and the rest of
/// it when the sound stops.
#[derive(Debug)]
pub(crate) struct Lines {
    script: Script,
    /// The turn's line, from its first window on.
    line: Option<String>,
    /// The bytes of it heard so far.
    heard: usize,
    /// The windows of the turn so far.
    windows: u32,
}

impl Lines {
    const fn new(script: Script) -> Self {
        Self { script, line: None, heard: 0, windows: 0 }
    }
}

impl Recognizer for Lines {
    fn accept(&mut self, _window: &[i16; AUDIO_FRAME_SAMPLES]) {
        let line = self.line.get_or_insert_with(|| self.script.next());
        self.windows += 1;
        if self.windows.is_multiple_of(WINDOWS_PER_WORD) {
            let rest = line.get(self.heard..).unwrap_or_default();
            let word = rest.trim_start();
            let end = word.find(char::is_whitespace).unwrap_or(word.len());
            self.heard += rest.len() - word.len() + end;
        }
    }

    fn settle(&mut self) {
        self.heard = self.line.as_ref().map_or(0, String::len);
    }

    fn partial(&self) -> (&str, bool) {
        let line = self.line.as_deref().unwrap_or_default();
        (line.get(..self.heard).unwrap_or_default(), self.heard == line.len())
    }

    fn finish(&mut self) -> Heard {
        (self.heard, self.windows) = (0, 0);
        Heard { text: self.line.take().unwrap_or_default(), confidence_pct: SURE_PCT }
    }

    fn reset(&mut self) {
        (self.heard, self.windows) = (0, 0);
        if let Some(line) = self.line.take().filter(|line| !line.is_empty()) {
            self.script.give_back(line);
        }
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

impl Engines for Script {
    type Vad = Loud;
    type Asr = Lines;

    fn streams(&mut self, _source: u16) -> (Loud, Lines) {
        (Loud, Lines::new(self.clone()))
    }
}

/// Every pause ends a turn that has its words.
#[derive(Debug)]
pub(crate) struct EveryPause;

impl TurnDetector for EveryPause {
    fn vote(&mut self, _audio: &[i16], _partial: &str) -> Vote {
        Vote { complete: true, smart_turn_pct: SURE_PCT }
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

/// The stages of `--stub`: the script behind the real listening, and the tone.
pub(crate) struct Stub<M> {
    listening: Listening<Script, EveryPause, M>,
    /// The utterance last spoken, and its next clause's number: the core numbers a reply's
    /// clauses on across the commands that bring them.
    speaking: Option<(SpeakId, u16)>,
}

impl<M: MintTurn> Stub<M> {
    pub(crate) const fn new(script: Script, mint: M) -> Self {
        Self { listening: Listening::new(script, EveryPause, mint), speaking: None }
    }

    /// Answers a `Speak` as an engine does: each clause's sound, then that it is ready, and at
    /// the end that all of them are. About 40 s of sound can wait for the core; a clause past
    /// that is not spoken and nor is any after it, which the core then shows instead.
    fn speak(&mut self, ctx: TraceCtx, speak: SpeakId, clauses: &[String], to: &mut Replies<'_>) {
        let mut clause = match self.speaking {
            Some((last, next)) if last == speak => next,
            _ => 0,
        };
        for text in clauses {
            if let Err(why) = say(ctx, speak, clause, text, to) {
                tracing::warn!(%why, "the stub leaves the rest of the reply unspoken");
                break;
            }
            clause = clause.saturating_add(1);
        }
        self.speaking = Some((speak, clause));
        answer(ctx, VoiceEvent::SpeakDone { speak }, to);
    }
}

/// Sends the sound of one clause, then that it is ready.
fn say(
    ctx: TraceCtx,
    speak: SpeakId,
    clause: u16,
    text: &str,
    to: &mut Replies<'_>,
) -> Result<(), ReplyError> {
    let chars = text.chars().count();
    let tone = tone(chars.saturating_mul(SAMPLES_PER_CHAR).clamp(1, CLAUSE_MAX));
    let count = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
    let event =
        VoiceEvent::ClauseReady { speak, clause, chars: count(chars), samples: count(tone.len()) };
    to.pcm(PcmHeader { speak, clause, sample_rate: SAMPLE_RATE }, tone)?;
    to.event(SpeechEventFrame { ctx, span: 0, event })
}

fn answer(ctx: TraceCtx, event: VoiceEvent, to: &mut Replies<'_>) {
    if let Err(why) = to.event(SpeechEventFrame { ctx, span: 0, event }) {
        tracing::warn!(%why, "the stub's answer was not sent");
    }
}

/// A soft triangle wave of 240 Hz, about 30 dB below full scale, from a zero on.
fn tone(samples: usize) -> Vec<i16> {
    let wave = (0..100_i16).map(|at| match at {
        0..25 => at * 70,
        25..75 => (50 - at) * 70,
        _ => (at - 100) * 70,
    });
    wave.cycle().take(samples).collect()
}

impl<M: MintTurn> Stages for Stub<M> {
    fn audio(&mut self, frame: AudioIn, replies: &mut Replies<'_>) {
        self.listening.audio(frame, replies);
    }

    fn command(&mut self, frame: SpeechCommandFrame, replies: &mut Replies<'_>) {
        let SpeechCommandFrame { ctx, span: _, cmd } = frame;
        match cmd {
            SpeechCmd::Speak { speak, clauses, .. } => self.speak(ctx, speak, &clauses, replies),
            SpeechCmd::Check { request, check: _ } => {
                let reason = "the stub has no models to check with".to_owned();
                let result = SpeechCheck::Unavailable { reason };
                answer(ctx, VoiceEvent::CheckResult { request, result }, replies);
            }
            // An embedding made up here would match things at random, so none is sent.
            SpeechCmd::Embed { .. } => tracing::debug!("the stub makes no embedding"),
            // Nothing to set, load or learn, and what was synthesized is already on its way: the
            // core drops what it does not want of it.
            SpeechCmd::Cancel { .. }
            | SpeechCmd::Resume { .. }
            | SpeechCmd::SetMode(_)
            | SpeechCmd::SetHotwords { .. }
            | SpeechCmd::LoadModel { .. }
            | SpeechCmd::UnloadModel { .. }
            | SpeechCmd::Enroll { .. }
            | SpeechCmd::CloneFromRecording { .. }
            | SpeechCmd::DeleteVoice { .. } => {}
        }
    }

    fn open_turn(&self) -> Option<TurnId> {
        self.listening.open_turn()
    }
}

#[cfg(test)]
mod tests;
