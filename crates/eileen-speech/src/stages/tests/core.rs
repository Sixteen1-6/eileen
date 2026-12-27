//! The listening stages at the end of a real pipe, with the audio component's ring and the core's
//! own turns at the other. What counts here is what the core routes: every command once, in the
//! order it was spoken, whatever becomes of the process that listens.
//!
//! This is no test under `tests/it` because the stages are not public, and the process there has
//! engines that answer at once.

use std::cell::Cell;
use std::future::pending;
use std::io;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_audio::{
    AcceptError, AudioConfig, ByteRead, ByteWrite, ConnectionId, Pace, SpeechConnection,
    SpeechTransport, StreamFormat, WavClip, WavSource, component,
};
use eileen_contracts::connectors::AppCapability;
use eileen_contracts::core_io::{ActivityEvent, Effect, Input};
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{Envelope, MonoTime, SessionId, TraceCtx, TurnId, WallTime};
use eileen_contracts::intent::{Capabilities, FollowUp, Resolution, ResolveCtx};
use eileen_contracts::learn::{PhrasingFact, RouteStat, SkillMeta};
use eileen_contracts::ports::{
    Backpressure, ComponentCtx, ComponentError, EffectSource, InputSink, IntentResolver,
    ShutdownSignal,
};
use eileen_contracts::speech::{
    AUDIO_FRAME_SAMPLES, Frame, FrameBody, LanguageSupport, SpeechHelloFrame, VoiceEvent,
};
use eileen_contracts::tools::ToolSpec;
use eileen_core::{Core, CoreConfig, CorePorts};
use eileen_rt::channel::{Receiver, Sender, bounded};
use eileen_stdx::rng::CoreRng;
use tokio::io::{
    AsyncReadExt as _, AsyncWriteExt as _, DuplexStream, ReadHalf, WriteHalf, duplex, split,
};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, sleep_until, timeout};

use super::{Complete, Run};
use crate::lane::{Bell, Unfit};
use crate::listen::{Final, Heard, MintTurn, Partial, Recognizer, VoiceActivity};
use crate::pipe::{PipeError, serve};
use crate::stages::{Engines, Listening};

/// What the ports of the component return.
type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Two commands told apart by how loud they are, each with its first window and how many it has.
const FIRST: (usize, usize, i16) = (32, 32, 8_000);
const SECOND: (usize, usize, i16) = (96, 48, 16_000);

/// When window `n` has been heard, from the start of the test.
fn window(n: u32) -> Duration {
    Duration::from_millis(32) * n
}

fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

struct Loud;

impl VoiceActivity for Loud {
    fn speech_probability(&mut self, window: &[i16; AUDIO_FRAME_SAMPLES]) -> f32 {
        if window[0] == 0 { 0.0 } else { 0.9 }
    }

    fn failures(&self) -> u32 {
        0
    }

    fn reset(&mut self) {}

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

/// What the recognizer's thread does with a finished turn.
#[derive(Clone, Copy)]
enum Answer {
    /// Its words come this much later.
    After(Duration),
    /// The thread is gone, which the engines say, and then no words come.
    Gone,
}

/// The recognizer's thread. A turn's words are which command it was and how many windows of it
/// this process heard.
#[derive(Clone, Default)]
struct Thread {
    bell: Bell,
    gone: Rc<Cell<bool>>,
}

struct Lane {
    thread: Thread,
    /// What becomes of each turn: the first, and all later ones.
    answers: [Answer; 2],
    turn: usize,
    loudest: i16,
    windows: usize,
}

impl Recognizer for Lane {
    fn accept(&mut self, window: &[i16; AUDIO_FRAME_SAMPLES]) {
        self.loudest = self.loudest.max(window[0]);
        self.windows += usize::from(window[0] > 0);
    }

    fn settle(&mut self) {}

    fn partial(&mut self) -> Partial {
        let text = if self.windows > 0 { "go".to_owned() } else { String::new() };
        Partial { text, stable: false, current: true }
    }

    fn finish(&mut self) -> Final {
        let which = if self.loudest > 12_000 { "second" } else { "first" };
        let heard = Heard { text: format!("{which} {}", self.windows), confidence_pct: 90 };
        let answer = self.answers[self.turn.min(1)];
        self.turn += 1;
        self.reset();
        let (there, words) = oneshot::channel();
        match answer {
            Answer::After(wait) => {
                let bell = self.thread.bell.clone();
                eileen_rt::task::spawn("test.words", async move {
                    sleep(wait).await;
                    // The process may be gone by now.
                    let _heard = there.send(heard);
                    bell.ring();
                });
            }
            Answer::Gone => {
                self.thread.gone.set(true);
                drop(there);
                self.thread.bell.ring();
            }
        }
        Final::Awaited(words)
    }

