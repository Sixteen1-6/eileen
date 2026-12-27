//! The energy barge-in fallback (BUILD.md section 2.8): while the speech process is not
//! connected, no VAD judges barge-in windows, so an energy detector on the echo-cancelled
//! microphone stands in for it. The component part feeds it and acts on what it reports.
//!
//! [`WindowAssembler`] gathers the canceller's 10 ms chunks into 32 ms windows, the VAD's and the
//! speech frames' 512 samples at 16 kHz, each paired with the microphone's samples it came from
//! and carrying the flags of every chunk it spans, a chunk split between two windows counting
//! in both; it hands each window to its [`EnergyDetector`]. The detector calls a window speech
//! when its level stands 12 dB over the room's noise floor and is at least -40 dBFS, the quietest
//! voice near the PC it is meant to hear, and, while AEC3 ran for it, lost at most 6 dB to the
//! canceller: a voice in the room passes AEC3 nearly whole, while a window it took more from was
//! mostly echo, whose remainder can still be loud when AEC3 briefly loses the room. Bypassed,
//! only noise suppression runs, which takes more than that from the first syllables after a
//! silence as it learns them, so the test does not apply. While AEC3 is still learning the room
//! (its first 3 s of sounding reference, `aec`) no window is speech: what it leaves of the echo
//! then is as loud as a voice, and no level tells the two apart. While other audio plays the
//! margin is 18 dB: section 2.8 makes barge-in stricter then (two VAD windows over its
//! threshold), and a bed's residual after AEC3 is less steady than a room's noise. The floor
//! drops to any quieter window at once and rises 5 dB a second otherwise, so a steady noise stops
//! counting within seconds while a spoken word, louder than the floor by far more than it rises
//! meanwhile, still counts. On noise-suppressed audio in a quiet room the floor sits low and the
//! -40 dBFS minimum decides; over a noisy room the margin does. It reports an onset at the third
//! speech window in a row (96 ms), the window at which section 2.8's barge-in pauses playback,
//! and once per run of speech windows.
//!
//! The 6 dB test trusts AEC3 to know when it has lost the room, and it does not always: over
//! music, a loud attack can knock its linear filter off for a second while it still counts the
//! filter usable, and its suppressor then passes the echo nearly whole, as if it were a voice
//! (#316; whether a given attack does depends on floating-point order, so on the architecture
//! and the sonora version). So the detector also asks how much of the microphone the reference
//! explains, as WebRTC's residual echo detector compares the capture's power with the render's,
//! but within a window rather than over seconds. It learns the echo's gain, the microphone's
//! level over the reference's, from the windows a converged AEC3 took 20 dB or more from while
//! the reference sounded within 10 dB of its recent peak, which were echo: in a fade or between
//! words the microphone holds the room's noise more than the echo. The gain falls 3 dB a second
//! while AEC3 runs, so it follows the speakers turned down, and rises at most 1 dB a window,
//! since AEC3 can take more than 20 dB from the first windows of a voice before it notices the
//! double talk. A window counts as speech only if the microphone or the canceller's output,
//! which lags it by a few samples, stands 3 dB over the echo the reference explains: the louder
//! of this window's reference and the previous one's, whose end can still be reaching the
//! microphone, plus the gain. That asks a voice to be about as loud as the echo under it, a
//! little more than the 6 dB test did (it passed a voice up to about 1 dB under the echo), and
//! more again over dynamic music, since each window's reference is its loudest chunk's. The gain
//! is learned again whenever AEC3 learns the room again.
//!
//! What remains after AEC3 of Eileen's voice and of a bed the PC plays stays under these
//! thresholds; `aec::tests` checks over ten minutes of each bed, in runs that each start from a
//! fresh canceller and overlap by its learning time, that it never fires, and that it fires on a
//! near-end command alone, over Eileen and over each bed.
//!
//! [`EnergyFallback`] keeps the utterance's position even while the speech process is
//! connected. On each disconnect it starts a fresh assembler, since an old noise floor would
//! be stale. It returns every speech window for the component to forward. The core needs
//! the first to duck and the third consecutive one to pause. Nothing here allocates.

