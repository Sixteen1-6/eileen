//! The hosts over the audio server's streams: the only part of the devices that is Linux code.
//!
//! The streams are `eileen-audio-linux`'s, on Eileen's own client of the `PulseAudio` protocol,
//! which `pipewire-pulse` serves on Ubuntu. They are not cpal's: on Linux cpal links ALSA whatever
//! its features, and BUILD.md section 4.1 keeps it under the Windows target table.
//!
//! An open gives a corked stream and `play` uncorks it, so a mute while a device opens leaves the
//! microphone unstarted. Capture comes in 48 kHz mono whatever the device runs at, and goes
//! through the same conversion to 16 kHz as a WASAPI endpoint's; the server fits the speakers'
//! 48 kHz stereo to their device.
//!
//! The server asks for a playback stream's prebuffer before its sink runs, which can be seconds
//! later (2 s on a null sink just loaded, on `PulseAudio` 17.0), and for more only as the sink
//! plays. So the prebuffer, some 15 ms, is silence of the host's own and not the component's: a
//! device is counted once it plays, a slow one is not taken for a quiet one and opened again, and
//! one that never plays takes nothing of a reply.
//!
//! The callbacks run on a thread of the stream's own, at normal priority. Real time comes from
//! `RealtimeKit`, over a D-Bus bridge that nothing gives the component yet.

use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{io, mem};

use eileen_audio_linux::{CaptureStream, Lost, RenderStream};
use eileen_platform::{Deadline, PlatformError};
use eileen_stdx::clock::SystemClock;

use super::Device;
use super::feed::{Feed, Reason, Trouble};
use super::keeper::Host;
use crate::stream::{AudioError, CaptureCallback, RenderCallback, StreamFormat};
use crate::{SharedSink, SharedSource};

/// How long the server has to open a stream, its lookups included, and then to start it. As long
/// as WASAPI's speakers have, since a Bluetooth headset changes profile when its microphone opens.
const ANSWER_WITHIN: Deadline = Deadline::after(Duration::from_secs(5));

/// What a capture stream's buffers are.
const HEARD: StreamFormat =
    StreamFormat { sample_rate_hz: CaptureStream::RATE_HZ, channels: CaptureStream::CHANNELS };

/// The callbacks a stream is opened with, boxed so that one function serves every open.
type OnAudio = Box<dyn FnMut(&[f32]) + Send>;
type OnFill = Box<dyn FnMut(&mut [f32]) + Send>;
type OnLost = Box<dyn FnMut(Lost) + Send>;

/// The default microphone, for [`AudioConfig::capture`](crate::AudioConfig::capture). It is opened
/// when its stream starts, not here. A machine whose default source is a sink's monitor, as both
/// servers have it with no microphone, has none.
#[must_use]
pub fn microphone() -> SharedSource {
    Arc::new(Mutex::new(Device::new(Microphone, Arc::new(SystemClock::new()))))
}

/// What the default speakers play, Eileen included: echo cancellation's far-end reference, from
/// the default sink's monitor. It gives buffers, of silence, while nothing plays.
///
/// Whether an open one follows a new default sink is up to the server. On Ubuntu's
/// `pipewire-pulse` it is moved to the new sink's monitor, and opened again there. On `PulseAudio`
/// it stays on the old sink's while there is a microphone, and hears silence that no report or
/// [`health`](crate::AudioStream::health) tells from a quiet room, until it is started again.
#[must_use]
pub fn loopback() -> SharedSource {
    Arc::new(Mutex::new(Device::new(Loopback, Arc::new(SystemClock::new()))))
}

/// The default speakers, for [`AudioConfig::playback`](crate::AudioConfig::playback).
#[must_use]
pub fn speakers() -> SharedSink {
    Arc::new(Mutex::new(Device::new(Speakers, Arc::new(SystemClock::new()))))
}

#[derive(Clone, Copy)]
struct Microphone;

impl Host for Microphone {
    const DEVICE: &'static str = "microphone";
    type Callback = CaptureCallback;
    type Stream = CaptureStream;

    fn open(&mut self, feed: Feed<CaptureCallback>) -> Result<CaptureStream, AudioError> {
        capture(feed, CaptureStream::microphone)
    }

