//! A whole session in memory: the test is the claude CLI and the dispatcher.

use std::num::NonZeroUsize;
use std::time::Duration;

use eileen_contracts::core_io::Rung;
use eileen_contracts::ids::{ConnectorId, ToolName, Untrusted};
use eileen_contracts::jobs::Toolset;
use eileen_contracts::tools::{DispatcherLine, ResultBudget, ShimLine, ToolSpec, Welcome};
use eileen_mcp::bridge::{Bridge, Limits};
use eileen_rt::channel::{Receiver, Sender, bounded};
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};

use super::{TOO_LARGE, run};
use crate::pipe::Pipe;
use crate::pipe::tests::{Pipes, result};
use crate::session_file::tests::Folder;

const PATIENCE: Duration = Duration::from_secs(120);

struct Cli {
    lines: Sender<String>,
    replies: Receiver<String>,
    session: JoinHandle<()>,
}

/// A session the core started.
fn start(pipes: &Pipes) -> Cli {
    start_on(pipes.pipe())
}

fn start_on(pipe: Pipe) -> Cli {
    let queued = NonZeroUsize::new(4).unwrap();
    let (lines, taken) = bounded("test.lines", queued);
    let (given, replies) = bounded("test.replies", queued);
    let session = run(Bridge::new(Limits::default()), pipe, taken, given);
    Cli { lines, replies, session: eileen_rt::task::spawn("test.session", session) }
}

impl Cli {
    async fn ask(&self, id: u64, method: &str) {
        let ask = json!({"jsonrpc": "2.0", "id": id, "method": method});
        self.lines.send(ask.to_string()).await.unwrap();
    }

    async fn call(&self, id: u64, args: &Value) {
        let params = json!({"name": "jobs_status", "arguments": args});
        let call = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params});
        self.lines.send(call.to_string()).await.unwrap();
    }

    async fn next(&mut self) -> Value {
        let reply = timeout(PATIENCE, self.replies.recv()).await.unwrap().unwrap();
        serde_json::from_str(&reply).unwrap()
    }

    /// The next reply's id, whether it is an error, and its text.
    async fn called(&mut self) -> (u64, bool, String) {
        let reply = self.next().await;
        let text = reply["result"]["content"][0]["text"].as_str().unwrap().to_owned();
        (reply["id"].as_u64().unwrap(), reply["result"]["isError"].as_bool().unwrap(), text)
    }
}

const fn welcome() -> Welcome {
    Welcome { tools: Vec::new() }
}

#[tokio::test(start_paused = true)]
async fn a_call_goes_to_the_dispatcher_and_its_result_comes_back() {
    let pipes = Pipes::default();
    let mut far = pipes.serve();
    let mut cli = start(&pipes);
    far.welcome(welcome()).await;
    cli.call(7, &json!({"job": "job_1"})).await;
    let Some(ShimLine::Call(call)) = far.next().await else { panic!("not a call") };
    assert_eq!(call.args, Untrusted::new(json!({"job": "job_1"})));
    far.write(&DispatcherLine::Result(result(call.id, "running"))).await;
    assert_eq!(cli.called().await, (7, false, "running".to_owned()));
}

#[tokio::test(start_paused = true)]
async fn a_lost_pipe_ends_its_calls_and_the_next_one_takes_the_rest() {
    let pipes = Pipes::default();
    let (mut first, mut second) = (pipes.serve(), pipes.serve());
    let mut cli = start(&pipes);
    first.welcome(welcome()).await;
    cli.call(1, &json!({})).await;
    let _sent = first.next().await;
    drop(first);
    let (id, failed, _text) = cli.called().await;
    assert_eq!((id, failed), (1, true));

    cli.call(2, &json!({})).await;
    second.welcome(welcome()).await;
    let Some(ShimLine::Call(call)) = second.next().await else { panic!("not a call") };
    second.write(&DispatcherLine::Result(result(call.id, "done"))).await;
    assert_eq!(cli.called().await, (2, false, "done".to_owned()), "the first is not sent again");
}