    fn reset(&mut self) {
        self.loudest = 0;
        self.windows = 0;
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

/// The engines of one process.
struct Models {
    answers: [Answer; 2],
    thread: Thread,
}

impl Engines for Models {
    type Vad = Loud;
    type Asr = Lane;

    fn streams(&mut self, _source: u16) -> (Loud, Lane) {
        let thread = self.thread.clone();
        (Loud, Lane { thread, answers: self.answers, turn: 0, loudest: 0, windows: 0 })
    }

    fn ready(&self) -> impl Future<Output = ()> {
        self.thread.bell.rung()
    }

    fn fit(&self) -> Result<(), Unfit> {
        if self.thread.gone.get() { Err(gone()) } else { Ok(()) }
    }
}

fn gone() -> Unfit {
    Unfit::Failing { engine: "the recognizer", why: "its thread is gone".to_owned() }
}

/// Turn IDs no process gives twice.
#[derive(Clone, Default)]
struct Mint(Rc<Cell<u128>>);

impl MintTurn for Mint {
    fn mint(&mut self) -> TurnId {
        self.0.set(self.0.get() + 1);
        TurnId::from_parts(1, self.0.get())
    }
}

/// Keeps what the core asks it about: the words of each turn it goes on with.
struct Routed(Arc<Mutex<Vec<String>>>);

impl IntentResolver for Routed {
    fn rebuild(&mut self, _: &[SkillMeta], _: &[PhrasingFact]) {}

    fn resolve(&self, utterance: &str, _: &ResolveCtx) -> Resolution {
        self.0.lock().unwrap().push(utterance.to_owned());
        Resolution::Brain { depth: None, addressee_unsure: false }
    }

    fn resolve_semantic(&self, _: &str, _: &[f32], _: &ResolveCtx) -> Resolution {
        Resolution::Brain { depth: None, addressee_unsure: false }
    }

    fn follow_up(&self, _: &str, _: &ResolveCtx) -> FollowUp {
        FollowUp::None
    }

    fn introspect(
        &self,
        _: &[ToolSpec],
        _: &[AppCapability],
        _: &[RouteStat],
        _: Option<&str>,
    ) -> Capabilities {
        panic!("nobody asks what Eileen can do here")
    }
}

/// The words the core goes on with, given all it was told.
fn routed(inputs: Vec<Input>) -> Vec<String> {
    let words = Arc::new(Mutex::new(Vec::new()));
    let ports = CorePorts {
        resolver: Box::new(Routed(Arc::clone(&words))),
        cleaner: Box::new(eileen_dictation::Cleaner),
        settings: Box::new(eileen_config::Validator),
        skills: Box::new(eileen_skills::Engine),
    };
    let mut core = Core::new(CoreConfig::default(), ports, None);
    let mut rng = CoreRng::from_seed(1);
    for (at, body) in (0..).zip(inputs) {
        let now = MonoTime(at * 1_000_000);
        let ctx = TraceCtx::default();
        let input = Envelope { seq: 0, at: WallTime(0), mono: now, ctx, body };
        core.step(now, &mut rng, input, &mut Vec::new());
    }
    let words = words.lock().unwrap();
    words.clone()
}

struct Reads(ReadHalf<DuplexStream>);

impl ByteRead for Reads {
    fn read<'a>(&'a mut self, buf: &'a mut [u8]) -> Boxed<'a, io::Result<usize>> {
        Box::pin(self.0.read(buf))
    }
}

struct Writes(WriteHalf<DuplexStream>);

impl ByteWrite for Writes {
    fn write<'a>(&'a mut self, buf: &'a [u8]) -> Boxed<'a, io::Result<usize>> {
        Box::pin(self.0.write(buf))
    }
}

/// Where the component gets its connections: from the test, one for each process.
struct Line(tokio::sync::Mutex<Receiver<SpeechConnection>>);

impl SpeechTransport for Line {
    fn accept(&self, within: Duration) -> Boxed<'_, Result<SpeechConnection, AcceptError>> {
        Box::pin(async move {
            timeout(within, async { self.0.lock().await.recv().await })
                .await
                .map_err(|_| AcceptError::TimedOut { within })?
                .ok_or(AcceptError::Shutdown)
        })
    }

    fn close(&self, connection: SpeechConnection) {
        drop(connection);
    }
}

struct Inputs(Sender<Envelope<Input>>);

impl InputSink for Inputs {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        self.0.try_send(input).map_err(|_| Backpressure { capacity: self.0.capacity() })
    }
}

/// Asks nothing of the component and never stops it.
struct Quiet;

impl EffectSource for Quiet {
    fn recv(&mut self) -> Boxed<'_, Option<Envelope<Effect>>> {
        Box::pin(pending())
    }
}

