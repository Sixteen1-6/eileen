//! The transport over in-memory connections and stand-in processes, on paused time; `os` runs
//! it on the OS's own pipe and processes.

use std::future::Future;
use std::io;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{Effect, Input};
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{Envelope, MonoTime, SessionId, TraceCtx, WallTime};
use eileen_contracts::ports::{Component as _, ComponentCtx, ComponentError};
use eileen_contracts::speech::{Frame, FrameBody, SpeechHelloFrame};
use eileen_rt::channel::{self, Receiver, Sender};
use eileen_supervisor::SupervisorError;
use eileen_supervisor::ipc::{IpcError, JobKey, PeerFacts};
use eileen_trace::{EventRecord, Redactor, test_support::capture};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, advance, sleep, timeout};

use super::door::{Refused, speech_caller};
use super::{Connections, Launch, Limits, Process, Setup, new, ready};
use crate::driver::Shutdown;
use crate::pipes::fakes::{Door, Inputs, Queue};
use crate::pipes::{Image, Incoming, Listener, Stream};
use crate::sessions::{OsRandom, RandomFailed, TOKEN_BYTES, TokenSource};

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod os;
mod starting;

const SPEECH: &str = r"C:\eileen\eileen-speech.exe";

/// Longer than every bound of the transport; on paused time a wait that fails costs nothing.
const PATIENCE: Duration = Duration::from_secs(120);

/// Long enough for everything already sent to be handled, and shorter than every bound.
const SETTLE: Duration = Duration::from_millis(10);

const fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

/// What the test sees of one stand-in process, and how it makes it end.
#[derive(Clone)]
struct Standing {
    token: SessionToken,
    /// Its exit code, once it has ended.
    end: watch::Sender<Option<i32>>,
    /// Whether it was killed.
    killed: watch::Sender<bool>,
    /// Whether whoever ran it has let go of it.
    dropped: watch::Sender<bool>,
    /// Whether a kill ends it.
    obeys: bool,
}

struct StandIn(Standing);

impl Process for StandIn {
    fn kill(&mut self) -> io::Result<()> {
        self.0.killed.send_replace(true);
        if self.0.obeys {
            self.0.end.send_replace(Some(1));
        }
        Ok(())
    }

    fn wait(&mut self) -> Pin<Box<dyn Future<Output = io::Result<Option<i32>>> + Send + '_>> {
        let mut end = self.0.end.subscribe();
        Box::pin(async move {
            let code = end.wait_for(Option::is_some).await.map(|code| *code);
            Ok(code.unwrap_or_default())
        })
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        self.0.dropped.send_replace(true);
        self.0.killed.send_if_modified(|killed| {
            !std::mem::replace(killed, self.0.end.borrow().is_none() || *killed)
        });
    }
}

/// Starts stand-ins, or refuses to.
#[derive(Default)]
struct Stand {
    all: Mutex<Vec<Standing>>,
    refuses: bool,
    /// Whether its processes go on after a kill.
    stubborn: bool,
}

impl Launch for Stand {
    fn launch(&self, token: &SessionToken) -> Result<Box<dyn Process>, SupervisorError> {
        if self.refuses {
            let source = io::Error::from(io::ErrorKind::NotFound);
            return Err(SupervisorError::Spawn { program: "eileen-speech".to_owned(), source });
        }
        let standing = Standing {
            token: token.clone(),
            end: watch::Sender::new(None),
            killed: watch::Sender::new(false),
            dropped: watch::Sender::new(false),
            obeys: !self.stubborn,
        };
        self.all.lock().unwrap().push(standing.clone());
        Ok(Box::new(StandIn(standing)))
    }
}

/// A running transport, with the ends the rest of Eileen would hold.
struct Rig {
    stand: Arc<Stand>,
    connections: Connections,
    door: Sender<Result<Incoming, IpcError>>,
    inputs: Receiver<Envelope<Input>>,
    effects: Sender<Envelope<Effect>>,
    shutdown: Shutdown,
    task: JoinHandle<Result<(), ComponentError>>,
}

struct Options {
    stand: Stand,
    /// How many inputs the core has room for.
    inputs: usize,
    random: Arc<dyn TokenSource>,
    redactor: Arc<Redactor>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            stand: Stand::default(),
            inputs: 64,
            random: Arc::new(OsRandom),
            redactor: Arc::new(Redactor::new()),
        }
    }
}

