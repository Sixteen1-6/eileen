//! The hosts over cpal's WASAPI host: the only part of the devices that is Windows code.
//!
//! cpal converts nothing on capture, so an input stream opens at the endpoint's own rate and
//! channels, and always converts on render, so an output stream opens at the sink's format on any
//! endpoint.
//!
//! A buffer is one device period, 10 ms by default, whatever size is asked for: the size is that
//! of the queue between Windows and cpal's thread. The speakers ask for none, which gives a shared
//! stream the shortest queue it can have, since what waits there is what a reply is late by. The
//! microphone and the loopback ask for 100 ms: cpal empties their queue at every period, so its
//! length delays nothing, and a thread held up for a few periods loses nothing.
//!
//! cpal starts its audio threads at normal priority, so each joins MMCSS' `Pro Audio` in its first
//! callback, the one place Eileen's code runs on that thread, and leaves it when cpal drops the
//! callback as the thread ends. That one call goes to the MMCSS service before the first buffer
//! is served; every later callback only checks that it was made.

use std::cell::OnceCell;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};
use cpal::{
    BufferSize, ErrorKind, InputCallbackInfo, OutputCallbackInfo, Stream, StreamConfig,
    SupportedStreamConfig,
};
use eileen_audio_win::AudioThreadBoost;
use eileen_stdx::clock::SystemClock;

use super::feed::{Feed, Reason, Trouble};
use super::keeper::Host;
use super::{Device, RENDERED};
use crate::stream::{AudioError, CaptureCallback, RenderCallback, StreamFormat};
use crate::{SharedSink, SharedSource};

/// How long the speakers have to activate. The microphone and the loopback are activated when
/// their format is asked for, which cpal gives no limit; one that never activates holds its device
/// thread, and the stream's health says that nothing comes.
const ACTIVATE_WITHIN: Duration = Duration::from_secs(5);

/// The default microphone, for [`AudioConfig::capture`](crate::AudioConfig::capture). It is opened
/// when its stream starts, not here.
#[must_use]
pub fn microphone() -> SharedSource {
    Arc::new(Mutex::new(Device::new(Microphone, Arc::new(SystemClock::new()))))
}

/// What the default speakers play, Eileen included: echo cancellation's far-end reference. It
/// gives no buffers while nothing plays, and is then opened again every few seconds; the stream of
/// [`speakers`], which plays silence between replies, keeps it going.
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
    type Stream = Stream;

    fn open(&mut self, feed: Feed<CaptureCallback>) -> Result<Stream, AudioError> {
        let device = cpal::default_host().default_input_device().ok_or(AudioError::NoDevice)?;
        let config = device.default_input_config().map_err(refused)?;
        capture(&device, &config, feed)
    }

    fn play(stream: &Stream) -> Result<(), AudioError> {
        stream.play().map_err(refused)
    }
}

#[derive(Clone, Copy)]
struct Loopback;

impl Host for Loopback {
    const DEVICE: &'static str = "loopback";
    type Callback = CaptureCallback;
    type Stream = Stream;

    fn open(&mut self, feed: Feed<CaptureCallback>) -> Result<Stream, AudioError> {
        let device = cpal::default_host().default_output_device().ok_or(AudioError::NoDevice)?;
        // An input stream on a render endpoint is its loopback, and takes the render format.
        let config = device.default_output_config().map_err(refused)?;
        capture(&device, &config, feed)
    }

    fn play(stream: &Stream) -> Result<(), AudioError> {
        stream.play().map_err(refused)
    }
}

#[derive(Clone, Copy)]
struct Speakers;

impl Host for Speakers {
    const DEVICE: &'static str = "speakers";
    type Callback = RenderCallback;
    type Stream = Stream;

