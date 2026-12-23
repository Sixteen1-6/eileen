//! The client and its streams on the session's `pipewire-pulse`: that the server lets the client
//! in, that a tone Eileen plays comes out of the default sink and one its microphone hears comes
//! in, that a record stream which drops is gone from the server, and what streams hear when the
//! default sink changes. Every tone goes into a null sink, so only its monitor hears it.

use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use eileen_audioserver_linux::{
    APPLICATION_NAME, AudioServer, Channels, PlaybackSpec, PlaybackStream, Rate, RecordIdentity,
    RecordSpec, RecordStream, STOP_WITHIN, Trouble,
};

use crate::lane::{DEADLINE, DefaultsBack, Device, Ear, FirstFill, MIC_FEED, NullSink, SPEAKERS};
use crate::lane::{Session, WAIT, measured, now, voice};
use crate::tone::{MONO_PEAK, PEAKS};

/// The microphone as the speech pipe takes it: the default source, at 16 kHz mono.
const MICROPHONE: RecordSpec = RecordSpec {
    source: None,
    identity: RecordIdentity::Microphone,
    rate: Rate::Hz16000,
    channels: Channels::Mono,
};

/// The echo reference: the monitor of `sink`, as the server names it, at 48 kHz stereo.
fn monitor_of(session: &Session, sink: &str) -> RecordSpec {
    let source = Some(session.monitor_of(sink));
    let identity = RecordIdentity::Loopback;
    RecordSpec { source, identity, rate: Rate::Hz48000, channels: Channels::Stereo }
}

/// What a stream's trouble callback heard, and when.
type Troubles = Receiver<(Duration, Trouble)>;

/// A trouble callback that hands what it hears to the test.
fn troubles() -> (impl FnMut(Trouble) + Send + 'static, Troubles) {
    let (heard, troubles) = sync_channel(64);
    let on_trouble = move |trouble| {
        let _ignored = heard.try_send((now(), trouble));
    };
    (on_trouble, troubles)
}

/// Waits for the stream to hear that it moved after `asked`: when it did, and all it heard from
/// `asked` up to then.
fn moved(troubles: &Troubles, asked: Duration) -> (Duration, Vec<Trouble>) {
    let mut heard = Vec::new();
    loop {
        let next = troubles.recv_timeout(WAIT);
        let (at, trouble) = next.unwrap_or_else(|why| panic!("no move, but {heard:?}: {why}"));
        if at < asked {
            continue;
        }
        heard.push(trouble);
        if trouble == Trouble::Moved {
            return (at, heard);
        }
    }
}

/// A record stream that has started, what it records, and what its trouble callback heard.
struct Recording {
    stream: RecordStream,
    ear: Ear,
    troubles: Troubles,
}

impl Recording {
    fn open(spec: RecordSpec) -> Self {
        let channels = if spec.channels == Channels::Mono { 1 } else { 2 };
        let rate = if spec.rate == Rate::Hz16000 { 16_000 } else { 48_000 };
        let (on_audio, ear) = Ear::listening(channels, rate);
        let (on_trouble, troubles) = troubles();
        let stream = RecordStream::open(spec, DEADLINE, on_audio, on_trouble).unwrap();
        stream.start(DEADLINE).unwrap();
        Self { stream, ear, troubles }
    }

    /// Forgets what came so far, so that the next window begins after this call.
    fn starts_afresh(&mut self) {
        self.ear.held.clear();
        self.ear.sound_at = None;
        while self.ear.audio.try_recv().is_ok() {}
    }
}

/// A playback stream that plays the tone.
struct Voice {
    _stream: PlaybackStream,
    first_fill: Receiver<FirstFill>,
    troubles: Troubles,
}

impl Voice {
    /// Plays the tone on `sink`, or on the default one, as Eileen speaks.
    fn play(sink: Option<&str>) -> Self {
        let (fill, first_fill) = voice();
        let (on_trouble, troubles) = troubles();
        let spec = PlaybackSpec { sink: sink.map(str::to_owned), ..PlaybackSpec::SPEAKERS };
        let stream = PlaybackStream::open(spec, DEADLINE, fill, on_trouble).unwrap();
        stream.play(DEADLINE).unwrap();
        Self { _stream: stream, first_fill, troubles }
    }
}

#[test]
fn the_server_lets_the_client_in_with_a_cookie_of_zeros() {
    let Some(session) = Session::find() else { return };
    let start = now();
    let server = AudioServer::connect(DEADLINE).unwrap();
    let took = now().saturating_sub(start);
    // As another client sees it: at the index the handshake gave, under the name it sent.
    let clients = session.pactl(&["list", "clients"]).unwrap();
    let heading = format!("Client #{}\n", server.client_index());
    let ours = clients.split("\n\n").find(|client| client.starts_with(&heading));
    let name = format!("application.name = \"{APPLICATION_NAME}\"\n");
    assert!(ours.is_some_and(|client| client.contains(&name)), "{heading} {name} in: {clients}");
    measured(&format!(
        "The audio server let the client in with a cookie of zeros in {} us: version {}, client {}.",
        took.as_micros(),
        server.version(),
        server.client_index(),
    ));
}

