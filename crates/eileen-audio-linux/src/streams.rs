//! [`CaptureStream`] and [`RenderStream`]: the default microphone, the default speakers and what
//! they play, as an audio host opens, starts and drops them. They are `eileen-audioserver-linux`'s
//! [`RecordStream`] and [`PlaybackStream`] with none of its types in a signature, since BUILD.md
//! section 3.1 lets `eileen-audio` take this crate and not the client.
//!
//! - Each open gives a corked stream, within one deadline for all it asks of the server, and
//!   `start` uncorks it apart, so a mute while a device opens leaves the microphone unstarted. A
//!   failed open drops the callbacks, one past its deadline only once its thread has ended, which
//!   can be after the answer.
//! - Capture comes in 48 kHz mono. The conversion to 16 kHz stays `eileen-audio`'s own, the one
//!   measured against BUILD.md section 6.6's bar. Mono costs nothing: `PulseAudio` 17.0
//!   (`resampler.c`) and `PipeWire` 1.4.0 (`channelmix-ops.c`) average a stereo source's channels,
//!   as `eileen-audio`'s downmix does.
//! - [`Lost`] says why a host is to open its stream again. A suspended device, a stream's first
//!   sound and an underflow say nothing: a host watches for a device that has gone quiet.
//!
//! # The loopback
//!
//! It is the default sink's monitor, by the name the sink gives it ([`default_monitor`]). A stream
//! of the default speakers or microphone moves to a new default, and hears so. This one does not:
//! `PulseAudio` leaves a stream on the source it named, and tells it nothing
//! (`pa_source_move_streams_to_default_source`, 17.0). So with a headset plugged in, the speakers'
//! stream reports [`Lost::Changed`] while an open loopback goes on recording the old sink, in
//! silence, whose buffers a host's watch takes for a device at work. The server tells only a client
//! that asks for its events (`SUBSCRIBE`), which `eileen-audioserver-linux` does not yet; until it
//! does, a host can take its speakers' report as its loopback's too.
//!
//! When the sink itself goes, `PulseAudio` moves the loopback to the default source, the
//! microphone where there is one. So a loopback that has moved hands on no more audio, and reports
//! the change: the user's own voice never passes for what the speakers play.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eileen_audioserver_linux::{
    AudioServer, Channels, PlaybackSpec, PlaybackStream, Rate, RecordSpec, RecordStream, Trouble,
    socket_path,
};
use eileen_platform::{Deadline, PlatformError};

use crate::endpoints::{Budget, default_monitor};

/// Why a host is to open its stream again: `eileen-audio`'s reasons, but for the quiet device,
/// which it tells by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// The server moved the stream to another device: the default changed, the stream's device
    /// went and another took its place, or the user moved it.
    Changed,
    /// The server ended the stream, as it does when its device goes and none can take its place.
    Gone,
    /// The connection to the server ended, or the server sent what ends it.
    Failed,
}

impl Lost {
    /// What `trouble` means for a host, or `None` for what it is not told (the module's doc).
    const fn of(trouble: Trouble) -> Option<Self> {
        match trouble {
            Trouble::Moved => Some(Self::Changed),
            Trouble::Killed => Some(Self::Gone),
            Trouble::Ended => Some(Self::Failed),
            Trouble::Suspended | Trouble::Started | Trouble::Underflow => None,
        }
    }
}

/// The default microphone or what the default speakers play, on a connection and a thread of its
/// own, which calls `on_audio` with each buffer and `on_lost` with each [`Lost`]. Dropping it
/// deletes the stream on the server, waiting at most 50 ms for the answer, and then no callback
/// comes.
#[derive(Debug)]
pub struct CaptureStream(RecordStream);

impl CaptureStream {
    /// The rate `on_audio`'s buffers have.
    pub const RATE_HZ: u32 = 48_000;
    /// Their channels.
    pub const CHANNELS: u16 = 1;

    /// Opens the default microphone, corked, on this session's audio server, within `deadline`. A
    /// server with none answers [`PlatformError::NotFound`], and no server
    /// [`PlatformError::Unavailable`], as for each open here.
    pub fn microphone(
        deadline: Deadline,
        on_audio: impl FnMut(&[f32]) + Send + 'static,
        on_lost: impl FnMut(Lost) + Send + 'static,
    ) -> Result<Self, PlatformError> {
        Self::microphone_at(&session()?, deadline, on_audio, on_lost)
    }

    /// Opens the default microphone as [`CaptureStream::microphone`] does, on the audio server
    /// listening at `socket`.
    pub fn microphone_at(
        socket: &Path,
        deadline: Deadline,
        on_audio: impl FnMut(&[f32]) + Send + 'static,
        on_lost: impl FnMut(Lost) + Send + 'static,
    ) -> Result<Self, PlatformError> {
        Self::record(socket, None, deadline, on_audio, on_lost)
    }

