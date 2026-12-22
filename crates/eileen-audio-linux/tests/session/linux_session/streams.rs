//! The default devices' streams on the session's `pipewire-pulse`: that the microphone hears what
//! plays into it, that the loopback hears what the speakers play, that the speakers ask for their
//! audio once they start and leave nothing on the server when they drop, and that a default source
//! which is a sink's monitor is no microphone. Every tone goes into a null sink, so only its monitor
//! hears it.

use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

use eileen_audio_linux::{CaptureStream, Lost, RenderStream};
use eileen_audioserver_linux::{PlaybackSpec, PlaybackStream};
use eileen_platform::PlatformError;

use crate::lane::{DEADLINE, DefaultsBack, Device, Ear, FirstFill, MIC_FEED, NullSink, Session};
use crate::lane::{WAIT, measured, now, voice};
use crate::tone::MONO_PEAK;

/// The two capture streams.
#[derive(Debug, Clone, Copy)]
enum Capture {
    Microphone,
    Loopback,
}

/// A loss callback that hands what it hears to the test.
fn losses() -> (impl FnMut(Lost) + Send + 'static, Receiver<Lost>) {
    let (heard, losses) = sync_channel(64);
    let on_lost = move |lost| {
        let _ignored = heard.try_send(lost);
    };
    (on_lost, losses)
}

/// Opens the capture stream `of` as a host does, and starts it: the stream, what it records and why
/// it was lost.
fn capture(of: Capture) -> (CaptureStream, Ear, Receiver<Lost>) {
    let (on_audio, ear) = Ear::listening(CaptureStream::CHANNELS, CaptureStream::RATE_HZ);
    let (on_lost, lost) = losses();
    let stream = match of {
        Capture::Microphone => CaptureStream::microphone(DEADLINE, on_audio, on_lost),
        Capture::Loopback => CaptureStream::loopback(DEADLINE, on_audio, on_lost),
    };
    let stream = stream.unwrap_or_else(|error| panic!("opening the {of:?}: {error}"));
    stream.start(DEADLINE).unwrap();
    (stream, ear, lost)
}

/// Opens the speakers as a host does, corked: the stream, which is to play the tone, its first fill
/// and why it was lost.
fn speakers() -> (RenderStream, Receiver<FirstFill>, Receiver<Lost>) {
    let (fill, first_fill) = voice();
    let (on_lost, lost) = losses();
    (RenderStream::speakers(DEADLINE, fill, on_lost).unwrap(), first_fill, lost)
}

/// Every loss so far.
fn so_far(lost: &Receiver<Lost>) -> Vec<Lost> {
    lost.try_iter().collect()
}

#[test]
fn the_microphone_hears_a_tone_into_its_feed() {
    let Some(_session) = Session::find() else { return };
    let (_microphone, mut ear, lost) = capture(Capture::Microphone);
    ear.hears_nothing();
    // A stand-in for the user's voice, on the sink that feeds the microphone and not the speakers.
    let (fill, first_fill) = voice();
    let feed = PlaybackSpec { sink: Some(MIC_FEED.to_owned()), ..PlaybackSpec::SPEAKERS };
    let user = PlaybackStream::open(feed, DEADLINE, fill, |_| {}).unwrap();
    user.play(DEADLINE).unwrap();
    ear.hears_the_tone(&[MONO_PEAK]);
    assert_eq!(so_far(&lost), [], "it kept its device");
    measured(&format!(
        "`CaptureStream::microphone` heard a tone into the microphone's feed {:.1} ms after its \
         first fill.",
        ear.heard_after(&first_fill.try_recv().unwrap()),
    ));
}

#[test]
fn the_loopback_hears_what_the_speakers_play() {
    let Some(_session) = Session::find() else { return };
    let (_loopback, mut ear, loopback_lost) = capture(Capture::Loopback);
    ear.hears_nothing();
    let (speakers, first_fill, speakers_lost) = speakers();
    speakers.start(DEADLINE).unwrap();
    ear.hears_the_tone(&[MONO_PEAK]);
    assert_eq!(so_far(&loopback_lost), [], "the loopback kept its device");
    assert_eq!(so_far(&speakers_lost), [], "and so did the speakers");
    measured(&format!(
        "`CaptureStream::loopback` heard what `RenderStream::speakers` plays {:.1} ms after its \
         first fill.",
        ear.heard_after(&first_fill.try_recv().unwrap()),
    ));
}

#[test]
fn the_speakers_fill_once_started_and_their_drop_leaves_no_stream() {
    let Some(session) = Session::find() else { return };
    let others = session.streams("sink-inputs");
    let ours = || {
        let mut streams = session.streams("sink-inputs");
        streams.retain(|index| !others.contains(index));
        streams
    };
    let (speakers, first_fill, _lost) = speakers();
    let open = ours();
    assert_eq!(open.len(), 1, "the open stream, beside the {others:?} there were: {open:?}");
    let early = first_fill.try_recv();
    assert!(matches!(early, Err(TryRecvError::Empty)), "filled before the start: {early:?}");

    let started = now();
    speakers.start(DEADLINE).unwrap();
    let first = first_fill.recv_timeout(WAIT).expect("a fill once it starts");
    assert_eq!(ours(), open, "it plays on");

    let dropped = now();
    drop(speakers);
    let took = now().saturating_sub(dropped);
    // The server can still list a stream whose end it has not worked through yet, so it is asked
    // again, each time through a `pactl` of its own.
    while !ours().is_empty() {
        let waited = now().saturating_sub(dropped);
        assert!(waited < WAIT, "{open:?} is still on the server {waited:?} after its drop");
    }
    measured(&format!(
        "`RenderStream::speakers` filled {} frames {:.1} ms after its start was asked for, and was \
         gone from the server after its drop, which took {} us.",
        first.frames,
        first.at.saturating_sub(started).as_secs_f64() * 1000.0,
        took.as_micros(),
    ));
}

/// With no microphone, a server's default source is a sink's monitor, which hears what Eileen says
/// and not the user.
#[test]
fn a_default_source_that_is_a_monitor_is_no_microphone() {
    let Some(session) = Session::find() else { return };
    let sink = NullSink::load(&session, "eileen-monitored-sink");
    let back = DefaultsBack(&session);
    session.set_default(Device::Source, &session.monitor_of(sink.name)).unwrap();
    let opened = CaptureStream::microphone(DEADLINE, |_| {}, |_| {});
    let what = "default capture endpoint";
    assert_eq!(opened.unwrap_err(), PlatformError::NotFound { what }, "a monitor");
    // The lane's own source again, a microphone by the same lookup.
    drop(back);
    drop(CaptureStream::microphone(DEADLINE, |_| {}, |_| {}).unwrap());
}
