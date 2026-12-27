//! The capture callback's code (BUILD.md section 6.6): each buffer a source gives, at the
//! endpoint's rate and channel count, becomes 16 kHz mono and is cut into the speech pipe's
//! 512-sample frames, which go into the ring through its [`CaptureWriter`].
//!
//! [`Framer::push`] runs on the audio thread, so it allocates, frees, blocks and logs nothing:
//! [`ToSpeech`]'s scratch buffers are allocated once, in [`ToSpeech::new`], and a buffer longer
//! than them is taken a chunk at a time. A real device's source converts with a [`ToSpeech`] of
//! its own (`device`), so that a new device may run at another rate; its 16 kHz mono then passes
//! through the framer's unchanged. Each frame's capture time is its first sample's place on the
//! source's clock: the buffer's time plus the samples before it, so the ring's replayed flag needs
//! no clock of its own.
//!
//! Echo cancellation is not here: sonora allocates as it runs AEC3 (`aec`'s module doc), so the
//! ring's reader takes the echo out of these frames (`echo`), and the capture flags come from it.
//! The framer gives every frame no capture flag.
//!
//! [`Capture`] is the component's side: it starts the source's stream with a framer in its
//! callback, and stops it on a mute, which empties the ring. When the component cancels echo and
//! was given a loopback, the loopback's stream starts and stops with the microphone's, so nothing
//! the speakers play is captured while Eileen is muted.

use std::sync::PoisonError;
use std::time::Duration;

use eileen_contracts::speech::AUDIO_FRAME_SAMPLES;
use eileen_trace::names;

use crate::SharedSource;
use crate::echo::{self, Counts, Echo, Line};
use crate::resample::{ResampleError, Resampler, downmix};
use crate::ring::{CaptureFlags, CaptureWriter, HANDOFF_FRAMES, STORE_FRAMES, SpeechRing};
use crate::stream::{AudioStream, CaptureCallback, CaptureInfo, StreamFormat, StreamHealth};

/// The speech pipe's rate.
pub(crate) const SPEECH_RATE_HZ: u32 = 16_000;

/// The most device frames taken in one step: 10 ms at 48 kHz, a WASAPI endpoint's default
/// period, so a usual buffer is one step. A Mac's 512 frames are two.
const CHUNK_FRAMES: usize = 480;

/// Turns a device's interleaved buffers into the speech pipe's 16 kHz mono, a chunk at a time. Its
/// scratch buffers and coefficients are allocated once, in [`ToSpeech::new`].
pub(crate) struct ToSpeech {
    channels: u16,
    rate_hz: u32,
    /// `None` when the buffers already come at 16 kHz.
    resampler: Option<Resampler>,
    /// One chunk downmixed to mono.
    mono: Box<[f32]>,
    /// One chunk at 16 kHz.
    speech: Box<[f32]>,
}

impl ToSpeech {
    /// A converter from this format. Refuses a format with no channels or a rate no conversion of
    /// this crate takes to 16 kHz.
    pub(crate) fn new(format: StreamFormat) -> Result<Self, ResampleError> {
        if format.channels == 0 {
            return Err(ResampleError::NoChannels);
        }
        let resampler = if format.sample_rate_hz == SPEECH_RATE_HZ {
            None
        } else {
            Some(Resampler::between(format.sample_rate_hz, SPEECH_RATE_HZ)?)
        };
        Ok(Self {
            channels: format.channels,
            rate_hz: format.sample_rate_hz,
            resampler,
            mono: vec![0.0; CHUNK_FRAMES].into_boxed_slice(),
            // Every conversion to 16 kHz lowers the rate, so a chunk gives at most one sample
            // more than it holds frames (the first output of a fresh phase).
            speech: vec![0.0; CHUNK_FRAMES + 1].into_boxed_slice(),
        })
    }

    /// How long one buffer of interleaved samples took to capture.
    pub(crate) fn length(&self, buffer: &[f32]) -> Duration {
        offset(buffer.len(), self.rate_hz.saturating_mul(u32::from(self.channels)))
    }

