//! The transport over the runtime's own speech component, on in-memory connections, a stand-in
//! process and paused time, then a run's audio and sidecar components talking through it.

use std::future::{Future, pending, poll_fn};
use std::io;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use eileen_audio::{
    AcceptError, CaptureSink, ConnectionError, ConnectionId, Pace, SpeechConnection,
    SpeechTransport, StreamFormat, WavClip, WavSource,
};
use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{Effect, EffectFamily, Input};
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{Envelope, MonoTime, SessionId, SpeakId, TraceCtx, WallTime};
use eileen_contracts::ports::{Backpressure, ComponentCtx, EffectSource, InputSink};
use eileen_contracts::speech::{
    AUDIO_FRAME_SAMPLES, Frame, FrameBody, FrameReader, PcmHeader, SpeechHelloFrame,
};
use eileen_rt::channel::{self, Receiver, Sender};
use eileen_runtime::Component;
use eileen_runtime::driver::Shutdown;
use eileen_runtime::pipes::{Image, Incoming, Listener};
use eileen_runtime::sessions::OsRandom;
use eileen_runtime::speech::{Launch, Limits, Process, Setup, new};
use eileen_supervisor::SupervisorError;
use eileen_supervisor::ipc::{IpcError, JobKey, PeerFacts};
use eileen_trace::Redactor;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
use tokio::time::{Instant, timeout};

use super::Speech;
use crate::wiring;
use crate::wiring::sound::Sound;

const SPEECH: &str = r"C:\eileen\eileen-speech.exe";

/// The deadline each test gives a wait for a connection.
const WAIT: Duration = Duration::from_secs(5);

/// Longer than every bound of the runtime's side; on paused time a wait that fails costs nothing.
const PATIENCE: Duration = Duration::from_secs(120);

fn queue<T: Send + 'static>(name: &'static str) -> (Sender<T>, Receiver<T>) {
    channel::bounded(name, NonZeroUsize::new(64).unwrap())
}

/// The speech pipe, whose connections the test makes.
struct Door(Receiver<Incoming>);

impl Listener for Door {
    fn accept(&mut self) -> Pin<Box<dyn Future<Output = Result<Incoming, IpcError>> + Send + '_>> {
        Box::pin(async {
            match self.0.recv().await {
                Some(incoming) => Ok(incoming),
                None => pending().await,
            }
        })
    }
}

/// Starts stand-ins that run until they are killed, and tells the test each one's token.
struct Stand(Sender<SessionToken>);

struct StandIn;

impl Launch for Stand {
    fn launch(&self, token: &SessionToken) -> Result<Box<dyn Process>, SupervisorError> {
        self.0.try_send(token.clone()).unwrap();
        Ok(Box::new(StandIn))
    }
}

impl Process for StandIn {
    fn kill(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn wait(&mut self) -> Pin<Box<dyn Future<Output = io::Result<Option<i32>>> + Send + '_>> {
        Box::pin(pending())
    }
}

/// The core's end of a component's queues.
struct Inputs(Sender<Envelope<Input>>);

impl InputSink for Inputs {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        self.0.try_send(input).map_err(|_| Backpressure { capacity: self.0.capacity() })
    }
}

struct Effects(Receiver<Envelope<Effect>>);

impl EffectSource for Effects {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(self.0.recv())
    }
}

/// The core and the OS, as the test plays them.
struct Rig {
    door: Sender<Incoming>,
    started: Receiver<SessionToken>,
    to_core: Sender<Envelope<Input>>,
    inputs: Receiver<Envelope<Input>>,
    /// Every component's effects, kept so none ends for want of them.
    effects: Vec<(&'static str, Sender<Envelope<Effect>>)>,
    shutdown: Shutdown,
}

/// The speech of a run over a pipe of the test's own, and the test's ends of it.
fn rig() -> (Speech, Rig) {
    let (door, from_door) = queue("test.speech");
    let (tokens, started) = queue("test.tokens");
    let (to_core, inputs) = queue("test.inputs");
    let setup = Setup {
        image: Image::new(SPEECH.to_owned()),
        launch: Arc::new(Stand(tokens)),
        random: Arc::new(OsRandom),
        redactor: Arc::new(Redactor::new()),
        limits: Limits::default(),
    };
    let (sidecars, connections) = new(Box::new(Door(from_door)), setup);
    let shutdown = Shutdown::new();
    let rig = Rig { door, started, to_core, inputs, effects: Vec::new(), shutdown };
    (Speech::over(sidecars, connections), rig)
}

/// The transport alone, with the component behind it running.
fn transport() -> (Arc<dyn SpeechTransport>, Rig) {
    let (speech, mut rig) = rig();
    rig.run(speech.sidecars.unwrap());
    (speech.transport.unwrap(), rig)
}

impl Rig {
    fn run(&mut self, component: Box<dyn Component>) {
        let (effects, source) = queue("test.effects");
        self.effects.push((component.name(), effects));
        let ctx = ComponentCtx {
            inputs: Box::new(Inputs(self.to_core.clone())),
            effects: Box::new(Effects(source)),
            data_dir: PathBuf::from("data"),
            session: SessionId::from_parts(1, 1),
            shutdown: Box::new(self.shutdown.clone()),
        };
        let _task = eileen_rt::task::spawn("test.component", component.start(ctx));
    }

