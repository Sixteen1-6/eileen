//! Calls by capture frame (BUILD.md sections 2.8 and 3.3.7): whether speech was heard while
//! another app held the microphone, judged by the numbers of the audio frames it was heard in,
//! not by when its events reach the core.
//!
//! An Audio frame's number counts captured frames from the core's start and never restarts
//! (decision D81), so it places a turn exactly however long the speech process held its events:
//! behind an earlier turn's late words, for room in its outbox, or in a replay of the ring.
//! Judged by arrival, call speech that arrives after the call ends would go out as live speech,
//! and a command said after a call that arrives behind a late end would be dropped as call
//! speech; judged by frame, neither happens.
//!
//! **By overlap.** A turn is call speech when any frame it was heard in meets a call, as the core's
//! rule today is "any of this utterance heard during a call": from [`PRE_ROLL`] frames before its
//! start (the recognizer hears that much from before the onset) to the frame of its end. A turn
//! that began before a call and ran into it is call speech, and so is one whose pre-roll holds
//! the last frames before a release.
//!
//! **Where the frames come from** (decision D107). `SpeechStarted.frame` is the frame the turn's
//! ID was minted at and `EndOfTurn.frame` its last frame, however late each is sent. On
//! `MicInUseElsewhere` the core sends `AudioCmd::MicElsewhere`, and the audio component answers
//! with `VoiceEvent::MicElsewhereAt`, stamped with the next frame it will capture. The core gives
//! each start to [`CallFrames::started`], each stamp to [`CallFrames::taken`] or
//! [`CallFrames::released`], and asks [`CallFrames::ended`] when a turn's end comes.
//!
//! **The order it relies on.** The audio component stamps an edge and forwards it in the same
//! task that forwards the speech process's events, so an edge stamped at frame `x` reaches the
//! core before every event caused by a frame at or after `x`. Events caused before `x` may come
//! after it, late; that is what this type is for.
//!
//! **Margins, and where they end.** The operating system reports a grab after it happens, so a
//! span begins [`TAKE_GUARD`] frames before the take's stamp; a release's stamp is already later
//! than the release. A turn is judged when its end arrives, so a turn whose end arrives before
//! the take's stamp is judged without that call: a turn ended inside the guard is private only if
//! the take overtook its end, and if the take is stamped more than [`TAKE_GUARD`] frames after
//! the real grab, speech in between is judged live. Frames alone are therefore not enough for
//! privacy until that latency is measured on each OS: the core must keep today's arrival rule
//! beside this one (either saying "call" wins), and the outbox its late mark.
//!
//! **Bounded.** At most [`MAX_SPANS`] closed spans are kept; past that the two oldest merge into
//! one covering both and the gap between them, which only makes old audio more private.
//!
//! Prior art (read 2026-12-23): Pipecat's user mute strategies
//! (`src/pipecat/turns/user_mute/function_call_user_mute_strategy.py` at `bf3cf086`) and the
//! core's own first rule judge by arrival: a flag set as frames pass. `LiveKit` Agents rebuilds
//! when speech began as wall time from the VAD's speech and inference durations and the
//! recognizer's audio-relative end times (`livekit-agents/livekit/agents/voice/
//! audio_recognition.py`, `_input_started_at` and `speech_start_time`, at `9592e041`), which
//! clock drift and queueing blur. Home Assistant's assist pipeline numbers each chunk by its
//! position in the stream (`homeassistant/components/assist_pipeline/audio_input.py`,
//! `timestamp_ms += MS_PER_CHUNK`, at `825424ff`). Eileen takes the stream position, as Home
//! Assistant does, already exact in D81's frame numbers, and judges the call's edges in the same
//! numbers rather than in time.

#[cfg(test)]
mod tests;

use std::collections::VecDeque;

use eileen_contracts::ids::TurnId;

/// Frames a span begins before the take's stamp, for the time the operating system takes to
/// report a grab: 512 ms. A placeholder until the shell's notice is measured on each OS.
pub const TAKE_GUARD: u64 = 16;

/// The closed spans kept. Far more than the ring's 180 s can replay calls of.
pub const MAX_SPANS: usize = 32;

/// The frames the recognizer hears from before a turn's start: the speech process's own pre-roll
/// (`PRE_ROLL` in eileen-speech's listener, 320 ms), kept equal by hand.
pub const PRE_ROLL: u64 = 10;

/// One call, in capture frames: `from` up to, not including, `until`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Span {
    from: u64,
    until: u64,
}

/// The frames during which another app held the microphone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct CallFrames {
    /// Closed calls in the order they closed; they may overlap.
    spans: VecDeque<Span>,
    /// The first frame of the call still open.
    open: Option<u64>,
    /// The turn last started and the frame of its earliest start.
    start: Option<(TurnId, u64)>,
}

impl CallFrames {
    /// Another app took the microphone; `frame` is the first frame captured after it was
    /// stamped. A take while a call is open changes nothing. Its guard may reach back into the
    /// last call; spans may overlap.
    pub const fn taken(&mut self, frame: u64) {
        if self.open.is_some() {
            return;
        }
        self.open = Some(frame.saturating_sub(TAKE_GUARD));
    }

    /// The other app gave the microphone back; `frame` is the first frame captured after it
    /// was stamped. With no call open, its take was lost, so the call may have run since the
    /// last one known, or since the first frame.
    pub fn released(&mut self, frame: u64) {
        let from = match self.open.take() {
            Some(from) => from,
            None => self.spans.back().map_or(0, |last| last.until),
        };
        if frame <= from {
            return;
        }
        self.spans.push_back(Span { from, until: frame });
        if self.spans.len() > MAX_SPANS
            && let Some(oldest) = self.spans.pop_front()
            && let Some(next) = self.spans.front_mut()
        {
            next.from = next.from.min(oldest.from);
        }
    }

    /// A start of `turn` heard at `frame`. A start repeated after a pause, or sent again from a
    /// replay, belongs to the same turn and keeps its earliest frame.
    pub fn started(&mut self, turn: TurnId, frame: u64) {
        let frame = match self.start {
            Some((open, from)) if open == turn => from.min(frame),
            Some(_) | None => frame,
        };
        self.start = Some((turn, frame));
    }

    /// Whether `turn`, whose last frame was `end`, was heard during a call, from its start's
    /// frame as [`CallFrames::started`] took it. A turn whose start never came is judged from
    /// its end alone; the core keeps such a turn heard during a call as call speech anyway.
    #[must_use]
    pub fn ended(&self, turn: TurnId, end: u64) -> bool {
        let start = match self.start {
            Some((open, from)) if open == turn => from,
            Some(_) | None => end,
        };
        self.during_call(start, end)
    }

    /// Whether a turn heard from frame `start` (its start's) to frame `end` (its end's) was
    /// heard during a call, its pre-roll included.
    #[must_use]
    pub fn during_call(&self, start: u64, end: u64) -> bool {
        let first = start.saturating_sub(PRE_ROLL);
        let last = end.max(start);
        self.open.is_some_and(|from| last >= from)
            || self.spans.iter().any(|span| first < span.until && last >= span.from)
    }
}
