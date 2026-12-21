//! End of turn for one audio source (BUILD.md sections 2.2 and 2.8). Silence is measured
//! in captured audio, so frames replayed at load time keep the length of each silence. A vote that
//! takes time does not keep up with a replay: there the silence cap ends nearly every turn.
//! Smart Turn scored seven of nine synthetic cuts as complete (voice-stack report, section 5).
//! A continuation word therefore holds the turn open even with a high score. The recognizer
//! may revise the partial while it flushes, so only the model vote is cached for the pause.
//! A vote may take longer than a window. The turn goes on meanwhile, and counts it from the first
//! window after it arrives; speaking on takes the question back.

use std::collections::VecDeque;
use std::time::Duration;

use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, LanguageSupport, TurnEndReason};
use tokio::sync::oneshot;
use tokio::sync::oneshot::error::TryRecvError;

/// A speech pipe frame holds 512 samples at 16 kHz.
const FRAME_MS: u32 = 32;
const VOTE_AFTER_MS: u32 = 200;
const SILENCE_CAP_MS: u32 = 1_200;
const CONTINUATION_CAP_MS: u32 = 2_500;
const HISTORY_SAMPLES: usize = 8 * 16_000;

/// The model owns its threshold. The rounded score is for reporting the decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Vote {
    pub(crate) complete: bool,
    pub(crate) smart_turn_pct: u8,
}

impl Vote {
    /// No answer, yet or at all: the silence cap decides.
    pub(crate) const NONE: Self = Self { complete: false, smart_turn_pct: 0 };
}

/// The vote a pause was given, or where it will come. Dropping it tells the engine that nobody
/// waits any more.
#[derive(Debug)]
pub(crate) enum Ballot {
    Cast(Vote),
    Awaited(oneshot::Receiver<Vote>),
}

impl Ballot {
    /// The vote as it stands. An engine that went away without an answer gave none.
    fn so_far(&mut self) -> Vote {
        let vote = match self {
            Self::Cast(vote) => *vote,
            Self::Awaited(answer) => match answer.try_recv() {
                Ok(vote) => vote,
                Err(TryRecvError::Empty) => return Vote::NONE,
                Err(TryRecvError::Closed) => Vote::NONE,
            },
        };
        *self = Self::Cast(vote);
        vote
    }
}

/// The end-of-turn engine. The audio is the most recent eight seconds of the turn, or
/// the whole turn if shorter. An engine needing padding supplies its own.
pub(crate) trait TurnDetector {
    /// Returns at once: it is called between two reads of the pipe, whose heartbeat waits.
    fn vote(&mut self, audio: &[i16], partial: &str) -> Ballot;
    #[cfg_attr(not(test), expect(dead_code, reason = "the core asks once engines report"))]
    fn languages(&self) -> LanguageSupport;
    #[cfg_attr(not(test), expect(dead_code, reason = "the core asks once engines report"))]
    fn measured_cost(&self) -> Option<Duration>;
}

/// The part of `VoiceEvent::EndOfTurn` decided here. The recognizer supplies the final text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct End {
    pub(crate) reason: TurnEndReason,
    pub(crate) silence_ms: u32,
    pub(crate) smart_turn_pct: u8,
}

/// Empty history means no turn is open. No transcript is retained between frames.
#[derive(Debug)]
pub(crate) struct Turn {
    audio: VecDeque<i16>,
    silence_ms: u32,
    ballot: Option<Ballot>,
}

impl Default for Turn {
    fn default() -> Self {
        Self { audio: VecDeque::with_capacity(HISTORY_SAMPLES), silence_ms: 0, ballot: None }
    }
}

impl Turn {
    /// Discard the open turn on a break in capture and after each decision.
    pub(crate) fn reset(&mut self) {
        self.audio.clear();
        self.silence_ms = 0;
        self.ballot = None;
    }

    /// Take one window, its voice activity and the latest recognizer partial. A pause
    /// gets one vote, however many more quiet windows arrive before speech resumes.
    pub(crate) fn frame(
        &mut self,
        samples: &[i16; AUDIO_FRAME_SAMPLES],
        speech: bool,
        partial: &str,
        detector: &mut dyn TurnDetector,
    ) -> Option<End> {
        if !speech && self.audio.is_empty() {
            return None;
        }
        if self.audio.len() + samples.len() > HISTORY_SAMPLES {
            self.audio.drain(..AUDIO_FRAME_SAMPLES);
        }
        self.audio.extend(samples);
        if speech {
            self.silence_ms = 0;
            self.ballot = None;
            return None;
        }

        self.silence_ms += FRAME_MS;
        if self.silence_ms < VOTE_AFTER_MS {
            return None;
        }
        let vote = self
            .ballot
            .get_or_insert_with(|| detector.vote(self.audio.make_contiguous(), partial))
            .so_far();
        let end = End {
            reason: end_reason(self.silence_ms, vote, partial)?,
            silence_ms: self.silence_ms,
            smart_turn_pct: vote.smart_turn_pct,
        };
        if end.reason == TurnEndReason::Silence && matches!(self.ballot, Some(Ballot::Awaited(_))) {
            tracing::info!(silence_ms = end.silence_ms, "the silence cap came before the vote");
        }
        self.reset();
        Some(end)
    }
}

/// A recognizer that has yet to return a word gets the ordinary cap to catch up.
/// A word arriving late can change the cap, but never the time already spent in silence.
fn end_reason(silence_ms: u32, vote: Vote, partial: &str) -> Option<TurnEndReason> {
    // Keep identifiers such as "save_as" intact, but skip stray underscores.
    let mut words = partial
        .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| word.chars().any(char::is_alphanumeric));
    let last = words.next();
    let unfinished = last.is_some_and(|word| continues(word, words));
    let cap = if unfinished { CONTINUATION_CAP_MS } else { SILENCE_CAP_MS };
    if silence_ms >= cap {
        Some(TurnEndReason::Silence)
    } else if vote.complete && last.is_some() && !unfinished {
        Some(TurnEndReason::SmartTurn)
    } else {
        None
    }
}

/// English continuation cues for the conversational recognizer.
fn continues<'a>(last: &'a str, previous: impl Iterator<Item = &'a str> + Clone) -> bool {
    const CUES: &[&str] = &[
        "a", "an", "the", "and", "or", "nor", "but", "because", "if", "unless", "while",
        "although", "whether", "about", "after", "as", "at", "before", "between", "by", "for",
        "from", "in", "into", "near", "of", "on", "onto", "over", "through", "to", "under",
        "until", "with", "without",
    ];
    // "Go on" needs no object. In the other requests the object comes earlier
    // (BUILD.md E4 and section 2.4). "I was working on" alone still needs one.
    const COMPLETE_ENDINGS: &[&str] =
        &["go on", "what am i looking at", "file i was working on", "what are you built on"];

    if !CUES.iter().any(|cue| last.eq_ignore_ascii_case(cue)) {
        return false;
    }
    let reversed = std::iter::once(last).chain(previous);
    !COMPLETE_ENDINGS.iter().any(|ending| {
        let mut words = reversed.clone();
        ending
            .rsplit(' ')
            .all(|expected| words.next().is_some_and(|word| word.eq_ignore_ascii_case(expected)))
    })
}

#[cfg(test)]
mod tests;
