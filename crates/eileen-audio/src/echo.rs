//! Echo cancellation in the capture path (BUILD.md sections 2.2 step 1 and 2.8): what the speech
//! process hears has what the speakers played taken out, by [`EchoCanceller`] (`aec`), on the
//! reader's side of the speech ring.
//!
//! Three parts:
//!
//! - A [`Tap`] runs on an audio thread and takes a far-end reference as it goes by: in the render
//!   callback, every buffer Eileen's playback hands the speakers, her own PCM; in the loopback's
//!   capture callback, what the speakers play, other programs included. It converts the buffer to
//!   16 kHz mono and hands it, with its time, over an SPSC queue (`rtrb`), packed into pieces of
//!   10 ms whatever the device's buffer size, so the queue holds a fixed length of audio. Like
//!   every audio callback it allocates, frees, blocks and logs nothing (`tests`).
//! - A [`Line`] is the reader's end of one reference: the samples placed by their time on a
//!   16 kHz timeline, so the canceller can ask for the 10 ms that played while a given 10 ms of
//!   microphone audio was captured. Where nothing was given for a time, the line holds silence.
//! - [`Echo`] sits between the ring's handoff and its store: it takes each frame the microphone
//!   gave, cuts it into the canceller's 10 ms chunks, runs each against the lines at the same
//!   time, and puts the frame back together with the echo taken out and the chunks' capture
//!   flags, with its number and capture time unchanged. A chunk whose loopback has not all come
//!   waits for it, at most [`LOOPBACK_WAIT`] of the microphone's time.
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
//! A loopback hands a buffer over once it has captured it, so its last samples come about one
//! device period after their time, the same order as the microphone's frame: the chunk is held
//! until the loopback's line holds its end, or until the microphone has run [`LOOPBACK_WAIT`]
//! past it. Her own PCM is handed over before it sounds, but the last few ms of a buffer stay in
//! the [`Tap`] until the next one fills their piece, and a microphone with little delay gives a
//! frame that ends in them: a chunk that ends just past her line waits for it the same way, and
//! one far past it does not, since her speakers' stream then gives nothing.
//!
//! While no frame comes (a mute, or a microphone that failed or was refused), nothing reads the
//! lines, and the render callback goes on queueing her PCM: each look of the component throws
//! what was queued away, uncounted, so the queue never fills and the first frame after finds
//! the reference of its own time.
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

/// Chunks in a row in which Eileen sounded and a loopback that was started gave none of it, after
/// which it counts as not carrying her: 2 s, past the half second a loopback takes to follow a new
/// default device.
pub(crate) const WITHOUT_HER_CHUNKS: u32 = 200;

/// Pieces a reference's queue holds. The tap fills every piece but the one before a break in the
/// stamps, so this is 5.12 s of audio whatever size of buffer the device gives: past the 4 s
/// the ring's handoff holds, so a reader that waited out a write and a read still finds the
/// reference of every frame it takes.
pub(crate) const QUEUE_PIECES: usize = 512;

/// How long of the microphone's time a chunk waits for its loopback: one frame, 32 ms. A chunk
/// is looked at again as each frame comes, so a loopback up to one frame late is waited for, and
/// one later than that is read as silence where it has not come. A guess from the loopback's
/// design (it hands a buffer over one device period after its time): it must be measured on the
/// PC, with the real loopback and microphone, before it is trusted.
pub(crate) const LOOPBACK_WAIT: u64 = FRAME_SAMPLES;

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
    let piece = Piece { at: Duration::ZERO, len: 0, samples: [0.0; PIECE] };
    let tap = Tap { input, queue, lost: Arc::clone(&lost), piece };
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
    /// The piece being filled.
    piece: Piece,
}