use eileen_contracts::ids::SpeakId;
use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, VoiceEvent};

use crate::aec::{CHUNK, ChunkReport, Reference};

/// Samples in one window: 32 ms at 16 kHz, a speech frame.
pub(crate) const WINDOW: usize = AUDIO_FRAME_SAMPLES;

/// [`WINDOW`] as a divisor.
#[expect(clippy::cast_precision_loss, reason = "512 is exact in f32")]
const WINDOW_LEN: f32 = WINDOW as f32;

/// Speech windows in a row that make an onset: 96 ms, where barge-in pauses playback.
pub(crate) const ONSET_WINDOWS: u32 = 3;

/// How far over the floor a window must be to count as speech, in dB.
const MARGIN_DB: f32 = 12.0;

/// The margin while other audio plays.
const MARGIN_OTHER_AUDIO_DB: f32 = 18.0;

/// The quietest window that counts as speech, in dBFS.
const MIN_SPEECH_DBFS: f32 = -40.0;

/// The most the canceller may take from a window that counts as speech, in dB.
const MAX_CANCELLED_DB: f32 = 6.0;

/// How fast the floor rises, in dB per window: 5 dB a second.
const FLOOR_RISE_DB: f32 = 5.0 * 0.032;

/// How far over the echo the reference explains the microphone must stand for a window to
/// count as speech, in dB: a voice at least as loud as the echo under it.
const OVER_ECHO_DB: f32 = 3.0;

/// The least a converged AEC3 takes from a window for the window to teach the echo's gain, in
/// dB: a window it took that much from was echo, or the room's noise, which the next two rule out.
const ECHO_TAKEN_DB: f32 = 20.0;

/// The faintest reference a window teaches the echo's gain with, in dBFS: the canceller's own
/// line for a reference that sounds (`aec`'s 1e-6 mean square).
const TEACHING_REFERENCE_DBFS: f32 = -60.0;

/// How far under the reference's recent peak a window's reference may be and still teach, in
/// dB. In a fade, a gap between words or a reverb tail the microphone holds the room's noise
/// more than the echo, and its level over the faint reference would make the gain far too high.
const TEACHING_UNDER_PEAK_DB: f32 = 10.0;

/// How fast the reference's recent peak falls, in dB per window: 5 dB a second.
const REFERENCE_PEAK_FALL_DB: f32 = 5.0 * 0.032;

/// How fast the learned echo gain falls, in dB per window: 3 dB a second.
const ECHO_GAIN_FALL_DB: f32 = 3.0 * 0.032;

/// The most one window raises the learned echo gain, in dB. AEC3 can take more than
/// [`ECHO_TAKEN_DB`] from the first windows of a voice over the far end before it notices the
/// double talk, and such a window teaches a gain as loud as the voice; a room 10 dB louder
/// raises it in about 11 windows (350 ms) instead, in which echo it lets through is not caught.
const ECHO_GAIN_RISE_DB: f32 = 1.0;

/// The level of a window of digital silence, in dBFS, so the logarithm stays finite.
const SILENCE_DBFS: f32 = -120.0;

/// What the canceller did over a window, from the least cautious reading to the most: the
/// window takes the last of these that any of its chunks had.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Canceller {
    /// AEC3 was bypassed: only the high-pass filter and noise suppression ran.
    Bypassed,
    /// AEC3 ran, and has learned the room.
    Converged,
    /// AEC3 ran, and is still learning the room.
    Learning,
}

impl Canceller {
    /// What the canceller did for one chunk.
    pub(crate) const fn of(report: ChunkReport) -> Self {
        match report.reference {
            Reference::Bypassed => Self::Bypassed,
            Reference::Loopback | Reference::OwnPcm if report.learning => Self::Learning,
            Reference::Loopback | Reference::OwnPcm => Self::Converged,
        }
    }
}

