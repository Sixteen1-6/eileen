//! The dispatcher's server on paused tokio time, over in-memory streams: the session registry
//! is real, and the test plays the shims, the facts of their processes and the core's ends.

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::core_io::{
    Caller, Content, Effect, EffectFamily, Input, Rung, ShimRole, ToolCallRequest, ToolResult,
};
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{
    CallId, ConnectorId, Envelope, JobId, MonoTime, SessionId, ToolName, TraceCtx, TurnId,
    Untrusted, WallTime, WorkerSessionId,
};
use eileen_contracts::jobs::{CallOrigin, Route, Toolset, TurnAuthority};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError};
use eileen_contracts::tools::{
    CallLine, CallMeta, DISPATCH_VERSION, DispatcherLine, ResultBudget, ResultLine, ShimHello,
    ShimLine, ToolSpec,
};
use eileen_mcp::dispatch::{encode, parse};
use eileen_platform::{FakePathProbe, FinalPath};
use eileen_rt::channel::{self, Receiver, Sender};
use eileen_stdx::clock::ManualClock;
use eileen_supervisor::ipc::{IpcError, JobKey, PeerFacts};
use serde_json::json;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, DuplexStream};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

use super::ended::Ended;
use super::{Dispatcher, Limits, NAME, Origins, Pipes, Setup};
use crate::dispatch::Refusal;
use crate::door;
use crate::driver::Shutdown;
use crate::paths::place::Grounds;
use crate::paths::repository::OsFiles;
use crate::pipes::fakes::{Door, Inputs, Queue};
use crate::pipes::refusals::{Refusals, TELL_AGAIN};
use crate::pipes::{Image, Incoming};
use crate::sessions::{OsRandom, Sessions, TokenSource};

const SHIM: &str = r"C:\eileen\eileen-shim.exe";

/// Longer than every bound of the server; on paused time a wait that fails costs nothing.
const PATIENCE: Duration = Duration::from_secs(120);

/// Long enough for everything already sent to be handled, and shorter than every bound.
const SETTLE: Duration = Duration::from_millis(10);

const fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

fn ws(n: u128) -> WorkerSessionId {
    WorkerSessionId::from_parts(1_790_000_000_000, n)
}

/// The tools of the test's catalogue, with the toolset each belongs to.
const CATALOGUE: [(&str, Toolset); 9] = [
    ("jobs_dispatch", Toolset::Brain),
    ("jobs_status", Toolset::Brain),
    ("ask_user", Toolset::Brain),
    ("desktop_volume", Toolset::Act),
    ("report", Toolset::Worker),
    ("learn_skill_list", Toolset::Learn),
    ("session_say", Toolset::Session),
    ("mesh_list", Toolset::Mesh),
    ("dev_codemap", Toolset::Dev),
];

fn tool((name, toolset): (&str, Toolset)) -> ToolSpec {
    ToolSpec {
        name: ToolName::new(name).unwrap(),
        connector: ConnectorId::new("eileen").unwrap(),
        toolset,
        description: format!("{name}, for a test"),
        ops: Vec::new(),
        selector: None,
        timeout_ms: 1_000,
        budget: ResultBudget::MAX,
        input_schema: json!({"type": "object"}),
        schema_hash: String::new(),
        rung: Rung::AppApi,
    }
}

/// What every session is doing, as the test last set it.
#[derive(Default)]
struct Doing(Mutex<Vec<(WorkerSessionId, CallOrigin)>>);

impl Doing {
    fn set(&self, session: WorkerSessionId, origin: CallOrigin) {
        self.0.lock().unwrap().push((session, origin));
    }

    /// `session` has nothing to do any more.
    fn idle(&self, session: WorkerSessionId) {
        self.0.lock().unwrap().retain(|(of, _)| *of != session);
    }
}

/// The id of a call that belongs to a turn already ended, in every session.
const LATE: &str = "toolu_late";

impl Origins for Doing {
    fn origin(&self, session: WorkerSessionId, call: Option<&str>) -> Option<CallOrigin> {
        if call == Some(LATE) {
            return None;
        }
        let all = self.0.lock().unwrap();
        all.iter().rev().find(|(of, _)| *of == session).map(|(_, origin)| origin.clone())
    }
}