impl Tap {
    /// Takes one buffer of interleaved samples whose first sample is at `at`. Allocates, frees,
    /// blocks and logs nothing.
    pub(crate) fn push(&mut self, buffer: &[f32], at: Duration) {
        let Self { input, queue, lost, piece } = self;
        input.convert(buffer, at, |samples, at| {
            // A stamp past the tolerance from where the piece runs on: what it holds goes first,
            // so the line takes the new stamp.
            let runs_to = index(piece.at.saturating_add(offset(piece.len, RATE_HZ)));
            if piece.len > 0 && runs_to.abs_diff(index(at)) > TOLERANCE {
                send(queue, lost, piece);
            }
            let mut done = 0_usize;
            while let Some(rest) = samples.get(done..).filter(|rest| !rest.is_empty()) {
                if piece.len == 0 {
                    piece.at = at.saturating_add(offset(done, RATE_HZ));
                }
                let take = rest.len().min(PIECE.saturating_sub(piece.len));
                let into = piece.samples.get_mut(piece.len..piece.len.saturating_add(take));
                if let (Some(into), Some(from)) = (into, rest.get(..take)) {
                    into.copy_from_slice(from);
                }
                piece.len = piece.len.saturating_add(take);
                done = done.saturating_add(take.max(1));
                if piece.len >= PIECE {
                    send(queue, lost, piece);
                }
            }
        });
    }
}

/// Queues `piece`, or counts it lost to a full queue, and empties it.
fn send(queue: &mut Producer<Piece>, lost: &AtomicU64, piece: &mut Piece) {
    if queue.push(*piece).is_err() {
        lost.fetch_add(1, Ordering::Relaxed);
    }
    piece.len = 0;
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

    /// Whether the line holds samples up to sample `end`, or never will: a piece stamped at or
    /// after it has come.
    fn covers(&mut self, end: u64) -> bool {
        self.take_until(end);
        self.next.is_some_and(|next| next >= end) || self.queue.peek().is_ok()
    }

    /// Whether what the line lacks before sample `end` is on its way: it ran on to less than a
    /// frame before it, so its stream runs and its next buffer brings the rest.
    fn is_near(&self, end: u64) -> bool {
        self.next.is_some_and(|next| next.saturating_add(FRAME_SAMPLES) > end)
    }

    /// Throws away every piece queued and the count of those lost, as nothing reads the line.
    fn discard(&mut self) {
        while self.queue.pop().is_ok() {}
        self.lost.store(0, Ordering::Relaxed);
    }

    /// Pieces lost to a full queue since the count was last taken.
    fn take_lost(&self) -> u64 {
        self.lost.swap(0, Ordering::Relaxed)
    }
}