/// What the detector made of one window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EnergyWindow {
    /// The window counts as speech.
    pub(crate) speech: bool,
    /// Speech windows in a row, this one included; 0 when it is not speech.
    pub(crate) run: u32,
    /// This window is the run's [`ONSET_WINDOWS`]th: the user started to talk.
    pub(crate) onset: bool,
    /// The window's level after the canceller, and at the microphone, in dBFS.
    pub(crate) level_dbfs: f32,
    pub(crate) heard_dbfs: f32,
    /// How many dB the window fell short of speech, 0 or less when it is speech; infinite while
    /// AEC3 learns. It is the larger of the shortfalls of its level against the thresholds and of
    /// the louder of its level and the microphone's against the echo the reference explains.
    /// Tests use it to show their margins.
    pub(crate) short_db: f32,
    /// The flags it was judged with.
    pub(crate) other_audio: bool,
    pub(crate) canceller: Canceller,
}

/// The energy barge-in detector. See the module doc.
#[derive(Debug, Clone)]
pub(crate) struct EnergyDetector {
    /// The noise floor in dBFS, from the first window on.
    floor_db: Option<f32>,
    run: u32,
    /// The microphone's level over the reference's in the windows a converged AEC3 took
    /// [`ECHO_TAKEN_DB`] or more from, in dB: how loud the room returns the speakers. None until
    /// such a window, and again while AEC3 learns the room.
    echo_gain_db: Option<f32>,
    /// The previous window's reference level, in dBFS: the echo of its end can reach the
    /// microphone in this window.
    last_reference_dbfs: f32,
    /// The reference's recent peak, in dBFS: the loudest window's, falling
    /// [`REFERENCE_PEAK_FALL_DB`] a window.
    reference_peak_dbfs: f32,
}

impl EnergyDetector {
    /// A detector that has heard nothing yet: its first window sets the floor.
    pub(crate) const fn new() -> Self {
        Self {
            floor_db: None,
            run: 0,
            echo_gain_db: None,
            last_reference_dbfs: SILENCE_DBFS,
            reference_peak_dbfs: SILENCE_DBFS,
        }
    }

    /// Judges one window of echo-cancelled 16 kHz audio, `cancelled`, against the microphone's
    /// window it came from, `heard`. `reference_dbfs` is the level of what the canceller ran
    /// against over the window, the loudest of its chunks, [`SILENCE_DBFS`] while bypassed.
    /// `other_audio` is the capture flag of the same time, and `aec3` what the canceller did over
    /// the window.
    pub(crate) fn window(
        &mut self,
        cancelled: &[f32; WINDOW],
        heard: &[f32; WINDOW],
        reference_dbfs: f32,
        other_audio: bool,
        aec3: Canceller,
    ) -> EnergyWindow {
        let level = level_dbfs(cancelled);
        let heard_dbfs = level_dbfs(heard);
        let explained = self.echo(level, heard_dbfs, reference_dbfs, aec3);
        let floor = match self.floor_db {
            Some(floor) => (floor + FLOOR_RISE_DB).min(level),
            None => level,
        };
        self.floor_db = Some(floor);
        let margin = if other_audio { MARGIN_OTHER_AUDIO_DB } else { MARGIN_DB };
        let loud_enough = MIN_SPEECH_DBFS.max(floor + margin);
        let needed = if aec3 == Canceller::Converged {
            loud_enough.max(heard_dbfs - MAX_CANCELLED_DB)
        } else {
            loud_enough
        };
        let short_db = if aec3 == Canceller::Learning {
            f32::INFINITY
        } else {
            // Echo is all a window holds when neither the microphone nor the canceller's output,
            // which lags it by a few samples, stands over what the reference explains.
            (needed - level).max(explained + OVER_ECHO_DB - heard_dbfs.max(level))
        };
        let speech = short_db <= 0.0;
        self.run = if speech { self.run.saturating_add(1) } else { 0 };
        EnergyWindow {
            speech,
            run: self.run,
            onset: self.run == ONSET_WINDOWS,
            level_dbfs: level,
            heard_dbfs,
            short_db,
            other_audio,
            canceller: aec3,
        }
    }

