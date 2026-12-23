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
//! # The microphone and the loopback
//!
//! The microphone is the default source, unless the user gave its stream another in a mixer, and
//! the loopback the default sink's monitor, by the name the sink gives it ([`default_monitor`]).
//! Neither may pass for the other, and a server moves one onto the other. With no microphone left,
//! the default source is a sink's monitor: `PulseAudio` 17.0 only ranks one below other sources
//! (`compare_sources`), and `WirePlumber` 0.4.17 and 0.5.8 count sinks among the candidates. A
//! loopback whose sink goes moves to the default source, the microphone where there is one. So:
//!
//! - the microphone's open looks the default source up first, and a monitor is `NotFound`
//!   ([`default_microphone`]);
//! - it looks up the source its stream was given too, where the server's reply names another
//!   ([`microphone_named`]): the one the user chose for the microphone in a mixer, which the server
//!   saves for its next stream, or a default that changed since the lookup. A stream on a monitor
//!   is deleted without having started, and one that names the default microphone opened in its
//!   place: both servers leave a stream that names its source there. Otherwise a monitor once
//!   chosen in a mixer would be every later open's, with no row left there to move back. If the
//!   second is on another source too, the answer is `NotFound`. A stream whose source the reply
//!   does not name ([`RecordStream::source`]) passes on the first check alone;
//! - each has an identity of its own ([`RecordIdentity`]), so a server that saves a source, volume
//!   or mute for one does not give it to the other;
//! - a capture stream that has moved hands on no more audio, and reports [`Lost::Changed`]: the
//!   host's next open looks the device up again.
//!
//! The speakers and the microphone name no device, and move to a new default, as a microphone
//! opened by the default's name does: `PulseAudio` and `WirePlumber` (`checkFollowDefault`) have a
//! stream that names the default follow it, and `WirePlumber` forgets a saved source then. The
//! loopback names its monitor, and `PulseAudio` moves only the old default's streams to a new one:
//! the sink's inputs, and the default source's outputs
//! (`pa_source_move_streams_to_default_source`). The monitor is not the default source while there
//! is a microphone, so with a headset plugged in, the speakers' stream reports [`Lost::Changed`]
//! while an open loopback goes on recording the old sink, in silence, whose buffers a host's watch
//! takes for a device at work. The server tells only a client that asks for its events
//! (`SUBSCRIBE`), as `eileen-audioserver-linux`'s `DefaultsWatch` does; no stream here takes it
//! yet, and until one does, a host can take its speakers' report as its loopback's too. With no
//! microphone, the monitor can be the default source, and then the loopback does move, onto the new
//! sink's monitor or a microphone just plugged in, and reports it.
//!
//! # The speakers
//!
//! The speakers are the default sink. A server with no output device still has one, a placeholder
//! that takes audio as a device does and plays it into nothing (`auto_null`), so a reply would pass
//! for played there. So the speakers' open looks the default sink up first, and the placeholder is
//! `NotFound` ([`default_speakers`]), as it is for the loopback. A stream whose device goes, with
//! no other left, moves there and reports [`Lost::Changed`]: the host's next open answers
//! `NotFound`. A default that becomes the placeholder between the lookup and the stream's creation,
//! one after the other, is not seen.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use eileen_audioserver_linux::{
    AudioServer, AudioServerError, Channels, PlaybackSpec, PlaybackStream, Rate, RecordIdentity,
    RecordSpec, RecordStream, Trouble, socket_path,
};
use eileen_platform::{Deadline, PlatformError};