/// A full chunk of microphone audio that waits to be run.
#[derive(Clone, Copy)]
struct Held {
    samples: [f32; CHUNK],
    /// Where it starts on the microphone's timeline.
    at: u64,
    /// How many of its samples are the microphone's; the rest completed it with silence.
    keep: usize,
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
    /// Eileen has now sounded for [`WITHOUT_HER_CHUNKS`] with none of it in the loopback started.
    pub(crate) without_her: bool,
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
    /// Full chunks that wait for their references, oldest first: at most four.
    held: VecDeque<Held>,
    own_chunk: [f32; CHUNK],
    loopback_chunk: [f32; CHUNK],
    out: [f32; CHUNK],
    /// Frames taken whose samples are not all back, oldest first: at most three.
    waiting: VecDeque<Waiting>,
    /// Frames done, for the store, oldest first: at most three.
    ready: VecDeque<RingFrame>,
    /// A frame came since the counts were last taken.
    heard: bool,
    counts: Counts,
    /// Chunks in a row in which she sounded with none of it in the loopback started, since the
    /// loopback last carried her.
    without_her: u32,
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
            held: VecDeque::with_capacity(8),
            own_chunk: [0.0; CHUNK],
            loopback_chunk: [0.0; CHUNK],
            out: [0.0; CHUNK],
            waiting: VecDeque::with_capacity(4),
            ready: VecDeque::with_capacity(4),
            heard: false,
            counts: Counts::default(),
            without_her: 0,
            last: None,
        }
    }

    /// The loopback's line, when its stream starts (`Some`) or stops (`None`). A started one runs
    /// until [`Echo::loopback_runs`] says otherwise.
    pub(crate) fn set_loopback(&mut self, line: Option<Line>) {
        self.loopback_runs = line.is_some();
        self.loopback = line;
        self.without_her = 0;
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
        self.heard = true;
        let samples = frame.samples;
        self.waiting.push_back(Waiting { frame: *frame, done: 0 });
        for sample in samples {
            if let Some(slot) = self.chunk.get_mut(self.filled) {
                *slot = f32::from(sample) / f32::from(i16::MAX);
            }
            self.filled += 1;
            if self.filled == CHUNK {
                self.hold(CHUNK);
            }
        }
        self.drain(false);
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
        self.held.clear();
        self.filled = 0;
        self.next = None;
        self.discard();
    }

    /// What was counted since the last call. When no frame came since then, nothing read the
    /// lines: what they queued is thrown away first, and what they lost is not counted.
    pub(crate) fn take_counts(&mut self) -> Counts {
        if !std::mem::take(&mut self.heard) {
            self.discard();
        }
        let lost =
            self.own.take_lost().saturating_add(self.loopback.as_ref().map_or(0, Line::take_lost));
        let counts = Counts { lost, ..self.counts };
        self.counts = Counts::default();
        counts
    }

    /// Throws away what both lines queued, uncounted.
    fn discard(&mut self) {
        self.own.discard();
        if let Some(line) = self.loopback.as_mut() {
            line.discard();
        }
    }

    /// Completes the chunk begun, if any, with silence, and runs every chunk held, so every
    /// frame taken comes out.
    fn flush(&mut self) {
        if self.filled > 0 {
            let filled = self.filled;
            for slot in self.chunk.iter_mut().skip(filled) {
                *slot = 0.0;
            }
            self.hold(filled);
        }
        self.drain(true);
    }

    /// Holds the full chunk, of which the first `keep` samples are the microphone's, and starts
    /// the next.
    fn hold(&mut self, keep: usize) {
        self.held.push_back(Held { samples: self.chunk, at: self.chunk_at, keep });
        self.chunk_at = self.chunk_at.saturating_add(CHUNK_SAMPLES);
        self.filled = 0;
    }

    /// Runs the chunks held, oldest first, while their references are in, or give nothing, or
    /// have been waited for [`LOOPBACK_WAIT`]; all of them when `all`.
    fn drain(&mut self, all: bool) {
        let heard_to = self.next.map_or(0, |(_, next)| next);
        while let Some(held) = self.held.front().copied() {
            let end = held.at.saturating_add(CHUNK_SAMPLES);
            let ready = all
                || heard_to >= end.saturating_add(LOOPBACK_WAIT)
                || ((self.own.covers(end) || !self.own.is_near(end))
                    && match self.loopback.as_mut() {
                        Some(line) if self.loopback_runs => line.covers(end),
                        Some(_) | None => true,
                    });
            if !ready {
                return;
            }
            self.held.pop_front();
            self.run(&held);
        }
    }

    /// Runs one chunk and writes its first `keep` samples back into the waiting frames.
    fn run(&mut self, held: &Held) {
        let Held { samples, at, keep } = *held;
        self.own.read(at, &mut self.own_chunk);
        let loopback = match self.loopback.as_mut() {
            Some(line) if self.loopback_runs => {
                line.read(at, &mut self.loopback_chunk);
                Some(&self.loopback_chunk)
            }
            Some(_) | None => None,
        };
        let processed = self.canceller.process(&samples, loopback, &self.own_chunk, &mut self.out);
        let flags = if let Ok(report) = processed {
            self.counts.repaired = self.counts.repaired.saturating_add(u64::from(report.repaired));
            self.last = Some(report.reference);
            self.hear_her(report.reference, report.flags.playback);
            report.flags
        } else {
            // The output holds the microphone's samples unprocessed.
            self.counts.refused = self.counts.refused.saturating_add(1);
            CaptureFlags::default()
        };
        let mut samples = self.out.get(..keep).unwrap_or_default().iter();
        while let Some(waiting) = self.waiting.front_mut() {
            for slot in waiting.frame.samples.iter_mut().skip(waiting.done) {
                let Some(sample) = samples.next() else { return };
                *slot = to_i16(*sample);
                waiting.frame.flags.playback |= flags.playback;
                waiting.frame.flags.other_audio |= flags.other_audio;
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

    /// Counts how long the loopback started has carried none of her voice, from the `reference` of
    /// a chunk and whether she `sounds` in it. A stream's health cannot say this: Windows' loopback
    /// gives no buffer while nothing plays, as a failed one does.
    const fn hear_her(&mut self, reference: Reference, sounds: bool) {
        match reference {
            Reference::Loopback => self.without_her = 0,
            Reference::OwnPcm if sounds && self.loopback.is_some() => {
                self.without_her = self.without_her.saturating_add(1);
                if self.without_her == WITHOUT_HER_CHUNKS {
                    self.counts.without_her = true;
                }
            }
            Reference::OwnPcm | Reference::Bypassed => {}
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
