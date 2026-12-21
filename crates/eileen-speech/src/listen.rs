//! Listening on one audio source (BUILD.md sections 2.2 step 2, 2.8 and 3.3.7): voice activity
//! on every window, the turn ID minted at the first onset after the previous end of turn, the
//! recognizer fed while voice activity reports speech with 300 ms of pre-roll before each
//! onset, [`Turn`] deciding the end, and the events the core hears, in order.
//!
//! A turn opens once voice activity has held for [`OPEN_AFTER`] windows in a row, so a click or
//! a cough opens none. Its ID is minted at the run's first window and reported from then on, so
//! the core's ring keeps the run's audio; a run that falls short drops it unsent. Inside an open
//! turn every speech window counts, so the end of turn hears each pause as it is. The windows
//! the recognizer has not heard wait in a pre-roll, and it hears the newest of them before each
//! onset. At each offset the recognizer settles the words it holds, and its partial is read on
//! every window of the turn, so a word that lands in a pause reaches the core and the vote. A
//! capture break drops everything, the open turn included, which the core's `hear` forgets once
//! a new ID arrives. Barge-in windows, the stricter threshold while Eileen speaks and the input
//! gain from calibration come in later parts.

use std::collections::VecDeque;
use std::time::Duration;

use eileen_contracts::ids::{Personal, TurnId};
use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, AudioFlags, LanguageSupport, VoiceEvent};
use tokio::sync::oneshot;

use crate::lane::Unfit;
use crate::pipe::AudioIn;
use crate::turn::{Turn, TurnDetector};

/// The speech probability at which a quiet source starts speaking: Silero VAD's own default.
const ENTER: f32 = 0.5;

/// The probability under which a speaking source falls quiet: Silero's default, 0.15 under
/// [`ENTER`], so a voice that wavers around one threshold does not flicker.
const LEAVE: f32 = 0.35;

/// Speech windows in a row that open a turn: 256 ms, about Silero's 250 ms minimum speech.
const OPEN_AFTER: usize = 8;

/// The windows the recognizer hears from before each onset: 320 ms, the shortest whole number
/// of windows that covers section 2.2's 300 ms pre-roll.
const PRE_ROLL: usize = 10;

/// The unheard windows kept: the pre-roll before a turn's onset and the rest of the run that
/// opens it.
const HELD: usize = PRE_ROLL + OPEN_AFTER - 1;

/// The quietest level a window is given, in dB below full scale; digital silence has no
/// logarithm.
const FLOOR_DB: u8 = 120;

/// One count for each whole dB from full scale down to [`FLOOR_DB`].
const LEVELS: usize = FLOOR_DB as usize + 1;

/// [`AUDIO_FRAME_SAMPLES`] for the level's arithmetic.
const WINDOW_LEN: f64 = 512.0;
const _: () = assert!(AUDIO_FRAME_SAMPLES == 512, "WINDOW_LEN is the window's length");

/// The windows in a row, about a second of them, that voice activity may fail to score before the
/// source counts as deaf. A failed window reads as the one before it, so nothing else would show
/// it.
const DEAF_AFTER: u32 = 30;

/// The probability that each window holds speech.
pub(crate) trait VoiceActivity {
    /// Scores the next window of the source, 0 to 1. Windows come in capture order. One that
    /// cannot be scored gets 0 and counts in `failures`.
    fn speech_probability(&mut self, window: &[i16; AUDIO_FRAME_SAMPLES]) -> f32;
    /// How many of the latest windows, without a scored one between them, could not be scored.
    fn failures(&self) -> u32;
    /// Forgets the audio scored so far, after a break in capture.
    fn reset(&mut self);
    /// The languages the engine handles.
    #[expect(dead_code, reason = "the core asks for it once the engines report themselves")]
    fn languages(&self) -> LanguageSupport;
    /// The time one window takes, once measured.
    #[expect(dead_code, reason = "the core asks for it once the engines report themselves")]
    fn measured_cost(&self) -> Option<Duration>;
}

