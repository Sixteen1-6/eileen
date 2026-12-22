//! The client and its streams on the session's `pipewire-pulse`: that the server lets the client
//! in, that a tone Eileen plays comes out of the default sink and one its microphone hears comes
//! in, that a record stream which drops is gone from the server, and what streams hear when the
//! default sink changes. Every tone goes into a null sink, so only its monitor hears it.

use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use eileen_audioserver_linux::{
    APPLICATION_NAME, AudioServer, Channels, PlaybackSpec, PlaybackStream, Rate, RecordSpec,
    RecordStream, STOP_WITHIN, Trouble,
};

use super::{DEADLINE, DefaultBack, MIC_FEED, NullSink, SPEAKERS, Session, WAIT, measured, now};

/// The tone: 1 kHz, which is 48 frames a cycle at 48 kHz.
const TONE: f64 = 1000.0;
const CYCLE: u16 = 48;
/// Its peak on the left and on the right, one twice the other, so that a swap would show.
const PEAKS: [f32; 2] = [0.25, 0.125];

/// A window of audio is a tenth of a second, a hundred cycles of the tone, so the tone falls in
/// the middle of its Goertzel bin, which is 10 Hz wide.
const WINDOWS_PER_SECOND: u32 = 10;
/// How many windows in a row have to hold the tone at its level: half a second with no gap.
const STEADY: usize = 5;
/// How far from the tone's peak a window's may be, as a part of it.
const NEAR: f64 = 0.05;
/// The least a sample is that counts as sound, a hundredth of the quieter peak.
const AUDIBLE: f32 = 0.001_25;

/// The microphone as the speech pipe takes it: the default source, at 16 kHz mono.
const MICROPHONE: RecordSpec =
    RecordSpec { source: None, rate: Rate::Hz16000, channels: Channels::Mono };

/// The echo reference: the monitor of `sink`, as the server names it, at 48 kHz stereo.
fn monitor_of(session: &Session, sink: &str) -> RecordSpec {
    let source = session.server.sink_by_name(sink, DEADLINE).unwrap().monitor_source_name;
    assert!(source.is_some(), "{sink} has a monitor");
    RecordSpec { source, rate: Rate::Hz48000, channels: Channels::Stereo }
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

/// Waits for the stream to hear that it moved: when it did, and all it heard up to then.
fn moved(troubles: &Troubles) -> (Duration, Vec<Trouble>) {
    let mut heard = Vec::new();
    loop {
        let next = troubles.recv_timeout(WAIT);
        let (at, trouble) = next.unwrap_or_else(|why| panic!("no move, but {heard:?}: {why}"));
        heard.push(trouble);
        if trouble == Trouble::Moved {
            return (at, heard);
        }
    }
}

/// A record stream that has started, and what it records.
struct Ear {
    stream: RecordStream,
    audio: Receiver<(Duration, Vec<f32>)>,
    troubles: Troubles,
    channels: usize,
    rate: u32,
    /// What came after the last window's end.
    held: Vec<f32>,
    /// When the first buffer with sound in it came.
    sound_at: Option<Duration>,
}

impl Ear {
    fn open(spec: RecordSpec) -> Self {
        let channels = if spec.channels == Channels::Mono { 1 } else { 2 };
        let rate = if spec.rate == Rate::Hz16000 { 16_000 } else { 48_000 };
        // Forty seconds of buffers of 10 ms, more than a test leaves waiting.
        let (heard, audio) = sync_channel(4096);
        let on_audio = move |samples: &[f32]| {
            let _ignored = heard.try_send((now(), samples.to_vec()));
        };
        let (on_trouble, troubles) = troubles();
        let stream = RecordStream::open(spec, DEADLINE, on_audio, on_trouble).unwrap();
        stream.start(DEADLINE).unwrap();
        Self { stream, audio, troubles, channels, rate, held: Vec::new(), sound_at: None }
    }

    /// The tone's peak on each channel in the next window.
    fn window(&mut self) -> Vec<f64> {
        let frames = usize::try_from(self.rate / WINDOWS_PER_SECOND).unwrap();
        while self.held.len() < frames * self.channels {
            let (at, samples) = self.audio.recv_timeout(WAIT).expect("the stream's audio");
            if samples.iter().any(|sample| sample.abs() > AUDIBLE) {
                self.sound_at.get_or_insert(at);
            }
            self.held.extend(samples);
        }
        let rest = self.held.split_off(frames * self.channels);
        let window = std::mem::replace(&mut self.held, rest);
        let channel = |first| window.iter().skip(first).step_by(self.channels);
        (0..self.channels).map(|first| peak(channel(first), f64::from(self.rate))).collect()
    }

    /// Listens for a window and expects no sound in it, nor before it.
    fn hears_nothing(&mut self) {
        let window = self.window();
        assert_eq!(self.sound_at, None, "nothing plays yet, but the tone's peaks are {window:?}");
    }

    /// Listens until [`STEADY`] windows in a row hold the tone at `peaks`, one for each channel.
    /// Panics with every window's peaks when they do not come in time.
    fn hears_the_tone(&mut self, peaks: &[f64]) {
        let until = now() + WAIT;
        let mut steady = 0;
        let mut heard = Vec::new();
        while steady < STEADY {
            assert!(now() < until, "no steady tone at {peaks:?} but {heard:.4?}");
            let window = self.window();
            assert_eq!(window.len(), peaks.len(), "a peak for each channel");
            let near = window.iter().zip(peaks).all(|(is, peak)| (is - peak).abs() < NEAR * peak);
            steady = if near { steady + 1 } else { 0 };
            heard.push(window);
        }
        println!("steady after {} windows: {heard:.4?}", heard.len());
    }

    /// Forgets what came so far, so that the next window begins after this call.
    fn starts_afresh(&mut self) {
        self.held.clear();
        self.sound_at = None;
        while self.audio.try_recv().is_ok() {}
    }
}

/// The peak of the [`TONE`] in `samples`, one channel at `rate`, from the tone's Goertzel bin.
fn peak<'s>(samples: impl Iterator<Item = &'s f32>, rate: f64) -> f64 {
    let turn = 2.0 * (std::f64::consts::TAU * TONE / rate).cos();
    let (mut last, mut before, mut count) = (0.0, 0.0, 0.0);
    for sample in samples {
        (last, before) = (f64::from(*sample) + turn * last - before, last);
        count += 1.0;
    }
    2.0 * (last * last + before * before - turn * last * before).sqrt() / count
}