    /// Opens what the default speakers play, corked, on this session's audio server, within
    /// `deadline` for its lookup and its open together: echo cancellation's far-end reference. The
    /// module's doc says what an open one does not hear.
    pub fn loopback(
        deadline: Deadline,
        on_audio: impl FnMut(&[f32]) + Send + 'static,
        on_lost: impl FnMut(Lost) + Send + 'static,
    ) -> Result<Self, PlatformError> {
        Self::loopback_at(&session()?, deadline, on_audio, on_lost)
    }

    /// Opens what the default speakers play as [`CaptureStream::loopback`] does, on the audio
    /// server listening at `socket`.
    pub fn loopback_at(
        socket: &Path,
        deadline: Deadline,
        mut on_audio: impl FnMut(&[f32]) + Send + 'static,
        mut on_lost: impl FnMut(Lost) + Send + 'static,
    ) -> Result<Self, PlatformError> {
        let budget = Budget::start(deadline);
        let server = AudioServer::connect_to(socket, budget.left())?;
        let monitor = default_monitor(&server, &budget)?;
        // Its one use: the stream has a connection of its own.
        drop(server);
        // Both callbacks run on the stream's thread, so the flag orders nothing.
        let moved = Arc::new(AtomicBool::new(false));
        let moving = Arc::clone(&moved);
        let on_audio = move |samples: &[f32]| {
            if !moved.load(Ordering::Relaxed) {
                on_audio(samples);
            }
        };
        let on_lost = move |lost| {
            moving.store(true, Ordering::Relaxed);
            on_lost(lost);
        };
        Self::record(socket, Some(monitor), budget.left(), on_audio, on_lost)
    }

    /// Opens a stream on `source`, or on the default source.
    fn record(
        socket: &Path,
        source: Option<String>,
        deadline: Deadline,
        on_audio: impl FnMut(&[f32]) + Send + 'static,
        on_lost: impl FnMut(Lost) + Send + 'static,
    ) -> Result<Self, PlatformError> {
        let spec = RecordSpec { source, rate: Rate::Hz48000, channels: Channels::Mono };
        Ok(Self(RecordStream::open_at(socket, spec, deadline, on_audio, telling(on_lost))?))
    }

    /// Starts the stream within `deadline`: from here on its audio comes.
    pub fn start(&self, deadline: Deadline) -> Result<(), PlatformError> {
        Ok(self.0.start(deadline)?)
    }

    /// The kernel id of the thread the callbacks run on, as `RealtimeKit` names a thread.
    #[must_use]
    pub const fn thread_id(&self) -> u64 {
        self.0.thread_id()
    }
}

/// The default speakers, on a connection and a thread of its own, which calls `fill` for each
/// buffer to play and `on_lost` with each [`Lost`]. Dropping it deletes the stream on the server,
/// with what it still held to play, as [`CaptureStream`]'s drop does.
#[derive(Debug)]
pub struct RenderStream(PlaybackStream);

impl RenderStream {
    /// The rate `fill`'s buffers have.
    pub const RATE_HZ: u32 = 48_000;
    /// Their channels, interleaved: left, then right.
    pub const CHANNELS: u16 = 2;

    /// Opens the default speakers, corked, on this session's audio server, within `deadline`.
    /// `fill` sets every sample of each buffer it is handed, and is handed none before the start.
    pub fn speakers(
        deadline: Deadline,
        fill: impl FnMut(&mut [f32]) + Send + 'static,
        on_lost: impl FnMut(Lost) + Send + 'static,
    ) -> Result<Self, PlatformError> {
        Self::speakers_at(&session()?, deadline, fill, on_lost)
    }

    /// Opens the default speakers as [`RenderStream::speakers`] does, on the audio server
    /// listening at `socket`.
    pub fn speakers_at(
        socket: &Path,
        deadline: Deadline,
        fill: impl FnMut(&mut [f32]) + Send + 'static,
        on_lost: impl FnMut(Lost) + Send + 'static,
    ) -> Result<Self, PlatformError> {
        let spec = PlaybackSpec::SPEAKERS;
        Ok(Self(PlaybackStream::open_at(socket, spec, deadline, fill, telling(on_lost))?))
    }

    /// Starts the stream within `deadline`: `fill` is asked for the first buffers, then for each
    /// as the server has room for it.
    pub fn start(&self, deadline: Deadline) -> Result<(), PlatformError> {
        Ok(self.0.play(deadline)?)
    }

    /// The kernel id of the thread the callbacks run on, as [`CaptureStream::thread_id`] gives it.
    #[must_use]
    pub const fn thread_id(&self) -> u64 {
        self.0.thread_id()
    }
}

/// The client's trouble callback that tells `on_lost` what a host is to hear.
fn telling(mut on_lost: impl FnMut(Lost) + Send + 'static) -> impl FnMut(Trouble) + Send + 'static {
    move |trouble| {
        if let Some(lost) = Lost::of(trouble) {
            on_lost(lost);
        }
    }
}

/// This session's audio server's socket, where the client finds it.
fn session() -> Result<PathBuf, PlatformError> {
    let pulse_server = std::env::var_os("PULSE_SERVER");
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR");
    socket_path(pulse_server.as_deref(), runtime_dir.as_deref())
        .ok_or(PlatformError::Unavailable { what: "the audio server" })
}
