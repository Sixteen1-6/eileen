//! A Mesh node (BUILD.md section 6.13) and the agents its home runs on it, over all that a node is
//! made of: the host, the starter, its hub, Eileen's own servers and harness, the real
//! `eileen-shim`, and `eileen-stub-harness` for the claude CLI.
//!
//! - **In the place of `eileen`.** A node admits only the `eileen-shim` beside its own program,
//!   and the shim answers only to a program named `eileen`. So each test copies this binary and
//!   the shim into a folder of its own and runs there again, with nothing of the user's in its
//!   environment.
//! - **What the stub does not do.** It starts no MCP server, and it asks the guard's hook only about
//!   a `permission_request` line of its script. The test does both in its stead, from the session's
//!   own job, as the files and the environment of the session say. So no tool of a script may have
//!   run, or its agent is ended ([`hello`]).
//! - **No test waits for a length of time.** Each wait ends with what it waits for, or with
//!   [`HANG`].

mod e2e;
mod pairing;
mod permits;

use std::env::{consts::EXE_SUFFIX, current_exe, temp_dir, var, var_os};
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::id;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use eileen_cli::mesh::MeshError;
use eileen_cli::mesh::hub::HubError;
use eileen_cli::mesh::starter::{Door, make};
use eileen_cli::wiring::routes;
use eileen_contracts::config::{KindRouting, RoutingConfig};
use eileen_contracts::core_io::Rung;
use eileen_contracts::ids::{AgentId, AgentInputId, ConnectorId, SessionId, WorkerSessionId};
use eileen_contracts::jobs::{JobKind, Tier};
use eileen_contracts::mesh::name;
use eileen_contracts::tools::{ObservesRule, TierRule};
use eileen_harness::session::{MCP_FILE, SETTINGS_FILE};
use eileen_mcp::catalogue::{Op, Tool, specs};
use eileen_mesh::host::Host;
use eileen_rt::{channel, task};
use eileen_runtime::cli::{Root, RunArgs};
use eileen_runtime::driver::Shutdown;
use eileen_stdx::clock::{Clock, SystemClock};
use eileen_supervisor::ipc::{JobKey, Jobs};
use eileen_supervisor::{Child, ChildSpec, spawn};
use eileen_trace::Redactor;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::net::TcpStream;
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc::error::TryRecvError;
use tokio::task::{JoinHandle, yield_now};
use tokio::time::timeout;

use crate::support;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);
/// Names the folder a test runs in, for its copy there.
const PLACE: &str = "EILEEN_MESH_TEST_PLACE";
/// The hook [`as_the_cli`] asks, as its address, a tab and its body.
const HOOK: &str = "EILEEN_MESH_TEST_HOOK";
/// The file, in a test's folder, that the stub writes each session's environment to.
const ENVS: &str = "env.ndjson";

const HELLO: &str = include_str!("../../../../tests/harness-scripts/worker-hello.ndjson");
const CRASH: &str = include_str!("../../../../tests/harness-scripts/worker-crash.ndjson");
const HOLD: &str = include_str!("../../../../tests/harness-scripts/driver-hold.ndjson");
/// A CLI that never comes to its first turn, since `eileen` does not connect there.
const PENDING: &str = include_str!("../../../../tests/harness-scripts/driver-pending.ndjson");
/// How [`HELLO`]'s one turn ends.
const HELLO_ENDS: &str = "Created hello.txt containing hi.";
/// How its one tool does, and how it does in [`hello`].
const RAN: &str = r#""content":"(Bash completed with no output)","is_error":false"#;
const FAILED: &str = r#""content":"The disk is full","is_error":true"#;
/// The CLI does nothing for longer than any test runs.
const STAYS: &str = r#"{"kind": "delay", "ms": 600000}"#;
/// Mesh's folder in Eileen's data folder.
const MESH: &str = "mesh";
/// The model in every script.
const MODEL: &str = "claude-haiku-5-5";
/// The vendor's id for each use of a tool that a test plays.
const USE: &str = "toolu_01MeshTest";

