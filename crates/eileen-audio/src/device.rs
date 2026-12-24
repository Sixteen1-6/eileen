//! Real devices as a source and a sink: the default microphone, the default speakers and, on
//! Windows and Linux, their loopback (BUILD.md sections 2.8 and 6.6), through cpal on Windows,
//! Eileen's own client of the audio server on Linux and Core Audio on macOS.
//!
//! A [`Device`] is a source or sink whose format never changes, over a device that may. The source
//! gives 16 kHz mono whatever the endpoint runs at (48, 44.1 or 16 kHz, and 24 kHz on macOS; any
//! other rate is refused, logged and tried again, since the default device may change), and the
//! sink takes 48 kHz stereo, which Windows, the audio server or Core Audio fits to the endpoint. So
//! a lost or changed device needs no restart of the component: its device thread ([`keeper`])
//! opens the new default and the same callback carries on, with a reply's queued audio still in it.
//!
//! Why 48 kHz even on a 44.1 kHz endpoint, where section 6.6 leaves the choice between Windows'
//! converter and Eileen's 147:80 to this part: playback converts a reply as it queues it, up to
//! 30 s ahead, so a queue at the endpoint's own rate would be at the wrong one after a change to a
//! device at another, and the sink would have to ask a device its rate before the component starts.
//!
//! - [`feed`]: what the audio threads touch. No allocation, free, lock, wait or log.
//! - [`keeper`]: the device thread, one for each source or sink, which alone calls the device's
//!   library: open, watch, open again with a bounded backoff, close.
//! - `wasapi`, on Windows only: the three hosts over cpal; `pulse`, on Linux only: the three over
//!   `eileen-audio-linux`; `coreaudio`, on macOS only: two over `eileen-audio-mac`. Everything else
//!   is tested on every OS over a host the tests play (`tests`).
//!
//! # What the component sees
//!
//! - A start never waits for a device: the device thread opens it, and what fails is logged there.
//! - A stop first closes a gate the audio callback reads, so from then on the component's callback
//!   gets nothing even if the driver hangs, then waits up to [`STOP_WITHIN`] for the stream to be
//!   closed: a mute really stops the microphone, since a host's stream ends its callback and lets
//!   go of the endpoint when it drops.
//! - A microphone the system keeps from Eileen stays closed, and [`StreamHealth::refused`] says
//!   why. Whether it does is read before each open, so listening starts within 4 s of the user
//!   allowing it, and nothing here ever asks them.
//! - A microphone that gives only exact zeros for [`BLANK_AFTER`] is [`StreamHealth::blank`]: the
//!   quietest room has some noise. It stays open, unless the system turns out to refuse it now.
//! - [`AudioStream::health`] says whether buffers still move and how many devices the stream has
//!   run on. It is worked out on the asking side from a count, so a device call that never returns
//!   shows as a stall like any other. A device counts from its first buffer, not from its open,
//!   since cpal's `play` only queues the start, whose failure comes later as an error.
//! - A buffer is stamped as it comes, on the source's or sink's own clock, a captured one less its
//!   own length, so with its first sample's time. On macOS it is stamped less the device's own
//!   delay too, read at the open (some 127 ms on an iPhone used as the microphone, under 2 ms on a
//!   Mac's own), which the Windows host does not read. When the audio thread was held up the
//!   stamp is late by as long, at most its queue's 100 ms on Windows, and a frame's age is out by
//!   no more, well inside the 250 ms its replayed flag allows.
//!
//! # Prior art
//!
//! Read in their code on 2026-12-21, each at the commit given. `coreaudio` lists what was read for
//! macOS:
//!
//! - cpal 0.18.2, `src/host/wasapi/{device,stream}.rs`: a stream on the default device reports a
//!   new default as `StreamInvalidated`, a failed one ends its thread, a wait for a buffer has no
//!   deadline, and dropping a stream joins its thread. So a stream is opened again on any report,
//!   and its buffers are watched. Its comment that a stream stays on the old device is wrong, and
//!   cpal has taken it back (issue 1339, pull request 1350, not released yet): from Windows 10
//!   1607 a stream opened on the default device moves to the new one by itself (Microsoft's
//!   "Automatic Stream Routing"). Opening it again is a second move, about 50 ms by that issue's
//!   measure, kept because it takes the new device's own format and because nothing says that a
//!   loopback moves too.
//! - OBS Studio `8057a2e642bd`, `plugins/win-wasapi/win-wasapi.cpp`: capture and reconnection on
//!   threads apart, MMCSS joined on the capture thread, at once after a default change and every
//!   3 s after a failure. Taken: the two waits and MMCSS. Better: the wait grows from 0.25 s to 4 s
//!   instead of a fixed 3 s, and a device that goes quiet without an error is opened again; OBS
//!   waits for its buffers without a limit. It stamps a microphone's buffers on its own clock,
//!   less their length, unless told otherwise. Taken for every source.
//! - Chromium `e0a32e5a3929`, `media/audio/win/audio_low_latency_input_win.cc`: a capture queue of
//!   100 ms, since the shortest one had glitches, and its own clock for a stream whose first stamp
//!   from the driver is over 500 ms out. Taken: the queue. Better: no driver's stamp is used, so
//!   none has to be checked, and one that goes wrong later does no harm.
//! - `RustDesk` `0d0ed8b3ebaf`, `src/server/audio_service.rs` and `audio_capture_error.rs`: the
//!   error callback only sets a flag, each stream has its own flag, and the service thread opens
//!   the next stream. Taken: all three. Better: the flag wakes the thread instead of being polled.
//! - Zed `424843ec7fd8`, `crates/livekit_client/src/livekit_client/playback.rs`: a loop that opens
//!   the new default and carries on, on macOS only (its other listeners never fire). Its callbacks
//!   allocate, lock and log; none here do.
//! - `LiveKit`'s Rust SDK `3e9c6ef26537`, `examples/local_audio/src/audio_playback.rs`: the running
//!   flag its callback reads first. Taken as the gate; there a stop leaves the device running.
//! - Pipecat `f5ebf3e39d0d`, `src/pipecat/transports/local/audio.py`: no recovery from a lost
//!   device at all.

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod coreaudio;
mod feed;
mod keeper;
#[cfg(target_os = "linux")]
mod pulse;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod wasapi;