use crate::endpoints::microphone_named;
use crate::endpoints::{Budget, CAPTURE, default_microphone, default_monitor, default_speakers};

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

    /// Opens the default microphone, or the one the user chose for Eileen in a mixer, corked, on
    /// this session's audio server, within `deadline` for all it asks. A server with none answers
    /// [`PlatformError::NotFound`], one whose default source is a sink's monitor included, and no
    /// server [`PlatformError::Unavailable`], as for each open here. A monitor chosen in a mixer is
    /// passed over for the default microphone (the module's doc).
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
        let budget = Budget::start(deadline);
        let server = AudioServer::connect_to(socket, budget.left())?;
        let default = default_microphone(&server, &budget)?.name;
        // Its one use: the stream has a connection of its own.
        drop(server);
        // For the second stream too, once the first has gone, so neither lock is ever waited for.
        let (on_audio, on_lost) = (Arc::new(Mutex::new(on_audio)), Arc::new(Mutex::new(on_lost)));
        let open = |source| {
            let (on_audio, on_lost) = (Arc::clone(&on_audio), Arc::clone(&on_lost));
            let on_audio = move |samples: &[f32]| (*held(&on_audio))(samples);
            let on_lost = move |lost| (*held(&on_lost))(lost);
            let identity = RecordIdentity::Microphone;
            Self::record(socket, source, identity, budget.left(), on_audio, on_lost)
        };
        // With no source named, the server gives the one the user chose, else the default.
        let stream = open(None)?;
        let Some(given) = stream.on_another_than(&default) else { return Ok(stream) };
        let server = AudioServer::connect_to(socket, budget.left())?;
        match microphone_named(&server, &budget, given) {
            Err(AudioServerError::NotFound { .. }) => {}
            answer => return Ok(answer.map(|_microphone| stream)?),
        }
        drop((server, stream));
        let stream = open(Some(default.clone()))?;
        match stream.on_another_than(&default) {
            None => Ok(stream),
            Some(_) => Err(PlatformError::NotFound { what: CAPTURE }),
        }
    }

    /// The source the server gave the stream, where it names one and that is not `default`.
    fn on_another_than(&self, default: &str) -> Option<&str> {
        self.0.source().filter(|given| *given != default)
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
        on_audio: impl FnMut(&[f32]) + Send + 'static,
        on_lost: impl FnMut(Lost) + Send + 'static,
    ) -> Result<Self, PlatformError> {
        let budget = Budget::start(deadline);
        let server = AudioServer::connect_to(socket, budget.left())?;
        let monitor = default_monitor(&server, &budget)?;
        // Its one use: the stream has a connection of its own.
        drop(server);
        let identity = RecordIdentity::Loopback;
        Self::record(socket, Some(monitor), identity, budget.left(), on_audio, on_lost)
    }

    /// Opens the stream `identity` on `source`, or on the one the server gives it, that hands on no
    /// audio once it has been lost (the module's doc).
    fn record(
        socket: &Path,
        source: Option<String>,
        identity: RecordIdentity,
        deadline: Deadline,
        mut on_audio: impl FnMut(&[f32]) + Send + 'static,
        mut on_lost: impl FnMut(Lost) + Send + 'static,
    ) -> Result<Self, PlatformError> {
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
        let (rate, channels) = (Rate::Hz48000, Channels::Mono);
        let spec = RecordSpec { source, identity, rate, channels };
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

    /// Opens the default speakers, corked, on this session's audio server, within `deadline` for
    /// their lookup and their open together. A server with no output device answers
    /// [`PlatformError::NotFound`], though it still has a default sink. `fill` sets every sample of
    /// each buffer it is handed, and is handed none before the start.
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
        let budget = Budget::start(deadline);
        let server = AudioServer::connect_to(socket, budget.left())?;
        // Looked up for the check alone: a stream that names no sink follows the default.
        let _speakers = default_speakers(&server, &budget)?;
        // Its one use: the stream has a connection of its own.
        drop(server);
        let spec = PlaybackSpec::SPEAKERS;
        Ok(Self(PlaybackStream::open_at(socket, spec, budget.left(), fill, telling(on_lost))?))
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

/// `callback`, held for a call. One that panicked ended its stream's thread, and its lock with it.
fn held<T>(callback: &Mutex<T>) -> MutexGuard<'_, T> {
    callback.lock().unwrap_or_else(PoisonError::into_inner)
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
