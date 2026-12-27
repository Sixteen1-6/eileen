//! The pipe over in-memory streams on paused time, the test being whoever serves it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::core_io::{Content, ShimRole};
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{ToolName, Untrusted};
use eileen_contracts::tools::{
    CallLine, CallMeta, DispatcherLine, ResultLine, ShimHello, ShimLine, Welcome,
};
use eileen_mcp::dispatch::{encode, parse};
use eileen_supervisor::ipc::{IpcError, ServerFacts};
use eileen_trace::Redactor;
use serde_json::json;
use tokio::io::{
    AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, DuplexStream,
};
use tokio::time::{Instant, sleep, timeout};

use super::{Connect, Core, Ends, Event, Found, Known, Limits, Pipe, is_core};
use crate::session_file::tests::Folder;

/// The core's process in these tests.
const CORE: u32 = 42;
/// Longer than any wait the pipe has.
const PATIENCE: Duration = Duration::from_secs(120);
/// Time for every task to run, on a clock that only moves when all are idle.
const SETTLE: Duration = Duration::from_millis(1);

const SHIM: &str = if cfg!(windows) { r"C:\Eileen\eileen-shim.exe" } else { "/opt/e/eileen-shim" };
const EILEEN: &str = if cfg!(windows) { r"C:\Eileen\eileen.exe" } else { "/opt/e/eileen" };

fn server(pid: u32, image: &str) -> ServerFacts {
    ServerFacts { pid, image: Some(image.to_owned()), ours: Some(SHIM.to_owned()) }
}

type Look = Box<dyn FnOnce() -> Result<ServerFacts, IpcError> + Send>;
/// What a connect finds.
type Next = Result<(DuplexStream, Look), IpcError>;

/// What the next connects find, in order, and the pipes they asked for; no pipe once there is
/// nothing left.
#[derive(Clone, Default)]
pub(crate) struct Pipes(Arc<Mutex<VecDeque<Next>>>, Arc<Mutex<Vec<String>>>);

impl Pipes {
    /// The other end of the next connection, served by the core.
    pub(crate) fn serve(&self) -> Far {
        self.serve_as(Box::new(|| Ok(server(CORE, EILEEN))), 64 * 1024)
    }

    fn serve_as(&self, look: Look, holds: usize) -> Far {
        let (near, far) = tokio::io::duplex(holds);
        self.0.lock().unwrap().push_back(Ok((near, look)));
        Far(BufReader::new(far))
    }

    /// The pipe of a session of each kind: one the core started, and one the user did, whose
    /// session file in `folder` names the core.
    fn pipe_of_each(&self, folder: &Folder) -> [(Pipe, &'static str); 2] {
        folder.says("one", CORE, "a-token");
        [(self.pipe(), "the core's session"), (self.pipe_by(folder), "the user's session")]
    }

    /// The pipe of a session the core started.
    pub(crate) fn pipe(&self) -> Pipe {
        self.pipe_to(Known::Given(Core { pipe: "given".to_owned(), hello: hello(), pid: CORE }))
    }

    /// The pipe of a session the user started, whose session file is in `folder`.
    pub(crate) fn pipe_by(&self, folder: &Folder) -> Pipe {
        self.pipe_to(Known::File { path: folder.file(), redactor: Arc::default() })
    }

    fn pipe_to(&self, core: Known) -> Pipe {
        Pipe::new(Ends { core, connect: Box::new(self.clone()), limits: Limits::default() })
    }
}

impl Connect for Pipes {
    fn connect(&self, pipe: &str) -> Result<Found, IpcError> {
        self.1.lock().unwrap().push(pipe.to_owned());
        let next = self.0.lock().unwrap().pop_front();
        let nobody = || Err(IpcError::NoServer { name: pipe.to_owned() });
        let (near, server) = next.unwrap_or_else(nobody)?;
        Ok(Found { stream: Box::new(near), server })
    }
}

fn hello() -> ShimHello {
    ShimHello { v: 1, token: SessionToken::new("a-token".to_owned()), role: ShimRole::Brain }
}

/// The next event while something runs on the blocking pool, which holds paused time still: so
/// the test moves it.
async fn next_while_held(pipe: &mut Pipe) -> Event {
    loop {
        tokio::select! {
            biased;
            event = pipe.next() => break event,
            () = tokio::task::yield_now() => {
                tokio::time::advance(Duration::from_millis(50)).await;
            }
        }
    }
}

/// The dispatcher's end of one connection.
pub(crate) struct Far(BufReader<DuplexStream>);

impl Far {
    /// The shim's next line, or `None` once it has closed the pipe.
    pub(crate) async fn next(&mut self) -> Option<ShimLine> {
        let mut line = Vec::new();
        let read = timeout(PATIENCE, self.0.read_until(b'\n', &mut line)).await.unwrap().unwrap();
        (read > 0).then(|| parse(&line).unwrap())
    }