/// A test's folder, removed at its end.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        // Short, since a Linux socket's path under it holds 108 bytes.
        let dir = temp_dir().join(format!("e-mesh-{}-{next}", id()));
        let _left_by_a_crash = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap();
        // Linux's sockets go in a folder of the user's alone.
        fs::create_dir_all(dir.join("run")).unwrap();
        #[cfg(unix)]
        fs::set_permissions(dir.join("run"), std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _best_effort = fs::remove_dir_all(&self.0);
    }
}

/// The program `name` in `folder`.
fn program(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}{EXE_SUFFIX}"))
}

/// The folder the test `name` runs in, when this is its copy there. Otherwise it runs that copy
/// and expects it to pass, and there is nothing left to do here.
async fn place(name: &str) -> Option<PathBuf> {
    if let Some(place) = var_os(PLACE) {
        return Some(place.into());
    }
    if !support::beside_eileen(&["eileen-shim", "eileen-stub-harness"]) {
        return None;
    }
    let folder = Folder::new();
    let built = Path::new(env!("CARGO_BIN_EXE_eileen")).parent().unwrap();
    fs::copy(program(built, "eileen-shim"), program(&folder.0, "eileen-shim")).unwrap();
    fs::copy(current_exe().unwrap(), program(&folder.0, "eileen")).unwrap();
    let home = ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA"];
    let spec = ChildSpec::new("test.node", program(&folder.0, "eileen"))
        .args([&format!("mesh::{name}"), "--exact", "--nocapture"])
        .envs(home.map(|var| (var, folder.0.join("home"))))
        .envs([(PLACE, folder.0.clone()), ("XDG_RUNTIME_DIR", folder.0.join("run"))])
        .envs([("EILEEN_STUB_ENV_FILE", folder.0.join(ENVS))])
        // What Windows itself needs of a process's environment.
        .envs(["SystemRoot", "SystemDrive", "windir", "TEMP", "TMP"].iter().filter_map(|name| {
            var_os(name).map(|value| (*name, value))
        }));
    let mut child = spawn(&ChildSpec { env_clear: true, raw_stderr: true, ..spec }).unwrap();
    let (mut said, mut why) = (String::new(), String::new());
    let (mut stdout, mut stderr) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    let read =
        async { tokio::join!(stdout.read_to_string(&mut said), stderr.read_to_string(&mut why)) };
    let read = timeout(HANG * 2, read).await;
    let status = timeout(HANG, child.wait()).await;
    let passed = matches!(&status, Ok(Ok(status)) if status.success()) && said.contains("1 passed");
    assert!(read.is_ok() && passed, "{status:?}: {said}{why}");
    None
}

/// The name of a pipe for the person's own sessions, in this process alone.
fn pipe(name: &str) -> String {
    format!("eileen-mesh-{name}-{}", id())
}

/// A door for the person's own sessions, with a tool.
fn door() -> Door {
    let mesh_stop = Tool {
        name: "mesh_stop",
        description: "Ends an agent.",
        ops: vec![Op::new("", TierRule::Fixed(Tier::Observe), ObservesRule::None)],
        timeout_ms: 1_000,
        budget: 100,
        rung: Rung::AppApi,
    };
    let tools = specs(&ConnectorId::new("pc.mesh").unwrap(), vec![mesh_stop]).unwrap();
    let (calls, _) = channel::bounded("test.calls", NonZeroUsize::MIN);
    Door { session_file: None, tools, calls }
}

/// A node in this process.
struct Node {
    host: Host,
    jobs: Jobs,
    shutdown: Shutdown,
    run: JoinHandle<Result<(), HubError>>,
    /// The test's folder, which holds the node's own.
    place: PathBuf,
}

impl Node {
    /// A node whose claude CLI plays `script`.
    fn new(place: PathBuf, script: &str) -> Self {
        Self::with(place, script, &RoutingConfig::default())
    }