    /// The core starts the speech process, which connects, says hello and sends `more`.
    async fn connect(&mut self, more: &[u8]) -> DuplexStream {
        let body = Effect::Sidecar(SidecarId::Speech, SidecarCmd::Start);
        let (at, mono) = (WallTime(0), MonoTime(0));
        let start = Envelope { seq: 0, at, mono, ctx: TraceCtx::default(), body };
        let (_, effects) = self.effects.iter().find(|(name, _)| *name == "sidecars").unwrap();
        effects.send(start).await.unwrap();
        let token = timeout(PATIENCE, self.started.recv()).await.expect("none started").unwrap();
        let (mut ours, theirs) = tokio::io::duplex(64 * 1024);
        let mut bytes = Frame::new(FrameBody::Hello(SpeechHelloFrame { token })).encode().unwrap();
        bytes.extend_from_slice(more);
        ours.write_all(&bytes).await.unwrap();
        let jobs = vec![JobKey::Sidecar(SidecarId::Speech)];
        let facts = PeerFacts { image: Some(SPEECH.to_owned()), jobs, in_any_job: true };
        let incoming = Incoming { stream: Box::new(theirs), facts: Box::new(move || Ok(facts)) };
        self.door.send(incoming).await.unwrap();
        ours
    }

    /// What the core hears next of the speech process.
    async fn heard(&mut self) -> SidecarEvent {
        let input = timeout(PATIENCE, self.inputs.recv()).await.expect("the core heard nothing");
        let Input::Sidecar(SidecarId::Speech, event) = input.unwrap().body else {
            panic!("not about the speech process")
        };
        event
    }
}

/// Polls `accept` once, and whether it goes on waiting.
async fn waits(
    accept: &mut Pin<Box<dyn Future<Output = Result<SpeechConnection, AcceptError>> + Send + '_>>,
) -> bool {
    poll_fn(|cx| Poll::Ready(accept.as_mut().poll(cx).is_pending())).await
}

#[tokio::test(start_paused = true)]
async fn an_accept_ends_at_its_deadline_and_the_next_one_still_works() {
    let (transport, mut rig) = transport();
    let since = Instant::now();
    for _ in 0..2 {
        let waited = transport.accept(WAIT).await;
        assert_eq!(waited.unwrap_err(), AcceptError::TimedOut { within: WAIT });
    }
    assert_eq!(since.elapsed(), WAIT * 2, "each took its deadline, no more");
    let _speech = rig.connect(&[]).await;
    assert_eq!(transport.accept(WAIT).await.unwrap().id(), ConnectionId::new(1));
}

#[tokio::test(start_paused = true)]
async fn an_accept_dropped_after_a_connection_came_has_taken_none() {
    let (transport, mut rig) = transport();
    let mut dropped = transport.accept(PATIENCE);
    assert!(waits(&mut dropped).await, "nothing has connected");
    let _speech = rig.connect(&[]).await;
    // Paused time moves only once the check of the caller has ended, so the connection waits.
    tokio::time::sleep(Duration::from_millis(10)).await;
    drop(dropped);
    let taken = transport.accept(WAIT).await.unwrap();
    assert_eq!(taken.id(), ConnectionId::new(1), "the first anyone took");
    assert!(matches!(rig.heard().await, SidecarEvent::Ready { .. }), "ready once it is taken");
}

#[tokio::test(start_paused = true)]
async fn a_connection_carries_bytes_both_ways_and_ends_when_it_is_closed() {
    let (transport, mut rig) = transport();
    // Sent with the hello, so the first read shows that nothing past the hello was lost.
    let mut speech = rig.connect(b"event").await;
    let mut connection = transport.accept(WAIT).await.unwrap();
    let mut heard = [0; 5];
    assert_eq!(connection.reader().read(&mut heard, WAIT).await.unwrap(), heard.len());
    assert_eq!(&heard, b"event", "speech to core");
    connection.writer().write_all(b"audio", WAIT).await.unwrap();
    speech.read_exact(&mut heard).await.unwrap();
    assert_eq!(&heard, b"audio", "core to speech");

    transport.close(connection);
    let end = timeout(PATIENCE, speech.read(&mut heard)).await.expect("still open");
    assert_eq!(end.unwrap(), 0, "the process sees its connection end");
    let restarted = timeout(PATIENCE, rig.started.recv()).await;
    assert!(restarted.is_err(), "and only the core starts another");

    let mut second = rig.connect(&[]).await;
    let mut connection = transport.accept(WAIT).await.unwrap();
    assert_eq!(connection.id(), ConnectionId::new(2), "a number of its own");
    second.shutdown().await.unwrap();
    drop(second);
    let gone = connection.reader().read(&mut heard, WAIT).await;
    assert!(matches!(gone, Err(ConnectionError::Closed)), "{gone:?}");
}

#[tokio::test(start_paused = true)]
async fn an_accept_ends_with_the_run_and_none_begins_after_it() {
    let (transport, rig) = transport();
    let mut waiting = transport.accept(PATIENCE);
    assert!(waits(&mut waiting).await);
    let since = Instant::now();
    rig.shutdown.trigger();
    assert_eq!(waiting.await.unwrap_err(), AcceptError::Shutdown);
    assert_eq!(transport.accept(PATIENCE).await.unwrap_err(), AcceptError::Shutdown);
    assert!(since.elapsed() < WAIT, "no deadline was waited for: {:?}", since.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_run_s_audio_talks_to_the_process_its_sidecars_started() {
    let (speech, mut rig) = rig();
    let platform = wiring::platform(Path::new("data")).unwrap();
    for component in
        wiring::components(&platform, eileen_harness::unwired(), speech, Sound::default())
    {
        let claims = component.accepts();
        // The others read the machine, or have no part in this.
        if claims.contains(&EffectFamily::Sidecar) || claims.contains(&EffectFamily::Speech) {
            rig.run(component);
        }
    }
    let names: Vec<&str> = rig.effects.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["audio", "sidecars"]);

    let mut speech = rig.connect(&[]).await;
    let mut frames = FrameReader::for_speech();
    let mut heard = [0; 1024];
    let read = timeout(PATIENCE, speech.read(&mut heard)).await.expect("the audio side is silent");
    let (_, first) = frames.feed(&heard[..read.unwrap()]).unwrap();
    assert!(matches!(first.unwrap().body, FrameBody::Ping), "the audio component's first frame");
    speech.write_all(&Frame::new(FrameBody::Pong).encode().unwrap()).await.unwrap();
    assert!(matches!(rig.heard().await, SidecarEvent::Ready { .. }), "first");
    assert!(matches!(rig.heard().await, SidecarEvent::Heartbeat), "then alive");
}

#[tokio::test(start_paused = true)]
async fn a_recording_reaches_the_speech_process_and_its_voice_the_capture() {
    const LOUD: i16 = 8_000;
    let mono = |sample_rate_hz| StreamFormat { sample_rate_hz, channels: 1 };
    let file = std::env::temp_dir().join(format!("eileen-says-{}.wav", std::process::id()));
    // A 400 Hz square wave: echo cancellation's high-pass filter would take a constant out, and
    // its noise suppression changes the samples, so the frames are judged by their level.
    let square = (0..16_000).map(|n| if n / 20 % 2 == 0 { 0.25 } else { -0.25 }).collect();
    let recording = WavClip::new(mono(16_000), square).unwrap();
    let sound = Sound {
        capture: Some(Arc::new(Mutex::new(WavSource::new(recording, Pace::RealTime).unwrap()))),
        playback: Some(Arc::new(Mutex::new(
            CaptureSink::create(&file, mono(48_000), Pace::RealTime).unwrap(),
        ))),
        ..Sound::default()
    };
    let (speech, mut rig) = rig();
    let platform = wiring::platform(Path::new("data")).unwrap();
    for component in wiring::components(&platform, eileen_harness::unwired(), speech, sound) {
        if ["audio", "sidecars"].contains(&component.name()) {
            rig.run(component);
        }
    }

    let mut speech = rig.connect(&[]).await;
    let mut frames = FrameReader::for_speech();
    let mut read = vec![0; 16 * 1024];
    // The first second of frames, by when the recording has reached the speech process.
    let (mut windows, mut loud) = (0, Vec::new());
    while windows < 31 {
        let came = timeout(PATIENCE, speech.read(&mut read)).await.expect("nothing was heard");
        let mut bytes = &read[..came.unwrap()];
        while !bytes.is_empty() {
            let (used, frame) = frames.feed(bytes).unwrap();
            bytes = &bytes[used..];
            let Some(FrameBody::Audio(window)) = frame.map(|frame| frame.body) else { continue };
            windows += 1;
            loud.push(window.iter().filter(|sample| sample.unsigned_abs() > 4_000).count());
        }
    }
    assert!(loud.iter().any(|n| *n > AUDIO_FRAME_SAMPLES / 4), "the recording's level: {loud:?}");

    let header = PcmHeader { speak: SpeakId::from_parts(1, 1), clause: 0, sample_rate: 24_000 };
    let voice = Frame::new(FrameBody::Pcm { header, samples: vec![LOUD; 2_400] });
    speech.write_all(&voice.encode().unwrap()).await.unwrap();
    // The voice is a tenth of a second long, and the paused clock runs on to its end.
    tokio::time::sleep(Duration::from_secs(1)).await;
    rig.shutdown.trigger();
    rig.effects.clear();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let says = WavClip::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let voiced = says.samples().iter().filter(|sample| **sample > 0.2).count();
    assert!((4_500..=4_900).contains(&voiced), "a tenth of a second at 48 kHz: {voiced}");
}
