//! How long each answer took to start: one `turn.answered` line in the core's log for each turn
//! the person spoke that is answered aloud (BUILD.md section 4.3's "end of speech to first
//! sound"). It is read off the inputs and effects as the driver passes them, and changes none.
//!
//! **`first_sound_ms`** is the time from the end of the person's speech to the first sound of the
//! answer.
//!
//! - *It starts* at the end of the last 32 ms window the speech process counted as speech: when
//!   the turn's last audio frame was captured, less `silence_ms`. No event says when a frame was
//!   captured, but a turn's ID holds the time it was minted, at a frame `SpeechStarted` names,
//!   and each frame after that one is 32 ms of capture. So it starts late, and the number is
//!   short, by the time that frame took to reach the speech process: about 10 ms, and under
//!   250 ms in one that had fallen behind, past which the frame counts as replayed. The sound of
//!   the last word can end up to a window before it.
//! - *It ends* when the answer's first sample was handed to the output device: when the first
//!   report of its playback came, less the audio that report counts, but never before the words
//!   went to the voice. Playback counts a whole buffer as it hands it over, so this is early, and
//!   the number short, by up to the buffer that completed the report, or by more when a late
//!   device takes several at once. What the device then adds before the sample is heard is not
//!   in it.
//!
//! Its parts follow one another, so they add up to it but for the parts of a millisecond each
//! drops: `silence_ms` until the turn ended, `settle_ms` until its final words were here,
//! `words_ms` until the first words of the answer went to the voice (on the brain's route, its
//! first whole clause), and `voice_ms` until they sounded, which has the error of the end.
//!
//! **Which turns have a line:**
//!
//! - One answered with no sound has none, nor has one whose answer was stopped before its first
//!   sound, whatever is said for it later. Nor has an answer of under 50 ms, which playback does
//!   not report and no word fits in.
//! - Only the first answer of a turn counts.
//! - What is said for a job and for no turn is no answer: its announcement at its end, and a deep
//!   answer, the better answer of BUILD.md section 4.3, which has no line. When it takes the place
//!   of a reply the brain had not begun, that turn is answered aloud and has none either.
//! - An earcon is not one either, and is left out: playback reports none. The brain's own first
//!   words are its answer, "let me look" among them.
//! - A turn whose start was heard late (`replayed`) has a line without `first_sound_ms` and
//!   `settle_ms`, since when its speech ended is not known. So has one whose ID is not from the
//!   last second by the wall clock, which was set meanwhile.
//!
//! The line holds the turn's ID, the route and these numbers, and no word of what was said.

use std::collections::BTreeMap;

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::core_io::{Effect, Input, PlaybackEvent};
use eileen_contracts::ids::{Envelope, SpeakId, TurnId};
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};
use eileen_trace::names;

/// The turns kept at once, the oldest let go first: speech nobody answers leaves its turn here.
const MAX_TURNS: usize = 32;

/// One audio frame, in nanoseconds.
const FRAME_NS: u64 = 32_000_000;

const NS_PER_MS: u64 = 1_000_000;

/// The longest a start is on its way: it goes 224 ms after its turn's ID was minted, and counts as
/// replayed from 256 ms later.
const START_WITHIN_US: u64 = 1_000_000;

/// The turns that may still be answered. Every time in here is the driver's monotonic one, in
/// nanoseconds.
#[derive(Debug, Default)]
pub(super) struct Answers(BTreeMap<TurnId, Turn>);

#[derive(Debug)]
struct Turn {
    /// The frame its ID was minted at, and when that was; no time when it is not known.
    minted: (u64, Option<u64>),
    ended: Option<Ended>,
    route: &'static str,
    /// Its first answer, and when the first words of it went to the voice.
    answer: Option<(SpeakId, u64)>,
}

#[derive(Debug, Clone, Copy)]
struct Ended {
    /// When its last frame was captured, if that is known.
    captured: Option<u64>,
    silence: u64,
    /// When its final words reached the core.
    at: u64,
}

impl Answers {
    /// Takes note of an input, stamped, on its way to the core.
    pub(super) fn heard(&mut self, input: &Envelope<Input>) {
        if let Input::Voice(event) = &input.body {
            self.spoken(input, event);
        } else if let Input::Playback(event) = &input.body {
            self.played(*event, input.mono.0);
        }
    }