fn rig(options: Options) -> Rig {
    let (door, from_door) = channel::bounded("test.speech", nz(64));
    let stand = Arc::new(options.stand);
    let setup = Setup {
        image: Image::new(SPEECH.to_owned()),
        launch: Arc::<Stand>::clone(&stand),
        random: options.random,
        redactor: options.redactor,
        limits: Limits::default(),
    };
    run(Box::new(Door(from_door)), setup, options.inputs, stand, door)
}

/// Runs the component over `pipe`; `stand` and `door` are the test's ends of stand-ins for the
/// OS, when it uses them.
fn run(
    pipe: Box<dyn Listener>,
    setup: Setup,
    inputs: usize,
    stand: Arc<Stand>,
    door: Sender<Result<Incoming, IpcError>>,
) -> Rig {
    let (to_core, inputs) = channel::bounded("test.inputs", nz(inputs));
    let (effects, queue) = channel::bounded("test.effects", nz(64));
    let shutdown = Shutdown::new();
    let (sidecars, connections) = new(pipe, setup);
    let ctx = ComponentCtx {
        inputs: Box::new(Inputs(to_core)),
        effects: Box::new(Queue(queue)),
        data_dir: PathBuf::from("data"),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(shutdown.clone()),
    };
    let task = eileen_rt::task::spawn("test.sidecars", Box::new(sidecars).start(ctx));
    Rig { stand, connections, door, inputs, effects, shutdown, task }
}

/// What the OS says of the speech process Eileen started.
fn own() -> PeerFacts {
    let jobs = vec![JobKey::Sidecar(SidecarId::Speech)];
    PeerFacts { image: Some(SPEECH.to_owned()), jobs, in_any_job: true }
}

fn hello(token: &SessionToken) -> Vec<u8> {
    Frame::new(FrameBody::Hello(SpeechHelloFrame { token: token.clone() })).encode().unwrap()
}

impl Rig {
    async fn tell(&self, cmd: SidecarCmd) {
        self.effect(Effect::Sidecar(SidecarId::Speech, cmd)).await;
    }

    async fn effect(&self, body: Effect) {
        self.send(body).await;
        sleep(SETTLE).await;
    }

    async fn send(&self, body: Effect) {
        let effect =
            Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body };
        self.effects.send(effect).await.unwrap();
    }

    /// Starts a process, and returns what the test sees of it.
    async fn started(&self, cmd: SidecarCmd) -> Standing {
        let before = self.count();
        self.tell(cmd).await;
        assert_eq!(self.count(), before + 1, "one process was started");
        self.stand.all.lock().unwrap().last().unwrap().clone()
    }

    /// Fills a core's queue that holds one input, with a process that comes and goes.
    async fn fill(&self) {
        self.started(SidecarCmd::Start).await.end.send_replace(Some(1));
        sleep(SETTLE).await;
    }

    /// How many processes were ever started.
    fn count(&self) -> usize {
        self.stand.all.lock().unwrap().len()
    }

    /// Connects a process with these `facts`, which sends `bytes` at once.
    async fn connect(&self, facts: PeerFacts, bytes: &[u8]) -> DuplexStream {
        let ours = self.call(Box::new(move || Ok(facts)), bytes).await;
        // Paused time does not move while a check of a caller's facts still runs.
        sleep(SETTLE).await;
        ours
    }

    /// Connects the speech process with `token`, its check held for as long as `gate` is.
    async fn held(&self, gate: &Gate, token: &SessionToken) -> DuplexStream {
        let waits = Arc::clone(&gate.waits);
        let facts = Box::new(move || {
            let _until_it_is_dropped = waits.lock().unwrap().recv();
            Ok(own())
        });
        let ours = self.call(facts, &hello(token)).await;
        busy().await;
        ours
    }

    async fn call(&self, facts: Facts, bytes: &[u8]) -> DuplexStream {
        let (mut ours, theirs) = tokio::io::duplex(64 * 1024);
        ours.write_all(bytes).await.unwrap();
        self.door.send(Ok(Incoming { stream: Box::new(theirs), facts })).await.unwrap();
        ours
    }

    /// The next connection the audio side is given.
    async fn taken(&self) -> Box<dyn Stream> {
        let next = timeout(PATIENCE, self.connections.next());
        next.await.expect("no connection came").expect("the transport has ended")
    }

    /// Whether no connection waits for the audio side.
    async fn nothing_to_take(&self) -> bool {
        timeout(SETTLE, self.connections.next()).await.is_err()
    }

    /// The next thing the core hears.
    async fn heard(&mut self) -> Heard {
        let input = timeout(PATIENCE, self.inputs.recv()).await.expect("the core heard nothing");
        let input = input.unwrap();
        assert_eq!((input.seq, input.at, input.mono), (0, WallTime(0), MonoTime(0)));
        let Input::Sidecar(SidecarId::Speech, event) = input.body else {
            panic!("not about the speech process: {:?}", input.body)
        };
        match event {
            SidecarEvent::Ready { .. } => Heard::Ready,
            SidecarEvent::Exited { code } => Heard::Exited(code),
            SidecarEvent::Heartbeat | SidecarEvent::Event(_) => panic!("not its life: {event:?}"),
        }
    }

    /// Whether the core hears nothing more.
    async fn core_is_idle(&mut self) -> bool {
        timeout(SETTLE, self.inputs.recv()).await.is_err()
    }

    async fn stop(self) {
        self.shutdown.trigger();
        timeout(PATIENCE, self.task).await.expect("it stops").unwrap().unwrap();
    }
}