/// A playback stream that plays the tone.
struct Voice {
    _stream: PlaybackStream,
    /// When the first fill was asked for, and its samples.
    first_fill: Receiver<(Duration, usize)>,
    troubles: Troubles,
}

impl Voice {
    /// Plays the tone on `sink`, or on the default one, as Eileen speaks.
    fn play(sink: Option<&str>) -> Self {
        let (fills, first_fill) = sync_channel(1);
        let mut frame = 0;
        let fill = move |samples: &mut [f32]| {
            // The channel has one place, so it keeps the first fill alone.
            let _ignored = fills.try_send((now(), samples.len()));
            for pair in samples.as_chunks_mut::<2>().0 {
                let turn = f32::from(frame) / f32::from(CYCLE);
                let wave = (std::f32::consts::TAU * turn).sin();
                *pair = PEAKS.map(|peak| peak * wave);
                frame = (frame + 1) % CYCLE;
            }
        };
        let (on_trouble, troubles) = troubles();
        let spec = PlaybackSpec { sink: sink.map(str::to_owned), ..PlaybackSpec::SPEAKERS };
        let stream = PlaybackStream::open(spec, DEADLINE, fill, on_trouble).unwrap();
        stream.play(DEADLINE).unwrap();
        Self { _stream: stream, first_fill, troubles }
    }

    /// How long after the first fill `ear` had its first sound, in ms, and the fill's frames.
    fn reached(&self, ear: &Ear) -> (f64, usize) {
        let (filled_at, samples) = self.first_fill.try_recv().unwrap();
        let took = ear.sound_at.unwrap().saturating_sub(filled_at);
        (took.as_secs_f64() * 1000.0, samples / 2)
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
    let mut ear = Ear::open(monitor_of(&session, SPEAKERS));
    ear.hears_nothing();
    let voice = Voice::play(None);
    ear.hears_the_tone(&PEAKS.map(f64::from));
    let (took, frames) = voice.reached(&ear);
    measured(&format!(
        "A tone on the default sink came out of its monitor {took:.1} ms after the first fill, \
         of {frames} frames."
    ));
}

#[test]
fn a_tone_into_the_microphone_feed_comes_in_on_the_default_source() {
    let Some(_session) = Session::find() else { return };
    let mut ear = Ear::open(MICROPHONE);
    ear.hears_nothing();
    let voice = Voice::play(Some(MIC_FEED));
    // Mono is the mean of the two channels.
    let [left, right] = PEAKS.map(f64::from);
    ear.hears_the_tone(&[f64::midpoint(left, right)]);
    let (took, _frames) = voice.reached(&ear);
    measured(&format!(
        "A tone into the microphone feed came in on the default source, at 16 kHz mono, \
         {took:.1} ms after the first fill."
    ));
}

#[test]
fn a_dropped_record_stream_is_gone_from_the_server() {
    let Some(session) = Session::find() else { return };
    let others = session.source_outputs();
    let mut quickest = Duration::MAX;
    for _ in 0..5 {
        let mut ear = Ear::open(MICROPHONE);
        ear.hears_nothing();
        let mut ours = session.source_outputs();
        ours.retain(|index| !others.contains(index));
        assert_eq!(ours.len(), 1, "the open stream, beside the {others:?} there were: {ours:?}");
        let start = now();
        drop(ear.stream);
        quickest = quickest.min(now().saturating_sub(start));
        // Asked once, with no second try: the drop has returned.
        let left = session.source_outputs();
        assert!(!left.contains(&ours[0]), "{ours:?} records on after its drop: {left:?}");
    }
    // The end of its connection ends a stream too, but only after the drop has waited this long
    // for an answer to the delete. A busy runner can make one answer late, not all five.
    let quickest_us = quickest.as_micros();
    assert!(quickest < STOP_WITHIN, "no delete answered: the quickest drop took {quickest_us} us");
    measured(&format!(
        "The server answered a dropped record stream's delete in {quickest_us} us, the quickest of \
         five."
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
    let mut reference = Ear::open(monitor_of(&session, SPEAKERS));
    let voice = Voice::play(None);
    reference.hears_the_tone(&peaks);

    let _back = DefaultBack(&session);
    let asked = now();
    session.set_default_sink(second.name).unwrap();
    let (voice_at, voice_heard) = moved(&voice.troubles);
    let (reference_at, reference_heard) = moved(&reference.troubles);
    measured(&format!(
        "A new default sink moved the speakers' stream in {} ms, which heard {voice_heard:?}, and \
         the echo reference, on the old one's monitor by name, in {} ms, which heard \
         {reference_heard:?}.",
        voice_at.saturating_sub(asked).as_millis(),
        reference_at.saturating_sub(asked).as_millis(),
    ));

    // The tone comes out of the new default sink, and the reference records it there.
    Ear::open(monitor_of(&session, second.name)).hears_the_tone(&peaks);
    reference.starts_afresh();
    reference.hears_the_tone(&peaks);
}