    /// The same, where the person has set `routing`.
    fn with(place: PathBuf, script: &str, routing: &RoutingConfig) -> Self {
        // As it is for a person: Mesh's own folder is in Eileen's, and an agent may use neither.
        let eileens = place.join("data");
        let data = eileens.join(MESH);
        fs::create_dir_all(&data).unwrap();
        fs::write(place.join("script.ndjson"), script).unwrap();
        let stub_harness = Some(place.join("script.ndjson"));
        let args = RunArgs { stub_harness, ..RunArgs::default() };
        let built = || Ok(env!("CARGO_BIN_EXE_eileen").into());
        let mut routes = routes::read(&args, &data, built).unwrap();
        routes.make().unwrap();
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let (session, jobs) = (SessionId::from_parts(1, id().into()), Jobs::new());
        let redactor = &Arc::new(Redactor::new());
        let root = Root { data_dir: &data, session, redactor, clock: &clock, jobs: &jobs };
        let (hub, starter) =
            make(&root, &eileens, routing, pipe("test"), Some(door()), routes.stub).unwrap();
        let shutdown = Shutdown::new();
        let stop = shutdown.clone();
        let run = task::spawn("test.hub", async move { hub.run(&data, session, stop).await });
        Self { host: Host::new(Box::new(starter), clock), jobs, shutdown, run, place }
    }

    fn ask(&self, what: &str, with: Value) -> Map<String, Value> {
        let Value::Object(with) = with else { panic!("a request is an object") };
        self.host.ask(what, with).unwrap()
    }

    /// Starts the agent on `task`, with `model` when there is one.
    fn start(&self, model: Option<&str>, task: &str) {
        self.ask(
            name::START,
            json!({"agent": agent(), "route": "claude", "label": "writer", "folder": "",
                   "model": model, "task": task}),
        );
    }

    /// What the agent did so far.
    fn did(&self) -> Vec<Value> {
        let page = self.ask(name::READ, json!({"agent": agent(), "after": 0, "limit": 64}));
        page["entries"].as_array().unwrap().iter().map(|entry| entry["event"].clone()).collect()
    }

    /// The same, once it did a thing of `kind` for the `count`th time.
    async fn until(&self, kind: &str, count: usize) -> Vec<Value> {
        let did =
            |did: &Vec<Value>| did.iter().filter(|event| event["kind"] == kind).count() >= count;
        self.once(|| Some(self.did()).filter(did)).await
    }

    /// What `there` gives, once it gives something.
    async fn once<T>(&self, there: impl Fn() -> Option<T>) -> T {
        let wait = async {
            loop {
                if let Some(there) = there() {
                    return there;
                }
                yield_now().await;
            }
        };
        timeout(HANG, wait).await.unwrap_or_else(|_| panic!("a hang: {:#?}", self.did()))
    }

    /// The folder with a folder for each session.
    fn runs(&self) -> PathBuf {
        self.place.join("data").join(MESH).join("run")
    }

    /// The agent's session, by the folder it has.
    fn session(&self) -> WorkerSessionId {
        let runs = fs::read_dir(self.runs()).unwrap();
        let mut names = runs.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.find_map(|name| name.parse().ok()).expect("a session's folder")
    }

    /// The file `name` of the agent's session.
    fn file(&self, name: &str) -> Value {
        let folder = self.runs().join(self.session().to_string());
        serde_json::from_str(&fs::read_to_string(folder.join(name)).unwrap()).unwrap()
    }

    /// The environment of the agent's CLI, when that is the only one the node started.
    fn env(&self) -> Map<String, Value> {
        let envs = fs::read_to_string(self.place.join(ENVS)).unwrap();
        let mut envs = envs.lines();
        let env = envs.next().map(|env| serde_json::from_str(env).unwrap());
        assert_eq!(envs.next(), None, "a node has no brain");
        env.unwrap()
    }

    /// `text`, with each `${NAME}` and `$NAME` of the session's environment in it.
    fn expanded(&self, text: &str) -> String {
        self.env().iter().fold(text.to_owned(), |text, (name, value)| {
            let value = value.as_str().unwrap();
            text.replace(&format!("${{{name}}}"), value).replace(&format!("${name}"), value)
        })
    }

