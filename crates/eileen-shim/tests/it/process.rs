//! The shim binary started the way the runtime starts children, through the supervisor, and
//! spoken to on its stdio as the claude CLI speaks to it.

use std::time::Duration;

use eileen_stdx::clock::{Clock as _, SystemClock};
use eileen_supervisor::qos::is_opted_out;
use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::time::timeout;

const INITIALIZE: &str = concat!(
    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","#,
    r#""capabilities":{},"clientInfo":{"name":"claude-code","version":"2.1.304"}}}"#,
    "\n",
);

const PING: &str = "{\"jsonrpc\":\"2.0\",\"id\":0,\"method\":\"ping\"}\n";

/// How long a reply may take before the test calls the shim hung: a guard against a hang, far
/// above anything a working shim needs, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// Writes one request line and reads one reply line.
async fn ask(
    stdin: &mut ChildStdin,
    lines: &mut Lines<BufReader<ChildStdout>>,
    line: &str,
) -> Value {
    stdin.write_all(line.as_bytes()).await.unwrap();
    let reply = timeout(HANG, lines.next_line()).await.expect("the shim hung").unwrap().unwrap();
    serde_json::from_str(&reply).unwrap()
}

/// The shim as the claude CLI starts it for the brain, with a pipe nothing serves. It is no
/// sidecar, for which the supervisor would do more.
fn alone() -> ChildSpec {
    ChildSpec::new("eileen-shim", env!("CARGO_BIN_EXE_eileen-shim"))
        .class(ChildClass::Tool)
        .args(["--pipe", "eileen-shim-test-nobody", "--role", "brain"])
        .envs([("EILEEN_SHIM_TOKEN", "a-token"), ("EILEEN_CORE_PID", "1")])
}

/// WP0 acceptance 3: the shim answers `initialize` within 100 ms, here without a core. A `ping`
/// first shows the process is up, so the timed round trip is the answer, not the process start.
#[tokio::test]
async fn the_binary_answers_initialize_within_100_ms() {
    let mut child = spawn(&alone()).unwrap();
    let mut stdin = child.take_stdin().unwrap();
    let mut lines = BufReader::new(child.take_stdout().unwrap()).lines();

    let pong = ask(&mut stdin, &mut lines, PING).await;
    assert_eq!(pong["id"], 0, "the shim is up");
    assert_eq!(is_opted_out(child.id().unwrap()), Ok(true), "Windows may not slow it down");

    let clock = SystemClock::new();
    let start = clock.mono();
    let hello = ask(&mut stdin, &mut lines, INITIALIZE).await;
    let elapsed_ms = clock.mono().0.saturating_sub(start.0) / 1_000_000;
    assert_eq!(hello["id"], 1, "the answer to initialize");
    assert_eq!(hello["result"].get("instructions"), None, "Eileen tells its own sessions itself");
    assert!(elapsed_ms < 100, "initialize answered in {elapsed_ms} ms");

    drop(stdin);
    let status = timeout(HANG, child.wait()).await.expect("the shim did not exit").unwrap();
    assert!(status.success(), "it exits cleanly when its stdin closes");
}

#[tokio::test]
async fn the_binary_refuses_to_start_without_its_arguments() {
    let mut child = spawn(&alone().args(["--session", "nobody"])).unwrap();
    let status = timeout(HANG, child.wait()).await.expect("the shim did not exit").unwrap();
    assert_eq!(status.code(), Some(1));
}

/// The shim's own log, which the CLI keeps, says why there is no pipe.
#[tokio::test]
async fn the_binary_says_on_stderr_why_it_has_no_pipe_and_never_its_token() {
    let mut child = spawn(&ChildSpec { raw_stderr: true, ..alone() }).unwrap();
    let mut stdin = child.take_stdin().unwrap();
    let mut log = BufReader::new(child.take_stderr().unwrap()).lines();
    stdin.write_all(PING.as_bytes()).await.unwrap();
    let mut said = String::new();
    while !said.contains("dispatcher pipe") {
        said += &timeout(HANG, log.next_line()).await.expect("no word").unwrap().unwrap();
    }
    assert!(!said.contains("a-token"), "{said}");
    drop(stdin);
    let status = timeout(HANG, child.wait()).await.expect("it did not end").unwrap();
    assert!(status.success(), "{status:?}");
}
