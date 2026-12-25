//! Echo cancellation in the capture path (BUILD.md sections 2.2 step 1 and 2.8): what the speech
//! process hears has what the speakers played taken out, by [`EchoCanceller`] (`aec`), on the
//! reader's side of the speech ring.
//!
//! Three parts:
//!
//! - A [`Tap`] runs on an audio thread and takes a far-end reference as it goes by: in the render
//!   callback, every buffer Eileen's playback hands the speakers, her own PCM; in the loopback's
//!   capture callback, what the speakers play, other programs included. It converts the buffer to
//!   16 kHz mono and hands it, with its time, over an SPSC queue (`rtrb`). Like every audio
//!   callback it allocates, frees, blocks and logs nothing (`tests`).
//! - A [`Line`] is the reader's end of one reference: the samples placed by their time on a
//!   16 kHz timeline, so the canceller can ask for the 10 ms that played while a given 10 ms of
//!   microphone audio was captured. Where nothing was given for a time, the line holds silence.
//! - [`Echo`] sits between the ring's handoff and its store: it takes each frame the microphone
//!   gave, cuts it into the canceller's 10 ms chunks, runs each against the lines at the same
//!   time, and puts the frame back together with the echo taken out and the chunks' capture
//!   flags, with its number and capture time unchanged.
//!
//! Times: a buffer's time is the device's stamp, `plays_at` for the speakers and `captured_at`
//! for the microphone and the loopback, all on the process's monotonic clock (each device's own
//! `SystemClock`, made one after the other, so they agree to within microseconds), and a test's
//! on the room's one timeline. A stamp is late or early by an audio thread's wakeup, so each
//! timeline runs on by its own sample count, and takes a stamp again only when it differs from
//! that count by more than 5 ms, as `PulseAudio`'s echo canceller resynchronises past its 5 ms
//! tolerance: a device change, a lost buffer or clocks that drifted apart. Her speakers' stamp is
//! when the device asked, sooner than the sound by what waits in its queue, and the microphone's
//! is late by what waited in its own, so the echo always comes after its reference, which AEC3's
//! delay estimate finds.
//!
//! A frame is 512 samples and a chunk 160, so a frame's last chunk ends in the next frame for
//! four frames in five: such a frame leaves [`Echo`] when the next one comes, 32 ms later. A
//! frame after a gap in the microphone's timeline (a new stream, a lost frame) first completes
//! the chunk the earlier one began with silence.
//!
//! Prior art, read in the code: `PulseAudio`'s `module-echo-cancel.c` (commit `5ec2aec56abe`:
//! `calc_diff`, `apply_diff_time`, `do_resync`, `do_push`), `PipeWire`'s
//! `src/modules/module-echo-cancel.c` (commit `318141257335`: `process`, the play and delayed
//! play ring buffers) and Zed's `crates/audio/src/audio_pipeline.rs` with
//! `audio_pipeline/echo_canceller.rs` (commit `51241d4560e9`). docs/wp/WP4-voice.md says what was
//! taken from each and what is better here.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use eileen_contracts::speech::AUDIO_FRAME_SAMPLES;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::aec::{CHUNK, EchoCanceller, RATE_HZ, Reference};
use crate::capture::{ToSpeech, offset, to_i16};
use crate::resample::ResampleError;
use crate::ring::{CaptureFlags, RingFrame};
use crate::stream::StreamFormat;

/// Samples a piece of reference carries at most: one chunk.
const PIECE: usize = CHUNK;

/// Pieces a reference's queue holds: 5.12 s, past the 4 s the ring's handoff holds, so a
/// reader that waited out a write and a read still finds the reference of every frame it takes.
pub(crate) const QUEUE_PIECES: usize = 512;

/// Samples a line keeps: 2.048 s, a power of two.
const LINE_SAMPLES: usize = 1 << 15;

/// How far a stamp may be from where its timeline runs on before the timeline takes it: 5 ms.
const TOLERANCE: u64 = 80;