impl ShutdownSignal for Quiet {
    fn wait(&self) -> Boxed<'_, ()> {
        Box::pin(pending())
    }
}

/// The audio component, hearing both commands from the moment it starts.
struct Rig {
    began: Instant,
    line: Sender<SpeechConnection>,
    audio: JoinHandle<Result<(), ComponentError>>,
    inputs: Receiver<Envelope<Input>>,
    mint: Mint,
    processes: u64,
}

impl Rig {
    fn start() -> Self {
        let mut samples = vec![0.0_f32; 400 * AUDIO_FRAME_SAMPLES];
        for (from, windows, level) in [FIRST, SECOND] {
            let from = from * AUDIO_FRAME_SAMPLES;
            samples[from..from + windows * AUDIO_FRAME_SAMPLES].fill(f32::from(level) / 32_767.0);
        }
        let format = StreamFormat { sample_rate_hz: 16_000, channels: 1 };
        let clip = WavClip::new(format, samples).unwrap();
        let microphone = WavSource::new(clip, Pace::RealTime).unwrap();
        let (line, connections) = bounded("test.connections", nz(4));
        let (inputs_tx, inputs) = bounded("test.inputs", nz(4_096));
        let config = AudioConfig {
            speech: Some(Arc::new(Line(tokio::sync::Mutex::new(connections)))),
            capture: Some(Arc::new(Mutex::new(microphone))),
            ..AudioConfig::default()
        };
        let ctx = ComponentCtx {
            inputs: Box::new(Inputs(inputs_tx)),
            effects: Box::new(Quiet),
            data_dir: PathBuf::from("data"),
            session: SessionId::from_parts(1, 1),
            shutdown: Box::new(Quiet),
        };
        let audio = eileen_rt::task::spawn("test.audio", component(&config).start(ctx));
        Self { began: Instant::now(), line, audio, inputs, mint: Mint::default(), processes: 0 }
    }

    /// One speech process, killed at `until` from the start of the test unless it ends by itself
    /// before, and then how.
    async fn process(
        &mut self,
        answers: [Answer; 2],
        until: Duration,
    ) -> Option<Result<(), PipeError>> {
        let models = Models { answers, thread: Thread::default() };
        let mut stages = Listening::new(models, Complete, self.mint.clone());
        let token = SessionToken::new("a-test-token-not-a-secret".to_owned());
        let hello = Frame::new(FrameBody::Hello(SpeechHelloFrame { token: token.clone() }));
        let (mut core, speech) = duplex(8 * 1024 * 1024);
        self.processes += 1;
        let id = ConnectionId::new(self.processes);
        let connected = async {
            // The transport reads the hello before it hands a connection on.
            let mut read = vec![0; hello.encode().unwrap().len()];
            core.read_exact(&mut read).await?;
            let (from_speech, to_speech) = split(core);
            let connection = SpeechConnection::new(
                id,
                Box::new(Reads(from_speech)),
                Box::new(Writes(to_speech)),
            );
            self.line.send(connection).await.map_err(|_| io::ErrorKind::BrokenPipe)?;
            pending::<io::Result<()>>().await
        };
        let served = async {
            let (from_core, to_core) = split(speech);
            serve(from_core, to_core, &token, &mut stages).await
        };
        tokio::select! {
            ended = served => Some(ended),
            lost = connected => panic!("the core's end: {lost:?}"),
            () = sleep_until(self.began + until) => None,
        }
    }

    /// The words the core went on with, once every process is gone.
    async fn routed(mut self) -> Vec<String> {
        sleep(Duration::from_secs(1)).await;
        self.audio.abort();
        routed(std::iter::from_fn(|| self.inputs.try_recv().ok()).map(|input| input.body).collect())
    }
}

const SOON: Answer = Answer::After(Duration::from_millis(64));

/// Both commands whole, and each once.
const BOTH: [&str; 2] = ["first 32", "second 48"];

#[tokio::test(start_paused = true)]
async fn the_core_routes_a_turn_whose_words_come_after_the_next_has_started() {
    // From just before the second command to long after it.
    for late in [0, 700, 1_000, 1_500, 5_000] {
        let mut rig = Rig::start();
        let answers = [Answer::After(Duration::from_millis(late)), SOON];
        assert_eq!(rig.process(answers, window(400)).await, None);
        assert_eq!(rig.routed().await, BOTH, "words {late} ms after the end");
    }
}

