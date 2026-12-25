//! The shim binary against a real pipe and the OS's own word on who serves it. This test's
//! executable is copied beside the shim, once as `eileen` and once under another name, and the
//! copy is the core: it serves the pipe. For a session the core starts it is the claude CLI too,
//! starts the shim and talks to both its ends. For one the user starts, the test is the CLI,
//! outside every job of the core's, and the shim finds the core through its session file.

use std::env::{consts::EXE_SUFFIX, current_exe, temp_dir, var, var_os};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::id;
use std::time::Duration;

use eileen_contracts::core_io::{Content, Rung, ShimRole};
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{ConnectorId, ToolName, Untrusted};
use eileen_contracts::jobs::Toolset;
use eileen_contracts::tools::{
    CallLine, DispatcherLine, ResultBudget, ResultLine, SESSION_FILE_FORMAT, SessionFile, ShimLine,
    ToolSpec, Welcome,
};
use eileen_mcp::dispatch::{encode, parse};
use eileen_mcp::handshake::USER_SESSION;
use eileen_supervisor::ipc::{
    Jobs, Peer, PipeConn, PipeServer, adopt_orphans, end_run, write_user_only,
};
use eileen_supervisor::{Child, ChildSpec, spawn};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);
/// Names the folder of the copies, for the copy that runs as the core.
const FOLDER: &str = "EILEEN_SHIM_TEST_FOLDER";
/// Names the one tool of [`as_a_run`].
const TOOL: &str = "EILEEN_SHIM_TEST_TOOL";
/// Where Linux's sockets go, in that folder, and the session file.
const RUN: &str = "run";
const TOKEN: &str = "the-token-of-this-session";

/// A folder with the shim and this test's executable as `name`, removed at the end.
struct Install(PathBuf);

