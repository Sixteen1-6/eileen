//! The hosts over cpal's WASAPI host: the only part of the devices that is Windows code.
//!
//! cpal converts nothing on capture, so an input stream opens at the endpoint's own rate and
//! channels, and always converts on render, so an output stream opens at the sink's format on any
//! endpoint. A buffer is one device period, 10 ms by default, whatever size is asked for; the
//! size asked for here, 10 ms too, only keeps the endpoint's queue as short as it goes.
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
    StreamInstant, SupportedStreamConfig,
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
/// gives no buffers while nothing plays.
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
    const STEADY_BUFFERS: bool = false;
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
                ten_ms(RENDERED),
                move |out: &mut [f32], info: &OutputCallbackInfo| {
                    let _boosted = boost.get_or_init(AudioThreadBoost::join);
                    feed.fill(out, since_boot(info.timestamp().playback));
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
            ten_ms(format),
            move |buffer: &[f32], info: &InputCallbackInfo| {
                let _boosted = boost.get_or_init(AudioThreadBoost::join);
                feed.push(buffer, since_boot(info.timestamp().capture));
            },
            move |error: cpal::Error| report(&trouble, &error),
            Some(ACTIVATE_WITHIN),
        )
        .map_err(refused)
}

const fn ten_ms(format: StreamFormat) -> StreamConfig {
    StreamConfig {
        channels: format.channels,
        sample_rate: format.sample_rate_hz,
        buffer_size: BufferSize::Fixed(format.sample_rate_hz / 100),
    }
}

/// A cpal instant as time on the performance counter, which every stream's instants are read from.
fn since_boot(at: StreamInstant) -> Duration {
    at.saturating_duration_since(StreamInstant::ZERO)
}

/// Tells the device thread what ended or outdated a stream. Runs on the audio thread, inside its
/// real-time work for an `Xrun`, a glitch the stream goes on after. It goes on after a refused
/// priority too, which cpal reports only with its `realtime` feature, off here.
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
    if error.kind() == ErrorKind::DeviceNotAvailable {
        AudioError::NoDevice
    } else {
        AudioError::Io(io::Error::other(error))
    }
}