    /// Starts `program` as the session's CLI does: in its job.
    fn in_its_job(
        &self,
        program: impl Into<PathBuf>,
        more: impl FnOnce(ChildSpec) -> ChildSpec,
    ) -> Child {
        let spec = ChildSpec {
            jobs: Some(self.jobs.clone()),
            job_key: Some(JobKey::Session(self.session())),
            ..ChildSpec::new("test.child", program)
        };
        spawn(&more(spec)).unwrap()
    }

    /// The session's own shim, as its MCP configuration has the CLI start it.
    fn shim(&self) -> Shim {
        let server = self.file(MCP_FILE)["mcpServers"]["eileen"].take();
        let args = server["args"].as_array().unwrap().iter().map(|arg| arg.as_str().unwrap());
        let env = server["env"].as_object().unwrap().iter();
        let env = env.map(|(name, value)| (name, self.expanded(value.as_str().unwrap())));
        let command = server["command"].as_str().unwrap();
        let mut child = self.in_its_job(command, |spec| spec.args(args).envs(env));
        let stdin = child.take_stdin().unwrap();
        let lines = BufReader::new(child.take_stdout().unwrap()).lines();
        Shim { stdin, lines, _child: child }
    }

    /// What the CLI is told before it uses a tool, by the hook that the session's settings have it
    /// ask: `ask`, `deny`, or `none` when nothing is in the way.
    async fn decides(&self, tool: &str, input: &Value, used: &str) -> String {
        self.hooks(tool, input, used).await.0
    }

    /// The same, and what the model reads of it beside the tool's result, or an empty text.
    async fn hooks(&self, tool: &str, input: &Value, used: &str) -> (String, String) {
        let mut hook = self.file(SETTINGS_FILE)["hooks"]["PreToolUse"][0]["hooks"][0].take();
        let headers = std::mem::take(hook["headers"].as_object_mut().unwrap());
        let line = |(name, value): (&String, &Value)| {
            format!("{name}: {}\r\n", self.expanded(value.as_str().unwrap()))
        };
        let headers = headers.iter().map(line).collect::<Vec<_>>().concat();
        let body = json!({"session_id": "a3b57c79-73b3-485d-8511-c5ae9b1cdac5",
            "hook_event_name": "PreToolUse", "permission_mode": "dontAsk", "tool_name": tool,
            "tool_input": input, "tool_use_id": used});
        let asks = format!("{}\t{headers}\t{body}", hook["url"].as_str().unwrap());
        let mut child = self.in_its_job(current_exe().unwrap(), |spec| {
            spec.args(["mesh::as_the_cli", "--exact", "--nocapture"]).envs([(HOOK, asks)])
        });
        let mut said = String::new();
        let mut stdout = child.take_stdout().unwrap();
        timeout(HANG, stdout.read_to_string(&mut said)).await.expect("a hang").unwrap();
        let answer = said.lines().find_map(|line| line.strip_prefix("answer "));
        let answer = answer.unwrap_or_else(|| panic!("no answer: {said}"));
        let answer: Value = serde_json::from_str(answer).unwrap();
        let [decides, words] = ["permissionDecision", "additionalContext"]
            .map(|field| answer["hookSpecificOutput"][field].as_str());
        assert_eq!(answer == json!({}), decides.or(words).is_none(), "{answer}");
        let decides = decides.unwrap_or("none");
        assert!(["ask", "deny", "none"].contains(&decides), "never an allow: {answer}");
        (decides.to_owned(), words.unwrap_or_default().to_owned())
    }

    /// Closes it, which leaves no process of an agent.
    async fn close(self) {
        self.host.close().await;
        assert!(self.jobs.is_empty(), "an agent's process is left");
        self.shutdown.trigger();
        timeout(HANG, self.run).await.expect("a hang").unwrap().unwrap();
    }
}

/// The session's shim, spoken to as the CLI speaks to it.
struct Shim {
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    _child: Child,
}

impl Shim {
    /// Calls a tool for the use `used`.
    async fn calls(&mut self, tool: &str, args: &Value, used: &str) -> Value {
        self.asks("tools/call", called(tool, args, used)).await;
        self.result().await
    }

    async fn asks(&mut self, method: &str, params: Value) {
        let ask = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        self.stdin.write_all(format!("{ask}\n").as_bytes()).await.unwrap();
    }