/// A running server, with the ends the rest of Eileen would hold.
struct Rig {
    sessions: Sessions,
    owner: SessionToken,
    doing: Arc<Doing>,
    door: Arc<door::Door>,
    from_sessions: Sender<Result<Incoming, IpcError>>,
    from_owner: Sender<Result<Incoming, IpcError>>,
    inputs: Receiver<Envelope<Input>>,
    effects: Sender<Envelope<Effect>>,
    shutdown: Shutdown,
    task: JoinHandle<Result<(), ComponentError>>,
}

/// What a test changes of the server's setup.
struct Options {
    limits: Limits,
    /// How many inputs the core has room for.
    inputs: usize,
    random: Arc<dyn TokenSource>,
    tools: Vec<ToolSpec>,
}

impl Default for Options {
    fn default() -> Self {
        let tools = CATALOGUE.into_iter().map(tool).collect();
        Self { limits: Limits::default(), inputs: 64, random: Arc::new(OsRandom), tools }
    }
}

/// A door that places Windows' paths, on every OS. All that it looks for is on its disk, but for
/// the library that would make `C:\job` Git Bash's own folder, where no path can be placed.
fn a_door() -> Arc<door::Door> {
    let probe = FakePathProbe::default();
    let missing = vec!["msys-2.0.dll".to_owned()];
    let found = FinalPath { existing: r"C:\job\usr\bin".to_owned(), missing };
    probe.set_final_path(r"C:\job\usr\bin\msys-2.0.dll", Ok(found));
    let limits = door::Limits { pending: 8, placing: 8 };
    Arc::new(door::Door::new(Arc::new(probe), Arc::new(OsFiles), limits))
}

fn rig(options: Options) -> Rig {
    let sessions = Sessions::new(47_615, "eileen-dispatch-test".to_owned(), Arc::new(OsRandom));
    let owner = SessionToken::new("a".repeat(64));
    let doing = Arc::new(Doing::default());
    let door = a_door();
    let (from_sessions, session_door) = channel::bounded("test.sessions", nz(64));
    let (from_owner, owner_door) = channel::bounded("test.owner", nz(64));
    let (to_core, inputs) = channel::bounded("test.inputs", nz(options.inputs));
    let (effects, queue) = channel::bounded("test.effects", nz(256));
    let shutdown = Shutdown::new();
    let dispatcher = Dispatcher::new(
        Pipes { sessions: Box::new(Door(session_door)), owner: Box::new(Door(owner_door)) },
        Setup {
            sessions: sessions.clone(),
            owner: owner.clone(),
            shim: Image::new(SHIM.to_owned()),
            origins: Arc::<Doing>::clone(&doing),
            door: Arc::clone(&door),
            tools: options.tools,
            clock: Arc::new(ManualClock::new(WallTime(1_790_000_000_000_000))),
            random: options.random,
            limits: options.limits,
        },
    );
    let ctx = ComponentCtx {
        inputs: Box::new(Inputs(to_core)),
        effects: Box::new(Queue(queue)),
        data_dir: PathBuf::from("data"),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(shutdown.clone()),
    };
    let task = eileen_rt::task::spawn("test.dispatcher", Box::new(dispatcher).start(ctx));
    Rig { sessions, owner, doing, door, from_sessions, from_owner, inputs, effects, shutdown, task }
}

fn facts(jobs: &[JobKey], in_any_job: bool) -> PeerFacts {
    PeerFacts { image: Some(SHIM.to_owned()), jobs: jobs.to_vec(), in_any_job }
}

/// The shim's end of one connection.
struct Shim(BufReader<DuplexStream>);

impl Shim {
    async fn write(&mut self, line: &ShimLine) {
        self.0.get_mut().write_all(&encode(line).unwrap()).await.unwrap();
    }

    async fn hello(&mut self, token: &SessionToken, role: ShimRole) {
        let hello = ShimHello { v: DISPATCH_VERSION, token: token.clone(), role };
        self.write(&ShimLine::Hello(hello)).await;
    }

    async fn call(&mut self, id: u64, tool: &str) {
        self.write(&call(id, tool)).await;
    }

