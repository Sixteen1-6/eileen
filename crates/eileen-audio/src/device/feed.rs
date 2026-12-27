//! What a device's own audio thread touches: the component's callback on loan, the counts and
//! flags the other threads read, and the conversion to the format the component was promised.
//!
//! Everything here that a buffer or an error reaches is an atomic load or store, a read of the
//! monotonic clock, arithmetic on buffers allocated at the open, or the component's callback, so it
//! allocates, frees, blocks and logs nothing (`tests::no_audio_callback_allocates`). The callback
//! goes back to the device thread when the audio thread lets go of its closure, after its last
//! buffer.

use std::mem;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::Thread;
use std::time::Duration;

use eileen_stdx::clock::Clock;

use crate::capture::ToSpeech;
use crate::stream::{
    AudioError, CaptureCallback, CaptureInfo, Refusal, RenderCallback, RenderInfo, StreamFormat,
};

/// A lock whose data stays usable after a panic elsewhere: every holder only moves a value.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The clock's monotonic time.
pub(super) fn now(clock: &dyn Clock) -> Duration {
    Duration::from_nanos(clock.mono().0)
}

/// What one start of a source or sink shares between the component, the device thread and the
/// audio threads of the devices it opens in turn.
#[derive(Debug, Default)]
pub(super) struct Run {
    /// The component stopped it: its callback is not called again.
    stopped: AtomicBool,
    /// Buffers its devices have given or taken.
    buffers: AtomicU64,
    /// Devices that have given or taken a buffer, one after the other.
    devices: AtomicU32,
    /// Nanoseconds of exact zeros captured since the last sample that was not one.
    blank: AtomicU64,
    /// Why the system keeps the device from Eileen, as the device thread last read it.
    refused: Mutex<Option<Refusal>>,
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

    pub(super) fn devices(&self) -> u32 {
        self.devices.load(Ordering::Relaxed)
    }

    /// How long its devices have captured nothing but exact zeros.
    pub(super) fn blank(&self) -> Duration {
        Duration::from_nanos(self.blank.load(Ordering::Relaxed))
    }

    /// Notes a captured buffer of this length, on the audio thread, the one thread that does.
    fn captured(&self, buffer: &[f32], length: Duration) {
        let blank = if buffer.iter().any(|sample| *sample != 0.0) {
            0
        } else {
            let length = u64::try_from(length.as_nanos()).unwrap_or(u64::MAX);
            self.blank.load(Ordering::Relaxed).saturating_add(length)
        };
        self.blank.store(blank, Ordering::Relaxed);
    }

    pub(super) fn refusal(&self) -> Option<Refusal> {
        *lock(&self.refused)
    }

    /// Notes whether the system keeps the device from Eileen.
    pub(super) fn refuse(&self, refusal: Option<Refusal>) {
        *lock(&self.refused) = refusal;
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

/// Why a stream has to be opened again, as its error callback tells the device thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Reason {
    /// Another device is the default now, to which Windows may have moved the stream already, or
    /// the device runs at another rate.
    Changed = 1,
    /// The endpoint was invalidated: unplugged, or only reconfigured, so another may be there.
    Gone = 2,
    /// The stream failed.
    Failed = 3,
    /// The device stopped giving or taking buffers and said nothing.
    Quiet = 4,
    /// The system keeps the device from Eileen now, and sends zeros in its place.
    Refused = 5,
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
        [Reason::Changed, Reason::Gone, Reason::Failed, Reason::Quiet, Reason::Refused]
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
    /// The source's or sink's own clock, which stamps each buffer as it comes. The driver's stamps
    /// are not used: a bad driver's stand still or start hours away, and speech from before a
    /// restart of the speech process would then go out as live.
    clock: Arc<dyn Clock>,
    /// Its device is counted: a buffer has moved.
    counted: bool,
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
        clock: &Arc<dyn Clock>,
        trouble: &Arc<Trouble>,
    ) -> Option<Self> {
        let callback = Some(lock(home).take()?);
        let (home, run, clock) = (Arc::clone(home), Arc::clone(run), Arc::clone(clock));
        Some(Self { callback, home, run, clock, counted: false, trouble: Arc::clone(trouble) })
    }

    /// Where the stream's error callback reports.
    pub(super) fn trouble(&self) -> Arc<Trouble> {
        Arc::clone(&self.trouble)
    }

    /// Counts a buffer, and its device with the first one, and gives the callback unless the
    /// component stopped the stream.
    fn buffer(&mut self) -> Option<&mut C> {
        if !mem::replace(&mut self.counted, true) {
            self.run.devices.fetch_add(1, Ordering::Relaxed);
        }
        self.run.buffers.fetch_add(1, Ordering::Relaxed);
        if self.run.is_stopped() { None } else { self.callback.as_mut() }
    }
}

impl Feed<RenderCallback> {
    /// Fills a device's buffer: with the component's audio, or with silence once it stopped the
    /// stream.
    pub(super) fn fill(&mut self, out: &mut [f32]) {
        let plays_at = now(&*self.clock);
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
        Ok(CaptureFeed { feed: self, speech, behind: Duration::ZERO })
    }
}

/// A capture stream's feed: the device's buffers become 16 kHz mono on their way.
pub(super) struct CaptureFeed {
    feed: Feed<CaptureCallback>,
    speech: ToSpeech,
    /// How long before its buffer comes a sample was heard, besides the buffer's own length.
    behind: Duration,
}

impl CaptureFeed {
    /// The same feed for a device whose samples come `delay` after they were heard, besides the
    /// buffer they are in.
    #[cfg_attr(
        all(not(test), not(all(target_os = "macos", target_arch = "aarch64"))),
        expect(dead_code, reason = "only Core Audio and the tests read a capture delay")
    )]
    pub(super) fn behind(self, delay: Duration) -> Self {
        Self { behind: delay, ..self }
    }

    /// Takes a device's buffer.
    pub(super) fn push(&mut self, buffer: &[f32]) {
        // It comes once its last sample is captured and has been on its way, and is stamped with
        // its first one's time.
        let length = self.speech.length(buffer);
        let captured_at = now(&*self.feed.clock).saturating_sub(length.saturating_add(self.behind));
        self.feed.run.captured(buffer, length);
        let Some(on_buffer) = self.feed.buffer() else { return };
        self.speech.convert(buffer, captured_at, |samples, captured_at| {
            on_buffer(samples, CaptureInfo { captured_at });
        });
    }
}