#[tokio::test(start_paused = true)]
async fn a_process_that_dies_leaves_the_next_every_turn_the_core_has_no_end_of() {
    // The first command is over at window 71; the second goes from 97 to 144, and is over at 151.
    // A Ping comes every 31 windows. So the words of the first come before the second starts,
    // within it, after its end, or never, and the process dies at moments all through this.
    let never = 10_000;
    for late in [10, 40, 85, never] {
        for dies in (72..160).step_by(8) {
            let mut rig = Rig::start();
            let answers = [Answer::After(window(late)), Answer::After(window(4))];
            assert_eq!(rig.process(answers, window(dies)).await, None);
            assert_eq!(rig.process([SOON; 2], window(400)).await, None);
            assert_eq!(rig.routed().await, BOTH, "words {late} windows late, death at {dies}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_recognizer_that_is_gone_ends_no_turn_and_the_next_process_hears_it_again() {
    let mut rig = Rig::start();
    let ended = rig.process([Answer::Gone; 2], window(400)).await;
    let Unfit::Failing { engine, why } = gone() else { panic!("not a failure") };
    assert_eq!(ended, Some(Err(PipeError::Failing { engine, why })));
    assert_eq!(rig.process([SOON; 2], window(400)).await, None);
    assert_eq!(rig.routed().await, BOTH);
}

/// What the core hears: the events the stages sent, with the microphone taken by another app before
/// the one at `taken` and given back before the one at `given`.
fn with_a_call(sent: &[(u64, VoiceEvent)], taken: usize, given: usize) -> Vec<Input> {
    let voice = |sent: &[(u64, VoiceEvent)]| {
        sent.iter().map(|(_, event)| Input::Voice(event.clone())).collect::<Vec<_>>()
    };
    let mut inputs = voice(&sent[..taken]);
    inputs.push(Input::Activity(ActivityEvent::MicInUseElsewhere(true)));
    inputs.extend(voice(&sent[taken..given]));
    inputs.push(Input::Activity(ActivityEvent::MicInUseElsewhere(false)));
    inputs.extend(voice(&sent[given..]));
    inputs
}

#[test]
fn speech_held_behind_a_late_end_through_a_call_goes_to_nobody() {
    // The first command ends at frame 15 and its words are late. A call takes the microphone, the
    // second is said during it, the call ends, and only then do the first one's words come.
    let mut run = Run::new();
    let there = run.next_words_late();
    run.hear(0, 8, true);
    run.hear(0, 10, false);
    let call = run.sent.len();
    run.hear(0, 10, true);
    run.hear(0, 10, false);
    let after = run.sent.len();
    there.send(Heard { text: "first".to_owned(), confidence_pct: 90 }).unwrap();
    run.pump();
    // The second command's start leaves long after its frame, so it is marked heard late, and the
    // core keeps call speech it hears late private. The first is lost to the call as well, since
    // it was still open for the core when the call began, and so is a command said after the
    // call whose start waits behind a late end (the next test; docs/wp/WP4-voice.md, open
    // questions). The core also judges a call by frame (decision D107), but these inputs carry
    // no stamps of the call.
    assert_eq!(routed(with_a_call(&run.sent, call, after)), Vec::<String>::new());
}

#[test]
fn a_command_held_behind_a_late_end_after_a_call_goes_to_nobody_as_well() {
    // Today's cost of the stopgap above, pinned until the late mark goes. The core judges a call
    // by frame number now (decision D107), but the mark stays until the grab notice's latency is
    // measured on each OS (docs/wp/WP1-core.md, `wp1/call-by-frame`). The
    // first command's words are late, an app takes the microphone and gives it back, and the
    // second is said after the call is over. Its start waits behind the first one's end, so it is
    // marked heard late. The core drops the first as call speech, still thinks late speech may
    // be from the call, and drops the second too. So it goes for every later turn held behind a
    // late end, until a turn the core did not mark as call speech ends (docs/wp/WP4-voice.md,
    // open questions). Privacy first: a missed command is the smaller harm.
    let mut run = Run::new();
    let there = run.next_words_late();
    run.hear(0, 8, true);
    run.hear(0, 10, false);
    let call = run.sent.len();
    run.hear(0, 8, true);
    run.hear(0, 10, false);
    there.send(Heard { text: "first".to_owned(), confidence_pct: 90 }).unwrap();
    run.pump();
    assert_eq!(routed(with_a_call(&run.sent, call, call)), Vec::<String>::new());
}