    /// Converts one buffer of interleaved samples captured at `at`, and gives `take` each chunk
    /// with its own capture time. A buffer that ends part way through a device frame loses that
    /// partial frame and nothing else.
    pub(crate) fn convert(
        &mut self,
        buffer: &[f32],
        at: Duration,
        mut take: impl FnMut(&[f32], Duration),
    ) {
        let Self { channels, rate_hz, resampler, mono, speech } = self;
        let width = usize::from(*channels);
        // Whole device frames only, so every chunk below holds whole frames and downmixes.
        let partial = buffer.len().checked_rem(width).unwrap_or_default();
        let buffer = buffer.get(..buffer.len() - partial).unwrap_or_default();
        let mut done = 0_usize;
        for chunk in buffer.chunks(CHUNK_FRAMES.saturating_mul(width)) {
            let chunk_at = at.saturating_add(offset(done, *rate_hz));
            let Ok(frames) = downmix(chunk, *channels, mono) else {
                return;
            };
            done = done.saturating_add(frames);
            let mono = mono.get(..frames).unwrap_or_default();
            let samples = match resampler.as_mut() {
                Some(resampler) => match resampler.process(mono, speech) {
                    Ok(n) => speech.get(..n).unwrap_or_default(),
                    Err(_) => return,
                },
                None => mono,
            };
            take(samples, chunk_at);
        }
    }
}

/// Turns a source's buffers into the ring's frames.
pub(crate) struct Framer {
    writer: CaptureWriter,
    input: ToSpeech,
    /// The frame being filled, and how much of it is.
    frame: [i16; AUDIO_FRAME_SAMPLES],
    filled: usize,
    /// When the frame's first sample was captured.
    frame_at: Duration,
}

impl Framer {
    /// A framer for a source of this format, writing into the ring through `writer`. Refuses a
    /// format [`ToSpeech`] refuses.
    pub(crate) fn new(format: StreamFormat, writer: CaptureWriter) -> Result<Self, ResampleError> {
        Ok(Self {
            writer,
            input: ToSpeech::new(format)?,
            frame: [0; AUDIO_FRAME_SAMPLES],
            filled: 0,
            frame_at: Duration::ZERO,
        })
    }

    /// The capture callback that runs this framer.
    pub(crate) fn into_callback(mut self) -> CaptureCallback {
        Box::new(move |buffer: &[f32], info: CaptureInfo| self.push(buffer, info))
    }

    /// Takes one buffer of interleaved samples captured at `info.captured_at`.
    pub(crate) fn push(&mut self, buffer: &[f32], info: CaptureInfo) {
        let Self { writer, input, frame, filled, frame_at } = self;
        input.convert(buffer, info.captured_at, |samples, chunk_at| {
            for (at, sample) in samples.iter().enumerate() {
                if *filled == 0 {
                    *frame_at = chunk_at.saturating_add(offset(at, SPEECH_RATE_HZ));
                }
                if let Some(slot) = frame.get_mut(*filled) {
                    *slot = to_i16(*sample);
                }
                *filled += 1;
                if *filled == AUDIO_FRAME_SAMPLES {
                    // A full handoff loses the frame but uses its number, so the ring sees the
                    // gap and counts it; there is nothing to do about it here.
                    let _handed = writer.push(frame, *frame_at, CaptureFlags::default());
                    *filled = 0;
                }
            }
        });
    }
}

/// The time `samples` take at `rate_hz`.
pub(crate) fn offset(samples: usize, rate_hz: u32) -> Duration {
    let samples = u64::try_from(samples).unwrap_or(u64::MAX);
    Duration::from_nanos(samples.saturating_mul(1_000_000_000) / u64::from(rate_hz.max(1)))
}

/// A sample as the pipe's `i16`: clamped to full scale, and silence for a NaN.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the value is clamped to full scale first, and a NaN casts to zero"
)]
pub(crate) fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16
}

/// The component's side of the microphone: its source, the stream while capture runs, and the
/// ring it fills.
pub(crate) struct Capture {
    /// Every frame the speech process has not confirmed.
    pub(crate) ring: SpeechRing,
    source: Option<SharedSource>,
    stream: Option<Box<dyn AudioStream>>,
    /// The loopback, echo cancellation's reference of everything the speakers play, and its
    /// stream while capture runs.
    loopback: Option<SharedSource>,
    loopback_stream: Option<Box<dyn AudioStream>>,
    /// Reference pieces lost to a full queue so far.
    reference_lost: u64,
    /// Mutes so far, so a write of audio can tell that one came while it waited.
    mutes: u64,
    /// What the last look found.
    hears: Hears,
    /// The person was told that the loopback did not start, or gives nothing of her voice.
    told_loopback: bool,
}