#[test]
fn a_tone_on_the_default_sink_comes_out_of_its_monitor() {
    let Some(session) = Session::find() else { return };
    let mut monitor = Recording::open(monitor_of(&session, SPEAKERS));
    monitor.ear.hears_nothing();
    let voice = Voice::play(None);
    monitor.ear.hears_the_tone(&PEAKS.map(f64::from));
    let filled = voice.first_fill.try_recv().unwrap();
    measured(&format!(
        "A tone on the default sink came out of its monitor {:.1} ms after the first fill, of {} \
         frames.",
        monitor.ear.heard_after(&filled),
        filled.frames,
    ));
}

#[test]
fn a_tone_into_the_microphone_feed_comes_in_on_the_default_source() {
    let Some(_session) = Session::find() else { return };
    let mut microphone = Recording::open(MICROPHONE);
    microphone.ear.hears_nothing();
    let voice = Voice::play(Some(MIC_FEED));
    microphone.ear.hears_the_tone(&[MONO_PEAK]);
    let filled = voice.first_fill.try_recv().unwrap();
    measured(&format!(
        "A tone into the microphone feed came in on the default source, at 16 kHz mono, {:.1} ms \
         after the first fill.",
        microphone.ear.heard_after(&filled),
    ));
}

#[test]
fn a_dropped_record_stream_is_gone_from_the_server() {
    let Some(session) = Session::find() else { return };
    let others = session.streams("source-outputs");
    let mut quickest = Duration::MAX;
    for _ in 0..5 {
        let mut microphone = Recording::open(MICROPHONE);
        microphone.ear.hears_nothing();
        let mut ours = session.streams("source-outputs");
        ours.retain(|index| !others.contains(index));
        assert_eq!(ours.len(), 1, "the open stream, beside the {others:?} there were: {ours:?}");
        let start = now();
        drop(microphone.stream);
        quickest = quickest.min(now().saturating_sub(start));
        // Asked once, with no second try: the drop has returned.
        let left = session.streams("source-outputs");
        assert!(!left.contains(&ours[0]), "{ours:?} records on after its drop: {left:?}");
    }
    // This does not show that the server took the delete: a refused one, or a thread that ended
    // without it, lets the drop return as soon, and the end of its connection ends a stream too.
    // That the delete is sent, `it::record::a_dropped_stream_is_deleted_before_its_connection_closes`
    // shows. A busy runner can make one drop late, not all five.
    let quickest_us = quickest.as_micros();
    assert!(quickest < STOP_WITHIN, "each drop waited its whole 50 ms: {quickest_us} us at best");
    measured(&format!(
        "A record stream was gone from the server once its drop returned, in {quickest_us} us, the \
         quickest of five."
    ));
}

/// Both streams the voice loop has on the speakers follow a new default sink on `pipewire-pulse`,
/// and hear of it: the one that plays, which names no sink, and the echo reference, which names the
/// old default's monitor. The second is `WirePlumber`'s doing (its `linking.follow-default-target`,
/// on by default); under `PulseAudio` a stream on a named monitor stays there and hears nothing.
#[test]
fn a_new_default_sink_moves_the_speakers_and_the_echo_reference() {
    let Some(session) = Session::find() else { return };
    let peaks = PEAKS.map(f64::from);
    let second = NullSink::load(&session, "eileen-second-sink");
    let mut reference = Recording::open(monitor_of(&session, SPEAKERS));
    let voice = Voice::play(None);
    reference.ear.hears_the_tone(&peaks);

    let _back = DefaultsBack(&session);
    let asked = now();
    session.set_default(Device::Sink, second.name).unwrap();
    let (voice_at, voice_heard) = moved(&voice.troubles, asked);
    let (reference_at, reference_heard) = moved(&reference.troubles, asked);
    measured(&format!(
        "A new default sink moved the speakers' stream in {} ms, which heard {voice_heard:?}, and \
         the echo reference, on the old one's monitor by name, in {} ms, which heard \
         {reference_heard:?}.",
        voice_at.saturating_sub(asked).as_millis(),
        reference_at.saturating_sub(asked).as_millis(),
    ));

    // The tone comes out of the new default sink, and the reference records it there.
    Recording::open(monitor_of(&session, second.name)).ear.hears_the_tone(&peaks);
    reference.starts_afresh();
    reference.ear.hears_the_tone(&peaks);
}