impl Install {
    /// The folder of the test `test`, with this executable as `name`.
    fn new(test: &str, name: &str) -> Self {
        // Short, since a Linux socket's path under it holds 108 bytes.
        let dir = temp_dir().join(format!("e-shim-{}-{test}", id()));
        let _left_by_a_crash = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Linux's sockets go in a folder named `eileen` too, so not beside the executables, and
        // in one that is the user's alone.
        fs::create_dir_all(dir.join(RUN)).unwrap();
        #[cfg(unix)]
        fs::set_permissions(dir.join(RUN), std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .unwrap();
        let put = |from: &Path, name: &str| {
            fs::copy(from, dir.join(format!("{name}{EXE_SUFFIX}"))).unwrap();
        };
        put(Path::new(env!("CARGO_BIN_EXE_eileen-shim")), "eileen-shim");
        put(&current_exe().unwrap(), name);
        Self(dir)
    }

    /// The copy `name` as the core, through the test `entry`.
    fn core(&self, name: &str, entry: &str) -> ChildSpec {
        ChildSpec::new("test.core", self.0.join(format!("{name}{EXE_SUFFIX}")))
            .args([entry, "--exact", "--nocapture"])
            .envs([(FOLDER, &self.0), ("XDG_RUNTIME_DIR", &self.0.join(RUN))])
    }

    /// Runs the copy `name` as the core, through the test `entry`, and expects it to pass.
    async fn runs(&self, name: &str, entry: &str) {
        let mut child = spawn(&self.core(name, entry)).unwrap();
        let mut said = String::new();
        let mut stdout = child.take_stdout().unwrap();
        timeout(HANG * 2, stdout.read_to_string(&mut said)).await.expect("a hang").unwrap();
        let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
        assert!(status.success() && said.contains("1 passed"), "{status:?}: {said}");
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        let _best_effort = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn the_shim_connects_its_session_to_the_core() {
    Install::new("core", "eileen").runs("eileen", "core::as_the_core").await;
}

#[tokio::test]
async fn the_shim_tells_a_server_that_is_not_the_core_nothing() {
    Install::new("other", "other").runs("other", "core::as_another_program").await;
}

/// The user's session is there first. Eileen starts after it, ends, and starts again as another
/// process with another token and another pipe.
#[tokio::test]
async fn a_session_the_user_started_finds_eileen_each_time_it_starts() {
    let install = Install::new("user", "eileen");
    let mut cli = Cli::start(&user_shim(&install.0));
    let hello = cli.ask(1, "initialize", &json!({})).await;
    assert_eq!(hello["result"]["serverInfo"]["name"], "eileen");
    assert_eq!(hello["result"]["instructions"], USER_SESSION, "when to look for tools");
    let none = cli.ask(2, "tools/list", &json!({})).await;
    assert_eq!(none["result"]["tools"], json!([]), "no Eileen runs yet");
    for (id, tool) in [(3, "session_status"), (5, "session_jobs")] {
        let run = install.core("eileen", "core::as_a_run").envs([(TOOL, tool)]);
        let mut run = spawn(&run).unwrap();
        let changed = cli.next().await;
        assert_eq!(changed["method"], "notifications/tools/list_changed", "{changed}");
        let listed = cli.ask(id, "tools/list", &json!({})).await;
        assert_eq!(listed["result"]["tools"][0]["name"], tool);
        let called = json!({"name": tool, "arguments": {"of": tool}});
        let called = cli.ask(id + 1, "tools/call", &called).await;
        assert_eq!(called["result"]["content"][0]["text"], format!("{tool} was called"));

        drop(run.take_stdin());
        let mut said = String::new();
        let mut stdout = run.take_stdout().unwrap();
        timeout(HANG, stdout.read_to_string(&mut said)).await.expect("a hang").unwrap();
        let status = timeout(HANG, run.wait()).await.expect("a hang").unwrap();
        assert!(status.success() && said.contains("1 passed"), "{status:?}: {said}");
    }
    cli.ends().await;
}

/// The dispatcher refuses such a shim by this word of the OS alone, since it finds the right
/// Eileen and says the right token. That it does is shown in `eileen-runtime`.
#[tokio::test]
async fn the_os_says_that_the_same_shim_stands_in_a_job_when_eileen_started_it() {
    Install::new("worker", "eileen").runs("eileen", "core::as_a_run_whose_worker_calls").await;
}

#[tokio::test]
async fn a_session_file_that_names_another_process_gets_it_no_token() {
    Install::new("stale", "eileen").runs("eileen", "core::as_a_run_the_file_does_not_name").await;
}

/// The CLI keeps the shim's log. To a session the user started it is no trouble that no Eileen
/// runs. The token in the session file is not in the log, even when another program has written
/// it as the pipe's name too, which the reason for having no pipe quotes.
#[tokio::test]
async fn the_log_stays_calm_with_no_eileen_and_never_has_the_file_s_token() {
    let install = Install::new("log", "eileen");
    let mut shim = spawn(&ChildSpec { raw_stderr: true, ..user_shim(&install.0) }).unwrap();
    let stdin = shim.take_stdin().unwrap();
    let mut log = BufReader::new(shim.take_stderr().unwrap()).lines();
    let no_file = line_with("no session file", &mut log).await;
    assert!(no_file.contains(" INFO "), "{no_file}");
    says(&install.0, TOKEN, id(), TOKEN);
    let no_server = line_with("no pipe named", &mut log).await;
    assert!(no_server.contains("[redacted:") && !no_server.contains(TOKEN), "{no_server}");
    drop(stdin);
    let status = timeout(HANG, shim.wait()).await.expect("it did not end").unwrap();
    assert!(status.success(), "{status:?}");
}

/// The next line of a shim's log with `words` in it.
async fn line_with(words: &str, log: &mut Lines<BufReader<ChildStderr>>) -> String {
    loop {
        let line = timeout(HANG, log.next_line()).await.expect("no word").unwrap().unwrap();
        if line.contains(words) {
            return line;
        }
    }
}

/// The shim beside this copy, told that this process is the core.
fn shim(folder: &Path, pipe: &str) -> ChildSpec {
    ChildSpec::new("eileen-shim", folder.join(format!("eileen-shim{EXE_SUFFIX}")))
        .args(["--pipe", pipe, "--role", "brain"])
        .envs([("EILEEN_SHIM_TOKEN", TOKEN.to_owned()), ("EILEEN_CORE_PID", id().to_string())])
}

/// The same shim as a session the user started has it: by the session file's path, with nothing
/// of Eileen's in its environment, which is empty where a program can start from an empty one.
fn user_shim(folder: &Path) -> ChildSpec {
    let spec = ChildSpec::new("eileen-shim", folder.join(format!("eileen-shim{EXE_SUFFIX}")))
        .args(["--role", "session", "--file"])
        .args([session_file(folder)])
        .envs([("XDG_RUNTIME_DIR", folder.join(RUN))]);
    ChildSpec { env_clear: cfg!(unix), ..spec }
}

fn session_file(folder: &Path) -> PathBuf {
    folder.join(RUN).join("session.json")
}

/// Writes the session file: process `pid` serves `pipe` to a shim with `token`.
fn says(folder: &Path, pipe: &str, pid: u32, token: &str) {
    let (pipe, token) = (pipe.to_owned(), SessionToken::new(token.to_owned()));
    let file = SessionFile { format: SESSION_FILE_FORMAT, pipe, pid, token };
    write_user_only(&session_file(folder), &serde_json::to_vec(&file).unwrap()).unwrap();
}

/// The claude CLI's side of a shim.
struct Cli {
    shim: Child,
    asks: ChildStdin,
    replies: Lines<BufReader<ChildStdout>>,
}

impl Cli {
    fn start(shim: &ChildSpec) -> Self {
        let mut shim = spawn(shim).unwrap();
        let (asks, replies) = (shim.take_stdin().unwrap(), shim.take_stdout().unwrap());
        Self { shim, asks, replies: BufReader::new(replies).lines() }
    }

    /// The reply to one request, when nothing else comes before it.
    async fn ask(&mut self, id: u64, method: &str, params: &Value) -> Value {
        let ask = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.asks.write_all(format!("{ask}\n").as_bytes()).await.unwrap();
        let reply = self.next().await;
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    async fn next(&mut self) -> Value {
        let line = timeout(HANG, self.replies.next_line()).await.expect("a hang").unwrap();
        serde_json::from_str(&line.expect("the shim goes on")).unwrap()
    }

    /// Ends the session, and expects the shim to end with it.
    async fn ends(mut self) {
        drop(self.asks);
        let status = timeout(HANG, self.shim.wait()).await.expect("a hang").unwrap();
        assert!(status.success(), "{status:?}");
    }
}

/// An Eileen that runs in this process, as the sessions the user starts find it.
struct Run {
    server: PipeServer,
    pipe: String,
    token: String,
    jobs: Jobs,
    folder: PathBuf,
}

impl Run {
    /// Starts it in `folder`. The session file does not say so yet.
    fn new(folder: PathBuf) -> Self {
        adopt_orphans().unwrap();
        let pipe = format!("eileen-shim-test-{}", id());
        let server = PipeServer::bind(&pipe).unwrap();
        let token = format!("the-token-of-run-{}", id());
        Self { server, pipe, token, jobs: Jobs::new(), folder }
    }

    /// The user's shim, started by this run in a job of its own.
    fn starts_a_shim(&self) -> Cli {
        Cli::start(&ChildSpec { jobs: Some(self.jobs.clone()), ..user_shim(&self.folder) })
    }

    /// Writes the session file, with `pid` as the process to look for.
    fn says_it_is(&self, pid: u32) {
        says(&self.folder, &self.pipe, pid, &self.token);
    }

    /// The next shim that says this run's own token as the `session` role, and whether it runs in
    /// a job of this run's, where the dispatcher takes no `session` hello (section 2.12).
    async fn next(&mut self) -> (BufReader<PipeConn>, bool) {
        let conn = timeout(HANG, self.server.accept()).await.expect("a hang").unwrap();
        let peer = Peer::open(conn.client_pid().unwrap(), conn.since()).unwrap();
        let facts = peer.facts(&self.jobs).unwrap();
        let shim = format!("eileen-shim{EXE_SUFFIX}");
        assert!(facts.image.is_some_and(|image| image.ends_with(&shim)));
        let mut conn = BufReader::new(conn);
        let ShimLine::Hello(hello) = next(&mut conn).await else { panic!("not a hello") };
        assert_eq!((hello.token.expose(), hello.role), (&*self.token, ShimRole::Session));
        (conn, facts.in_any_job)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        end_run();
    }
}

/// The core's side of the user's session, until its stdin closes; nothing unless that test
/// started it.
#[tokio::test]
async fn as_a_run() {
    let (Some(folder), Ok(tool)) = (var_os(FOLDER), var(TOOL)) else { return };
    let mut run = Run::new(folder.into());
    run.says_it_is(id());
    let (mut pipe, in_a_job) = run.next().await;
    assert!(!in_a_job, "the test started the shim, not this run");
    say(&mut pipe, &DispatcherLine::Welcome(Welcome { tools: vec![spec_of(&tool)] })).await;
    let ShimLine::Call(CallLine { id, args, .. }) = next(&mut pipe).await else {
        panic!("not a call")
    };
    assert_eq!(args, Untrusted::new(json!({"of": tool})));
    let content = vec![Content::Text(Untrusted::new(format!("{tool} was called")))];
    say(&mut pipe, &DispatcherLine::Result(ResultLine { id, content, is_error: false })).await;
    let closed = eileen_rt::task::spawn_blocking("test.stdin", || {
        std::io::copy(&mut std::io::stdin(), &mut std::io::sink())
    });
    timeout(HANG, closed).await.expect("a hang").unwrap().unwrap();
    fs::remove_file(session_file(&run.folder)).unwrap();
}

/// The core's side of a worker that starts the user's shim: it finds the right Eileen and says
/// the right token, and the OS says each time that it stands in a job.
#[tokio::test]
async fn as_a_run_whose_worker_calls() {
    let Some(folder) = var_os(FOLDER) else { return };
    let mut run = Run::new(folder.into());
    run.says_it_is(id());
    let cli = run.starts_a_shim();
    for _ in 0..2 {
        let (_closed, in_a_job) = run.next().await;
        assert!(in_a_job);
    }
    cli.ends().await;
}

/// The side of a run whose session file names another process, here the shim's own: it runs
/// `eileen` and serves the pipe the file names, and hears nothing until the file names it.
#[tokio::test]
async fn as_a_run_the_file_does_not_name() {
    let Some(folder) = var_os(FOLDER) else { return };
    let mut run = Run::new(folder.into());
    let cli = run.starts_a_shim();
    run.says_it_is(cli.shim.id().unwrap());
    hears_nothing(&mut run.server).await;
    run.says_it_is(id());
    let (_heard, _in_a_job) = run.next().await;
    cli.ends().await;
}

fn spec_of(tool: &str) -> ToolSpec {
    ToolSpec {
        name: ToolName::new(tool).unwrap(),
        connector: ConnectorId::new("eileen").unwrap(),
        toolset: Toolset::Session,
        description: "For a test.".to_owned(),
        ops: Vec::new(),
        selector: None,
        timeout_ms: 1_000,
        budget: ResultBudget::MAX,
        input_schema: json!({"type": "object"}),
        schema_hash: String::new(),
        rung: Rung::AppApi,
    }
}

/// The core's side of the first test; nothing unless that test started it.
#[tokio::test]
async fn as_the_core() {
    let Some(folder) = var_os(FOLDER) else { return };
    let name = format!("eileen-shim-test-{}", id());
    let mut server = PipeServer::bind(&name).unwrap();
    let mut child = spawn(&shim(Path::new(&folder), &name)).unwrap();
    let (mut stdin, stdout) = (child.take_stdin().unwrap(), child.take_stdout().unwrap());
    let mut replies = BufReader::new(stdout).lines();
    let mut pipe = BufReader::new(timeout(HANG, server.accept()).await.expect("a hang").unwrap());

    let ShimLine::Hello(hello) = next(&mut pipe).await else { panic!("not a hello") };
    assert_eq!((hello.token.expose(), hello.role), (TOKEN, ShimRole::Brain));
    say(&mut pipe, &DispatcherLine::Welcome(Welcome { tools: Vec::new() })).await;

    let params = json!({"name": "jobs_status", "arguments": {"job": "job_1"}});
    let ask = json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": params});
    stdin.write_all(format!("{ask}\n").as_bytes()).await.unwrap();
    let ShimLine::Call(call) = next(&mut pipe).await else { panic!("not a call") };
    assert_eq!(call.args, Untrusted::new(json!({"job": "job_1"})));
    let content = vec![Content::Text(Untrusted::new("running".to_owned()))];
    let result = ResultLine { id: call.id, content, is_error: false };
    say(&mut pipe, &DispatcherLine::Result(result)).await;
    let reply = timeout(HANG, replies.next_line()).await.expect("a hang").unwrap().unwrap();
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["id"], 5);
    assert_eq!(reply["result"]["content"][0]["text"], "running");

    drop(stdin);
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    assert!(status.success(), "it ends with its session: {status:?}");
}

/// The other program's side of the second test; nothing unless that test started it. It serves
/// the pipe and is the process each shim was told of, but does not run `eileen`.
#[tokio::test]
async fn as_another_program() {
    let Some(folder) = var_os(FOLDER) else { return };
    let mut run = Run::new(folder.into());
    run.says_it_is(id());
    for shim in [shim(&run.folder, &run.pipe), user_shim(&run.folder)] {
        let _child = spawn(&shim).unwrap();
        hears_nothing(&mut run.server).await;
    }
}

/// Expects the next two connections to close without a byte.
async fn hears_nothing(server: &mut PipeServer) {
    for _ in 0..2 {
        let mut pipe = timeout(HANG, server.accept()).await.expect("a hang").unwrap();
        let mut heard = Vec::new();
        let _closed = timeout(HANG, pipe.read_to_end(&mut heard)).await.expect("a hang");
        assert!(heard.is_empty(), "{} bytes came", heard.len());
    }
}

async fn next(pipe: &mut BufReader<PipeConn>) -> ShimLine {
    let mut line = Vec::new();
    timeout(HANG, pipe.read_until(b'\n', &mut line)).await.expect("a hang").unwrap();
    parse(&line).unwrap()
}

async fn say(pipe: &mut BufReader<PipeConn>, line: &DispatcherLine) {
    pipe.get_mut().write_all(&encode(line).unwrap()).await.unwrap();
}