    /// Learns the echo's gain from a window, and returns the level of the echo the reference
    /// explains at the microphone, in dBFS, or negative infinity when it explains none.
    fn echo(&mut self, level: f32, heard_dbfs: f32, reference_dbfs: f32, aec3: Canceller) -> f32 {
        let reference = reference_dbfs.max(self.last_reference_dbfs);
        self.last_reference_dbfs = reference_dbfs;
        self.reference_peak_dbfs = reference.max(self.reference_peak_dbfs - REFERENCE_PEAK_FALL_DB);
        let sounding = reference > SILENCE_DBFS;
        if aec3 != Canceller::Converged {
            // AEC3 learns the room afresh after its reference changed, and so does the detector.
            // Bypassed, there is no echo to learn from, and AEC3 comes back to the room it knew,
            // so the gain is kept as it was, not let fall.
            if aec3 == Canceller::Learning {
                self.echo_gain_db = None;
            }
            return f32::NEG_INFINITY;
        }
        let fallen = self.echo_gain_db.map(|gain| gain - ECHO_GAIN_FALL_DB);
        let teaches = reference >= TEACHING_REFERENCE_DBFS
            && reference >= self.reference_peak_dbfs - TEACHING_UNDER_PEAK_DB
            && level <= heard_dbfs - ECHO_TAKEN_DB;
        let taught = teaches.then_some(heard_dbfs - reference);
        self.echo_gain_db = match (fallen, taught) {
            (Some(fallen), Some(taught)) => {
                Some(fallen.max(taught.min(fallen + ECHO_GAIN_RISE_DB)))
            }
            (fallen, taught) => fallen.or(taught),
        };
        match self.echo_gain_db {
            Some(gain) if sounding => reference + gain,
            _ => f32::NEG_INFINITY,
        }
    }
}

/// Gathers the canceller's chunks into windows and judges each. See the module doc.
#[derive(Debug, Clone)]
pub(crate) struct WindowAssembler {
    detector: EnergyDetector,
    /// The window being filled, after the canceller and at the microphone.
    cancelled: [f32; WINDOW],
    heard: [f32; WINDOW],
    filled: usize,
    /// The loudest reference among the chunks it spans so far, as a mean square.
    reference_power: f32,
    /// The flags of the chunks it spans so far.
    other_audio: bool,
    canceller: Canceller,
}

impl WindowAssembler {
    /// An assembler with a fresh detector and an empty window.
    pub(crate) const fn new() -> Self {
        Self {
            detector: EnergyDetector::new(),
            cancelled: [0.0; WINDOW],
            heard: [0.0; WINDOW],
            filled: 0,
            reference_power: 0.0,
            other_audio: false,
            canceller: Canceller::Bypassed,
        }
    }

    /// Takes one chunk, `out` from the canceller and `mic` it came from, with the canceller's
    /// report for it, and returns the window it completes, if it completes one.
    pub(crate) fn push(
        &mut self,
        out: &[f32; CHUNK],
        mic: &[f32; CHUNK],
        report: ChunkReport,
    ) -> Option<EnergyWindow> {
        let canceller = Canceller::of(report);
        let other_audio = report.flags.other_audio;
        self.other_audio |= other_audio;
        self.canceller = self.canceller.max(canceller);
        self.reference_power = self.reference_power.max(report.reference_power);

        let room = WINDOW - self.filled;
        let first = CHUNK.min(room);
        self.copy(out, mic, 0..first);
        if self.filled < WINDOW {
            return None;
        }
        let judged = self.detector.window(
            &self.cancelled,
            &self.heard,
            dbfs(self.reference_power),
            self.other_audio,
            self.canceller,
        );
        self.clear_window();
        if first < CHUNK {
            // The rest of the chunk opens the next window, which carries its flags too.
            self.reference_power = report.reference_power;
            self.other_audio = other_audio;
            self.canceller = canceller;
            self.copy(out, mic, first..CHUNK);
        }
        Some(judged)
    }

