//! Connecting over in-memory streams on paused time, the test being whoever serves them.

use std::collections::VecDeque;
use std::future::{pending, ready};
use std::sync::Mutex;

use eileen_trace::test_support::capture;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};

use super::*;

const CORE: u32 = 42;
const OURS: &str =
    if cfg!(windows) { r"C:\Eileen\eileen-speech.exe" } else { "/opt/e/eileen-speech" };
const EILEEN: &str = if cfg!(windows) { r"C:\Eileen\eileen.exe" } else { "/opt/e/eileen" };
const OTHER: &str = if cfg!(windows) { r"C:\Eileen\other.exe" } else { "/opt/e/other" };

/// What each connect finds, in order; no pipe once there is nothing left.
#[derive(Default)]
struct Pipes(Mutex<VecDeque<Found>>);

type Found = Result<(Box<dyn Stream>, Asked), IpcError>;

impl Pipes {
    fn then(&self, found: Found) {
        self.0.lock().unwrap().push_back(found);
    }

    /// The far end of a connection `asked` answers for.
    fn serve(&self, asked: Asked) -> DuplexStream {
        let (near, far) = tokio::io::duplex(64);
        self.then(Ok((Box::new(near), asked)));
        far
    }
}

impl Connect for Pipes {
    fn connect(&self) -> Found {
        let found = self.0.lock().unwrap().pop_front();
        found.unwrap_or_else(|| Err(IpcError::NoServer { name: "test".to_owned() }))
    }
}

fn says(pid: u32, image: &str) -> Asked {
    let facts = ServerFacts { pid, image: Some(image.to_owned()), ours: Some(OURS.to_owned()) };
    Box::pin(ready(Ok(facts)))
}

fn core() -> Core {
    Core { pid: CORE, token: SessionToken::new("a-token".to_owned()) }
}

fn read(token: Option<&str>, pid: Option<&str>) -> Result<Core, NotStarted> {
    Core::read(|name| {
        match name {
            "EILEEN_SPEECH_TOKEN" => token,
            "EILEEN_CORE_PID" => pid,
            other => panic!("{other}"),
        }
        .map(str::to_owned)
    })
}

#[test]
fn the_core_is_read_from_the_variables_it_sets() {
    assert_eq!(read(Some("a-token"), Some("42")), Ok(core()));
    for (token, pid, missing) in [
        (None, Some("42"), TOKEN),
        (Some(""), Some("42"), TOKEN),
        (Some("a-token"), None, CORE_PID),
        (Some("a-token"), Some("-1"), CORE_PID),
        (Some("a-token"), Some("eileen"), CORE_PID),
    ] {
        assert_eq!(read(token, pid), Err(NotStarted(missing)), "{token:?} {pid:?}");
    }
    assert!(!read(Some("a-token"), Some("a-token")).unwrap_err().to_string().contains("a-token"));
}

#[tokio::test(start_paused = true)]
async fn a_server_that_is_not_the_core_is_told_nothing_and_the_core_is_found_after_it() {
    let pipes = Pipes::default();
    pipes.then(Err(IpcError::Busy { name: "test".to_owned() }));
    let mut others = [
        pipes.serve(says(CORE + 1, EILEEN)),
        pipes.serve(says(CORE, OTHER)),
        pipes.serve(Box::pin(ready(Err(IpcError::PeerTooNew { pid: CORE }.into())))),
    ];
    let mut far = pipes.serve(says(CORE, EILEEN));

    let mut stream = connect(&pipes, &core()).await.unwrap();
    for other in &mut others {
        let mut heard = Vec::new();
        let closed = timeout_at(Instant::now() + CONNECT_WITHIN, other.read_to_end(&mut heard));
        closed.await.expect("a wrong server's connection is closed").unwrap();
        assert!(heard.is_empty(), "with nothing said");
    }
    stream.write_all(b"hello").await.unwrap();
    let mut heard = [0; 5];
    far.read_exact(&mut heard).await.unwrap();
    assert_eq!(&heard, b"hello", "the core's is the one handed over");
}

#[tokio::test(start_paused = true)]
async fn with_no_core_it_gives_up_in_time_and_says_why() {
    let start = Instant::now();
    let pipes = Pipes::default();
    assert!(matches!(connect(&pipes, &core()).await, Err(NoCore::Pipe(IpcError::NoServer { .. }))));
    assert!(start.elapsed() <= CONNECT_WITHIN, "{:?}", start.elapsed());
    assert!(start.elapsed() > CONNECT_WITHIN / 2, "it kept trying: {:?}", start.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_check_that_never_answers_ends_in_time_and_closes_the_connection() {
    let start = Instant::now();
    let pipes = Pipes::default();
    let mut far = pipes.serve(Box::pin(pending()));
    let core = core();
    let tried = timeout_at(start + CONNECT_WITHIN * 2, connect(&pipes, &core));
    assert!(matches!(tried.await.expect("it gives up"), Err(NoCore::Unchecked)));
    assert_eq!(start.elapsed(), CONNECT_WITHIN);
    assert_eq!(far.read(&mut [0; 1]).await.unwrap(), 0, "it was told nothing");
}

#[tokio::test]
async fn the_os_s_pipe_has_no_server_while_no_core_listens() {
    let pipe = OsPipe(format!("eileen-speech-none-{}", std::process::id()));
    let Err(NoCore::Pipe(why)) = once(&pipe, &core()).await else { panic!("a connection") };
    // Linux may have no folder for sockets here, and this pipe exists on no other system.
    assert!(!cfg!(windows) || matches!(why, IpcError::NoServer { .. }), "{why}");
}

#[test]
fn each_reason_is_logged_once_and_a_wrong_server_as_a_warning() {
    let pipes = Pipes::default();
    for _ in 0..3 {
        pipes.serve(says(CORE, OTHER));
    }
    let mut builder = tokio::runtime::Builder::new_current_thread();
    let runtime = builder.enable_time().start_paused(true).build().unwrap();
    let (found, log) = capture(|| runtime.block_on(connect(&pipes, &core())));
    assert!(found.is_err_and(|why| why.usual()), "the last tries found nobody");
    let levels: Vec<_> = log.events.iter().map(|event| event.level.as_str()).collect();
    assert_eq!(levels, ["WARN", "INFO"]);
}

#[tokio::test(start_paused = true)]
async fn a_system_or_a_name_with_no_pipe_ends_it_at_once() {
    let start = Instant::now();
    for never in [IpcError::Unsupported, IpcError::NoRuntime, IpcError::BadName] {
        let pipes = Pipes::default();
        let expected = never.to_string();
        pipes.then(Err(never));
        let Err(why) = connect(&pipes, &core()).await else { panic!("connected") };
        assert_eq!(why.to_string(), expected);
    }
    assert_eq!(start.elapsed(), Duration::ZERO);
}
