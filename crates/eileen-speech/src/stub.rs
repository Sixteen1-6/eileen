//! The stand-in for the speech models (`--stub FILE`, BUILD.md section 4.7), for tests and for a
//! PC without the models. The audio decides when someone speaks, the file decides what they say,
//! and Eileen's voice is a tone.
//!
//! The file holds one turn a line, taken in the order the turns open; a blank line is skipped, and
//! a process that is started again begins at the first. A turn is sound louder than
//! [`SPEECH_WITHIN_DB`] and goes on until the silence cap of section 2.8, since no pause tells the
//! stub that a sentence is over. So the same file works with a recorded WAV and, in a quiet room,
//! with a real microphone; noise over that level is heard as someone speaking.
//!
//! A line may begin with what the judge of unnamed speech says of it, `@no`, `@unsure` or `@yes`, as
//! in `@no want coffee?`, which is not heard. It holds for the line's words, so the same words later
//! in the file need no other. A file without such a mark has no judge.
//!
//! Everything from there on is the real process. The stub stands in for the models only: [`Lines`]
//! is a [`Decoder`] on the recognizer's own thread (`asr`), [`Tone`] a [`Synth`] on the voice's
//! (`voice`) and [`Marked`] the judge's model on its own (`judge`), so the turns, the partials, the
//! speaking rules, the threads, the pipe and its heartbeat are the ones the models run under. A turn
//! that is lost before its words were whole, by a break in capture say, gives its line back to the
//! next one.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use std::{fs, io};

use eileen_contracts::speech::{
    AUDIO_FRAME_SAMPLES, JUDGE_CHARS, Judgement, LanguageSupport, SaidBefore,
};

use crate::decoder::{DecodeError, Decoder, Flushed};
use crate::judge::Verdicts;
use crate::lane::Beat;
use crate::listen::{Heard, VoiceActivity, level_below_full_scale};
use crate::synth::{Clause, Stop, Synth, SynthError};
use crate::turn::{Ballot, TurnDetector, Vote};

/// A window this near full scale, in dB, is speech: quieter than a person at a desk, louder than
/// the room.
const SPEECH_WITHIN_DB: u8 = 45;

/// A word of the turn's line is heard every this many windows, about five a second.
const WINDOWS_PER_WORD: u32 = 6;

/// How sure the stub is of every turn, percent.
const SURE_PCT: u8 = 95;

/// The longest line, in bytes: minutes of talk, and an `EndOfTurn` with it still fits its frame.
const LINE_MAX: usize = 4_096;

/// The tone's samples for a character: 15 characters a second, as people speak.
const SAMPLES_PER_CHAR: usize = 1_600;

/// The longest clause, 20 s.
const CLAUSE_MAX: usize = 20 * 24_000;

/// What the next turns say, shared by every source's recognizer, on whichever thread it runs.
#[derive(Debug, Clone, Default)]
pub(crate) struct Script {
    lines: Arc<Mutex<VecDeque<String>>>,
    marked: Marked,
}

impl Script {
    /// Reads the lines of the file at `path`.
    ///
    /// # Errors
    ///
    /// When it is no regular file, cannot be read, is not UTF-8, or has a line over
    /// [`LINE_MAX`].
    pub(crate) fn load(path: &Path) -> io::Result<Self> {
        // Reading a named pipe would wait for a writer before the core hears anything.
        if !fs::metadata(path)?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "it is not a file"));
        }
        Self::new(&fs::read_to_string(path)?).map_err(|line| {
            let why = format!("line {line} is longer than {LINE_MAX} bytes");
            io::Error::new(io::ErrorKind::InvalidData, why)
        })
    }

    /// The script `text` holds, or the number of a line that is too long.
    fn new(text: &str) -> Result<Self, usize> {
        // Windows' Notepad can put a byte order mark first.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let lines = text.lines().map(str::trim);
        if let Some(long) = lines.clone().position(|line| line.len() > LINE_MAX) {
            return Err(long + 1);
        }
        let (mut said, mut marked) = (VecDeque::new(), Vec::new());
        for line in lines.filter(|line| !line.is_empty()) {
            let mark = line.split_once(char::is_whitespace);
            let mark = mark.and_then(|(mark, line)| Some((judgement(mark)?, line.trim_start())));
            let line = mark.map_or(line, |(_, line)| line).to_owned();
            // The judge hears the end of a long line only.
            let unheard = line.chars().count().saturating_sub(JUDGE_CHARS);
            let heard = || line.chars().skip(unheard).collect();
            marked.extend(mark.map(|(verdict, _)| (heard(), verdict)));
            said.push_back(line);
        }
        Ok(Self { lines: Arc::new(Mutex::new(said)), marked: Marked(marked.into()) })
    }

    /// The judge of the lines that have a mark, when any has one.
    pub(crate) fn marked(&self) -> Option<Marked> {
        (!self.marked.0.is_empty()).then(|| self.marked.clone())
    }

    fn lines(&self) -> MutexGuard<'_, VecDeque<String>> {
        self.lines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next(&self) -> String {
        self.lines().pop_front().unwrap_or_else(|| {
            tracing::warn!("the stub's file has no line left, so this turn says nothing");
            String::new()
        })
    }

    /// Gives back the line of a turn that was lost, for the turn that comes instead.
    fn give_back(&self, line: String) {
        self.lines().push_front(line);
    }
}