    const fn clear_window(&mut self) {
        self.filled = 0;
        self.reference_power = 0.0;
        self.other_audio = false;
        self.canceller = Canceller::Bypassed;
    }

    /// Appends `range` of the chunk to the window.
    fn copy(&mut self, out: &[f32; CHUNK], mic: &[f32; CHUNK], range: std::ops::Range<usize>) {
        let len = range.len();
        let to = self.filled..self.filled + len;
        if let (Some(cancelled), Some(heard), Some(out), Some(mic)) = (
            self.cancelled.get_mut(to.clone()),
            self.heard.get_mut(to),
            out.get(range.clone()),
            mic.get(range),
        ) {
            cancelled.copy_from_slice(out);
            heard.copy_from_slice(mic);
        }
        self.filled += len;
    }
}

/// One per capture stream. Dropping it on mute also drops any incomplete window.
#[derive(Debug)]
pub(crate) struct EnergyFallback {
    last_speak: Option<SpeakId>,
    was_playing: bool,
    /// Capture samples since this utterance began, including any pause.
    samples: usize,
    assembler: Option<WindowAssembler>,
}

impl EnergyFallback {
    pub(crate) const fn new() -> Self {
        Self { last_speak: None, was_playing: false, samples: 0, assembler: None }
    }

    /// Takes each 10 ms chunk once at capture, never on replay. `playing` identifies the
    /// utterance at the renderer, including its quiet syllable gaps, and is absent
    /// during a pause. The playback flag alone only says whether its PCM sounded.
    pub(crate) fn push(
        &mut self,
        out: &[f32; CHUNK],
        mic: &[f32; CHUNK],
        report: ChunkReport,
        playing: Option<SpeakId>,
        connected: bool,
    ) -> Option<VoiceEvent> {
        let started = playing.is_some() && playing != self.last_speak;
        if started {
            self.last_speak = playing;
            self.samples = 0;
        }
        if started || self.was_playing != playing.is_some() {
            self.was_playing = playing.is_some();
            // Keep the room's floor, but never carry speech across a playback boundary.
            if let Some(assembler) = &mut self.assembler {
                assembler.clear_window();
                assembler.detector.run = 0;
            }
        }
        self.samples = self.samples.wrapping_add(CHUNK);
        if connected {
            self.assembler = None;
            return None;
        }

        let assembler = self.assembler.get_or_insert_with(WindowAssembler::new);
        let judged = assembler.push(out, mic, report)?;
        let speak = playing.filter(|_| judged.speech)?;
        // A chunk can also start the next window. Count only through the end of this
        // one, even when a disconnect started the assembler partway through playback.
        // The low byte of that one-based count wraps just as the core counts a run.
        let completed = self.samples.wrapping_sub(assembler.filled) / WINDOW;
        let [window, ..] = completed.to_le_bytes();
        Some(VoiceEvent::BargeInWindow { speak, window, prob_pct: 100 })
    }
}

/// A window's level: its mean square in dB relative to full scale.
fn level_dbfs(samples: &[f32; WINDOW]) -> f32 {
    let sum: f32 = samples.iter().map(|sample| sample * sample).sum();
    dbfs(sum / WINDOW_LEN)
}

/// A mean square in dBFS, [`SILENCE_DBFS`] for silence.
fn dbfs(mean_square: f32) -> f32 {
    if mean_square > 0.0 { (10.0 * mean_square.log10()).max(SILENCE_DBFS) } else { SILENCE_DBFS }
}

#[cfg(test)]
mod tests;