    fn open(&mut self, mut feed: Feed<RenderCallback>) -> Result<Stream, AudioError> {
        let device = cpal::default_host().default_output_device().ok_or(AudioError::NoDevice)?;
        let trouble = feed.trouble();
        let boost = OnceCell::new();
        device
            .build_output_stream(
                stream_config(RENDERED, BufferSize::Default),
                move |out: &mut [f32], _: &OutputCallbackInfo| {
                    let _boosted = boost.get_or_init(AudioThreadBoost::join);
                    feed.fill(out);
                },
                move |error: cpal::Error| report(&trouble, &error),
                Some(ACTIVATE_WITHIN),
            )
            .map_err(refused)
    }

    fn play(stream: &Stream) -> Result<(), AudioError> {
        stream.play().map_err(refused)
    }
}

/// Opens an input stream at the endpoint's own rate and channels.
fn capture(
    device: &cpal::Device,
    config: &SupportedStreamConfig,
    feed: Feed<CaptureCallback>,
) -> Result<Stream, AudioError> {
    let format = StreamFormat { sample_rate_hz: config.sample_rate(), channels: config.channels() };
    let trouble = feed.trouble();
    let mut feed = feed.capturing(format)?;
    let boost = OnceCell::new();
    device
        .build_input_stream(
            stream_config(format, BufferSize::Fixed(format.sample_rate_hz / 10)),
            move |buffer: &[f32], _: &InputCallbackInfo| {
                let _boosted = boost.get_or_init(AudioThreadBoost::join);
                feed.push(buffer);
            },
            move |error: cpal::Error| report(&trouble, &error),
            Some(ACTIVATE_WITHIN),
        )
        .map_err(refused)
}

const fn stream_config(format: StreamFormat, buffer_size: BufferSize) -> StreamConfig {
    StreamConfig { channels: format.channels, sample_rate: format.sample_rate_hz, buffer_size }
}

/// Tells the device thread what ended or outdated a stream. Runs on the audio thread, inside its
/// real-time work for an `Xrun`, a glitch the stream goes on after. It goes on after a refused
/// priority too, which cpal reports only with its `realtime` feature, off here. cpal 0.18.2 calls
/// a new default `StreamInvalidated`, and the release after it `DeviceChanged`; from then on the
/// first means a failure only.
fn report(trouble: &Trouble, error: &cpal::Error) {
    let kind = error.kind();
    if matches!(kind, ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
        return;
    }
    let reason = if matches!(kind, ErrorKind::StreamInvalidated | ErrorKind::DeviceChanged) {
        Reason::Changed
    } else if kind == ErrorKind::DeviceNotAvailable {
        Reason::Gone
    } else {
        Reason::Failed
    };
    trouble.report(reason);
}

/// A call cpal refused. Its messages are its own and Windows', never an endpoint's name.
fn refused(error: cpal::Error) -> AudioError {
    AudioError::Io(io::Error::other(error))
}

#[cfg(test)]
mod tests {
    use std::thread;

    use cpal::ErrorKind;

    use super::{Reason, Trouble, refused, report};
    use crate::stream::AudioError;

    #[test]
    fn a_refused_call_keeps_what_cpal_said() {
        let refusal = cpal::Error::with_message(ErrorKind::DeviceNotAvailable, "why");
        let AudioError::Io(source) = refused(refusal) else { panic!("cpal's words were dropped") };
        assert_eq!(source.to_string(), "why");
    }

    #[test]
    fn a_glitch_leaves_a_stream_running_and_any_other_error_opens_it_again() {
        let trouble = Trouble::new(thread::current());
        for kind in [ErrorKind::Xrun, ErrorKind::RealtimeDenied] {
            report(&trouble, &kind.into());
            assert_eq!(trouble.reason(), None, "{kind:?}");
        }
        for (kind, reason) in [
            (ErrorKind::StreamInvalidated, Reason::Changed),
            (ErrorKind::DeviceChanged, Reason::Changed),
            (ErrorKind::DeviceNotAvailable, Reason::Gone),
            (ErrorKind::BackendError, Reason::Failed),
        ] {
            report(&trouble, &kind.into());
            assert_eq!(trouble.reason(), Some(reason), "{kind:?}");
        }
    }
}