    /// The next line, or `None` once the server has closed the connection.
    async fn next(&mut self) -> Option<DispatcherLine> {
        let mut line = Vec::new();
        let read = self.0.read_until(b'\n', &mut line);
        match timeout(PATIENCE, read).await.expect("the shim was left waiting") {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(parse(&line).unwrap()),
        }
    }

    /// The names of the tools it is welcomed with.
    async fn welcomed(&mut self) -> Vec<String> {
        match self.next().await {
            Some(DispatcherLine::Welcome(welcome)) => {
                welcome.tools.into_iter().map(|tool| tool.name.as_str().to_owned()).collect()
            }
            other => panic!("not a welcome: {other:?}"),
        }
    }

    async fn result(&mut self) -> ResultLine {
        match self.next().await {
            Some(DispatcherLine::Result(result)) => result,
            other => panic!("not a result: {other:?}"),
        }
    }

    /// Whether the connection is still open with nothing to read.
    async fn is_quiet(&mut self) -> bool {
        timeout(SETTLE, self.0.fill_buf()).await.is_err()
    }
}

fn call(id: u64, tool: &str) -> ShimLine {
    ShimLine::Call(CallLine {
        id,
        tool: ToolName::new(tool).unwrap(),
        args: Untrusted::new(json!({"n": id})),
        meta: CallMeta::default(),
    })
}

fn text(content: &str) -> Vec<Content> {
    vec![Content::Text(Untrusted::new(content.to_owned()))]
}

/// The error result of call `id` that says `why`.
fn refused(id: u64, why: &str) -> ResultLine {
    ResultLine { id, content: text(why), is_error: true }
}

impl Rig {
    /// Connects to one of the pipes from a process with these `facts`.
    async fn connect(
        &self,
        door: &Sender<Result<Incoming, IpcError>>,
        facts: Result<PeerFacts, IpcError>,
    ) -> Shim {
        self.connect_with(door, 64 * 1024, Box::new(move || facts)).await
    }

    async fn connect_with(
        &self,
        door: &Sender<Result<Incoming, IpcError>>,
        room: usize,
        facts: Box<dyn FnOnce() -> Result<PeerFacts, IpcError> + Send>,
    ) -> Shim {
        let (ours, theirs) = tokio::io::duplex(room);
        door.send(Ok(Incoming { stream: Box::new(theirs), facts })).await.unwrap();
        Shim(BufReader::new(ours))
    }

    /// Opens session `n` with `role` and returns its shim token.
    fn open(&self, n: u128, role: ShimRole) -> SessionToken {
        self.sessions.open(ws(n), role, Grounds::default()).unwrap().1.token
    }

    /// A connection from inside session `n`'s job.
    async fn inside(&self, n: u128) -> Shim {
        self.connect(&self.from_sessions, Ok(facts(&[JobKey::Session(ws(n))], true))).await
    }

    /// Session `n`'s shim, admitted and welcomed.
    async fn shim(&self, n: u128, token: &SessionToken, role: ShimRole) -> Shim {
        let mut shim = self.inside(n).await;
        shim.hello(token, role).await;
        let _tools = shim.welcomed().await;
        shim
    }

    /// The brain of session `n` in an addressed turn, with its shim admitted.
    async fn brain(&self, n: u128) -> Shim {
        let token = self.open(n, ShimRole::Brain);
        self.doing.set(ws(n), turn(n, TurnAuthority::Addressed));
        self.shim(n, &token, ShimRole::Brain).await
    }

    /// The owner's shim, admitted and welcomed.
    async fn owner(&self) -> Shim {
        let mut shim = self.connect(&self.from_owner, Ok(facts(&[], false))).await;
        shim.hello(&self.owner, ShimRole::Session).await;
        let _tools = shim.welcomed().await;
        shim
    }

    /// The next call the core gets.
    async fn called(&mut self) -> (CallId, ToolCallRequest) {
        let input = timeout(PATIENCE, self.inputs.recv()).await.expect("no call came").unwrap();
        let Input::ToolCall(request) = input.body else { panic!("not a call: {:?}", input.body) };
        (input.ctx.call.unwrap(), request)
    }