/// The recognizer's final words for a turn; by default none, and not sure of that either.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Heard {
    /// The final transcript.
    pub(crate) text: String,
    /// The recognizer's confidence, percent.
    pub(crate) confidence_pct: u8,
}

/// The words of a turn that goes on.
#[derive(Debug, Clone)]
pub(crate) struct Partial {
    /// The text so far.
    pub(crate) text: String,
    /// The recognizer will not change it.
    pub(crate) stable: bool,
    /// It covers every window the recognizer was given. One on a thread of its own can be behind,
    /// and words that are missing must not let a turn end early.
    #[expect(dead_code, reason = "the end-of-turn rules read it once a recognizer can be behind")]
    pub(crate) current: bool,
}

/// A turn's final words, or where they will come.
#[derive(Debug)]
pub(crate) enum Final {
    Ready(Heard),
    /// Dropping it tells the recognizer that nobody waits any more. One that closes without an
    /// answer has no words to give: the turn was lost, or the recognizer's thread is gone, which
    /// [`Stages::fit`](crate::pipe::Stages::fit) then has to say.
    #[cfg_attr(not(test), expect(dead_code, reason = "a recognizer's thread answers so"))]
    Awaited(oneshot::Receiver<Heard>),
}

/// A streaming recognizer for one source, fed one turn at a time. Its calls return at once, as
/// every call from the connection's task must: one that is slow works on a thread of its own.
pub(crate) trait Recognizer {
    /// Takes the next window of the turn's audio.
    fn accept(&mut self, window: &[i16; AUDIO_FRAME_SAMPLES]);
    /// Speech paused: decodes the audio taken so far, so the partial catches up while the turn
    /// waits for its end. More audio of the same turn may follow.
    fn settle(&mut self);
    /// The latest words of the turn.
    fn partial(&mut self) -> Partial;
    /// Ends the turn's audio and asks for its words; the next window starts a new turn.
    fn finish(&mut self) -> Final;
    /// Drops the turn's audio unheard, after a break in capture.
    fn reset(&mut self);
    /// The languages the engine handles.
    #[expect(dead_code, reason = "the core asks for it once the engines report themselves")]
    fn languages(&self) -> LanguageSupport;
    /// The time one window takes, once measured.
    #[expect(dead_code, reason = "the core asks for it once the engines report themselves")]
    fn measured_cost(&self) -> Option<Duration>;
}

/// Mints each turn's ID: from the clock and randomness in the binary, scripted in tests.
pub(crate) trait MintTurn {
    /// A new turn ID.
    fn mint(&mut self) -> TurnId;
}

/// The turn between its first onset and its end.
#[derive(Debug)]
struct Open {
    id: TurnId,
    /// Its speech began in a replayed window, so every `SpeechStarted` of it says so.
    replayed: bool,
    /// The partial last sent, so an unchanged one is not sent again.
    partial: String,
    stable: bool,
    /// How many speech windows had each level, from 0 dBFS (index 0) down to [`FLOOR_DB`].
    levels: [u32; LEVELS],
}

/// One source's listening, with that source's voice activity and recognizer streams.
#[derive(Debug)]
pub(crate) struct Listener<V, R> {
    source: u16,
    vad: V,
    asr: R,
    turn: Turn,
    /// Whether the last window was speech.
    speaking: bool,
    /// Speech windows in a row so far, while no turn is open.
    run: usize,
    /// The ID minted at the run's first window, and whether that window was replayed.
    pending: Option<(TurnId, bool)>,
    /// The windows the recognizer has not heard, oldest first, at most [`HELD`].
    pre_roll: VecDeque<[i16; AUDIO_FRAME_SAMPLES]>,
    open: Option<Open>,
}

impl<V: VoiceActivity, R: Recognizer> Listener<V, R> {
    /// Listens on `source` with its own engine streams.
    pub(crate) fn new(source: u16, vad: V, asr: R) -> Self {
        Self {
            source,
            vad,
            asr,
            turn: Turn::default(),
            speaking: false,
            run: 0,
            pending: None,
            pre_roll: VecDeque::with_capacity(HELD),
            open: None,
        }
    }

