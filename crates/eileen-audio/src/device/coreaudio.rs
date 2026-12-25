//! The hosts over Core Audio, through `eileen-audio-mac`: the only part of the devices that is
//! macOS code.
//!
//! The microphone opens at the device's own rate, since the unit it runs through converts none on
//! the way in, and the speakers at the sink's format on any device, which that unit converts to
//! the device's. Nothing about a device is changed, so no other app hears a difference.
//!
//! macOS answers an app that may not use the microphone with exact zeros and no error, and one the
//! user was never asked about with a dialog. So the microphone's access state is read before every
//! open, and a refused one stays closed, with the reason in the log and in the stream's health. The
//! dialog comes from `eileen_audio_mac::ask_for_microphone` alone, which nothing here calls.
//!
//! # Why not cpal
//!
//! cpal 0.18.2 has a Core Audio host
//! (`src/host/coreaudio/macos/{mod,device,property_listener}.rs`), and Windows goes through cpal.
//! Four things in it break what `device` promises, so macOS goes through Core Audio itself:
//!
//! - It sets the device to the stream's rate, for every app, and an open fails on a device that
//!   has no such rate: 48 kHz playback on a Bluetooth headset whose microphone is open, say.
//! - It reports no new default microphone: an input stream stays on the old one.
//! - It says nothing of a refused microphone, which then gives zeros for ever.
//! - A stream's drop does not always close it: its watching thread can hold the stream just then
//!   and close it later, after a mute has returned.
//!
//! A listener of our own would still be needed beside it.
//!
//! # Prior art
//!
//! Read in their code on 2026-12-21, each at the commit given:
//!
//! - Chromium `087107eee2d3`, `media/audio/apple/audio_auhal.cc` and `audio_low_latency_input.cc`:
//!   AUHAL both ways, capture only at the device's own rate, a captured buffer rendered into memory
//!   of the client's with its exact byte count, and a callback's side that is leaked, not freed,
//!   when its unit will not close. Taken: all four. Better: its input callback takes a lock and
//!   allocates when buffers grow; here one with no room is dropped.
//! - OBS Studio `8057a2e642bd`, `plugins/mac-capture/mac-audio.c`: listeners for a lost device and
//!   a new default. Better: it closes the unit inside the listener, which holds a pointer to what
//!   it frees; here a listener holds a number, and only wakes the device thread. It tells the user
//!   nothing of zeros.
//! - WebRTC, `LiveKit`'s tree `02b23792db1a`, `modules/audio_device/mac/audio_device_mac.cc`: has
//!   Core Audio call listeners on its own thread, since a process without a main run loop may hear
//!   nothing. Taken. `audio_engine_device.mm` there reads the microphone's state before it opens
//!   and leaves the asking to the app. Taken, and read again when a stream gives only zeros.
//! - Zed `424843ec7fd8`, `crates/livekit_client/src/livekit_client/playback.rs`: opens again on a
//!   new default and on a device's new format, over cpal. Taken: both.

use std::io;
use std::sync::{Arc, Mutex};

use eileen_audio_mac::{Change, CoreAudioError, Layout, MicrophoneAccess, Stream};
use eileen_stdx::clock::SystemClock;

use super::feed::{Feed, Reason};
use super::keeper::Host;
use super::{Device, RENDERED};
use crate::stream::{AudioError, CaptureCallback, Refusal, RenderCallback, StreamFormat};
use crate::{SharedSink, SharedSource};

/// The default microphone, for [`AudioConfig::capture`](crate::AudioConfig::capture). It is opened
/// when its stream starts, not here, and only once the user has allowed it.
#[must_use]
pub fn microphone() -> SharedSource {
    Arc::new(Mutex::new(Device::new(Microphone, Arc::new(SystemClock::new()))))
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

    fn refusal(&mut self) -> Option<Refusal> {
        refusal(eileen_audio_mac::microphone_access())
    }

    fn open(&mut self, feed: Feed<CaptureCallback>) -> Result<Stream, AudioError> {
        let device = eileen_audio_mac::Microphone::find().map_err(refused)?;
        let Layout { sample_rate_hz, channels } = device.layout();
        let channels = u16::try_from(channels).unwrap_or(u16::MAX);
        let trouble = feed.trouble();
        let mut feed =
            feed.capturing(StreamFormat { sample_rate_hz, channels })?.behind(device.delay());
        let changed = move |change| trouble.report(reason(change));
        device.open(move |buffer: &[f32]| feed.push(buffer), changed).map_err(refused)
    }

    fn play(stream: &Stream) -> Result<(), AudioError> {
        stream.start().map_err(refused)
    }
}