    fn play(stream: &CaptureStream) -> Result<(), AudioError> {
        stream.start(ANSWER_WITHIN).map_err(refused)
    }
}

#[derive(Clone, Copy)]
struct Loopback;

impl Host for Loopback {
    const DEVICE: &'static str = "loopback";
    type Callback = CaptureCallback;
    type Stream = CaptureStream;

    fn open(&mut self, feed: Feed<CaptureCallback>) -> Result<CaptureStream, AudioError> {
        capture(feed, CaptureStream::loopback)
    }

    fn play(stream: &CaptureStream) -> Result<(), AudioError> {
        stream.start(ANSWER_WITHIN).map_err(refused)
    }
}

#[derive(Clone, Copy)]
struct Speakers;

impl Host for Speakers {
    const DEVICE: &'static str = "speakers";
    type Callback = RenderCallback;
    type Stream = RenderStream;

    fn open(&mut self, feed: Feed<RenderCallback>) -> Result<RenderStream, AudioError> {
        render(feed, RenderStream::speakers)
    }

    fn play(stream: &RenderStream) -> Result<(), AudioError> {
        stream.start(ANSWER_WITHIN).map_err(refused)
    }
}

/// Opens a capture stream with `open`, its buffers going to `feed`.
fn capture(
    feed: Feed<CaptureCallback>,
    open: impl FnOnce(Deadline, OnAudio, OnLost) -> Result<CaptureStream, PlatformError>,
) -> Result<CaptureStream, AudioError> {
    let trouble = feed.trouble();
    let mut feed = feed.capturing(HEARD)?;
    let on_audio = Box::new(move |buffer: &[f32]| feed.push(buffer));
    open(ANSWER_WITHIN, on_audio, reporting(trouble)).map_err(refused)
}

/// Opens a playback stream with `open`, which `feed` fills after its prebuffer.
fn render(
    feed: Feed<RenderCallback>,
    open: impl FnOnce(Deadline, OnFill, OnLost) -> Result<RenderStream, PlatformError>,
) -> Result<RenderStream, AudioError> {
    let trouble = feed.trouble();
    open(ANSWER_WITHIN, filling(feed), reporting(trouble)).map_err(refused)
}

/// The callback that fills a playback stream: its first buffer, the prebuffer, with silence, and
/// each after it from `feed` (the module's doc).
fn filling(mut feed: Feed<RenderCallback>) -> OnFill {
    let mut plays = false;
    Box::new(move |out| {
        if mem::replace(&mut plays, true) {
            feed.fill(out);
        } else {
            out.fill(0.0);
        }
    })
}

/// The callback that tells the device thread why its stream has to be opened again. It runs on
/// the audio thread, and hears nothing of what a stream goes on after: a suspended device, which
/// the device thread sees go quiet, and an underflow.
fn reporting(trouble: Arc<Trouble>) -> OnLost {
    Box::new(move |lost| trouble.report(reason(lost)))
}

const fn reason(lost: Lost) -> Reason {
    match lost {
        Lost::Changed => Reason::Changed,
        Lost::Gone => Reason::Gone,
        Lost::Failed => Reason::Failed,
    }
}