/// What a microphone's stream gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hears {
    /// Audio, or nothing for a moment.
    Audio,
    /// No buffers.
    Nothing,
    /// Buffers of exact zeros.
    Zeros,
    /// The system keeps the microphone from Eileen, which the device thread has logged.
    Refused,
}

impl From<StreamHealth> for Hears {
    /// The cause comes before what follows from it: a refused microphone gives no buffers either.
    fn from(health: StreamHealth) -> Self {
        match health {
            StreamHealth { refused: Some(_), .. } => Self::Refused,
            StreamHealth { stalled: true, .. } => Self::Nothing,
            StreamHealth { blank: true, .. } => Self::Zeros,
            StreamHealth { .. } => Self::Audio,
        }
    }
}

impl Capture {
    /// Capture from `source`, into an empty ring; nothing runs until [`Self::set`] starts it.
    /// With `own`, the reader's end of Eileen's own PCM, the echo is
    /// taken out of every frame, against the `loopback` too when one is given.
    pub(crate) fn new(
        source: Option<SharedSource>,
        loopback: Option<SharedSource>,
        own: Option<Line>,
    ) -> Self {
        let mut ring = SpeechRing::new(STORE_FRAMES, HANDOFF_FRAMES);
        ring.echo = own.map(Echo::new);
        let loopback = loopback.filter(|_| ring.echo.is_some());
        let (stream, loopback_stream) = (None, None);
        Self {
            ring,
            source,
            stream,
            loopback,
            loopback_stream,
            reference_lost: 0,
            mutes: 0,
            hears: Hears::Audio,
            told_loopback: false,
        }
    }

    /// Whether the capture stream runs.
    pub(crate) const fn running(&self) -> bool {
        self.stream.is_some()
    }

    /// The mutes so far.
    pub(crate) const fn mutes(&self) -> u64 {
        self.mutes
    }

    /// Starts or stops capture. Stopping empties the ring, so nothing captured before a mute is
    /// written after it, and the first frame after capture resumes carries the break flag.
    pub(crate) fn set(&mut self, on: bool) {
        if !on {
            if let Some(stream) = self.stream.take() {
                stream.stop();
            }
            self.stop_loopback();
            self.ring.capture_stopped();
            self.mutes = self.mutes.wrapping_add(1);
            return;
        }
        if self.stream.is_some() {
            return;
        }
        let Some(source) = self.source.as_ref() else {
            return;
        };
        let mut source = source.lock().unwrap_or_else(PoisonError::into_inner);
        let framer = match Framer::new(source.format(), self.ring.open_capture()) {
            Ok(framer) => framer,
            Err(error) => {
                tracing::warn!(%error, format = ?source.format(), "capture did not start");
                return;
            }
        };
        let started = source.start(framer.into_callback());
        drop(source);
        match started {
            Ok(stream) => {
                self.stream = Some(stream);
                self.hears = Hears::Audio;
                if !self.start_loopback() {
                    self.tell_loopback("not_started");
                }
            }
            Err(error) => tracing::warn!(%error, "capture did not start"),
        }
    }

    /// Starts the loopback's stream, with a tap of echo cancellation's reference in its callback;
    /// `false` when there is one to start and it did not, which it has logged.
    fn start_loopback(&mut self) -> bool {
        let (Some(source), Some(echo)) = (self.loopback.as_ref(), self.ring.echo.as_mut()) else {
            return true;
        };
        let mut source = source.lock().unwrap_or_else(PoisonError::into_inner);
        let format = source.format();
        let (mut tap, line) = match echo::reference(format) {
            Ok(halves) => halves,
            Err(error) => {
                tracing::warn!(%error, ?format, "the loopback did not start");
                return false;
            }
        };
        let started = source.start(Box::new(move |buffer: &[f32], info: CaptureInfo| {
            tap.push(buffer, info.captured_at);
        }));
        drop(source);
        match started {
            Ok(stream) => {
                self.loopback_stream = Some(stream);
                echo.set_loopback(Some(line));
                true
            }
            Err(error) => {
                tracing::warn!(%error, "the loopback did not start");
                false
            }
        }
    }