#[derive(Clone, Copy)]
struct Speakers;

impl Host for Speakers {
    const DEVICE: &'static str = "speakers";
    type Callback = RenderCallback;
    type Stream = Stream;

    fn open(&mut self, mut feed: Feed<RenderCallback>) -> Result<Stream, AudioError> {
        let device = eileen_audio_mac::Speakers::find().map_err(refused)?;
        let StreamFormat { sample_rate_hz, channels } = RENDERED;
        let layout = Layout { sample_rate_hz, channels: channels.into() };
        let trouble = feed.trouble();
        let changed = move |change| trouble.report(reason(change));
        device.open(layout, move |out: &mut [f32]| feed.fill(out), changed).map_err(refused)
    }

    fn play(stream: &Stream) -> Result<(), AudioError> {
        stream.start().map_err(refused)
    }
}

const fn refusal(access: MicrophoneAccess) -> Option<Refusal> {
    match access {
        MicrophoneAccess::Allowed => None,
        MicrophoneAccess::Undecided => Some(Refusal::NotAsked),
        MicrophoneAccess::Denied => Some(Refusal::Denied),
        MicrophoneAccess::Restricted => Some(Refusal::Restricted),
    }
}

/// Why a change ends a stream. A device at another rate is opened again as another device is: the
/// microphone's conversion was made for the old rate.
const fn reason(change: Change) -> Reason {
    match change {
        Change::Default | Change::Layout => Reason::Changed,
        Change::Gone => Reason::Gone,
    }
}

/// A call Core Audio refused. The message names the call and its status, never a device.
fn refused(error: CoreAudioError) -> AudioError {
    match error {
        CoreAudioError::NoDevice => AudioError::NoDevice,
        CoreAudioError::NoAccess(_) | CoreAudioError::Refused { .. } => {
            AudioError::Io(io::Error::other(error))
        }
    }
}

#[cfg(test)]
mod tests {
    use eileen_audio_mac::{Change, CoreAudioError, MicrophoneAccess, Status};

    use super::{Reason, Refusal, reason, refusal, refused};
    use crate::stream::AudioError;

    #[test]
    fn only_an_allowed_microphone_is_not_refused() {
        for (access, refused) in [
            (MicrophoneAccess::Allowed, None),
            (MicrophoneAccess::Undecided, Some(Refusal::NotAsked)),
            (MicrophoneAccess::Denied, Some(Refusal::Denied)),
            (MicrophoneAccess::Restricted, Some(Refusal::Restricted)),
        ] {
            assert_eq!(refusal(access), refused, "{access:?}");
        }
    }

    #[test]
    fn a_change_or_a_refusal_keeps_its_reason() {
        let reasons = [Change::Default, Change::Layout, Change::Gone].map(reason);
        assert_eq!(reasons, [Reason::Changed, Reason::Changed, Reason::Gone]);
        assert!(matches!(refused(CoreAudioError::NoDevice), AudioError::NoDevice));
        let status = Status(i32::from_be_bytes(*b"!dev"));
        let refusal = refused(CoreAudioError::Refused { step: "start", status });
        let AudioError::Io(source) = refusal else { panic!("the status was dropped") };
        assert_eq!(source.to_string(), "Core Audio did not start: '!dev'");
    }
}

/// The hosts on this Mac's own devices, by `cargo xtask test --owner`, which holds `desktop.lock`.
/// Nothing here makes a sound or asks for the microphone, and the test that opens it wants a person
/// at the Mac.
#[cfg(test)]
mod owner_pc {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    use eileen_stdx::clock::{Clock, SystemClock};

    use super::super::feed::{Feed, Run, Trouble, now};
    use super::{Layout, Reason, microphone, speakers};
    use crate::stream::{RenderCallback, StreamHealth};

    const RUNS: StreamHealth =
        StreamHealth { stalled: false, devices: 1, blank: false, refused: None };

    /// Looks every 10 ms until `done` or `limit`, and says which it was.
    fn within(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
        let clock = SystemClock::new();
        let end = now(&clock).saturating_add(limit);
        while !done() {
            if now(&clock) >= end {
                return false;
            }
            thread::park_timeout(Duration::from_millis(10));
        }
        true
    }