/// What the mark `mark` has the judge say.
fn judgement(mark: &str) -> Option<Judgement> {
    match mark {
        "@no" => Some(Judgement::No),
        "@unsure" => Some(Judgement::Unsure),
        "@yes" => Some(Judgement::Yes),
        _ => None,
    }
}

/// The lines with a mark, and what the judge says of words that end with one. It is not sure of any
/// other.
#[derive(Debug, Clone, Default)]
pub(crate) struct Marked(Arc<[(String, Judgement)]>);

impl Verdicts for Marked {
    fn verdict(&mut self, said: &str, _before: &[SaidBefore]) -> Result<Judgement, String> {
        let ends = self.0.iter().filter(|(line, _)| said.ends_with(line.as_str()));
        let longest = ends.max_by_key(|(line, _)| line.len());
        Ok(longest.map_or(Judgement::Unsure, |&(_, verdict)| verdict))
    }
}

/// Speech wherever there is sound.
#[derive(Debug)]
pub(crate) struct Loud;

impl VoiceActivity for Loud {
    fn speech_probability(&mut self, window: &[i16; AUDIO_FRAME_SAMPLES]) -> f32 {
        if level_below_full_scale(window) <= SPEECH_WITHIN_DB { 1.0 } else { 0.0 }
    }

    fn failures(&self) -> u32 {
        0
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
/// it when the turn is decoded to its end, on the recognizer's thread.
#[derive(Debug)]
pub(crate) struct Lines(Script);

impl Lines {
    pub(crate) const fn new(script: Script) -> Self {
        Self(script)
    }
}

/// A turn's line, which goes back to the script when the last copy of a turn that was never
/// decoded to its end is dropped.
#[derive(Debug)]
struct Claim {
    line: String,
    script: Script,
    /// Its words were whole once, so they may have reached the core.
    used: AtomicBool,
}

impl Drop for Claim {
    fn drop(&mut self) {
        if !self.used.load(Ordering::Relaxed) && !self.line.is_empty() {
            self.script.give_back(std::mem::take(&mut self.line));
        }
    }
}

/// One turn as the stub hears it.
#[derive(Debug, Clone)]
pub(crate) struct Said {
    claim: Arc<Claim>,
    /// The bytes of the line heard so far.
    heard: usize,
    /// The windows of the turn so far.
    windows: u32,
}

impl Decoder for Lines {
    type State = Said;

    fn open(&self) -> Said {
        let claim =
            Claim { line: self.0.next(), script: self.0.clone(), used: AtomicBool::new(false) };
        Said { claim: Arc::new(claim), heard: 0, windows: 0 }
    }

    fn feed(
        &mut self,
        state: &mut Said,
        _window: &[i16; AUDIO_FRAME_SAMPLES],
    ) -> Result<(), DecodeError> {
        state.windows += 1;
        if state.windows.is_multiple_of(WINDOWS_PER_WORD) {
            let rest = state.claim.line.get(state.heard..).unwrap_or_default();
            let word = rest.trim_start();
            let end = word.find(char::is_whitespace).unwrap_or(word.len());
            state.heard += rest.len() - word.len() + end;
        }
        Ok(())
    }

    fn flush(
        &mut self,
        state: &mut Said,
        _go_on: &mut dyn FnMut() -> bool,
    ) -> Result<Flushed, DecodeError> {
        state.heard = state.claim.line.len();
        state.claim.used.store(true, Ordering::Relaxed);
        Ok(Flushed::Whole)
    }

    fn heard(&self, state: &Said) -> Heard {
        let text = state.claim.line.get(..state.heard).unwrap_or_default().to_owned();
        Heard { text, confidence_pct: SURE_PCT }
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }
}

/// Never says that a turn is over, so each ends with the silence cap. People pause for a quarter
/// of a second inside a sentence ("Eileen, what time is it?"), and a turn that ended there would
/// use up the next line for the rest of it.
#[derive(Debug)]
pub(crate) struct OnlySilence;

impl TurnDetector for OnlySilence {
    fn vote(&mut self, _audio: &[i16], _partial: &str) -> Ballot {
        Ballot::Cast(Vote::NONE)
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

/// Eileen's voice as a tone as long as the clause's words take to say, in one run.
#[derive(Debug)]
pub(crate) struct Tone;

impl Synth for Tone {
    fn say(
        &mut self,
        clause: &Clause,
        beat: &Beat,
        stop: &Stop,
        sink: &mut dyn FnMut(Vec<i16>, bool) -> bool,
    ) -> Result<(), SynthError> {
        let samples = clause.text.chars().count().saturating_mul(SAMPLES_PER_CHAR).min(CLAUSE_MAX);
        if samples > 0 && !stop.stopped() {
            let sound = beat.call(|| tone(samples));
            sink(sound, true);
        }
        Ok(())
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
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

#[cfg(test)]
mod tests;