    pub(crate) async fn write(&mut self, line: &DispatcherLine) {
        self.0.get_mut().write_all(&encode(line).unwrap()).await.unwrap();
    }

    /// Takes the hello of a session the core started and welcomes the shim.
    pub(crate) async fn welcome(&mut self, welcome: Welcome) {
        assert_eq!(self.greet(welcome).await, hello());
    }

    /// Takes a hello, welcomes the shim and gives the hello back.
    pub(crate) async fn greet(&mut self, welcome: Welcome) -> ShimHello {
        let Some(ShimLine::Hello(hello)) = self.next().await else { panic!("not a hello") };
        self.write(&DispatcherLine::Welcome(welcome)).await;
        hello
    }
}

pub(crate) fn result(id: u64, text: &str) -> ResultLine {
    let content = vec![Content::Text(Untrusted::new(text.to_owned()))];
    ResultLine { id, content, is_error: false }
}

fn call(id: u64, bytes: usize) -> ShimLine {
    ShimLine::Call(CallLine {
        id,
        tool: ToolName::new("jobs_status").unwrap(),
        args: Untrusted::new(json!({"of": "x".repeat(bytes)})),
        meta: CallMeta::default(),
    })
}

#[test]
fn only_the_core_s_process_running_eileen_beside_the_shim_is_the_core() {
    assert!(is_core(&server(CORE, EILEEN), CORE));
    assert!(!is_core(&server(CORE + 1, EILEEN), CORE), "another process");
    assert!(!is_core(&server(CORE, SHIM), CORE), "another program in the folder");
}

#[tokio::test(start_paused = true)]
async fn the_core_gets_the_hello_and_its_lines_come_back() {
    let pipes = Pipes::default();
    let (mut far, mut pipe) = (pipes.serve(), pipes.pipe());
    let core = async {
        far.welcome(Welcome { tools: Vec::new() }).await;
        assert_eq!(far.next().await, Some(call(1, 10)));
        far.write(&DispatcherLine::Result(result(1, "done"))).await;
    };
    let shim = async {
        assert_eq!(pipe.next().await, Event::Welcomed(Welcome { tools: Vec::new() }));
        pipe.send(&call(1, 10)).unwrap();
        assert_eq!(pipe.next().await, Event::Answered(result(1, "done")));
    };
    tokio::join!(core, shim);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_is_not_the_core_or_cannot_be_checked_is_told_nothing() {
    type Check = fn() -> Result<ServerFacts, IpcError>;
    let (folder, pipes) = (Folder::new("other"), Pipes::default());
    let looks: [(Check, &str); 5] = [
        (|| Ok(server(CORE + 1, EILEEN)), "another process, as after a crash and a new start"),
        (|| Ok(server(CORE, "/tmp/eileen")), "another program that has the core's process id"),
        (|| Ok(server(CORE, SHIM)), "another program of Eileen's"),
        (|| Err(IpcError::Unsupported), "a check that fails"),
        (|| panic!("for the test"), "a check that panics"),
    ];
    for (look, why) in looks {
        for (mut pipe, whose) in pipes.pipe_of_each(&folder) {
            let mut far = pipes.serve_as(Box::new(look), 1024);
            assert_eq!(pipe.next().await, Event::Lost, "{why}, for {whose}");
            assert_eq!(far.next().await, None, "{why}, for {whose}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn it_connects_again_after_longer_and_longer_waits() {
    let pipes = Pipes::default();
    let mut pipe = pipes.pipe();
    let mut waits = Vec::new();
    for _ in 0..8 {
        let since = Instant::now();
        assert_eq!(pipe.next().await, Event::Lost);
        waits.push(since.elapsed().as_millis());
    }
    assert_eq!(waits, [0, 250, 500, 1_000, 2_000, 4_000, 5_000, 5_000]);

    let mut far = pipes.serve();
    let (event, ()) = tokio::join!(pipe.next(), far.welcome(Welcome { tools: Vec::new() }));
    assert_eq!(event, Event::Welcomed(Welcome { tools: Vec::new() }));
    drop(far);
    assert_eq!(pipe.next().await, Event::Lost, "closed");
    let since = Instant::now();
    assert_eq!(pipe.next().await, Event::Lost);
    assert_eq!(since.elapsed().as_millis(), 250, "a welcome starts the waits over");
}

#[tokio::test(start_paused = true)]
async fn a_server_that_says_anything_but_a_welcome_in_time_is_left() {
    let (folder, pipes) = (Folder::new("says"), Pipes::default());
    let early = encode(&DispatcherLine::Result(result(1, "early"))).unwrap();
    for (says, why) in [(b"nonsense\n".to_vec(), "nonsense"), (early, "a result first")] {
        for (mut pipe, whose) in pipes.pipe_of_each(&folder) {
            let mut far = pipes.serve();
            far.0.get_mut().write_all(&says).await.unwrap();
            assert_eq!(pipe.next().await, Event::Lost, "{why}, for {whose}");
        }
    }
    for (mut pipe, whose) in pipes.pipe_of_each(&folder) {
        let (_silent, since) = (pipes.serve(), Instant::now());
        assert_eq!(pipe.next().await, Event::Lost, "silence, for {whose}");
        assert_eq!(since.elapsed(), Limits::default().welcome_within);
    }
}

#[tokio::test(start_paused = true)]
async fn a_second_welcome_ends_the_connection() {
    let pipes = Pipes::default();
    let (mut far, mut pipe) = (pipes.serve(), pipes.pipe());
    let welcome = Welcome { tools: Vec::new() };
    let (event, ()) = tokio::join!(pipe.next(), far.welcome(welcome.clone()));
    assert_eq!(event, Event::Welcomed(welcome.clone()));
    far.write(&DispatcherLine::Welcome(welcome)).await;
    assert_eq!(pipe.next().await, Event::Lost);
    assert_eq!(far.next().await, None);
}

#[tokio::test(start_paused = true)]
async fn dropping_the_wait_loses_no_byte_either_way() {
    let pipes = Pipes::default();
    let mut far = pipes.serve_as(Box::new(|| Ok(server(CORE, EILEEN))), 7);
    let mut pipe = pipes.pipe();
    let core = async {
        far.welcome(Welcome { tools: Vec::new() }).await;
        for id in 1..=20 {
            assert_eq!(far.next().await, Some(call(id, 30)));
            far.write(&DispatcherLine::Result(result(id, "done"))).await;
            sleep(Duration::from_millis(3)).await;
        }
    };
    let shim = async {
        let mut events = Vec::new();
        // Each wait is cut short again and again, as the session's select does.
        while events.len() < 21 {
            let Ok(event) = timeout(Duration::from_micros(700), pipe.next()).await else {
                continue;
            };
            if events.is_empty() {
                for id in 1..=20 {
                    pipe.send(&call(id, 30)).unwrap();
                }
            }
            events.push(event);
        }
        events
    };
    let ((), events) = tokio::join!(core, shim);
    let answered = events.into_iter().skip(1);
    assert!(answered.eq((1..=20).map(|id| Event::Answered(result(id, "done")))));
}

#[tokio::test(start_paused = true)]
async fn a_dispatcher_that_stops_reading_leaves_no_room_until_it_reads() {
    let pipes = Pipes::default();
    let (mut far, mut pipe) = (pipes.serve(), pipes.pipe());
    let welcome = Welcome { tools: Vec::new() };
    let (_welcomed, ()) = tokio::join!(pipe.next(), far.welcome(welcome));
    let mut sent = 0;
    while pipe.has_room() {
        sent += 1;
        pipe.send(&call(sent, 100 * 1024)).unwrap();
        let _waits = timeout(SETTLE, pipe.next()).await.unwrap_err();
    }
    assert!((10..13).contains(&sent), "{sent} calls of 100 KiB");
    let read = async {
        for id in 1..=sent {
            assert_eq!(far.next().await, Some(call(id, 100 * 1024)));
        }
    };
    let (_waits, ()) = tokio::join!(timeout(SETTLE, pipe.next()), read);
    assert!(pipe.has_room());
    assert!(pipe.send(&call(99, 17 * 1024 * 1024)).is_err(), "longer than a line may be");
    assert!(timeout(SETTLE, pipe.next()).await.is_err(), "and the pipe goes on");
}

#[tokio::test(start_paused = true)]
async fn a_dispatcher_that_takes_nothing_for_30_s_is_left() {
    let (folder, pipes) = (Folder::new("stuck"), Pipes::default());
    for (mut pipe, whose) in pipes.pipe_of_each(&folder) {
        let mut far = pipes.serve_as(Box::new(|| Ok(server(CORE, EILEEN))), 1024);
        let (_welcomed, _hello) =
            tokio::join!(pipe.next(), far.greet(Welcome { tools: Vec::new() }));
        sleep(Duration::from_secs(300)).await;
        let since = Instant::now();
        pipe.send(&call(1, 8 * 1024)).unwrap();
        // It reads a little every 20 s, far too slowly but not stuck, then not at all.
        let slow = async {
            for _ in 0..3 {
                sleep(Duration::from_secs(20)).await;
                far.0.read_exact(&mut [0; 1024]).await.unwrap();
            }
            sleep(PATIENCE).await;
        };
        let event = async {
            // The session cuts each wait short at every other thing that happens.
            loop {
                if let Ok(event) = timeout(Duration::from_secs(7), pipe.next()).await {
                    break event;
                }
            }
        };
        let (event, at) = tokio::select! {
            event = event => (event, since.elapsed()),
            () = slow => panic!("{whose} never left it"),
        };
        let expected = (Event::Lost, Duration::from_secs(90));
        assert_eq!((event, at), expected, "30 s after the last read, for {whose}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_check_that_hangs_is_not_started_twice() {
    let pipes = Pipes::default();
    let (release, wait) = std::sync::mpsc::sync_channel::<()>(1);
    let hangs: Look = Box::new(move || {
        let _released = wait.recv();
        Ok(server(CORE, EILEEN))
    });
    let (_first, mut second) = (pipes.serve_as(hangs, 1024), pipes.serve());
    let mut pipe = pipes.pipe();
    for _ in 0..2 {
        assert_eq!(next_while_held(&mut pipe).await, Event::Lost);
    }
    assert_eq!(second.next().await, None, "refused while the first still runs");
    drop(release);
}

/// Eileen may well run while the OS takes its time, so its silence is not taken for hers.
#[test]
fn a_session_file_the_os_does_not_give_in_time_holds_one_thread_and_says_nothing() {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.enable_all().start_paused(true).max_blocking_threads(1).build().unwrap();
    runtime.block_on(async {
        let (folder, pipes) = (Folder::new("slow"), Pipes::default());
        folder.says("one", CORE, "a-token");
        // The one thread that could read the file is taken, as a disk that hangs would take it.
        let (release, wait) = std::sync::mpsc::sync_channel::<()>(1);
        let _hangs = eileen_rt::task::spawn_blocking("test.hangs", move || wait.recv());
        let mut pipe = pipes.pipe_by(&folder);
        // The first look has 5 s. While it lasts there is no other, so each later try ends with
        // the wait before it.
        for after in [5_000, 250, 500] {
            let since = Instant::now();
            assert_eq!(next_while_held(&mut pipe).await, Event::Lost);
            let took = since.elapsed().as_millis();
            assert!((after..after + 100).contains(&took), "{took} ms, not {after} ms");
        }
        assert!(pipes.1.lock().unwrap().is_empty(), "no pipe was asked for");
        drop(release);
        let mut far = pipes.serve();
        let (event, _hello) = tokio::join!(pipe.next(), far.greet(Welcome { tools: Vec::new() }));
        assert_eq!(event, Event::Welcomed(Welcome { tools: Vec::new() }), "the next one is given");
    });
}

/// Eileen starts later than the session, then again as another process: each time the file says
/// where, and what to say there.
#[tokio::test(start_paused = true)]
async fn the_session_file_is_read_again_at_each_try() {
    let (folder, pipes) = (Folder::new("again"), Pipes::default());
    let mut pipe = pipes.pipe_by(&folder);
    assert_eq!(pipe.next().await, Event::Absent, "no Eileen runs yet");
    for (name, pid, token) in [("one", CORE, "first-token"), ("two", CORE + 1, "second-token")] {
        folder.says(name, pid, token);
        let mut far = pipes.serve_as(Box::new(move || Ok(server(pid, EILEEN))), 1024);
        let (event, hello) = tokio::join!(pipe.next(), far.greet(Welcome { tools: Vec::new() }));
        assert_eq!(event, Event::Welcomed(Welcome { tools: Vec::new() }), "{name}");
        assert_eq!((hello.token.expose(), hello.role), (token, ShimRole::Session), "{name}");
        assert_eq!(pipe.told, None, "the next failure is told, whichever was told before");
        drop(far);
        assert_eq!(pipe.next().await, Event::Lost, "{name} has ended");
    }
    folder.says_nothing();
    assert_eq!(pipe.next().await, Event::Absent, "and no other runs");
    assert_eq!(*pipes.1.lock().unwrap(), ["one", "two"], "one try each, by the name in the file");
}

/// The word that no Eileen runs shortens a wait and is told to the user, so it is given only
/// when it is so, and never to a session the core itself started.
#[tokio::test(start_paused = true)]
async fn only_the_session_file_can_say_that_no_eileen_runs() {
    let (folder, pipes) = (Folder::new("absent"), Pipes::default());
    assert_eq!(pipes.pipe_by(&folder).next().await, Event::Absent, "no file");
    std::fs::write(folder.file(), "{\"format\":2}").unwrap();
    assert_eq!(pipes.pipe_by(&folder).next().await, Event::Absent, "one it cannot read");
    folder.says("one", CORE, "a-token");
    assert_eq!(pipes.pipe_by(&folder).next().await, Event::Absent, "one a crash left");
    assert_eq!(pipes.pipe().next().await, Event::Lost, "the core's own session");

    drop(pipes.serve());
    assert_eq!(pipes.pipe_by(&folder).next().await, Event::Lost, "a pipe that closes");
    for error in [IpcError::Busy { name: "one".to_owned() }, IpcError::Unsupported] {
        let why = error.to_string();
        pipes.0.lock().unwrap().push_back(Err(error));
        assert_eq!(pipes.pipe_by(&folder).next().await, Event::Lost, "{why}");
    }
}

/// While a check of the server hangs there is no other look at the file, and none is needed: that
/// server is an Eileen, or something in its place.
#[tokio::test(start_paused = true)]
async fn a_server_whose_check_hangs_is_not_taken_for_none() {
    let (folder, pipes) = (Folder::new("hangs"), Pipes::default());
    folder.says("one", CORE, "a-token");
    let (release, wait) = std::sync::mpsc::sync_channel::<()>(1);
    let (hanging, hangs_now) = tokio::sync::oneshot::channel();
    let hangs: Look = Box::new(move || {
        hanging.send(()).unwrap();
        let _released = wait.recv();
        Ok(server(CORE, EILEEN))
    });
    let _far = pipes.serve_as(hangs, 1024);
    let mut pipe = pipes.pipe_by(&folder);
    // Before that the file is read, for as long as the disk takes: no time passes meanwhile.
    tokio::select! {
        event = pipe.next() => panic!("{event:?} before the check"),
        hangs = hangs_now => hangs.unwrap(),
    }
    for _ in 0..3 {
        assert_eq!(next_while_held(&mut pipe).await, Event::Lost);
    }
    assert_eq!(*pipes.1.lock().unwrap(), ["one"], "one connection, and no other until it ends");
    drop(release);
}

#[tokio::test(start_paused = true)]
async fn a_token_from_the_file_stays_out_of_the_log_while_it_is_in_use() {
    let (folder, pipes) = (Folder::new("log"), Pipes::default());
    let redactor = Arc::new(Redactor::new());
    let hides = |text: &str| !redactor.find(text).is_empty();
    folder.says("one", CORE, "first-token");
    let (path, log) = (folder.file(), Arc::clone(&redactor));
    let mut pipe = pipes.pipe_to(Known::File { path, redactor: log });
    let mut far = pipes.serve();
    let (_welcomed, _hello) = tokio::join!(pipe.next(), far.greet(Welcome { tools: Vec::new() }));
    assert!(hides("said first-token"));
    drop(far);
    assert_eq!(pipe.next().await, Event::Lost);
    assert!(!hides("said first-token"), "a token no longer in use takes no room there");
}