    /// Whether no call is waiting for the core.
    async fn core_is_idle(&mut self) -> bool {
        timeout(SETTLE, self.inputs.recv()).await.is_err()
    }

    /// The core's reply to `call`.
    async fn reply(&self, caller: Caller, call: CallId, content: &str) {
        self.reply_with(caller, call, text(content)).await;
    }

    async fn reply_with(&self, caller: Caller, call: CallId, content: Vec<Content>) {
        self.reply_as(caller, call, content, false).await;
    }

    async fn reply_as(&self, caller: Caller, call: CallId, content: Vec<Content>, is_error: bool) {
        let result = ToolResult {
            content,
            is_error,
            verification: None,
            output: None,
            duration_ms: 1,
            rung: None,
        };
        let effect = Envelope {
            seq: 0,
            at: WallTime(0),
            mono: MonoTime(0),
            ctx: TraceCtx::default(),
            body: Effect::ToolReply { caller, call, result },
        };
        self.effects.send(effect).await.unwrap();
    }
}

/// Session `n`'s turn.
fn turn(n: u128, authority: TurnAuthority) -> CallOrigin {
    CallOrigin::Brain { turn: TurnId::from_parts(1_790_000_000_000, n), authority }
}

/// Session `n`'s job.
fn job(n: u128) -> CallOrigin {
    CallOrigin::Worker {
        job: JobId::from_parts(1_790_000_000_000, n),
        session: ws(n),
        route: Route::CLAUDE,
    }
}

mod calls;
mod guard;

#[tokio::test(start_paused = true)]
async fn it_claims_tool_replies_under_its_name_and_shows_no_secret() {
    let rig = rig(Options::default());
    let (_unused, door) = channel::bounded("test.door", nz(1));
    let (_unused_too, owner_door) = channel::bounded("test.door", nz(1));
    let dispatcher = Dispatcher::new(
        Pipes { sessions: Box::new(Door(door)), owner: Box::new(Door(owner_door)) },
        Setup {
            sessions: rig.sessions.clone(),
            owner: rig.owner.clone(),
            shim: Image::new(SHIM.to_owned()),
            origins: Arc::new(Doing::default()),
            door: a_door(),
            tools: Vec::new(),
            clock: Arc::new(ManualClock::new(WallTime(0))),
            random: Arc::new(OsRandom),
            limits: Limits::default(),
        },
    );
    assert_eq!(dispatcher.name(), NAME);
    assert_eq!(dispatcher.accepts(), [EffectFamily::ToolReply]);
    let shown = format!("{dispatcher:?}");
    assert!(!shown.contains(rig.owner.expose()) && !shown.contains("eileen-shim"), "{shown}");
}

#[tokio::test(start_paused = true)]
async fn a_caller_that_is_refused_is_told_nothing() {
    let mut rig = rig(Options::default());
    rig.doing.set(ws(1), turn(1, TurnAuthority::Addressed));
    let brain = rig.open(1, ShimRole::Brain);
    let stray = SessionToken::new("0".repeat(64));
    let own = || facts(&[JobKey::Session(ws(1))], true);
    let other_image = PeerFacts { image: Some(r"C:\eileen\other.exe".to_owned()), ..own() };
    let table = [
        ("an unknown token", &rig.from_sessions, &stray, ShimRole::Brain, Ok(own())),
        ("another role", &rig.from_sessions, &brain, ShimRole::Librarian, Ok(own())),
        ("another program", &rig.from_sessions, &brain, ShimRole::Brain, Ok(other_image)),
        (
            "a process in another session's job",
            &rig.from_sessions,
            &brain,
            ShimRole::Brain,
            Ok(facts(&[JobKey::Session(ws(2))], true)),
        ),
        (
            "a process nothing is known of",
            &rig.from_sessions,
            &brain,
            ShimRole::Brain,
            Err(IpcError::Unsupported),
        ),
        (
            "the owner's token on the sessions' pipe",
            &rig.from_sessions,
            &rig.owner,
            ShimRole::Session,
            Ok(facts(&[], false)),
        ),
        (
            "a brain's token on the owner's pipe",
            &rig.from_owner,
            &brain,
            ShimRole::Brain,
            Ok(facts(&[], false)),
        ),
        (
            "a worker with the owner's token",
            &rig.from_owner,
            &rig.owner,
            ShimRole::Session,
            Ok(facts(&[JobKey::Session(ws(2))], true)),
        ),
    ];
    for (who, door, token, role, facts) in table {
        let mut shim = rig.connect(door, facts).await;
        shim.hello(token, role).await;
        assert_eq!(shim.next().await, None, "{who}");
    }
    assert!(rig.core_is_idle().await, "and the core heard of none");
}

