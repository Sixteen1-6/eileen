//! What a device's own audio thread touches: the component's callback on loan, the counts and
//! flags the other threads read, and the conversion to the format the component was promised.
//!
//! Everything here that a buffer or an error reaches is an atomic load or store, arithmetic on
//! buffers allocated at the open, or the component's callback, so it allocates, frees, blocks and
//! logs nothing (`tests::no_audio_callback_allocates`). The callback goes back to the device
//! thread when the audio thread lets go of its closure, after its last buffer.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::Thread;
use std::time::Duration;

use eileen_stdx::num;

use crate::capture::ToSpeech;
use crate::stream::{
    AudioError, CaptureCallback, CaptureInfo, RenderCallback, RenderInfo, StreamFormat,
};

/// A lock whose data stays usable after a panic elsewhere: every holder only moves a value.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What one start of a source or sink shares between the component, the device thread and the
/// audio threads of the devices it opens in turn.
#[derive(Debug, Default)]
pub(super) struct Run {
    /// The component stopped it: its callback is not called again.
    stopped: AtomicBool,
    /// Buffers its devices have given or taken.
    buffers: AtomicU64,
    /// Devices it has opened.
    opened: AtomicU32,
    /// Its last stream is closed and its callback dropped.
    closed: Mutex<bool>,
    closing: Condvar,
}

impl Run {
    /// From here on no buffer reaches the component's callback.
    pub(super) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    pub(super) fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    pub(super) fn buffers(&self) -> u64 {
        self.buffers.load(Ordering::Relaxed)
    }

    pub(super) fn note_opened(&self) {
        self.opened.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn opened(&self) -> u32 {
        self.opened.load(Ordering::Relaxed)
    }

    /// Notes that its last stream is closed.
    pub(super) fn close(&self) {
        *lock(&self.closed) = true;
        self.closing.notify_all();
    }

    /// Waits up to `limit` for [`Self::close`]; whether it came.
    pub(super) fn wait_closed(&self, limit: Duration) -> bool {
        match self.closing.wait_timeout_while(lock(&self.closed), limit, |closed| !*closed) {
            Ok((closed, _)) => *closed,
            Err(poisoned) => *poisoned.into_inner().0,
        }
    }
}

/// Where the source's or sink's clock starts: at the first buffer of its first stream, on the
/// devices' own clock, which every stream shares.
#[derive(Debug)]
pub(super) struct Epoch(AtomicU64);

impl Default for Epoch {
    fn default() -> Self {
        Self(AtomicU64::new(Self::UNSET))
    }
}

impl Epoch {
    const UNSET: u64 = u64::MAX;

    /// The source's or sink's time at a device's time `at`. One audio thread at a time asks.
    fn since(&self, at: Duration) -> Duration {
        let at = num::saturating_u64_from_u128(at.as_nanos());
        let mut start = self.0.load(Ordering::Relaxed);
        if start == Self::UNSET {
            start = at;
            self.0.store(at, Ordering::Relaxed);
        }
        Duration::from_nanos(at.saturating_sub(start))
    }
}

/// Why a stream has to be opened again, as its error callback tells the device thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Reason {
    /// Another device is the default now; the stream still runs on the old one.
    Changed = 1,
    /// The device went away and no other took its place.
    Gone = 2,
    /// The stream failed.
    Failed = 3,
    /// The device stopped giving or taking buffers and said nothing.
    Quiet = 4,
}

/// One stream's trouble. Each stream has its own, so a late report on a closed stream cannot
/// close the one after it.
#[derive(Debug)]
pub(super) struct Trouble {
    reason: AtomicU8,
    keeper: Thread,
}

impl Trouble {
    /// Trouble that wakes `keeper`, the device thread, when it comes.
    pub(super) const fn new(keeper: Thread) -> Self {
        Self { reason: AtomicU8::new(0), keeper }
    }

    /// Reports `reason` and wakes the device thread. Called on the audio thread.
    pub(super) fn report(&self, reason: Reason) {
        self.reason.store(reason as u8, Ordering::Release);
        self.keeper.unpark();
    }

    /// What was reported last, if anything was.
    pub(super) fn reason(&self) -> Option<Reason> {
        let reported = self.reason.load(Ordering::Acquire);
        [Reason::Changed, Reason::Gone, Reason::Failed, Reason::Quiet]
            .into_iter()
            .find(|reason| *reason as u8 == reported)
    }
}

/// Where the component's callback waits while no stream has it.
pub(super) type Home<C> = Arc<Mutex<Option<C>>>;

/// The component's callback and what its audio thread counts, for one stream. Dropping it, which
/// the audio thread does once its last buffer is done, puts the callback back in its home, so the
/// next stream runs the same one and no audio callback ever takes a lock.
pub(super) struct Feed<C> {
    callback: Option<C>,
    home: Home<C>,
    run: Arc<Run>,
    epoch: Arc<Epoch>,
    trouble: Arc<Trouble>,
}

impl<C> Drop for Feed<C> {
    fn drop(&mut self) {
        if let Some(callback) = self.callback.take() {
            *lock(&self.home) = Some(callback);
        }
    }
}

impl<C> Feed<C> {
    /// Takes the callback from its home for a new stream; `None` while another stream has it.
    pub(super) fn take(
        home: &Home<C>,
        run: &Arc<Run>,
        epoch: &Arc<Epoch>,
        trouble: &Arc<Trouble>,
    ) -> Option<Self> {
        let callback = Some(lock(home).take()?);
        let (home, run) = (Arc::clone(home), Arc::clone(run));
        Some(Self { callback, home, run, epoch: Arc::clone(epoch), trouble: Arc::clone(trouble) })
    }

    /// Where the stream's error callback reports.
    pub(super) fn trouble(&self) -> Arc<Trouble> {
        Arc::clone(&self.trouble)
    }

    /// Counts a buffer, and gives the callback unless the component stopped the stream.
    fn buffer(&mut self) -> Option<&mut C> {
        self.run.buffers.fetch_add(1, Ordering::Relaxed);
        if self.run.is_stopped() { None } else { self.callback.as_mut() }
    }
}

impl Feed<RenderCallback> {
    /// Fills a device's buffer that will play at `at` on the device's clock: with the component's
    /// audio, or with silence once it stopped the stream.
    pub(super) fn fill(&mut self, out: &mut [f32], at: Duration) {
        let plays_at = self.epoch.since(at);
        match self.buffer() {
            Some(fill) => fill(out, RenderInfo { plays_at }),
            None => out.fill(0.0),
        }
    }
}

impl Feed<CaptureCallback> {
    /// The feed of a device that captures at `format`, or why it cannot be captured.
    pub(super) fn capturing(self, format: StreamFormat) -> Result<CaptureFeed, AudioError> {
        let speech = ToSpeech::new(format).map_err(|_| AudioError::Unsupported(format))?;
        Ok(CaptureFeed { feed: self, speech })
    }
}

/// A capture stream's feed: the device's buffers become 16 kHz mono on their way.
pub(super) struct CaptureFeed {
    feed: Feed<CaptureCallback>,
    speech: ToSpeech,
}

impl CaptureFeed {
    /// Takes a device's buffer whose first sample it captured at `at` on its own clock.
    pub(super) fn push(&mut self, buffer: &[f32], at: Duration) {
        let captured_at = self.feed.epoch.since(at);
        let Some(on_buffer) = self.feed.buffer() else { return };
        self.speech.convert(buffer, captured_at, |samples, captured_at| {
            on_buffer(samples, CaptureInfo { captured_at });
        });
    }
}