/// Chunk length as the timeline's unit.
const CHUNK_SAMPLES: u64 = 160;

/// Frame length as the timeline's unit.
const FRAME_SAMPLES: u64 = 512;

/// No sample: the tag of a line's slot that holds none yet.
const EMPTY: u64 = u64::MAX;

/// Some reference audio and its first sample's time.
#[derive(Clone, Copy)]
struct Piece {
    at: Duration,
    len: usize,
    samples: [f32; PIECE],
}

/// A new reference: the audio thread's end, for buffers of `format`, and the reader's.
pub(crate) fn reference(format: StreamFormat) -> Result<(Tap, Line), ResampleError> {
    let input = ToSpeech::new(format)?;
    let (queue, from) = RingBuffer::new(QUEUE_PIECES);
    let lost = Arc::new(AtomicU64::new(0));
    let tap = Tap { input, queue, lost: Arc::clone(&lost) };
    let line = Line {
        queue: from,
        lost,
        samples: vec![0.0; LINE_SAMPLES].into_boxed_slice(),
        tags: vec![EMPTY; LINE_SAMPLES].into_boxed_slice(),
        next: None,
    };
    Ok((tap, line))
}

/// A reference's audio-thread end. See the module doc.
pub(crate) struct Tap {
    input: ToSpeech,
    queue: Producer<Piece>,
    /// Pieces lost to a full queue.
    lost: Arc<AtomicU64>,
}