#[tokio::test(start_paused = true)]
async fn the_caller_is_looked_at_only_once_its_token_has_passed() {
    let rig = rig(Options::default());
    let looked = Arc::new(Mutex::new(0));
    let token = rig.open(1, ShimRole::Brain);
    for (token, expected) in [(SessionToken::new("0".repeat(64)), 0), (token, 1)] {
        let seen = Arc::clone(&looked);
        let look = move || {
            *seen.lock().unwrap() += 1;
            Err(IpcError::Unsupported)
        };
        let mut shim = rig.connect_with(&rig.from_sessions, 1024, Box::new(look)).await;
        shim.hello(&token, ShimRole::Brain).await;
        assert_eq!(shim.next().await, None);
        assert_eq!(*looked.lock().unwrap(), expected);
    }
}

#[tokio::test(start_paused = true)]
async fn a_line_out_of_turn_ends_the_connection() {
    let mut rig = rig(Options::default());
    let token = rig.open(1, ShimRole::Brain);
    rig.doing.set(ws(1), turn(1, TurnAuthority::Addressed));
    let hello = ShimLine::Hello(ShimHello {
        v: DISPATCH_VERSION,
        token: token.clone(),
        role: ShimRole::Brain,
    });

    let since = Instant::now();
    let mut early = rig.inside(1).await;
    early.call(1, "jobs_status").await;
    assert_eq!(early.next().await, None, "a call before its hello");

    let mut long = rig.inside(1).await;
    long.0.get_mut().write_all(&[b' '; 2048]).await.unwrap();
    assert_eq!(long.next().await, None, "a first line past the first bound");
    assert!(since.elapsed() < Limits::default().hello_within, "neither waited for the hello");

    for line in [encode(&hello).unwrap(), b"{}\n".to_vec(), b"not json\n".to_vec()] {
        let mut shim = rig.shim(1, &token, ShimRole::Brain).await;
        shim.0.get_mut().write_all(&line).await.unwrap();
        assert_eq!(shim.next().await, None, "{:?}", String::from_utf8_lossy(&line));
    }
    assert!(rig.core_is_idle().await, "nothing reached the core");
}

#[tokio::test(start_paused = true)]
async fn calls_sent_with_the_hello_are_taken_after_the_welcome() {
    let mut rig = rig(Options::default());
    let token = rig.open(1, ShimRole::Brain);
    rig.doing.set(ws(1), turn(1, TurnAuthority::Addressed));
    let hello = ShimHello { v: DISPATCH_VERSION, token, role: ShimRole::Brain };
    let mut bytes = encode(&ShimLine::Hello(hello)).unwrap();
    for id in 1..=3 {
        bytes.extend(encode(&call(id, "jobs_status")).unwrap());
    }
    let mut shim = rig.inside(1).await;
    shim.0.get_mut().write_all(&bytes).await.unwrap();
    let _tools = shim.welcomed().await;
    for id in 1..=3 {
        let (call, request) = rig.called().await;
        assert_eq!(request.args, Untrusted::new(json!({"n": id})), "in order");
        rig.reply(request.caller, call, "done").await;
        assert_eq!(shim.result().await.id, id);
    }
}

#[tokio::test(start_paused = true)]
async fn a_hello_must_come_whole_and_in_time() {
    let rig = rig(Options::default());
    for started in [&b""[..], b"{\"hello\":"] {
        let mut shim = rig.inside(1).await;
        shim.0.get_mut().write_all(started).await.unwrap();
        let since = Instant::now();
        assert_eq!(shim.next().await, None);
        let waited = since.elapsed();
        let within = Limits::default().hello_within;
        assert!(waited >= within && waited < within * 2, "let go after {waited:?}");
    }
}