    /// Tells the person, once a run, that the loopback gives nothing, so what else the computer
    /// plays reaches Eileen.
    fn tell_loopback(&mut self, state: &'static str) {
        if !std::mem::replace(&mut self.told_loopback, true) {
            tracing::warn!(
                name: names::SOUND_DEVICE,
                device = "loopback",
                state,
                "Eileen cannot take what this computer plays out of what she hears: its sound does \
                 not reach her. She still takes her own voice out; wear headphones while music or \
                 a video plays."
            );
        }
    }

    fn stop_loopback(&mut self) {
        if let Some(stream) = self.loopback_stream.take() {
            stream.stop();
        }
        if let Some(echo) = self.ring.echo.as_mut() {
            echo.set_loopback(None);
        }
    }

    /// Logs a microphone that stopped giving audio, or never did, or gives only exact zeros, and
    /// one that is back: a device thread stuck in the driver logs nothing itself, and zeros are no
    /// trouble to it.
    pub(crate) fn look(&mut self) {
        // What waits in the handoff first: after a write that blocked, its frames still need the
        // reference that a look with no frame since the last one throws away.
        self.ring.pull();
        self.look_at_echo();
        let Some(stream) = self.stream.as_mut() else { return };
        let hears = Hears::from(stream.health());
        let before = std::mem::replace(&mut self.hears, hears);
        if hears == before {
            return;
        }
        match hears {
            Hears::Audio => tracing::info!("the microphone gives audio again"),
            Hears::Nothing => tracing::warn!("the microphone gives no audio"),
            Hears::Zeros => tracing::warn!(
                "the microphone gives exact zeros, not the noise of a quiet room: look for a mute \
                 on it, a closed lid, or a privacy setting"
            ),
            Hears::Refused => {}
        }
    }

    /// Stops the stream as the component stops, and leaves the ring as it is.
    pub(crate) fn finish(&mut self) {
        if let Some(stream) = self.stream.take() {
            stream.stop();
        }
        self.stop_loopback();
    }