    /// Run: `cargo xtask test --owner -p eileen-audio owner_pc::the_speakers_play`. Under a second
    /// of exact silence; nobody has to be there.
    #[test]
    fn the_speakers_play_silence_on_time_and_are_closed_by_a_stop() {
        let frames = Arc::new(AtomicU64::new(0));
        let played = Arc::clone(&frames);
        let fill: RenderCallback = Box::new(move |out: &mut [f32], _| {
            out.fill(0.0);
            played.fetch_add(u64::try_from(out.len() / 2).unwrap(), Ordering::Relaxed);
        });
        let sink = speakers();
        let mut stream = sink.lock().unwrap().start(fill).unwrap();
        let count = || u32::try_from(frames.load(Ordering::Relaxed)).unwrap();
        assert!(within(Duration::from_secs(1), || count() >= 2_400), "it starts");
        let clock = SystemClock::new();
        let from = count();
        let _half_a_second = within(Duration::from_millis(500), || false);
        let rate = f64::from(count() - from) / now(&clock).as_secs_f64();
        assert!((45_000.0..51_000.0).contains(&rate), "{rate} frames a second, not 48 000");
        assert_eq!(stream.health(), RUNS);
        stream.stop();
        assert_eq!(Arc::strong_count(&frames), 1, "the callback is gone, so the unit is");
    }

    /// Run: `cargo xtask test --owner -p eileen-audio owner_pc::the_real_audio_thread`. Under a
    /// second of exact silence; nobody has to be there. Decision D82's check on a real callback.
    #[test]
    fn the_real_audio_thread_allocates_nothing() {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let (run, trouble) = (Arc::new(Run::default()), Arc::new(Trouble::new(thread::current())));
        let fill: RenderCallback = Box::new(|out: &mut [f32], _| out.fill(0.0));
        let home = Arc::new(Mutex::new(Some(fill)));
        let mut feed = Feed::take(&home, &run, &clock, &trouble).unwrap();
        let (calls, reported) = (Arc::new(AtomicU64::new(0)), feed.trouble());
        let counted = Arc::clone(&calls);
        let layout = Layout { sample_rate_hz: 48_000, channels: 2 };
        let measured = move |out: &mut [f32]| {
            let measured = allocation_counter::measure(|| {
                feed.fill(out);
                reported.report(Reason::Changed);
            });
            counted.fetch_add(measured.count_total, Ordering::Relaxed);
        };
        let device = eileen_audio_mac::Speakers::find().unwrap();
        let stream = device.open(layout, measured, |_| {}).unwrap();
        stream.start().unwrap();
        assert!(within(Duration::from_secs(1), || run.buffers() >= 20), "it plays");
        drop(stream);
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        assert!(home.lock().unwrap().is_some(), "the closed stream gave the callback back");
    }

    /// The tests below wait for someone to do something, so a run without anyone fails at once.
    fn needs_a_person() {
        assert!(std::env::var_os("EILEEN_PERSON").is_some(), "this test needs a person at the Mac");
    }

    /// Run: `EILEEN_PERSON=1 cargo xtask test --owner -p eileen-audio owner_pc::the_speakers_follow
    /// --no-capture`, and choose another output in Control Center within 20 s. Exact silence.
    #[test]
    fn the_speakers_follow_a_new_default_by_themselves() {
        needs_a_person();
        let sink = speakers();
        let mut stream = sink.lock().unwrap().start(Box::new(|out, _| out.fill(0.0))).unwrap();
        println!("choose another output now");
        let moved = within(Duration::from_secs(20), || stream.health().devices == 2);
        assert!(moved, "still on the first: {:?}", stream.health());
    }

    /// Run, with someone at the Mac who has allowed the microphone to the terminal it runs in:
    /// `EILEEN_PERSON=1 cargo xtask test --owner -p eileen-audio owner_pc::the_microphone
    /// --no-capture`. Say something, and watch the orange dot by the clock go on, then out. Nothing
    /// is kept.
    #[test]
    fn the_microphone_hears_a_voice_and_a_mute_puts_its_dot_out() {
        needs_a_person();
        let loudest = Arc::new(Mutex::new(0.0_f32));
        let heard = Arc::clone(&loudest);
        let source = microphone();
        let mut stream = source
            .lock()
            .unwrap()
            .start(Box::new(move |buffer, _| {
                let mut loudest = heard.lock().unwrap();
                *loudest = buffer.iter().fold(*loudest, |most, sample| most.max(sample.abs()));
            }))
            .unwrap();
        println!("say something; the orange dot is on");
        let spoke = within(Duration::from_secs(20), || *loudest.lock().unwrap() > 0.05);
        assert!(spoke, "nothing was heard: {:?}", stream.health());
        assert_eq!(stream.health(), RUNS);
        stream.stop();
        assert_eq!(Arc::strong_count(&loudest), 1, "the callback is gone, so the unit is");
        println!("muted; the orange dot must be out");
        let _look = within(Duration::from_secs(4), || false);
    }
}