    fn spoken(&mut self, input: &Envelope<Input>, event: &VoiceEvent) {
        if let VoiceEvent::SpeechStarted { turn, replayed, frame, .. } = event {
            // A turn's start comes again when the person speaks on after a pause.
            if self.0.contains_key(turn) {
                return;
            }
            if self.0.len() >= MAX_TURNS {
                self.0.pop_first();
            }
            let minted = if *replayed { None } else { minted(input, *turn) };
            let minted = (*frame, minted);
            self.0.insert(*turn, Turn { minted, ended: None, route: "none", answer: None });
        } else if let VoiceEvent::EndOfTurn { turn, silence_ms, frame, .. } = event
            && let Some(turn) = self.0.get_mut(turn)
        {
            let (first, minted) = turn.minted;
            let frames = frame.saturating_sub(first).saturating_mul(FRAME_NS);
            let at = input.mono.0;
            // The core routes a turn's first end alone. No frame is captured after it was heard,
            // but a wall clock set back since the ID was minted would say so.
            let ended = Ended {
                captured: minted.map(|minted| minted.saturating_add(frames).min(at)),
                silence: u64::from(*silence_ms) * NS_PER_MS,
                at,
            };
            turn.ended.get_or_insert(ended);
        }
    }

    /// Takes note of a report of playback, each of which counts what the device has been handed.
    fn played(&mut self, event: PlaybackEvent, at: u64) {
        match event {
            PlaybackEvent::Played { speak, samples_played, .. }
            | PlaybackEvent::Paused { speak, samples_played, .. }
            | PlaybackEvent::Stopped { speak, samples_played, .. } => {
                if samples_played > 0 {
                    self.sounded(speak, samples_played, at);
                }
            }
            PlaybackEvent::Drained { .. }
            | PlaybackEvent::DeviceChanged
            | PlaybackEvent::Stalled => {}
        }
    }

    /// Takes note of what the core answered an input with.
    pub(super) fn asked(&mut self, effects: &[Envelope<Effect>]) {
        for effect in effects {
            let Some(turn) = effect.ctx.turn.and_then(|turn| self.0.get_mut(&turn)) else {
                continue;
            };
            if let Effect::Emit(BusEvent::TurnRouted { route, .. }) = &effect.body {
                turn.route = named(*route);
            } else if let Effect::Emit(BusEvent::JobAccepted { .. }) = &effect.body {
                turn.route = "job";
            } else if let Effect::Speech(SpeechCmd::Speak { speak, .. }) = &effect.body {
                turn.answer.get_or_insert((*speak, effect.mono.0));
            }
        }
    }

    /// Logs the turn whose first answer is `speak`, of which `samples` had been played by `at`,
    /// and lets it go.
    fn sounded(&mut self, speak: SpeakId, samples: u32, at: u64) {
        let answered = |turn: &Turn| turn.answer.is_some_and(|(first, _)| first == speak);
        let Some(id) = self.0.iter().find_map(|(id, turn)| answered(turn).then_some(*id)) else {
            return;
        };
        let Some(turn) = self.0.remove(&id) else { return };
        let (Some(ended), Some((_, asked))) = (turn.ended, turn.answer) else { return };
        // The voice speaks at 24 kHz, which is 125,000 ns for each three samples. The count holds
        // the whole buffer just handed over, so it can reach back before the words were asked for.
        let sound = at.saturating_sub(u64::from(samples) * 125_000 / 3).max(asked);
        let ms = |from: u64, to: u64| to.saturating_sub(from) / NS_PER_MS;
        tracing::info!(
            name: names::TURN_ANSWERED,
            turn_id = %id,
            route = turn.route,
            first_sound_ms = ended.captured.map(|last| ms(last.saturating_sub(ended.silence), sound)),
            silence_ms = ended.silence / NS_PER_MS,
            settle_ms = ended.captured.map(|last| ms(last, ended.at)),
            words_ms = ms(ended.at, asked),
            voice_ms = ms(asked, sound),
            "Eileen answered aloud",
        );
    }
}

/// When the ID of `turn`, whose start `input` is, was minted: its own wall time, on the clock of
/// the input's stamps.
fn minted(input: &Envelope<Input>, turn: TurnId) -> Option<u64> {
    let minted_us = i64::try_from(turn.ulid().timestamp_ms()).ok()?.checked_mul(1_000)?;
    let ago_us = u64::try_from(input.at.0.checked_sub(minted_us)?).ok()?;
    (ago_us <= START_WITHIN_US).then(|| input.mono.0.saturating_sub(ago_us * 1_000))
}

/// A route's name in the line; `job` is a turn that has started one by its first sound.
const fn named(route: TurnRoute) -> &'static str {
    match route {
        TurnRoute::FastPath => "fast_path",
        TurnRoute::Act => "act",
        TurnRoute::Replay => "replay",
        TurnRoute::Brain => "brain",
        TurnRoute::Clarify => "clarify",
        TurnRoute::Ignored => "ignored",
        TurnRoute::Dictation => "dictation",
    }
}