    /// The open turn, or the one a run of speech is opening, which each `Pong` reports so the
    /// core's ring keeps its audio.
    pub(crate) fn open_turn(&self) -> Option<TurnId> {
        self.open.as_ref().map(|open| open.id).or_else(|| self.pending.map(|(id, _)| id))
    }

    /// Whether the source can still be heard.
    pub(crate) fn fit(&self) -> Result<(), Unfit> {
        let failures = self.vad.failures();
        if failures < DEAF_AFTER {
            return Ok(());
        }
        let why = format!("it could not score {failures} windows in a row");
        Err(Unfit::Failing { engine: "voice activity", why })
    }

    /// Takes the source's next window and appends the events it causes to `out`.
    pub(crate) fn hear(
        &mut self,
        frame: &AudioIn,
        detector: &mut dyn TurnDetector,
        mint: &mut dyn MintTurn,
        out: &mut Vec<VoiceEvent>,
    ) {
        if frame.flags.contains(AudioFlags::BREAK) {
            self.vad.reset();
            self.asr.reset();
            self.turn.reset();
            self.speaking = false;
            self.run = 0;
            self.pending = None;
            self.pre_roll.clear();
            self.open = None;
        }
        let window = &*frame.samples;
        let probability = self.vad.speech_probability(window);
        let speech = if self.vad.failures() > 0 {
            // Nothing is known of this window. Read as silence it would end the turn of someone
            // who speaks on, and the core would drop what was said before `fit` can tell.
            self.speaking
        } else {
            // A NaN compares false either way, so it reads as silence.
            probability >= if self.speaking { LEAVE } else { ENTER }
        };
        let started = speech && !self.speaking;
        let stopped = !speech && self.speaking;
        self.speaking = speech;
        let opened = self.open.is_none();
        if opened && !self.open_after_run(frame, speech, started, detector, mint) {
            return;
        }
        let Some(open) = self.open.as_ref() else { return };
        let (turn, replayed) = (open.id, open.replayed);
        if started || opened {
            out.push(VoiceEvent::SpeechStarted { turn, source: self.source, replayed });
        } else if stopped {
            out.push(VoiceEvent::SpeechEnded { turn });
            self.asr.settle();
        }
        self.follow(window, speech, started && !opened, detector, out);
    }

    /// While no turn is open: mints the ID at a run's first window, counts the run, and opens
    /// the turn once it is [`OPEN_AFTER`] long, the recognizer hearing the pre-roll and the run
    /// and [`Turn`] the run. Returns whether it opened one.
    fn open_after_run(
        &mut self,
        frame: &AudioIn,
        speech: bool,
        started: bool,
        detector: &mut dyn TurnDetector,
        mint: &mut dyn MintTurn,
    ) -> bool {
        if started {
            self.pending = Some((mint.mint(), frame.flags.contains(AudioFlags::REPLAYED)));
        } else if !speech {
            self.pending = None;
        }
        self.run = if speech { self.run + 1 } else { 0 };
        if self.run < OPEN_AFTER {
            keep(&mut self.pre_roll, &frame.samples);
            return false;
        }
        self.run = 0;
        let (id, replayed) = self.pending.take().unwrap_or_else(|| (mint.mint(), false));
        let mut levels = [0; LEVELS];
        // The run's earlier windows are the newest held.
        let run_from = self.pre_roll.len().saturating_sub(OPEN_AFTER - 1);
        for (index, held) in self.pre_roll.drain(..).enumerate() {
            if index >= run_from {
                count(&mut levels, &held);
                // A speech window: the turn takes it in and decides nothing.
                self.turn.frame(&held, true, "", detector);
            }
            self.asr.accept(&held);
        }
        self.open = Some(Open { id, replayed, partial: String::new(), stable: false, levels });
        true
    }