impl Tap {
    /// Takes one buffer of interleaved samples whose first sample is at `at`. Allocates, frees,
    /// blocks and logs nothing.
    pub(crate) fn push(&mut self, buffer: &[f32], at: Duration) {
        let Self { input, queue, lost } = self;
        input.convert(buffer, at, |samples, at| {
            let mut done = 0_usize;
            for part in samples.chunks(PIECE) {
                let mut piece = Piece {
                    at: at.saturating_add(offset(done, RATE_HZ)),
                    len: part.len(),
                    samples: [0.0; PIECE],
                };
                if let Some(into) = piece.samples.get_mut(..part.len()) {
                    into.copy_from_slice(part);
                }
                done = done.saturating_add(part.len());
                if queue.push(piece).is_err() {
                    lost.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
    }
}

/// A reference's reader end: its samples by their place on the 16 kHz timeline. See the module
/// doc.
pub(crate) struct Line {
    queue: Consumer<Piece>,
    lost: Arc<AtomicU64>,
    samples: Box<[f32]>,
    /// The timeline's sample each slot holds, [`EMPTY`] for none.
    tags: Box<[u64]>,
    /// Where the last piece ended on the timeline.
    next: Option<u64>,
}

impl Line {
    /// The 10 ms of reference from sample `from` into `out`, silence where none was given.
    fn read(&mut self, from: u64, out: &mut [f32; CHUNK]) {
        self.take_until(from.saturating_add(CHUNK_SAMPLES));
        for (n, sample) in (from..).zip(out.iter_mut()) {
            let slot = slot(n);
            let tagged = self.tags.get(slot).is_some_and(|tag| *tag == n);
            *sample =
                if tagged { self.samples.get(slot).copied().unwrap_or_default() } else { 0.0 };
        }
    }

    /// Places every queued piece stamped before sample `until`, leaving later ones queued, so a
    /// reader that is behind still finds the samples it asks for.
    fn take_until(&mut self, until: u64) {
        while let Ok(piece) = self.queue.peek() {
            if index(piece.at) >= until {
                break;
            }
            let Ok(piece) = self.queue.pop() else { break };
            self.place(&piece);
        }
    }

    fn place(&mut self, piece: &Piece) {
        let start = resync(self.next, index(piece.at));
        let samples = piece.samples.get(..piece.len).unwrap_or_default();
        for (n, sample) in (start..).zip(samples) {
            let slot = slot(n);
            if let (Some(tag), Some(into)) = (self.tags.get_mut(slot), self.samples.get_mut(slot)) {
                *tag = n;
                *into = *sample;
            }
        }
        self.next = Some(start.saturating_add(u64::try_from(piece.len).unwrap_or(u64::MAX)));
    }

    /// Pieces lost to a full queue since the count was last taken.
    fn take_lost(&self) -> u64 {
        self.lost.swap(0, Ordering::Relaxed)
    }
}

/// A frame whose echo-cancelled samples are not all in.
struct Waiting {
    frame: RingFrame,
    /// Its samples written back so far.
    done: usize,
}

/// What [`Echo`] counted since it was last asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    /// Chunks in which a NaN, infinite or far too large sample was made silence.
    pub(crate) repaired: u64,
    /// Chunks the canceller refused, which went on as the microphone gave them.
    pub(crate) refused: u64,
    /// Reference pieces lost to a full queue.
    pub(crate) lost: u64,
}

/// The echo canceller between the ring's handoff and its store. See the module doc.
pub(crate) struct Echo {
    canceller: EchoCanceller,
    own: Line,
    /// The loopback's line while its stream is started, and whether it runs.
    loopback: Option<Line>,
    loopback_runs: bool,
    /// The capture stream of the last frame taken, and the microphone's timeline where it ended.
    next: Option<(u64, u64)>,
    /// The chunk being filled, how much of it is, and where it starts on the timeline.
    chunk: [f32; CHUNK],
    filled: usize,
    chunk_at: u64,
    own_chunk: [f32; CHUNK],
    loopback_chunk: [f32; CHUNK],
    out: [f32; CHUNK],
    /// Frames taken whose samples are not all back, oldest first: at most two.
    waiting: VecDeque<Waiting>,
    /// Frames done, for the store, oldest first: at most two.
    ready: VecDeque<RingFrame>,
    counts: Counts,
    /// The reference of the last chunk, which the tests read.
    last: Option<Reference>,
}

impl Echo {
    /// An echo canceller with Eileen's own PCM on `own`, and no loopback yet.
    pub(crate) fn new(own: Line) -> Self {
        Self {
            canceller: EchoCanceller::new(),
            own,
            loopback: None,
            loopback_runs: false,
            next: None,
            chunk: [0.0; CHUNK],
            filled: 0,
            chunk_at: 0,
            own_chunk: [0.0; CHUNK],
            loopback_chunk: [0.0; CHUNK],
            out: [0.0; CHUNK],
            waiting: VecDeque::with_capacity(3),
            ready: VecDeque::with_capacity(3),
            counts: Counts::default(),
            last: None,
        }
    }

    /// The loopback's line, when its stream starts (`Some`) or stops (`None`). A started one runs
    /// until [`Echo::loopback_runs`] says otherwise.
    pub(crate) fn set_loopback(&mut self, line: Option<Line>) {
        self.loopback_runs = line.is_some();
        self.loopback = line;
    }

    /// Whether the loopback's stream gives buffers, as its health says.
    pub(crate) const fn loopback_runs(&mut self, runs: bool) {
        self.loopback_runs = runs && self.loopback.is_some();
    }

    /// Takes one frame from the handoff. Frames come back out of [`Echo::pop`] in order.
    pub(crate) fn push(&mut self, frame: &RingFrame) {
        let at = index(frame.captured_at);
        let start = match self.next {
            Some((stream, next)) if stream == frame.stream => resync(Some(next), at),
            Some(_) | None => at,
        };
        if self.next.is_none_or(|(stream, next)| stream != frame.stream || next != start) {
            self.flush();
            self.chunk_at = start;
        }
        self.next = Some((frame.stream, start.saturating_add(FRAME_SAMPLES)));
        let samples = frame.samples;
        self.waiting.push_back(Waiting { frame: *frame, done: 0 });
        for sample in samples {
            if let Some(slot) = self.chunk.get_mut(self.filled) {
                *slot = f32::from(sample) / f32::from(i16::MAX);
            }
            self.filled += 1;
            if self.filled == CHUNK {
                self.run(CHUNK);
            }
        }
    }

    /// The oldest frame done.
    pub(crate) fn pop(&mut self) -> Option<RingFrame> {
        self.ready.pop_front()
    }

    /// Capture stopped: what was taken and not done is dropped, and the next frame starts a new
    /// timeline. AEC3's state stays, so it cancels from the first words after an unmute.
    pub(crate) fn restart(&mut self) {
        self.waiting.clear();
        self.ready.clear();
        self.filled = 0;
        self.next = None;
    }

    /// What was counted since the last call.
    pub(crate) fn take_counts(&mut self) -> Counts {
        let lost =
            self.own.take_lost().saturating_add(self.loopback.as_ref().map_or(0, Line::take_lost));
        let counts = Counts { lost, ..self.counts };
        self.counts = Counts::default();
        counts
    }

    /// Completes the chunk begun, if any, with silence, so every frame taken comes out.
    fn flush(&mut self) {
        if self.filled == 0 {
            return;
        }
        let filled = self.filled;
        for slot in self.chunk.iter_mut().skip(filled) {
            *slot = 0.0;
        }
        self.run(filled);
    }

    /// Runs the full chunk and writes its first `keep` samples back into the waiting frames.
    fn run(&mut self, keep: usize) {
        self.own.read(self.chunk_at, &mut self.own_chunk);
        let loopback = match self.loopback.as_mut() {
            Some(line) if self.loopback_runs => {
                line.read(self.chunk_at, &mut self.loopback_chunk);
                Some(&self.loopback_chunk)
            }
            Some(_) | None => None,
        };
        let processed =
            self.canceller.process(&self.chunk, loopback, &self.own_chunk, &mut self.out);
        let flags = if let Ok(report) = processed {
            self.counts.repaired = self.counts.repaired.saturating_add(u64::from(report.repaired));
            self.last = Some(report.reference);
            report.flags
        } else {
            // The output holds the microphone's samples unprocessed.
            self.counts.refused = self.counts.refused.saturating_add(1);
            CaptureFlags::default()
        };
        self.chunk_at = self.chunk_at.saturating_add(CHUNK_SAMPLES);
        self.filled = 0;
        let mut samples = self.out.get(..keep).unwrap_or_default().iter();
        while let Some(waiting) = self.waiting.front_mut() {
            waiting.frame.flags.playback |= flags.playback;
            waiting.frame.flags.other_audio |= flags.other_audio;
            for slot in waiting.frame.samples.iter_mut().skip(waiting.done) {
                let Some(sample) = samples.next() else { return };
                *slot = to_i16(*sample);
                waiting.done += 1;
            }
            if waiting.done < AUDIO_FRAME_SAMPLES {
                return;
            }
            if let Some(done) = self.waiting.pop_front() {
                self.ready.push_back(done.frame);
            }
        }
    }

    /// The reference of the last chunk.
    #[cfg(test)]
    pub(crate) const fn last_reference(&self) -> Option<Reference> {
        self.last
    }
}

/// Where a timeline that ran on to `next` goes on, given a stamp at `stamped`: on from `next`
/// within [`TOLERANCE`], at the stamp past it or with no timeline yet.
const fn resync(next: Option<u64>, stamped: u64) -> u64 {
    match next {
        Some(next) if next.abs_diff(stamped) <= TOLERANCE => next,
        Some(_) | None => stamped,
    }
}

/// A time's sample on the 16 kHz timeline, to the nearest.
fn index(at: Duration) -> u64 {
    let samples = (at.as_nanos() * u128::from(RATE_HZ) + 500_000_000) / 1_000_000_000;
    u64::try_from(samples).unwrap_or(u64::MAX)
}

/// The line's slot of sample `n`.
fn slot(n: u64) -> usize {
    usize::try_from(n % LINE_SAMPLES as u64).unwrap_or_default()
}

#[cfg(test)]
mod tests;