#[tokio::test(start_paused = true)]
async fn with_no_pipe_the_cli_still_gets_its_answers_in_time() {
    let mut cli = start(&Pipes::default());
    let since = Instant::now();
    let ask =
        |id: u64, method: &str| json!({"jsonrpc": "2.0", "id": id, "method": method}).to_string();
    cli.lines.send(ask(1, "initialize")).await.unwrap();
    assert_eq!(cli.next().await["result"]["serverInfo"]["name"], "eileen");
    assert_eq!(since.elapsed(), Duration::ZERO, "at once");
    cli.lines.send(ask(2, "tools/list")).await.unwrap();
    cli.call(3, &json!({})).await;
    assert_eq!(cli.next().await["result"]["tools"], json!([]));
    assert_eq!(cli.called().await.0, 3);
    assert_eq!(since.elapsed(), Limits::default().list_within);
}

#[tokio::test(start_paused = true)]
async fn a_call_too_large_for_the_pipe_is_answered_here() {
    let pipes = Pipes::default();
    let mut far = pipes.serve();
    let mut cli = start(&pipes);
    far.welcome(welcome()).await;
    // Small enough for a line of the CLI's, and with the call's own fields too long for ours.
    cli.call(1, &json!({"text": "x".repeat(16 * 1024 * 1024)})).await;
    assert_eq!(cli.called().await, (1, true, TOO_LARGE.to_owned()));
    cli.call(2, &json!({})).await;
    let Some(ShimLine::Call(_)) = far.next().await else { panic!("the pipe goes on") };
}

#[tokio::test(start_paused = true)]
async fn a_cli_that_reads_no_reply_for_30_s_ends_the_session() {
    let Cli { lines, replies, session } = start(&Pipes::default());
    let since = Instant::now();
    let asks = async { while lines.send("not json".to_owned()).await.is_ok() {} };
    timeout(PATIENCE, asks).await.unwrap();
    session.await.unwrap();
    assert_eq!(since.elapsed(), super::REPLY_WITHIN);
    drop(replies);
}

#[tokio::test(start_paused = true)]
async fn the_session_ends_with_the_cli() {
    let pipes = Pipes::default();
    let mut far = pipes.serve();
    let cli = start(&pipes);
    far.welcome(welcome()).await;
    let Cli { lines, replies, session } = cli;
    drop(lines);
    timeout(PATIENCE, session).await.unwrap().unwrap();
    assert_eq!(far.next().await, None, "and closes the pipe");
    drop(replies);

    let Cli { lines, replies, session } = start(&pipes);
    drop(replies);
    lines.send("not json".to_owned()).await.unwrap();
    timeout(PATIENCE, session).await.unwrap().unwrap();
}

/// The user's own session starts while Eileen is off: it is not held up, is told so in plain
/// words, and has the tools once Eileen runs.
#[tokio::test(start_paused = true)]
async fn a_session_the_user_started_first_gets_its_tools_once_eileen_runs() {
    let (folder, pipes) = (Folder::new("session"), Pipes::default());
    let mut cli = start_on(pipes.pipe_by(&folder));
    let since = Instant::now();
    cli.ask(1, "initialize").await;
    assert_eq!(cli.next().await["result"]["serverInfo"]["name"], "eileen");
    cli.ask(2, "tools/list").await;
    assert_eq!(cli.next().await["result"]["tools"], json!([]));
    assert_eq!(since.elapsed(), Duration::ZERO, "both at once");
    cli.call(3, &json!({})).await;
    let said = "Eileen is not running, so this call was not made.";
    assert_eq!(cli.called().await, (3, true, said.to_owned()));
    assert_eq!(since.elapsed(), Limits::default().call_within, "it may be starting");

    folder.says("one", 42, "a-token");
    let mut far = pipes.serve();
    let _hello = far.greet(Welcome { tools: vec![tool("session_status")] }).await;
    assert_eq!(cli.next().await["method"], "notifications/tools/list_changed");
    cli.ask(4, "tools/list").await;
    assert_eq!(cli.next().await["result"]["tools"][0]["name"], "session_status");
}

fn tool(name: &str) -> ToolSpec {
    ToolSpec {
        name: ToolName::new(name).unwrap(),
        connector: ConnectorId::new("eileen").unwrap(),
        toolset: Toolset::Session,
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