    /// Inside the open turn: feeds the recognizer each speech window, after the pre-roll at a
    /// renewed onset, sends a changed partial, and ends the turn when [`Turn`] says so with the
    /// latest one.
    fn follow(
        &mut self,
        window: &[i16; AUDIO_FRAME_SAMPLES],
        speech: bool,
        resumed: bool,
        detector: &mut dyn TurnDetector,
        out: &mut Vec<VoiceEvent>,
    ) {
        let Some(open) = self.open.as_mut() else { return };
        if speech {
            count(&mut open.levels, window);
            let skip = if resumed { self.pre_roll.len().saturating_sub(PRE_ROLL) } else { 0 };
            for held in self.pre_roll.drain(..).skip(skip) {
                self.asr.accept(&held);
            }
            self.asr.accept(window);
        } else {
            keep(&mut self.pre_roll, window);
        }
        // Quiet windows too: a settling recognizer can change its words during a pause.
        let Partial { text, stable, .. } = self.asr.partial();
        if text != open.partial || stable != open.stable {
            open.partial.clone_from(&text);
            open.stable = stable;
            out.push(VoiceEvent::Partial { turn: open.id, text: Personal::new(text), stable });
        }
        let Some(end) = self.turn.frame(window, speech, &open.partial, detector) else {
            return;
        };
        let heard = match self.asr.finish() {
            Final::Ready(heard) => heard,
            // Nothing holds an end back for its words yet, so one whose words are late has none.
            Final::Awaited(mut words) => words.try_recv().unwrap_or_else(|_| {
                tracing::warn!("a turn ended before its words were there, so it has none");
                Heard::default()
            }),
        };
        out.push(VoiceEvent::EndOfTurn {
            turn: open.id,
            text: Personal::new(heard.text),
            smart_turn_pct: end.smart_turn_pct,
            silence_ms: end.silence_ms,
            asr_confidence_pct: heard.confidence_pct,
            reason: end.reason,
            source: self.source,
            level_db: median_level(&open.levels),
        });
        self.open = None;
    }
}

/// Keeps `window` in the pre-roll, dropping the oldest past [`HELD`].
fn keep(pre_roll: &mut VecDeque<[i16; AUDIO_FRAME_SAMPLES]>, window: &[i16; AUDIO_FRAME_SAMPLES]) {
    if pre_roll.len() == HELD {
        pre_roll.pop_front();
    }
    pre_roll.push_back(*window);
}

/// Counts `window`'s level among a turn's speech windows.
fn count(levels: &mut [u32; LEVELS], window: &[i16; AUDIO_FRAME_SAMPLES]) {
    if let Some(count) = levels.get_mut(usize::from(level_below_full_scale(window))) {
        *count = count.saturating_add(1);
    }
}

/// A window's RMS level in whole dB below full scale (32,768), rounded to the nearest, from 0
/// to [`FLOOR_DB`].
pub(crate) fn level_below_full_scale(window: &[i16; AUDIO_FRAME_SAMPLES]) -> u8 {
    let energy: f64 = window.iter().map(|&sample| f64::from(sample) * f64::from(sample)).sum();
    let full_scale = f64::from(i16::MIN) * f64::from(i16::MIN);
    let mean_square = energy / (full_scale * WINDOW_LEN);
    if mean_square <= 0.0 {
        return FLOOR_DB;
    }
    let below = -10.0 * mean_square.log10();
    (0..FLOOR_DB).find(|&db| below < f64::from(db) + 0.5).unwrap_or(FLOOR_DB)
}

/// The median of the counted levels in dBFS: the louder middle window of an even count, and
/// the floor when nothing was counted.
fn median_level(levels: &[u32; LEVELS]) -> i16 {
    let total: u64 = levels.iter().map(|&count| u64::from(count)).sum();
    let mut quieter = 0;
    // From the floor up, the first level past half the windows.
    for (&count, below) in levels.iter().zip(0..=i16::from(FLOOR_DB)).rev() {
        quieter += u64::from(count);
        if quieter * 2 > total {
            return -below;
        }
    }
    -i16::from(FLOOR_DB)
}

#[cfg(test)]
mod tests;
