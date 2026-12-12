//! End of turn for one audio source (BUILD.md sections 2.2 and 2.8). Silence is measured
//! in captured audio, so even frames replayed at load time keep their original timing.

use std::collections::VecDeque;
use std::time::Duration;

use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, LanguageSupport, TurnEndReason};

/// A speech pipe frame holds 512 samples at 16 kHz.
const FRAME_MS: u32 = 32;
const VOTE_AFTER_MS: u32 = 200;
const HISTORY_SAMPLES: usize = 8 * 16_000;

/// The model owns its threshold. The rounded score is for reporting the decision.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Vote {
    pub(crate) complete: bool,
    pub(crate) smart_turn_pct: u8,
}

/// The end-of-turn engine. The audio is the most recent eight seconds of the turn, or
/// the whole turn if shorter. An engine needing padding supplies its own.
pub(crate) trait TurnDetector {
    fn vote(&mut self, audio: &[i16], partial: &str) -> Vote;
    fn languages(&self) -> LanguageSupport;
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
pub(crate) struct Turn {
    audio: VecDeque<i16>,
    silence_ms: u32,
    vote: Option<Vote>,
}

impl Default for Turn {
    fn default() -> Self {
        Self { audio: VecDeque::with_capacity(HISTORY_SAMPLES), silence_ms: 0, vote: None }
    }
}

impl Turn {
    /// Discard the open turn on a break in capture and after each decision.
    pub(crate) fn reset(&mut self) {
        self.audio.clear();
        self.silence_ms = 0;
        self.vote = None;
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
        if self.audio.len() == HISTORY_SAMPLES {
            self.audio.drain(..AUDIO_FRAME_SAMPLES);
        }
        self.audio.extend(samples);
        if speech {
            self.silence_ms = 0;
            self.vote = None;
            return None;
        }

        self.silence_ms += FRAME_MS;
        if self.silence_ms < VOTE_AFTER_MS {
            return None;
        }
        let vote =
            *self.vote.get_or_insert_with(|| detector.vote(self.audio.make_contiguous(), partial));
        if !vote.complete {
            return None;
        }
        let end = End {
            reason: TurnEndReason::SmartTurn,
            silence_ms: self.silence_ms,
            smart_turn_pct: vote.smart_turn_pct,
        };
        self.reset();
        Some(end)
    }
}

#[cfg(test)]
mod tests;
