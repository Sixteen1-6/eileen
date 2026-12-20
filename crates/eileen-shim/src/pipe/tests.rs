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
use eileen_supervisor::ipc::IpcError;
use serde_json::json;
use tokio::io::{
    AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, DuplexStream,
};
use tokio::time::{Instant, sleep, timeout};

use super::{Connect, Ends, Event, Found, Limits, Pipe, Server, is_core};

/// The core's process in these tests.
const CORE: u32 = 42;
/// Longer than any wait the pipe has.
const PATIENCE: Duration = Duration::from_secs(120);
/// Time for every task to run, on a clock that only moves when all are idle.
const SETTLE: Duration = Duration::from_millis(1);

const SHIM: &str = if cfg!(windows) { r"C:\Eileen\eileen-shim.exe" } else { "/opt/e/eileen-shim" };
const EILEEN: &str = if cfg!(windows) { r"C:\Eileen\eileen.exe" } else { "/opt/e/eileen" };

fn server(pid: u32, image: &str) -> Server {
    Server { pid, image: Some(image.to_owned()), ours: Some(SHIM.to_owned()) }
}

type Look = Box<dyn FnOnce() -> Result<Server, IpcError> + Send>;

/// What the next connects find, in order; no pipe once there is nothing left.
#[derive(Clone, Default)]
pub(crate) struct Pipes(Arc<Mutex<VecDeque<(DuplexStream, Look)>>>);

impl Pipes {
    /// The other end of the next connection, served by the core.
    pub(crate) fn serve(&self) -> Far {
        self.serve_as(Box::new(|| Ok(server(CORE, EILEEN))), 64 * 1024)
    }

    fn serve_as(&self, look: Look, holds: usize) -> Far {
        let (near, far) = tokio::io::duplex(holds);
        self.0.lock().unwrap().push_back((near, look));
        Far(BufReader::new(far))
    }

    pub(crate) fn pipe(&self) -> Pipe {
        Pipe::new(Ends {
            hello: hello(),
            core: CORE,
            connect: Box::new(self.clone()),
            limits: Limits::default(),
        })
    }
}

impl Connect for Pipes {
    fn connect(&self) -> Result<Found, IpcError> {
        let (near, server) = self
            .0
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| IpcError::NoServer { name: "test".to_owned() })?;
        Ok(Found { stream: Box::new(near), server })
    }
}

fn hello() -> ShimHello {
    ShimHello { v: 1, token: SessionToken::new("a-token".to_owned()), role: ShimRole::Brain }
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

    /// Takes the hello and welcomes the shim.
    pub(crate) async fn welcome(&mut self, welcome: Welcome) {
        assert_eq!(self.next().await, Some(ShimLine::Hello(hello())));
        self.write(&DispatcherLine::Welcome(welcome)).await;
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
    let elsewhere = EILEEN.replace("ileen", "lsewhere");
    for (server, why) in [
        (server(CORE + 1, EILEEN), "another process"),
        (server(CORE, SHIM), "another program in the folder"),
        (server(CORE, &elsewhere), "another folder"),
        (server(CORE, if cfg!(windows) { "eileen.exe" } else { "eileen" }), "no folder"),
        (Server { image: None, ..server(CORE, EILEEN) }, "an image with no name"),
        (Server { ours: None, ..server(CORE, EILEEN) }, "nothing to compare with"),
    ] {
        assert!(!is_core(&server, CORE), "{why}");
    }
    let shouted = server(CORE, &EILEEN.to_uppercase());
    assert_eq!(is_core(&shouted, CORE), cfg!(windows), "case counts where files differ by it");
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
    let pipes = Pipes::default();
    let looks: [(Look, &str); 4] = [
        (Box::new(|| Ok(server(CORE + 1, EILEEN))), "another process"),
        (Box::new(|| Ok(server(CORE, "/tmp/eileen"))), "another program"),
        (Box::new(|| Err(IpcError::Unsupported)), "a check that fails"),
        (Box::new(|| panic!("for the test")), "a check that panics"),
    ];
    for (look, why) in looks {
        let mut far = pipes.serve_as(look, 1024);
        let mut pipe = pipes.pipe();
        assert_eq!(pipe.next().await, Event::Lost, "{why}");
        assert_eq!(far.next().await, None, "{why}");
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
    let pipes = Pipes::default();
    let early = encode(&DispatcherLine::Result(result(1, "early"))).unwrap();
    for (says, why) in [(b"nonsense\n".to_vec(), "nonsense"), (early, "a result first")] {
        let (mut far, mut pipe) = (pipes.serve(), pipes.pipe());
        far.0.get_mut().write_all(&says).await.unwrap();
        assert_eq!(pipe.next().await, Event::Lost, "{why}");
    }
    let (_silent, mut pipe) = (pipes.serve(), pipes.pipe());
    let since = Instant::now();
    assert_eq!(pipe.next().await, Event::Lost, "silence");
    assert_eq!(since.elapsed(), Limits::default().welcome_within);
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
    let pipes = Pipes::default();
    let mut far = pipes.serve_as(Box::new(|| Ok(server(CORE, EILEEN))), 1024);
    let mut pipe = pipes.pipe();
    let (_welcomed, ()) = tokio::join!(pipe.next(), far.welcome(Welcome { tools: Vec::new() }));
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
        () = slow => panic!("it was never left"),
    };
    assert_eq!((event, at), (Event::Lost, Duration::from_secs(90)), "30 s after the last read");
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
    // A blocking task holds paused time still, so the test moves it.
    for _ in 0..2 {
        let event = async {
            loop {
                tokio::select! {
                    biased;
                    event = pipe.next() => break event,
                    () = tokio::task::yield_now() => {
                        tokio::time::advance(Duration::from_millis(50)).await;
                    }
                }
            }
        };
        assert_eq!(event.await, Event::Lost);
    }
    assert_eq!(second.next().await, None, "refused while the first still runs");
    drop(release);
}