/// Lets every task run until it waits. A blocking task holds paused time still, so a test with
/// one cannot sleep, and moves the time itself.
async fn turn_over() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn checks_that_hang_are_bounded_for_their_own_session_only() {
    let limits = Limits { per_session: 2, ..Limits::default() };
    let rig = rig(Options { limits, ..Options::default() });
    let token = rig.open(1, ShimRole::Worker(ws(1)));
    let started = Arc::new(Mutex::new(0));
    let mut held = Vec::new();
    let mut shims = Vec::new();
    for _ in 0..4 {
        let (release, wait) = std::sync::mpsc::sync_channel::<()>(1);
        let started = Arc::clone(&started);
        let look = move || {
            *started.lock().unwrap() += 1;
            let _released = wait.recv();
            Err(IpcError::Unsupported)
        };
        let mut shim = rig.connect_with(&rig.from_sessions, 1024, Box::new(look)).await;
        shim.hello(&token, ShimRole::Worker(ws(1))).await;
        turn_over().await;
        tokio::time::advance(limits.check_within + SETTLE).await;
        turn_over().await;
        held.push(release);
        shims.push(shim);
    }
    let mut line = Vec::new();
    for shim in &mut shims {
        assert_eq!(shim.0.read_until(b'\n', &mut line).await.unwrap_or(0), 0, "each refused");
    }
    let token = rig.open(2, ShimRole::Brain);
    let mut other = rig.inside(2).await;
    other.hello(&token, ShimRole::Brain).await;
    assert!(other.0.read_until(b'\n', &mut line).await.unwrap() > 0, "another session's is not");
    assert!(*started.lock().unwrap() <= limits.per_session, "no more threads than its share");
    drop(held);
}

#[tokio::test(start_paused = true)]
async fn a_session_that_closes_during_the_check_is_not_welcomed() {
    let rig = rig(Options::default());
    let token = rig.open(1, ShimRole::Brain);
    let sessions = rig.sessions.clone();
    let look = move || {
        sessions.close(ws(1));
        Ok(facts(&[JobKey::Session(ws(1))], true))
    };
    let mut shim = rig.connect_with(&rig.from_sessions, 1024, Box::new(look)).await;
    shim.hello(&token, ShimRole::Brain).await;
    assert_eq!(shim.next().await, None);
}

#[tokio::test(start_paused = true)]
async fn a_kind_of_refusal_is_told_once_a_minute_with_the_number_untold() {
    let refusals = Refusals::default();
    let token = Ended::Refused(Refusal::Token);
    assert_eq!(refusals.tell(token.kind()), Some(0));
    for _ in 0..1_000 {
        assert_eq!(refusals.tell(token.kind()), None);
    }
    assert_eq!(refusals.tell(Ended::Refused(Refusal::Image).kind()), Some(0), "another reason");
    assert_eq!(refusals.tell(Ended::Unchecked("a".to_owned()).kind()), Some(0), "another kind");
    assert_eq!(refusals.tell(Ended::Unchecked("b".to_owned()).kind()), None, "whatever its text");
    tokio::time::advance(TELL_AGAIN).await;
    assert_eq!(refusals.tell(token.kind()), Some(1_000));
    assert_eq!(refusals.tell(token.kind()), None);
}

#[tokio::test(start_paused = true)]
async fn a_check_of_the_caller_that_hangs_refuses_it() {
    let rig = rig(Options::default());
    let token = rig.open(1, ShimRole::Brain);
    let (release, held) = std::sync::mpsc::sync_channel::<()>(1);
    let look = move || {
        let _released = held.recv();
        Ok(facts(&[JobKey::Session(ws(1))], true))
    };
    let mut shim = rig.connect_with(&rig.from_sessions, 1024, Box::new(look)).await;
    shim.hello(&token, ShimRole::Brain).await;
    turn_over().await;
    tokio::time::advance(Limits::default().check_within + SETTLE).await;
    let mut line = Vec::new();
    let read = shim.0.read_until(b'\n', &mut line).await.unwrap_or(0);
    assert_eq!(read, 0, "closed with nothing said");
    drop(release);
}