/// What a call the server did not serve means. No server is no device, as no default device is;
/// anything else keeps its cause, whose words are the client's own and never a device's name.
fn refused(error: PlatformError) -> AudioError {
    match error {
        PlatformError::Unavailable { .. } | PlatformError::NotFound { .. } => AudioError::NoDevice,
        PlatformError::Os { .. }
        | PlatformError::DeadlineExceeded { .. }
        | PlatformError::Refused { .. }
        | PlatformError::Invalid { .. }
        | PlatformError::Io { .. } => AudioError::Io(io::Error::other(error)),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::thread;

    use eileen_stdx::clock::Clock;

    use super::super::RENDERED;
    use super::super::feed::{Home, Run, lock};
    use super::*;
    use crate::testing::{Scratch, recorder};

    /// Runs `open` with a feed over `callback`, as the device thread does, and expects no device
    /// within the deadline, with the callback back for the next open.
    fn finds_no_device<C, S>(callback: C, open: impl FnOnce(Feed<C>) -> Result<S, AudioError>) {
        let home: Home<C> = Arc::new(Mutex::new(Some(callback)));
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let trouble = Arc::new(Trouble::new(thread::current()));
        let feed = Feed::take(&home, &Arc::new(Run::default()), &clock, &trouble).unwrap();
        let started = clock.mono();
        let answer = open(feed).map(|_stream| "a stream");
        let took = Duration::from_nanos(clock.mono().0 - started.0);
        assert!(matches!(answer, Err(AudioError::NoDevice)), "{answer:?}");
        assert!(took < ANSWER_WITHIN.budget(), "{took:?}");
        assert!(lock(&home).is_some(), "the next open has no callback");
    }

    #[test]
    fn with_no_audio_server_there_is_no_device() {
        let scratch = Scratch::new("no-audio-server");
        // A socket whose server has gone, as one that crashed leaves it.
        let socket = scratch.join("native");
        drop(UnixListener::bind(&socket).unwrap());
        finds_no_device(recorder().0, |feed| {
            capture(feed, |within, on_audio, on_lost| {
                CaptureStream::microphone_at(&socket, within, on_audio, on_lost)
            })
        });
        finds_no_device(recorder().0, |feed| {
            capture(feed, |within, on_audio, on_lost| {
                CaptureStream::loopback_at(&socket, within, on_audio, on_lost)
            })
        });
        let silence: RenderCallback = Box::new(|out, _| out.fill(0.0));
        finds_no_device(silence, |feed| {
            render(feed, |within, on_fill, on_lost| {
                RenderStream::speakers_at(&socket, within, on_fill, on_lost)
            })
        });
    }

    #[test]
    fn the_prebuffer_is_silence_and_the_device_counts_from_the_buffer_after_it() {
        let voice: RenderCallback = Box::new(|out, _| out.fill(0.5));
        let (home, run) = (Arc::new(Mutex::new(Some(voice))), Arc::new(Run::default()));
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let trouble = Arc::new(Trouble::new(thread::current()));
        let mut on_fill = filling(Feed::take(&home, &run, &clock, &trouble).unwrap());
        for (played, buffers, devices) in [([0.0; 4], 0, 0), ([0.5; 4], 1, 1), ([0.5; 4], 2, 1)] {
            // What an earlier buffer left, which a fill has to set.
            let mut out = [0.9; 4];
            on_fill(&mut out);
            assert_eq!(out.map(f32::to_bits), played.map(f32::to_bits), "{buffers}: {out:?}");
            assert_eq!((run.buffers(), run.devices()), (buffers, devices));
        }
    }

    #[test]
    fn a_missing_default_device_is_no_device_and_any_other_refusal_keeps_its_cause() {
        let missing = refused(PlatformError::NotFound { what: "the default source" });
        assert!(matches!(missing, AudioError::NoDevice), "{missing:?}");
        let what = "the audio server's AUTH";
        for cause in [
            PlatformError::Refused { what, reason: "access denied" },
            PlatformError::DeadlineExceeded { call: what },
            PlatformError::Io { what, detail: "the server's error 10".to_owned() },
        ] {
            let said = cause.to_string();
            let AudioError::Io(source) = refused(cause) else { panic!("{said} was dropped") };
            assert_eq!(source.to_string(), said);
        }
    }

    #[test]
    fn each_loss_is_told_to_the_device_thread_as_its_reason() {
        let trouble = Arc::new(Trouble::new(thread::current()));
        let mut on_lost = reporting(Arc::clone(&trouble));
        assert_eq!(trouble.reason(), None, "nothing is lost yet");
        for (lost, reason) in [
            (Lost::Changed, Reason::Changed),
            (Lost::Gone, Reason::Gone),
            (Lost::Failed, Reason::Failed),
        ] {
            on_lost(lost);
            assert_eq!(trouble.reason(), Some(reason), "{lost:?}");
        }
    }

    #[test]
    fn the_speakers_are_filled_in_the_format_the_sink_promises() {
        let (sample_rate_hz, channels) = (RenderStream::RATE_HZ, RenderStream::CHANNELS);
        assert_eq!(RENDERED, StreamFormat { sample_rate_hz, channels });
    }
}