    /// The result of the last request.
    async fn result(&mut self) -> Value {
        let line = timeout(HANG, self.lines.next_line()).await.expect("a hang").unwrap();
        let mut answer: Value = serde_json::from_str(&line.expect("the shim ended")).unwrap();
        answer["result"].take()
    }

    /// What the CLI reads as the answer to its last request for a permission.
    async fn permission(&mut self) -> Value {
        let answer = self.result().await;
        assert_eq!(answer["isError"], false, "an error would be a broken tool to it: {answer}");
        serde_json::from_str(answer["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}

/// Asks the hook its environment names, and prints what it is answered. Nothing unless a test's
/// node started it.
#[tokio::test]
async fn as_the_cli() {
    let Ok(hook) = var(HOOK) else { return };
    let [url, headers, body] = hook.split('\t').collect::<Vec<_>>().try_into().unwrap();
    let (address, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let request = format!(
        "POST /{path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n{headers}\r\n{body}",
        body.len()
    );
    let mut conn = TcpStream::connect(address).await.unwrap();
    conn.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    timeout(HANG, conn.read_to_string(&mut answer)).await.expect("a hang").unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    println!("answer {body}");
}

fn agent() -> AgentId {
    AgentId::from_parts(1, 1)
}

/// What the CLI sends to call a tool for the use `used`.
fn called(tool: &str, args: &Value, used: &str) -> Value {
    json!({"name": tool, "arguments": args, "_meta": {"claudecode/toolUseId": used}})
}

fn told(input: Option<AgentInputId>, text: &str) -> Value {
    json!({"kind": "told", "input": input, "text": text})
}

fn said(text: &str) -> Value {
    json!({"kind": "said", "text": text})
}

fn started(folder: &Value) -> Value {
    json!({"kind": "started", "model": MODEL, "folder": folder})
}

fn ended(reason: &str) -> Value {
    json!({"kind": "ended", "reason": reason})
}

/// [`HELLO`], ending with `answer`, where its tool fails. One that ran has to have asked its hook.
fn hello(answer: &str) -> String {
    assert!(HELLO.contains(RAN) && HELLO.contains(HELLO_ENDS), "{HELLO}");
    HELLO.replace(RAN, FAILED).replace(HELLO_ENDS, answer)
}

/// The turn of [`hello`] as its home reads it.
fn reads_hello(answer: &str) -> [Value; 5] {
    let id = "toolu_01HelloTxtWriteScript01";
    let input = json!({"command": "echo hi > hello.txt", "description": "Write hi to hello.txt"});
    [
        said("Creating hello.txt in the scratch repository"),
        json!({"kind": "tool_used", "id": id, "tool": "Bash", "input": input}),
        json!({"kind": "tool_done", "id": id, "ok": false}),
        said(answer),
        json!({"kind": "turn_ended", "failed": false, "summary": answer}),
    ]
}

#[tokio::test]
async fn an_agent_answers_each_message_and_is_gone_once_it_is_stopped() {
    let name = "an_agent_answers_each_message_and_is_gone_once_it_is_stopped";
    let Some(place) = place(name).await else { return };
    let node = Node::new(place, &[hello(HELLO_ENDS), hello("It does.")].concat());
    // The model is the node's own choice, so its CLI is asked what that name means there.
    node.start(None, "Write hi to hello.txt.");
    let did = node.until("turn_ended", 1).await;
    let folder = &did[1]["folder"];
    let mut all = vec![told(None, "Write hi to hello.txt."), started(folder)];
    all.extend(reads_hello(HELLO_ENDS));
    assert_eq!(did, all);
    let own = node.runs().join(node.session().to_string()).join("cwd");
    assert!(own.is_dir(), "it works in a new folder of its own");
    let named = fs::canonicalize(folder.as_str().unwrap()).unwrap();
    assert_eq!(named, fs::canonicalize(&own).unwrap(), "and its home knows where that is");

    let input = AgentInputId::from_parts(1, 1);
    node.ask(name::TELL, json!({"agent": agent(), "input": input, "text": "Does it say hi?"}));
    all.push(told(Some(input), "Does it say hi?"));
    all.extend(reads_hello("It does."));
    assert_eq!(node.until("turn_ended", 2).await, all, "the same session, another turn");

    node.ask(name::STOP, json!({"agent": agent()}));
    all.push(ended("stopped"));
    assert_eq!(node.until("ended", 1).await, all);
    assert!(node.jobs.is_empty(), "its process is gone by then");
    node.close().await;
    assert!(own.is_dir(), "what it made there stays");
}

#[tokio::test]
async fn an_agent_asks_its_home_through_its_own_shim_and_uses_no_tool_unchecked() {
    let name = "an_agent_asks_its_home_through_its_own_shim_and_uses_no_tool_unchecked";
    let Some(place) = place(name).await else { return };
    let node = Node::new(place, HOLD);
    node.start(Some(MODEL), "Run the build.");
    let did = node.until("said", 1).await;

    let write = |folder: &Path| json!({"file_path": folder.join("a.txt"), "content": "hi"});
    let own = Path::new(did[1]["folder"].as_str().unwrap());
    // Where a path really leads is not known on macOS yet, so a person is asked about each there.
    let known = cfg!(any(windows, target_os = "linux"));
    let in_its_own = node.decides("Write", &write(own), "toolu_03MeshTest").await;
    assert_eq!(in_its_own, if known { "none" } else { "ask" });
    let outside = write(&node.place);
    assert_eq!(node.decides("Write", &outside, "toolu_04MeshTest").await, "ask");
    let build = json!({"command": "cargo build"});
    assert_eq!(node.decides("Bash", &build, "toolu_05MeshTest").await, "ask");
    // Nothing opens this one, not even the bypass mode of its home.
    let other = node.decides("mcp__eileen__settings", &json!({}), "toolu_06MeshTest").await;
    assert_eq!(other, "deny");
    let question = json!({"question": "Which build?", "options": ["Debug", "Release"]});
    assert_eq!(node.decides("mcp__eileen__ask_user", &question, USE).await, "none");
    // The CLI asks about every tool, Eileen's own too, since the hook does not say for which it is.
    let hooks = node.file(SETTINGS_FILE)["hooks"]["PreToolUse"].take();
    assert_eq!((hooks.as_array().unwrap().len(), hooks[0].get("matcher")), (1, None), "{hooks}");

    let env = node.env();
    // Else a `cd` stays, and the next line starts in another folder than its request says.
    assert_eq!(env["CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR"], "1");
    // An answer may take half a day, and the CLI ends no call before that.
    assert_eq!(env["MCP_TOOL_TIMEOUT"], (12 * 60 * 60 * 1_000 + 30_000).to_string());
    assert_eq!(env["CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT"], "0");
    let mut shim = node.shim();
    shim.asks("tools/list", json!({})).await;
    let tools = shim.result().await["tools"].take();
    let names: Vec<_> = tools.as_array().unwrap().iter().map(|tool| &tool["name"]).collect();
    assert_eq!(names, ["ask_user", "approve"], "and none of the person's own sessions");
    let other = shim.calls("ask_user", &question, "toolu_02MeshTest").await;
    assert_eq!(other["isError"], true, "nobody checked that use: {other}");
    shim.asks("tools/call", called("ask_user", &question, USE)).await;
    let did = node.until("asked", 1).await;
    let parts = json!([{"text": "Which build?", "choices": ["Debug", "Release"]}]);
    assert_eq!(did.last(), Some(&json!({"kind": "asked", "parts": parts})));
    let answer = json!({"agent": agent(), "question": did.len(), "answers": ["Release"]});
    node.ask(name::ANSWER, answer);
    let content = json!([{"type": "text", "text": "Release"}]);
    assert_eq!(shim.result().await, json!({"content": content, "isError": false}));

    drop(shim);
    assert!(!node.jobs.is_empty(), "it is still at work when its computer closes");
    node.close().await;
}

/// A turn that waits, once it began, until it is interrupted. Then it goes on and ends in order.
fn waits() -> String {
    let lines: Vec<&str> = HELLO.lines().collect();
    let [prompt, init, .., last, result] = lines.as_slice() else { panic!("{HELLO}") };
    [prompt, init, STAYS, last, result].join("\n")
}

#[tokio::test]
async fn an_agent_that_can_ask_nobody_is_denied_at_once_and_works_on() {
    let name = "an_agent_that_can_ask_nobody_is_denied_at_once_and_works_on";
    let Some(place) = place(name).await else { return };
    let node = Node::new(place, &waits());
    node.start(Some(MODEL), "Push the fix.");
    node.until("started", 1).await;

    // The test gives this node its orders itself, so no computer is the agent's home.
    let push = json!({"command": "git push"});
    assert_eq!(node.decides("Bash", &push, USE).await, "ask");
    let asks = json!({"tool_name": "Bash", "input": push, "tool_use_id": USE});
    let mut shim = node.shim();
    shim.asks("tools/call", called("approve", &asks, USE)).await;
    let reply = shim.permission().await;
    assert_eq!(reply["behavior"], "deny");
    let why = reply["message"].as_str().unwrap();
    assert!(why.starts_with("This needs a person's yes, and nobody can give one now."), "{why}");
    assert!(why.contains("Go on without it, or ask with ask_user"), "{why}");
    drop(shim);

    let input = AgentInputId::from_parts(1, 1);
    node.ask(name::INTERRUPT, json!({"agent": agent(), "input": input}));
    let did = node.until("turn_ended", 1).await;
    let ended = json!({"kind": "turn_ended", "failed": false, "summary": HELLO_ENDS});
    assert_eq!(did[2..], [said(HELLO_ENDS), ended]);
    node.close().await;
}

#[tokio::test]
async fn a_dropped_run_leaves_no_program_that_is_still_starting() {
    let name = "a_dropped_run_leaves_no_program_that_is_still_starting";
    let Some(place) = place(name).await else { return };
    let node = Node::new(place, PENDING);
    node.start(Some(MODEL), "Run the build.");
    node.once(|| (!node.jobs.is_empty()).then_some(())).await;
    node.run.abort();
    // It would have had two minutes to start in.
    node.once(|| node.jobs.is_empty().then_some(())).await;
    let did = node.until("ended", 1).await;
    assert_eq!(did, [told(None, "Run the build."), ended("node_closed")]);
    node.host.close().await;
}

#[tokio::test]
async fn an_agent_gets_the_model_that_the_person_set_for_coding() {
    let name = "an_agent_gets_the_model_that_the_person_set_for_coding";
    let Some(place) = place(name).await else { return };
    let coding = KindRouting { route: None, model: Some("my-own".to_owned()), depth: None };
    let kinds = [(JobKind::Coding, coding)].into();
    let node = Node::with(place, HELLO, &RoutingConfig { kinds, ..RoutingConfig::default() });
    node.start(None, "Run the build.");
    let did = node.until("ended", 1).await;
    // No model has that name, so the agent does not start and says which one it was to have.
    let why = did[1]["summary"].as_str().unwrap();
    assert!(why.contains("knows no model \"my-own\""), "{why}");
    node.close().await;
}

#[tokio::test]
async fn no_two_nodes_have_one_pipe_whether_they_have_a_door_or_not() {
    let name = "no_two_nodes_have_one_pipe_whether_they_have_a_door_or_not";
    let Some(place) = place(name).await else { return };
    let node = Node::new(place, HELLO);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let (data, redactor) = (node.place.join("other"), Arc::new(Redactor::new()));
    let jobs = Jobs::new();
    let another = |number, name: &str, door| {
        let session = SessionId::from_parts(number, id().into());
        let root =
            Root { data_dir: &data, session, redactor: &redactor, clock: &clock, jobs: &jobs };
        make(&root, &data, &RoutingConfig::default(), pipe(name), door, None)
    };
    for door in [Some(door()), None] {
        let Err(same) = another(2, "test", door) else { panic!("one for both") };
        assert_eq!(MeshError::from(same), MeshError::EileenRuns);
    }
    let (calls, mut taken) = channel::bounded("test.calls", NonZeroUsize::MIN);
    let _open = another(2, "other", Some(Door { calls, ..door() })).expect("another name");
    assert_eq!(taken.try_recv(), Err(TryRecvError::Empty), "its hub can hand calls on");
    let _shut = another(3, "third", None).expect("a third name");
    node.close().await;
}

/// Runs an agent whose CLI plays `script`, until it is gone, and gives what came after its start.
async fn gone(place: PathBuf, script: &str) -> Vec<Value> {
    let node = Node::new(place, script);
    node.start(Some(MODEL), "Run the build.");
    let mut did = node.until("ended", 1).await;
    node.close().await;
    assert_eq!(did[..2], [told(None, "Run the build."), started(&did[1]["folder"])]);
    did.split_off(2)
}

#[tokio::test]
async fn an_agent_whose_program_ends_in_its_turn_says_so() {
    let name = "an_agent_whose_program_ends_in_its_turn_says_so";
    let Some(place) = place(name).await else { return };
    let did = gone(place, CRASH).await;
    assert_eq!(did[0], said("Running the build"));
    let why = "Claude ended in the middle of its turn (exit code 3).";
    let last = [json!({"kind": "turn_ended", "failed": true, "summary": why}), ended("exited")];
    assert_eq!(did[2..], last, "after its tool");
}

/// A policy on a computer can switch the CLI's hooks off. Then it asks none, as the stub does.
#[tokio::test]
async fn an_agent_whose_tool_ran_without_a_hook_is_ended() {
    let name = "an_agent_whose_tool_ran_without_a_hook_is_ended";
    let Some(place) = place(name).await else { return };
    let did = gone(place, HELLO).await;
    let [.., done, turn_ended, last] = did.as_slice() else { panic!("{did:?}") };
    assert_eq!((&done["kind"], &done["ok"]), (&json!("tool_done"), &json!(true)));
    assert_eq!((&turn_ended["failed"], last), (&json!(true), &ended("stopped")));
    let why = turn_ended["summary"].as_str().unwrap();
    assert!(why.starts_with("Claude ran a tool that Eileen had not allowed"), "{why}");
    assert!(why.contains("disableAllHooks"), "{why}");
}

/// The end of a turn whose call to the model failed because nobody is signed in.
fn signed_out() -> String {
    let result = json!({"type": "result", "subtype": "success", "is_error": true, "num_turns": 0,
        "duration_ms": 120, "duration_api_ms": 0, "api_error_status": null,
        "result": "Failed to authenticate: OAuth session expired and could not be refreshed"});
    json!({"kind": "event", "json": result}).to_string()
}

/// Checks that an agent's home was told to sign in there, and that the agent is gone.
fn says_to_sign_in(did: &[Value]) {
    let [turn_ended, last] = did else { panic!("{did:?}") };
    assert_eq!(turn_ended["failed"], true);
    let why = turn_ended["summary"].as_str().unwrap();
    assert!(why.contains("not signed in on the agent's computer"), "{why}");
    assert_eq!(*last, ended("sign_in"));
}

#[tokio::test]
async fn an_agent_without_a_sign_in_says_what_to_do() {
    let name = "an_agent_without_a_sign_in_says_what_to_do";
    let Some(place) = place(name).await else { return };
    let result = signed_out();
    let script: Vec<&str> = HELLO.lines().take(2).chain([result.as_str()]).collect();
    says_to_sign_in(&gone(place, &script.join("\n")).await);
}

#[tokio::test]
async fn an_agent_says_so_too_when_its_signed_out_cli_writes_no_init() {
    let name = "an_agent_says_so_too_when_its_signed_out_cli_writes_no_init";
    let Some(place) = place(name).await else { return };
    let lines: Vec<&str> = HELLO.lines().collect();
    let [prompt, init, ..] = lines.as_slice() else { panic!("{HELLO}") };
    // The stub reads which servers to connect from the init, and never comes to write it.
    let script = [prompt, signed_out().as_str(), STAYS, init].join("\n");
    let node = Node::new(place, &script);
    node.start(Some(MODEL), "Run the build.");
    let did = node.until("ended", 1).await;
    node.close().await;
    assert_eq!(did[0], told(None, "Run the build."));
    says_to_sign_in(&did[1..]);
}