type Facts = Box<dyn FnOnce() -> Result<PeerFacts, IpcError> + Send>;

/// Holds every check it was given until it is dropped.
struct Gate {
    _held: SyncSender<()>,
    waits: Arc<Mutex<mpsc::Receiver<()>>>,
}

impl Gate {
    fn new() -> Self {
        let (held, waits) = mpsc::sync_channel(1);
        Self { _held: held, waits: Arc::new(Mutex::new(waits)) }
    }

    /// Lets the checks end, and waits until what follows from them has been done.
    async fn open(self) {
        drop(self);
        sleep(SETTLE).await;
    }
}

/// Lets every task run as far as it can while a check is held, when paused time stands still.
async fn busy() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

/// Whether the transport has closed this connection by now, with no wait.
async fn closed_by_now(stream: &mut DuplexStream) -> bool {
    busy().await;
    tokio::select! {
        biased;
        read = async { stream.read(&mut [0; 1]).await } => matches!(read, Ok(0) | Err(_)),
        () = std::future::ready(()) => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Ready,
    Exited(Option<i32>),
}

/// Whether the transport has closed this connection.
async fn is_closed(stream: &mut DuplexStream) -> bool {
    matches!(timeout(SETTLE, stream.read(&mut [0; 1])).await, Ok(Ok(0) | Err(_)))
}

#[tokio::test(start_paused = true)]
async fn a_process_is_ready_once_the_audio_side_takes_its_first_connection() {
    let mut rig = rig(Options::default());
    let process = rig.started(SidecarCmd::Start).await;
    let mut speech = rig.connect(own(), &hello(&process.token)).await;
    assert!(rig.core_is_idle().await, "not before the audio side has it");
    let mut taken = rig.taken().await;
    assert_eq!(rig.heard().await, Heard::Ready);
    speech.write_all(b"after").await.unwrap();
    let mut after = [0; 5];
    taken.read_exact(&mut after).await.unwrap();
    assert_eq!(&after, b"after");

    let _second = rig.connect(own(), &hello(&process.token)).await;
    let _taken = rig.taken().await;
    assert!(rig.core_is_idle().await, "only its first connection makes it ready");
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn bytes_sent_with_the_hello_are_left_for_the_audio_side() {
    let rig = rig(Options::default());
    let process = rig.started(SidecarCmd::Start).await;
    let pong = Frame::new(FrameBody::Pong).encode().unwrap();
    let both = [hello(&process.token), pong.clone()].concat();
    let _speech = rig.connect(own(), &both).await;
    let mut taken = rig.taken().await;
    let mut rest = vec![0; pong.len()];
    taken.read_exact(&mut rest).await.unwrap();
    assert_eq!(rest, pong);
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn only_the_process_eileen_started_with_its_own_token_is_taken() {
    let mut rig = rig(Options::default());
    let process = rig.started(SidecarCmd::Start).await;
    let right = hello(&process.token);
    let wrong = hello(&SessionToken::new("0".repeat(64)));
    let pong = Frame::new(FrameBody::Pong).encode().unwrap();
    let outside = PeerFacts { jobs: Vec::new(), in_any_job: false, ..own() };
    let other = PeerFacts { image: Some(r"C:\else\eileen-speech.exe".to_owned()), ..own() };
    for (what, facts, bytes) in [
        ("a wrong token", own(), &wrong),
        ("a first frame that is no hello", own(), &pong),
        ("a process Eileen did not start", outside, &right),
        ("another program", other, &right),
    ] {
        let mut caller = rig.connect(facts, bytes).await;
        assert!(is_closed(&mut caller).await, "{what} is closed");
        assert!(rig.nothing_to_take().await, "{what} never reaches the audio side");
    }
    assert!(rig.core_is_idle().await, "and the core hears of none");
    let _speech = rig.connect(own(), &right).await;
    let _taken = rig.taken().await;
    assert_eq!(rig.heard().await, Heard::Ready, "the real one still gets in");
    rig.stop().await;
}

#[test]
fn a_caller_needs_the_speech_process_s_image_and_job() {
    let image = Image::new(SPEECH.to_owned());
    assert!(speech_caller(&own(), &image).is_ok());
    let with = |image: Option<&str>, jobs: &[JobKey]| PeerFacts {
        image: image.map(str::to_owned),
        jobs: jobs.to_vec(),
        in_any_job: !jobs.is_empty(),
    };
    let (speech, hud) = (JobKey::Sidecar(SidecarId::Speech), JobKey::Sidecar(SidecarId::Hud));
    for (facts, image_is_wrong) in [
        (with(None, &[speech]), true),
        (with(Some(r"C:\eileen\eileen.exe"), &[speech]), true),
        (with(Some(SPEECH), &[]), false),
        (with(Some(SPEECH), &[hud]), false),
    ] {
        match speech_caller(&facts, &image) {
            Err(Refused::Image) => assert!(image_is_wrong, "{facts:?}"),
            Err(Refused::Job) => assert!(!image_is_wrong, "{facts:?}"),
            other => panic!("{facts:?}: {other:?}"),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_caller_that_says_nothing_is_closed_after_five_seconds() {
    let rig = rig(Options::default());
    let _process = rig.started(SidecarCmd::Start).await;
    let mut caller = rig.connect(own(), &[]).await;
    sleep(Duration::from_millis(4_900)).await;
    assert!(!is_closed(&mut caller).await);
    sleep(Duration::from_millis(200)).await;
    assert!(is_closed(&mut caller).await);
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn one_that_never_connects_is_killed_and_replaced_when_the_core_says_so() {
    let mut rig = rig(Options::default());
    let stuck = rig.started(SidecarCmd::Start).await;
    sleep(PATIENCE).await;
    assert!(rig.core_is_idle().await, "it is never ready");
    assert_eq!(rig.count(), 1, "and nothing replaces it unasked");

    rig.tell(SidecarCmd::HangDumpThenKill).await;
    assert!(*stuck.killed.borrow());
    assert_eq!(rig.heard().await, Heard::Exited(Some(1)));
    assert_eq!(rig.count(), 1, "a kill starts nothing");

    let next = rig.started(SidecarCmd::Restart).await;
    assert_ne!(stuck.token.expose(), next.token.expose(), "each has a token of its own");
    let mut late = rig.connect(own(), &hello(&stuck.token)).await;
    assert!(is_closed(&mut late).await, "the old one's opens nothing");
    let _speech = rig.connect(own(), &hello(&next.token)).await;
    let _taken = rig.taken().await;
    assert_eq!(rig.heard().await, Heard::Ready);
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_process_being_killed_cannot_connect_any_more() {
    let stand = Stand { stubborn: true, ..Stand::default() };
    let mut rig = rig(Options { stand, ..Options::default() });
    let process = rig.started(SidecarCmd::Start).await;
    let mut waiting = rig.connect(own(), &hello(&process.token)).await;
    rig.tell(SidecarCmd::HangDumpThenKill).await;
    assert!(is_closed(&mut waiting).await, "the connection nobody had taken is closed");
    let mut late = rig.connect(own(), &hello(&process.token)).await;
    assert!(is_closed(&mut late).await);
    assert!(rig.nothing_to_take().await);
    assert!(rig.core_is_idle().await, "it is still there, and not ready");
    process.end.send_replace(Some(7));
    assert_eq!(rig.heard().await, Heard::Exited(Some(7)));
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn an_exit_is_reported_and_its_waiting_connection_dropped() {
    let mut rig = rig(Options::default());
    let process = rig.started(SidecarCmd::Start).await;
    let mut speech = rig.connect(own(), &hello(&process.token)).await;
    process.end.send_replace(Some(3));
    assert_eq!(rig.heard().await, Heard::Exited(Some(3)));
    assert!(is_closed(&mut speech).await);
    assert!(rig.nothing_to_take().await, "a dead process's connection is no use to anyone");
    assert!(rig.core_is_idle().await);
    assert_eq!(rig.count(), 1, "and only the core starts another");
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_connection_handed_back_is_closed_and_starts_nothing() {
    let mut rig = rig(Options::default());
    let process = rig.started(SidecarCmd::Start).await;
    let mut speech = rig.connect(own(), &hello(&process.token)).await;
    drop(rig.taken().await);
    assert!(is_closed(&mut speech).await);
    assert_eq!(rig.heard().await, Heard::Ready);
    assert!(rig.core_is_idle().await);
    assert_eq!((rig.count(), *process.killed.borrow()), (1, false));
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_process_that_cannot_start_is_reported_as_gone() {
    let stand = Stand { refuses: true, ..Stand::default() };
    let mut rig = rig(Options { stand, ..Options::default() });
    for cmd in [SidecarCmd::Start, SidecarCmd::Restart] {
        rig.tell(cmd).await;
        assert_eq!(rig.heard().await, Heard::Exited(None));
    }
    rig.stop().await;
}

/// A random generator that gives nothing.
struct NoRandom;

impl TokenSource for NoRandom {
    fn fill(&self, _bytes: &mut [u8; TOKEN_BYTES]) -> Result<(), RandomFailed> {
        Err(RandomFailed)
    }
}

#[tokio::test(start_paused = true)]
async fn without_a_token_no_process_is_started() {
    let mut rig = rig(Options { random: Arc::new(NoRandom), ..Options::default() });
    rig.tell(SidecarCmd::Start).await;
    assert_eq!(rig.heard().await, Heard::Exited(None));
    assert_eq!(rig.count(), 0);
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn the_end_of_a_replaced_process_is_not_taken_for_its_successor_s() {
    let stand = Stand { stubborn: true, ..Stand::default() };
    let mut rig = rig(Options { stand, ..Options::default() });
    let old = rig.started(SidecarCmd::Start).await;
    let new = rig.started(SidecarCmd::Restart).await;
    assert!(*old.killed.borrow(), "there is never a second one on purpose");
    let _speech = rig.connect(own(), &hello(&new.token)).await;
    old.end.send_replace(Some(9));
    assert!(rig.core_is_idle().await, "the old one's end is old news");
    let _taken = rig.taken().await;
    assert_eq!(rig.heard().await, Heard::Ready, "and took nothing of the new one's with it");
    new.end.send_replace(Some(0));
    assert_eq!(rig.heard().await, Heard::Exited(Some(0)));
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn what_a_full_queue_refuses_reaches_the_core_later_and_in_order() {
    let mut rig = rig(Options { inputs: 1, ..Options::default() });
    rig.fill().await;
    let process = rig.started(SidecarCmd::Restart).await;
    let _speech = rig.connect(own(), &hello(&process.token)).await;
    let _taken = rig.taken().await;
    process.end.send_replace(Some(4));
    sleep(Duration::from_secs(1)).await;
    assert_eq!(rig.heard().await, Heard::Exited(Some(1)), "what filled it");
    assert_eq!(rig.heard().await, Heard::Ready);
    assert_eq!(rig.heard().await, Heard::Exited(Some(4)));
    assert!(rig.core_is_idle().await);
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn what_the_core_is_still_owed_about_a_process_is_dropped_with_its_replacement() {
    let mut rig = rig(Options { inputs: 1, ..Options::default() });
    rig.fill().await;
    let old = rig.started(SidecarCmd::Restart).await;
    let _speech = rig.connect(own(), &hello(&old.token)).await;
    let _taken = rig.taken().await;
    old.end.send_replace(Some(4));
    sleep(SETTLE).await;
    // The core gave up waiting for that end, and would take it for this one's.
    let new = rig.started(SidecarCmd::Restart).await;
    assert_eq!(rig.heard().await, Heard::Exited(Some(1)), "what filled it");
    // Longer than the wait before a full queue is tried again.
    sleep(Duration::from_secs(1)).await;
    assert!(rig.core_is_idle().await, "nothing of the old one");
    let _speech = rig.connect(own(), &hello(&new.token)).await;
    let _taken = rig.taken().await;
    assert_eq!(rig.heard().await, Heard::Ready);
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_process_replaced_while_it_is_checked_is_not_taken() {
    let rig = rig(Options::default());
    let old = rig.started(SidecarCmd::Start).await;
    let gate = Gate::new();
    let mut speech = rig.held(&gate, &old.token).await;
    rig.send(Effect::Sidecar(SidecarId::Speech, SidecarCmd::Restart)).await;
    busy().await;
    assert_eq!(rig.count(), 2);
    gate.open().await;
    assert!(is_closed(&mut speech).await);
    assert!(rig.nothing_to_take().await);
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_check_that_takes_too_long_refuses_its_caller() {
    let rig = rig(Options::default());
    let process = rig.started(SidecarCmd::Start).await;
    let gate = Gate::new();
    let mut speech = rig.held(&gate, &process.token).await;
    advance(Duration::from_millis(4_900)).await;
    assert!(!closed_by_now(&mut speech).await);
    advance(Duration::from_millis(200)).await;
    assert!(closed_by_now(&mut speech).await);
    gate.open().await;
    assert!(rig.nothing_to_take().await, "and an answer after that changes nothing");
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn no_more_callers_are_checked_at_once_than_the_limit() {
    let rig = rig(Options::default());
    let process = rig.started(SidecarCmd::Start).await;
    let gate = Gate::new();
    let mut held = Vec::new();
    for _ in 0..Limits::default().checks {
        held.push(rig.held(&gate, &process.token).await);
    }
    let mut more = rig.held(&gate, &process.token).await;
    assert!(closed_by_now(&mut more).await);
    for caller in &mut held {
        assert!(!closed_by_now(caller).await);
    }
    gate.open().await;
    let _taken = rig.taken().await;
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn one_whose_token_passed_is_never_closed_to_make_room_for_the_silent() {
    let rig = rig(Options::default());
    let process = rig.started(SidecarCmd::Start).await;
    let gate = Gate::new();
    let mut speech = rig.held(&gate, &process.token).await;
    let mut silent = Vec::new();
    for _ in 0..=Limits::default().silent {
        silent.push(rig.call(Box::new(|| Ok(own())), &[]).await);
        busy().await;
    }
    assert!(closed_by_now(silent.first_mut().unwrap()).await, "the longest silent made room");
    assert!(!closed_by_now(&mut speech).await);
    gate.open().await;
    let _taken = rig.taken().await;
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn the_newest_connection_is_the_one_the_audio_side_gets() {
    let rig = rig(Options::default());
    let process = rig.started(SidecarCmd::Start).await;
    let mut first = rig.connect(own(), &hello(&process.token)).await;
    let mut second = rig.connect(own(), &hello(&process.token)).await;
    assert!(is_closed(&mut first).await);
    second.write_all(b"second").await.unwrap();
    let mut heard = [0; 6];
    rig.taken().await.read_exact(&mut heard).await.unwrap();
    assert_eq!(&heard, b"second");
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_connection_nobody_took_goes_with_its_replaced_process() {
    let stand = Stand { stubborn: true, ..Stand::default() };
    let rig = rig(Options { stand, ..Options::default() });
    let old = rig.started(SidecarCmd::Start).await;
    let mut speech = rig.connect(own(), &hello(&old.token)).await;
    let _new = rig.started(SidecarCmd::Restart).await;
    assert!(is_closed(&mut speech).await);
    assert!(rig.nothing_to_take().await);
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_component_that_never_runs_ends_the_audio_side_s_wait() {
    let (_door, from_door) = channel::bounded("test.speech", nz(1));
    let setup = Setup {
        image: Image::new(SPEECH.to_owned()),
        launch: Arc::new(Stand::default()),
        random: Arc::new(OsRandom),
        redactor: Arc::new(Redactor::new()),
        limits: Limits::default(),
    };
    let (sidecars, connections) = new(Box::new(Door(from_door)), setup);
    drop(sidecars);
    assert!(timeout(PATIENCE, connections.next()).await.expect("it is told").is_none());
}

#[tokio::test(start_paused = true)]
async fn waiting_for_a_connection_and_giving_up_takes_none() {
    let rig = rig(Options::default());
    let process = rig.started(SidecarCmd::Start).await;
    for _ in 0..3 {
        assert!(rig.nothing_to_take().await);
    }
    let _speech = rig.connect(own(), &hello(&process.token)).await;
    let _taken = rig.taken().await;
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn at_the_end_the_process_may_leave_by_itself_and_is_killed_if_it_does_not() {
    for leaves in [true, false] {
        let rig = rig(Options::default());
        let process = rig.started(SidecarCmd::Start).await;
        let mut waiting = rig.connect(own(), &hello(&process.token)).await;
        let connections = rig.connections.clone();
        let since = Instant::now();
        rig.shutdown.trigger();
        sleep(Duration::from_secs(1)).await;
        assert!(connections.next().await.is_none(), "there are no more connections");
        assert!(is_closed(&mut waiting).await);
        if leaves {
            process.end.send_replace(Some(0));
        }
        timeout(PATIENCE, rig.task).await.expect("it stops").unwrap().unwrap();
        assert_eq!(*process.killed.borrow(), !leaves);
        assert!(since.elapsed() < Duration::from_secs(3), "{:?}", since.elapsed());
    }
}

#[tokio::test(start_paused = true)]
async fn a_process_no_kill_ends_holds_nobody_up_at_the_end() {
    let stand = Stand { stubborn: true, ..Stand::default() };
    let rig = rig(Options { stand, ..Options::default() });
    let old = rig.started(SidecarCmd::Start).await;
    let new = rig.started(SidecarCmd::Restart).await;
    let since = Instant::now();
    rig.stop().await;
    assert!(since.elapsed() < Duration::from_secs(5), "the driver gives 5 s");
    assert!(*old.killed.borrow() && *new.killed.borrow());
    assert!(*old.dropped.borrow() && *new.dropped.borrow(), "and no task still holds one");
}

#[tokio::test(start_paused = true)]
async fn a_component_that_is_dropped_ends_the_process_and_the_audio_side_s_wait() {
    let rig = rig(Options::default());
    let process = rig.started(SidecarCmd::Start).await;
    rig.task.abort();
    let next = timeout(PATIENCE, rig.connections.next()).await;
    assert!(next.expect("it is told").is_none());
    sleep(SETTLE).await;
    assert!(*process.killed.borrow());
}

#[test]
fn a_caller_refused_again_and_again_fills_no_log() {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.enable_all().start_paused(true).build().unwrap();
    let ((), log) = capture(|| {
        runtime.block_on(async {
            let rig = rig(Options::default());
            let _process = rig.started(SidecarCmd::Start).await;
            let wrong = hello(&SessionToken::new("0".repeat(64)));
            for _ in 0..20 {
                let mut caller = rig.connect(own(), &wrong).await;
                assert!(is_closed(&mut caller).await);
            }
            rig.stop().await;
        });
    });
    let refused = |event: &&EventRecord| format!("{event:?}").contains("was refused");
    assert_eq!(log.events.iter().filter(refused).count(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_command_for_another_sidecar_starts_nothing() {
    let rig = rig(Options::default());
    rig.effect(Effect::Sidecar(SidecarId::Hud, SidecarCmd::Start)).await;
    assert_eq!(rig.count(), 0);
    rig.stop().await;
}

#[test]
fn the_manifest_is_the_speech_process_s_with_no_tools() {
    let Some(Input::Sidecar(SidecarId::Speech, SidecarEvent::Ready { manifest })) = ready() else {
        panic!("no manifest");
    };
    assert_eq!((manifest.id.as_str(), manifest.tools.len()), ("pc.speech", 0));
}