#[tokio::test(start_paused = true)]
async fn closing_a_session_ends_its_connections_and_no_other() {
    let mut rig = rig(Options::default());
    let mut first = rig.brain(1).await;
    let mut second = rig.brain(2).await;
    let mut owner = rig.owner().await;
    first.call(1, "jobs_status").await;
    let (call, request) = rig.called().await;
    rig.sessions.close(ws(1));
    assert_eq!(first.next().await, None, "closed with its session");
    rig.reply(request.caller, call, "late").await;
    assert!(second.is_quiet().await && owner.is_quiet().await, "the others stay");
    second.call(1, "jobs_status").await;
    owner.call(1, "session_say").await;
    let _calls = (rig.called().await, rig.called().await);
}

#[tokio::test(start_paused = true)]
async fn a_session_holds_only_its_share_of_connections() {
    let limits = Limits { per_session: 2, ..Limits::default() };
    let rig = rig(Options { limits, ..Options::default() });
    let token = rig.open(1, ShimRole::Brain);
    let first = rig.shim(1, &token, ShimRole::Brain).await;
    let mut second = rig.shim(1, &token, ShimRole::Brain).await;
    let mut third = rig.inside(1).await;
    third.hello(&token, ShimRole::Brain).await;
    assert_eq!(third.next().await, None, "one more than its share");
    assert!(second.is_quiet().await, "and the others stay");
    drop(first);
    sleep(SETTLE).await;
    let _in_its_place = rig.shim(1, &token, ShimRole::Brain).await;
    for _ in 0..3 {
        let _owner = rig.owner().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_full_pipe_turns_callers_away_and_leaves_the_other_pipe_open() {
    let limits = Limits { connections: 2, ..Limits::default() };
    let rig = rig(Options { limits, ..Options::default() });
    let (first, _second) = (rig.brain(1).await, rig.brain(2).await);
    let token = rig.open(3, ShimRole::Brain);
    let mut third = rig.inside(3).await;
    third.hello(&token, ShimRole::Brain).await;
    assert_eq!(third.next().await, None, "no room");
    let _owner = rig.owner().await;
    drop(first);
    sleep(SETTLE).await;
    let _in_its_place = rig.shim(3, &token, ShimRole::Brain).await;
}

#[tokio::test(start_paused = true)]
async fn silent_callers_make_room_for_the_next_and_never_take_an_admitted_one_s() {
    let limits = Limits { silent: 3, connections: 2, ..Limits::default() };
    let rig = rig(Options { limits, ..Options::default() });
    let mut brain = rig.brain(1).await;
    let since = Instant::now();
    let mut silent = Vec::new();
    for _ in 0..4 {
        silent.push(rig.inside(9).await);
    }
    assert_eq!(silent[0].next().await, None, "the one silent the longest");
    assert!(since.elapsed() < limits.hello_within, "at once");
    assert!(silent[1].is_quiet().await, "the rest have their time");
    let mut late = rig.brain(2).await;
    assert_eq!(silent[1].next().await, None, "gone for the newcomer");
    assert!(brain.is_quiet().await && late.is_quiet().await, "the admitted stay");
}

#[tokio::test(start_paused = true)]
async fn an_accept_that_fails_is_tried_again() {
    let rig = rig(Options::default());
    for _ in 0..500 {
        rig.from_sessions.send(Err(IpcError::Unsupported)).await.unwrap();
    }
    let _brain = rig.brain(1).await;
}

#[tokio::test(start_paused = true)]
async fn shutting_down_ends_every_connection_and_the_server() {
    for by_trigger in [true, false] {
        let rig = rig(Options::default());
        let mut brain = rig.brain(1).await;
        let mut owner = rig.owner().await;
        let mut silent = rig.inside(2).await;
        sleep(SETTLE).await;
        if by_trigger {
            rig.shutdown.trigger();
        } else {
            drop(rig.effects);
        }
        timeout(PATIENCE, rig.task).await.expect("it did not stop").unwrap().unwrap();
        let since = Instant::now();
        for shim in [&mut brain, &mut owner, &mut silent] {
            assert_eq!(shim.next().await, None);
        }
        assert!(since.elapsed() < Limits::default().hello_within, "with the server, not later");
    }
}