use std::sync::Arc;
use std::thread::Thread;
use std::time::Duration;

use eileen_stdx::clock::Clock;
use eileen_stdx::thread::spawn_named;

use crate::capture::SPEECH_RATE_HZ;
use crate::stream::{
    AudioError, AudioSink, AudioSource, AudioStream, CaptureCallback, RenderCallback, SetupError,
    StreamFormat, StreamHealth,
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use coreaudio::{microphone, speakers};
use feed::{Run, now};
use keeper::{Host, Keeper, Order, Orders, Watch};
#[cfg(target_os = "linux")]
pub use pulse::{loopback, microphone, speakers};
#[cfg(windows)]
pub use wasapi::{loopback, microphone, speakers};

/// What every device source gives: the speech pipe's rate, so nothing after it converts again.
const CAPTURED: StreamFormat = StreamFormat { sample_rate_hz: SPEECH_RATE_HZ, channels: 1 };

/// What every device sink takes. Two channels, so a stereo endpoint sounds on both sides and one
/// with more keeps Eileen to its front pair.
const RENDERED: StreamFormat = StreamFormat { sample_rate_hz: 48_000, channels: 2 };

/// The most a stop waits for the device to close; a stream closes within a buffer, some 10 ms.
/// The wait holds the component's task, so it is half of the 100 ms the core gives the `Stopped` a
/// barge-in may be waiting for.
const STOP_WITHIN: Duration = Duration::from_millis(50);

/// How long no buffer moves before a stream counts as stalled. The device thread sees a quiet
/// device within 1.5 s, so a reply survives one that opens again in the half second after.
const STALLED_AFTER: Duration = Duration::from_secs(2);

/// How long a device captures nothing but exact zeros before its stream counts as blank. Some
/// send a few while they start.
const BLANK_AFTER: Duration = Duration::from_secs(5);

/// A source or sink over the default device of `H`.
struct Device<H: Host> {
    host: H,
    orders: Arc<Orders<H::Callback>>,
    clock: Arc<dyn Clock>,
    /// The device thread, from the first start.
    thread: Option<Thread>,
    /// The last start.
    run: Option<Arc<Run>>,
    stop_within: Duration,
}

impl<H: Host> Device<H> {
    fn new(host: H, clock: Arc<dyn Clock>) -> Self {
        let orders = Arc::default();
        Self { host, orders, clock, thread: None, run: None, stop_within: STOP_WITHIN }
    }

    /// Has the device thread run a stream with `callback`, on whichever device is the default,
    /// until the stream returned stops.
    fn begin(&mut self, callback: H::Callback) -> Result<Box<dyn AudioStream>, AudioError> {
        if self.run.as_ref().is_some_and(|run| !run.is_stopped()) {
            return Err(AudioError::Setup(SetupError::AlreadyRunning));
        }
        let thread = match &self.thread {
            Some(thread) => thread.clone(),
            None => self.spawn()?,
        };
        let run = Arc::new(Run::default());
        self.orders.place(Order { run: Arc::clone(&run), callback });
        thread.unpark();
        self.run = Some(Arc::clone(&run));
        let watch = Watch::new(0, now(&*self.clock));
        let (clock, stop_within) = (Arc::clone(&self.clock), self.stop_within);
        Ok(Box::new(DeviceStream { device: H::DEVICE, run, thread, clock, watch, stop_within }))
    }

    /// Starts the device thread, which this source or sink keeps until it drops.
    fn spawn(&mut self) -> Result<Thread, AudioError> {
        let (host, orders) = (self.host.clone(), Arc::clone(&self.orders));
        let clock = Arc::clone(&self.clock);
        let handle = spawn_named(format!("eileen-audio-{}", H::DEVICE), move || {
            Keeper::new(host, orders, clock).run();
        })
        .map_err(AudioError::Io)?;
        Ok(self.thread.insert(handle.thread().clone()).clone())
    }
}

impl<H: Host> Drop for Device<H> {
    fn drop(&mut self) {
        self.orders.end();
        if let Some(thread) = &self.thread {
            thread.unpark();
        }
    }
}

impl<H: Host<Callback = CaptureCallback>> AudioSource for Device<H> {
    fn format(&self) -> StreamFormat {
        CAPTURED
    }

    fn start(&mut self, on_buffer: CaptureCallback) -> Result<Box<dyn AudioStream>, AudioError> {
        self.begin(on_buffer)
    }
}

impl<H: Host<Callback = RenderCallback>> AudioSink for Device<H> {
    fn format(&self) -> StreamFormat {
        RENDERED
    }

    fn start(&mut self, fill: RenderCallback) -> Result<Box<dyn AudioStream>, AudioError> {
        self.begin(fill)
    }
}

/// A started stream, on whichever device has it now.
struct DeviceStream {
    device: &'static str,
    run: Arc<Run>,
    thread: Thread,
    clock: Arc<dyn Clock>,
    watch: Watch,
    stop_within: Duration,
}

impl AudioStream for DeviceStream {
    fn stop(self: Box<Self>) {
        drop(self);
    }

    fn health(&mut self) -> StreamHealth {
        let quiet = self.watch.quiet(self.run.buffers(), now(&*self.clock));
        StreamHealth {
            stalled: quiet >= STALLED_AFTER,
            devices: self.run.devices(),
            blank: self.run.blank() >= BLANK_AFTER,
            refused: self.run.refusal(),
        }
    }
}

impl Drop for DeviceStream {
    fn drop(&mut self) {
        self.run.stop();
        self.thread.unpark();
        if !self.run.wait_closed(self.stop_within) {
            tracing::warn!(
                device = self.device,
                "the audio device did not close in time; none of its buffers is taken"
            );
        }
    }
}