    /// Tells the echo canceller whether the loopback gives buffers, and logs what it counted.
    fn look_at_echo(&mut self) {
        let runs = self.loopback_stream.as_mut().is_some_and(|stream| !stream.health().stalled);
        let Some(echo) = self.ring.echo.as_mut() else { return };
        echo.loopback_runs(runs);
        let Counts { repaired, refused, lost, without_her } = echo.take_counts();
        if repaired > 0 {
            tracing::warn!(
                chunks = repaired,
                "echo cancellation made samples that are not sound silence: the microphone, the \
                 loopback or Eileen's own audio gave them"
            );
        }
        if refused > 0 {
            tracing::warn!(
                chunks = refused,
                "echo cancellation refused chunks, which went on as heard"
            );
        }
        if lost > 0 {
            self.reference_lost = self.reference_lost.saturating_add(lost);
            tracing::warn!(
                name: names::CHANNEL_FULL,
                channel = "audio.echo.reference",
                capacity = echo::QUEUE_PIECES,
                times = self.reference_lost,
                "echo cancellation's reference lost audio to a full queue"
            );
        }
        if without_her {
            self.tell_loopback("without_her");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use allocation_counter::AllocationInfo;
    use eileen_contracts::speech::AudioFlags;
    use eileen_trace::names;
    use eileen_trace::test_support::capture;

    use super::{Capture, Framer, echo, to_i16};
    use crate::ring::SpeechRing;
    use crate::stream::{
        AudioError, AudioSource, AudioStream, CaptureCallback, CaptureInfo, Refusal, StreamFormat,
        StreamHealth,
    };

    /// A microphone, and its stream, that does as the test says, and the callback it was given.
    #[derive(Clone, Default)]
    struct Told(Arc<Mutex<StreamHealth>>, Arc<Mutex<Option<CaptureCallback>>>);

    impl AudioSource for Told {
        fn format(&self) -> StreamFormat {
            StreamFormat { sample_rate_hz: 16_000, channels: 1 }
        }

        fn start(
            &mut self,
            on_buffer: CaptureCallback,
        ) -> Result<Box<dyn AudioStream>, AudioError> {
            *self.1.lock().unwrap() = Some(on_buffer);
            Ok(Box::new(self.clone()))
        }
    }

    impl AudioStream for Told {
        fn stop(self: Box<Self>) {}

        fn health(&mut self) -> StreamHealth {
            *self.0.lock().unwrap()
        }
    }

    #[test]
    fn a_microphone_that_gives_nothing_is_logged_once_and_once_more_when_it_is_back() {
        let source = Told::default();
        let health = Arc::clone(&source.0);
        let mut microphone = Capture::new(Some(Arc::new(Mutex::new(source))), None, None);
        let runs = StreamHealth { devices: 1, ..StreamHealth::default() };
        let stalled = StreamHealth { stalled: true, ..runs };
        let blank = StreamHealth { blank: true, ..runs };
        let ((), captured) = capture(|| {
            microphone.look();
            microphone.set(true);
            for now in [runs, stalled, stalled, runs, runs, blank, blank, runs, stalled] {
                *health.lock().unwrap() = now;
                microphone.look();
            }
            microphone.set(false);
            microphone.look();
            microphone.set(true);
            microphone.look();
            // The device thread has said why this one gives no buffers, so nothing is told here.
            microphone.set(false);
            microphone.set(true);
            *health.lock().unwrap() = StreamHealth { refused: Some(Refusal::Denied), ..stalled };
            microphone.look();
        });
        let told: Vec<_> = captured
            .events
            .iter()
            .map(|event| {
                let message = event.fields["message"].as_str().unwrap();
                (event.level.as_str(), message.split(',').next().unwrap())
            })
            .collect();
        let (nothing, back) = ("the microphone gives no audio", "the microphone gives audio again");
        let expected = [
            ("WARN", nothing),
            ("INFO", back),
            ("WARN", "the microphone gives exact zeros"),
            ("INFO", back),
            ("WARN", nothing),
            ("WARN", nothing),
        ];
        assert_eq!(told, expected, "zeros are not taken for a quiet room, nor for no audio");
    }

    /// A loopback whose stream never starts.
    struct Broken;

    impl AudioSource for Broken {
        fn format(&self) -> StreamFormat {
            StreamFormat { sample_rate_hz: 48_000, channels: 2 }
        }

        fn start(&mut self, _: CaptureCallback) -> Result<Box<dyn AudioStream>, AudioError> {
            Err(AudioError::NoDevice)
        }
    }

    #[test]
    fn a_muted_run_logs_no_full_reference_queue() {
        let (mut tap, own) =
            echo::reference(StreamFormat { sample_rate_hz: 16_000, channels: 1 }).unwrap();
        let source = Arc::new(Mutex::new(Told::default()));
        let mut microphone = Capture::new(Some(source), None, Some(own));
        let ((), captured) = capture(|| {
            microphone.set(true);
            microphone.set(false);
            // Ten seconds muted, while the render callback goes on and the component looks once
            // a second.
            for second in 0..10_u64 {
                for k in 0..100_u64 {
                    tap.push(&[0.1; 160], Duration::from_millis(second * 1_000 + k * 10));
                }
                microphone.look();
            }
        });
        let full = captured.events_named(names::CHANNEL_FULL);
        assert!(full.is_empty(), "{full:?}");
    }

    /// A write to a busy speech process blocks for a second, and the next look comes before the
    /// frames that waited meanwhile are taken.
    #[test]
    fn a_look_keeps_the_reference_of_frames_that_still_wait() {
        let format = StreamFormat { sample_rate_hz: 16_000, channels: 1 };
        let (mut tap, own) = echo::reference(format).unwrap();
        let source = Told::default();
        let heard = Arc::clone(&source.1);
        let mut microphone = Capture::new(Some(Arc::new(Mutex::new(source))), None, Some(own));
        microphone.set(true);
        microphone.look();
        for k in 0..100_u64 {
            tap.push(&[0.1; 160], Duration::from_millis(k * 10));
            heard.lock().unwrap().as_mut().unwrap()(&[0.01; 160], at(k * 10));
        }
        microphone.look();
        let mut frames = 0_u32;
        while let Some(frame) = microphone.ring.next_frame() {
            assert!(frame.flags.contains(AudioFlags::PLAYBACK), "frame {}: hers", frame.seq);
            frames += 1;
        }
        assert!(frames >= 30, "{frames} frames of a second");
    }

    #[test]
    fn a_loopback_that_does_not_start_says_once_to_wear_headphones() {
        let (_tap, own) =
            echo::reference(StreamFormat { sample_rate_hz: 16_000, channels: 1 }).unwrap();
        let source = Arc::new(Mutex::new(Told::default()));
        let loopback: crate::SharedSource = Arc::new(Mutex::new(Broken));
        let mut microphone = Capture::new(Some(source), Some(loopback), Some(own));
        let ((), captured) = capture(|| {
            for _ in 0..3 {
                microphone.set(true);
                microphone.set(false);
            }
        });
        let said = captured.events_named(names::SOUND_DEVICE);
        assert_eq!(said.len(), 1, "once, over three unmutes: {said:?}");
        assert_eq!(said[0].level.as_str(), "WARN");
        let message = said[0].fields["message"].as_str().unwrap();
        assert!(message.contains("headphones"), "{message}");
    }

    #[test]
    fn a_loopback_that_fails_once_started_says_once_to_wear_headphones() {
        let format = StreamFormat { sample_rate_hz: 16_000, channels: 1 };
        let (mut tap, own) = echo::reference(format).unwrap();
        // Both streams start, as the devices' do before their threads open anything, and the
        // loopback then gives no buffer.
        let (source, loopback) = (Told::default(), Told::default());
        *loopback.0.lock().unwrap() = StreamHealth { stalled: true, ..StreamHealth::default() };
        let (heard, loopback) = (Arc::clone(&source.1), Arc::new(Mutex::new(loopback)));
        let mut microphone =
            Capture::new(Some(Arc::new(Mutex::new(source))), Some(loopback), Some(own));
        let ((), captured) = capture(|| {
            for _ in 0..2 {
                microphone.set(true);
                // She speaks for 4 s, and the component looks once a second.
                for k in 0..400_u64 {
                    tap.push(&[0.1; 160], Duration::from_millis(k * 10));
                    let mut heard = heard.lock().unwrap();
                    heard.as_mut().unwrap()(&[0.01; 160], at(k * 10));
                    drop(heard);
                    if k % 100 == 99 {
                        microphone.ring.pull();
                        microphone.look();
                    }
                }
                microphone.set(false);
            }
        });
        let said = captured.events_named(names::SOUND_DEVICE);
        assert_eq!(said.len(), 1, "once, over two unmutes: {said:?}");
        assert_eq!(said[0].fields["device"], "loopback");
        assert!(said[0].fields["message"].as_str().unwrap().contains("headphones"));
    }

    fn at(ms: u64) -> CaptureInfo {
        CaptureInfo { captured_at: Duration::from_millis(ms) }
    }

    #[test]
    fn samples_become_the_pipes_i16_clamped_with_nan_as_silence() {
        assert_eq!(to_i16(0.5), 16_384);
        assert_eq!(to_i16(-1.0), -32_767);
        assert_eq!(to_i16(3.0), 32_767);
        assert_eq!(to_i16(f32::NAN), 0);
    }

    #[test]
    fn sixteen_kilohertz_mono_is_framed_sample_for_sample_with_each_frames_time() {
        let mut ring = SpeechRing::new(16, 16);
        let mut framer =
            Framer::new(StreamFormat { sample_rate_hz: 16_000, channels: 1 }, ring.open_capture())
                .unwrap();
        // 10 ms buffers of 160 samples whose values count up, so each frame's samples show where
        // it was cut.
        let mut next = 0_i16;
        for buffer in 0..10_u64 {
            let samples: Vec<f32> = (0..160)
                .map(|_| {
                    next += 1;
                    f32::from(next) / f32::from(i16::MAX)
                })
                .collect();
            framer.push(&samples, at(buffer * 10));
        }
        ring.connected();
        let first = ring.next_frame().unwrap();
        assert_eq!((first.seq, first.captured_at), (1, Duration::ZERO));
        assert_eq!((first.samples[0], first.samples[511]), (1, 512));
        let second = ring.next_frame().unwrap();
        assert_eq!(second.captured_at, Duration::from_millis(32), "512 samples later");
        assert_eq!((second.samples[0], second.samples[511]), (513, 1_024));
        let third = ring.next_frame().unwrap();
        assert_eq!(third.samples[0], 1_025);
        assert!(ring.next_frame().is_none(), "1 600 samples make three whole frames");
    }

    #[test]
    fn a_48_kilohertz_stereo_source_gives_a_frame_each_32_ms() {
        let mut ring = SpeechRing::new(64, 64);
        let mut framer =
            Framer::new(StreamFormat { sample_rate_hz: 48_000, channels: 2 }, ring.open_capture())
                .unwrap();
        let buffer = vec![0.25_f32; 960];
        for n in 0..100_u64 {
            framer.push(&buffer, at(n * 10));
        }
        ring.connected();
        let mut times = Vec::new();
        while let Some(frame) = ring.next_frame() {
            times.push(frame.captured_at);
        }
        assert_eq!(times.len(), 31, "one second at 16 kHz is 31 whole frames");
        assert_eq!(times[1], Duration::from_millis(32));
        assert_eq!(times[30], Duration::from_millis(960));
    }

    #[test]
    fn a_buffer_that_ends_inside_a_device_frame_loses_only_that_partial_frame() {
        // 48 kHz stereo buffers of 959 samples: 479 whole frames and one sample of the next, the
        // same as the buffer of 958 samples beside it apart from that one sample.
        let format = StreamFormat { sample_rate_hz: 48_000, channels: 2 };
        let mut ragged_ring = SpeechRing::new(64, 64);
        let mut whole_ring = SpeechRing::new(64, 64);
        let mut ragged = Framer::new(format, ragged_ring.open_capture()).unwrap();
        let mut whole = Framer::new(format, whole_ring.open_capture()).unwrap();
        for n in 0..64_u64 {
            // A ramp that wraps every 200 frames, so a frame cut in the wrong place shows in its
            // samples, and a stray last sample at full scale, so one that leaked in shows too.
            let buffer: Vec<f32> = (0..479_u64)
                .flat_map(|k| {
                    let level = f32::from(u16::try_from((n * 479 + k) % 200).unwrap()) / 400.0;
                    [level, level]
                })
                .chain(std::iter::once(1.0))
                .collect();
            assert_eq!(buffer.len(), 959, "479 whole frames and one sample");
            ragged.push(&buffer, at(n * 10));
            whole.push(&buffer[..958], at(n * 10));
        }
        let frames = |ring: &mut SpeechRing| {
            ring.connected();
            let mut frames = Vec::new();
            while let Some(frame) = ring.next_frame() {
                frames.push((frame.seq, frame.captured_at, *frame.samples));
            }
            frames
        };
        let got = frames(&mut ragged_ring);
        assert_eq!(got.len(), 19, "64 buffers of 479 frames at 48 kHz are 19 whole frames");
        assert!(got == frames(&mut whole_ring), "the frames of buffers that end on a whole frame");
    }

    #[test]
    fn formats_with_no_conversion_or_no_channels_are_refused() {
        let mut ring = SpeechRing::new(4, 4);
        assert!(
            Framer::new(StreamFormat { sample_rate_hz: 32_000, channels: 1 }, ring.open_capture())
                .is_err()
        );
        assert!(
            Framer::new(StreamFormat { sample_rate_hz: 48_000, channels: 0 }, ring.open_capture())
                .is_err()
        );
    }

    #[test]
    fn the_capture_callback_allocates_nothing() {
        let mut ring = SpeechRing::new(64, 64);
        let format = StreamFormat { sample_rate_hz: 44_100, channels: 2 };
        let mut callback = Framer::new(format, ring.open_capture()).unwrap().into_callback();
        // Longer than one chunk, so the chunking runs too.
        let buffer = vec![0.1_f32; 2 * 1_323];
        let counted = allocation_counter::measure(|| {
            for n in 0..10_u64 {
                callback(&buffer, at(n * 30));
            }
        });
        assert_eq!(counted, AllocationInfo::default(), "no allocation, reallocation or free");
    }
}
