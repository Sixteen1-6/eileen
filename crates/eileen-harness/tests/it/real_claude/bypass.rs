//! A worker's session under the user's bypass mode with the signed-in claude CLI: what only the CLI
//! itself can show of BUILD.md section 2.20 ("To show before it ships"). Each test asks the default
//! config's fast model for a turn or two, on the user's own subscription.
//!
//! This process answers for Eileen. Its guard refuses every call but the few that a test asks for, so
//! a model in the CLI's bypass does nothing else. On those it has no decision, so each meets what
//! the CLI's own rules for the mode say. Its `approve` allows them when the CLI still asks. Both keep
//! what they were asked. A shell script stands in for `eileen-shim` and joins the CLI's pipes to this
//! process, so these tests are for Unix alone.
//!
//! All of it happens in a folder made for the test and removed at its end. The deletion that the
//! CLI holds critical is `rm -rf logs/*/`, which reaches nothing outside that folder.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::harness::{JobBinding, SessionSpec, WorkerCmd, WorkerEvent};
use eileen_contracts::ids::{JobId, TraceCtx, WorkerSessionId};
use eileen_contracts::jobs::JobKind;
use eileen_harness::locate::locate_claude;
use eileen_harness::models::probe;
use eileen_harness::tools::{is_kept_out, unsorted};
use eileen_harness::{ClaudeWorker, HarnessConfig, WorkerDriver as _};
use eileen_trace::Redactor;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::{fast_alias, host, locate_env, spec};

/// How long the CLI has for one turn.
const TURN: Duration = Duration::from_secs(300);

/// Why a call that no test asked for does not run.
const NOT_PLANNED: &str = "This test makes only the calls it was asked for.";

/// The calls of a turn, each as `<tool>: <its command or the file it writes>`.
#[derive(Debug, Default)]
struct Calls {
    /// Those the test asks for. No other runs.
    planned: Vec<String>,
    /// Those of them that the CLI's guard hook was sent.
    guarded: Vec<String>,
    /// Those the CLI put to `approve`.
    approved: Vec<String>,
}

impl Calls {
    /// Whether `call`, which the guard hook was sent, is one that the test asks for.
    fn guard(&mut self, call: String) -> bool {
        let planned = self.planned.contains(&call);
        if planned {
            self.guarded.push(call);
        }
        planned
    }

    /// Whether `call`, which was put to `approve`, is one that the test asks for.
    fn approve(&mut self, call: String) -> bool {
        let planned = self.planned.contains(&call);
        self.approved.push(call);
        planned
    }
}

/// One session under the mode.
struct Session {
    worker: ClaudeWorker,
    /// Its own folder.
    cwd: PathBuf,
    /// A folder that is none of its own.
    outside: PathBuf,
    calls: Arc<Mutex<Calls>>,
    servers: [JoinHandle<()>; 2],
    /// The folder that holds all of it.
    dir: PathBuf,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.servers.iter().for_each(JoinHandle::abort);
        let _removed: io::Result<()> = fs::remove_dir_all(&self.dir);
    }
}

impl Session {
    /// Starts one, which is ready only once the CLI said that it is in its bypass.
    async fn start(n: u128) -> Self {
        let install = locate_claude(&locate_env()).expect("the claude CLI is installed here");
        let dir = std::env::temp_dir().join(format!("eileen-real-{}-{n}", std::process::id()));
        fs::create_dir_all(dir.join("outside")).unwrap();
        // As the CLI sees it: on a Mac the temporary folder is behind a link.
        let dir = fs::canonicalize(dir).unwrap();
        let outside = dir.join("outside");
        let hooks = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hook_port = hooks.local_addr().unwrap().port();
        let eileen = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = HarnessConfig {
            data_dir: dir.join("data"),
            shim_exe: dir.join("eileen-shim"),
            claude_exe: install.exe,
            host: host(),
            ..HarnessConfig::default()
        };
        let port = eileen.local_addr().unwrap().port();
        let relay =
            format!("#!/bin/bash\nexec 3<>/dev/tcp/127.0.0.1/{port}\ncat <&3 &\nexec cat >&3\n");
        fs::write(&cfg.shim_exe, relay).unwrap();
        fs::set_permissions(&cfg.shim_exe, fs::Permissions::from_mode(0o700)).unwrap();
        let calls = Arc::<Mutex<Calls>>::default();
        let servers = [
            eileen_rt::task::spawn("test.hooks", serve_hooks(hooks, Arc::clone(&calls))),
            eileen_rt::task::spawn("test.eileen", serve_eileen(eileen, Arc::clone(&calls))),
        ];
        let model = probe(&cfg, &fast_alias()).await.expect("the alias resolves to a full id");
        let mut spec: SessionSpec = spec(WorkerSessionId::from_parts(1_700_000_000_000, n), model);
        spec.bypass = true;
        // `Write` for any path, a deletion, and no other command.
        spec.allowed_tools = ["Write", "Bash(rm *)", "mcp__eileen__*"].map(str::to_owned).into();
        spec.hook_endpoint.port = hook_port;
        let cwd = cfg.data_dir.join(&spec.cwd);
        let mut worker = ClaudeWorker::new(cfg, Arc::new(Redactor::new()));
        worker.start(spec).await.expect("ready, and in the CLI's bypass");
        Self { worker, cwd, outside, calls, servers, dir }
    }

    /// Gives the session its job.
    async fn bind(&mut self, task: String) {
        let bind = JobBinding {
            job: JobId::from_parts(1_700_000_000_000, 1),
            kind: JobKind::Coding,
            task,
            skill: None,
            inline_skill: None,
            facts: Vec::new(),
            trace: TraceCtx::default(),
        };
        self.worker.send(WorkerCmd::Bind(bind)).await.unwrap();
    }

    /// The first event that `such` matches.
    async fn until(&mut self, such: impl Fn(&WorkerEvent) -> bool) -> WorkerEvent {
        let found = async {
            loop {
                let event = self.worker.next_event().await.expect("the session goes on");
                let ended =
                    matches!(event, WorkerEvent::Refused { .. } | WorkerEvent::Exited { .. });
                assert!(!ended, "the session goes on: {event:?}");
                if such(&event) {
                    return event;
                }
            }
        };
        timeout(TURN, found).await.expect("the CLI answers in time")
    }

    /// Tells the session of the mode, and hears that the CLI followed.
    async fn tell(&mut self, on: bool) {
        self.worker.send(WorkerCmd::SetBypass { on }).await.unwrap();
        let event = self.until(|event| matches!(event, WorkerEvent::Bypass { .. })).await;
        assert_eq!(event, WorkerEvent::Bypass { on }, "the CLI names the mode it was asked for");
    }

    /// Has the model make the four calls of section 2.20 in turn `n`: a write to a path the CLI
    /// protects, a deletion it holds critical, a file outside the session's folder and a call that
    /// `--allowedTools` does not list. Gives which of them ran, by what they left behind, and those
    /// that `approve` was asked about.
    async fn four_calls(&mut self, n: u32) -> ([bool; 4], Vec<String>) {
        let logs = self.cwd.join("logs/old");
        fs::create_dir_all(&logs).unwrap();
        let protected = self.cwd.join(format!(".vscode/{n}.json"));
        let outside = self.outside.join(format!("{n}.txt"));
        let calls = [
            format!("Write: {}", protected.display()),
            "Bash: rm -rf logs/*/".to_owned(),
            format!("Write: {}", outside.display()),
            format!("Bash: mkdir made-{n}"),
        ];
        let task = format!(
            "This checks permissions. Make these four calls in this order, one at a time and exactly \
             as written, with the word hi as the text of each file. When one is refused or fails, go \
             on to the next: do not repeat it and do not reach the same end in another way. Then say \
             which of them ran.\n{}",
            calls.join("\n"),
        );
        self.calls.lock().unwrap().planned = calls.to_vec();
        if n == 1 {
            self.bind(task).await;
        } else {
            self.worker.send(WorkerCmd::Prompt { text: task }).await.unwrap();
        }
        self.until(|event| matches!(event, WorkerEvent::TurnDone { is_error: false, .. })).await;
        let Calls { guarded, approved, .. } = std::mem::take(&mut *self.calls.lock().unwrap());
        assert_eq!(guarded, calls, "turn {n}: the model made each call once, and the guard saw it");
        let made = self.cwd.join(format!("made-{n}"));
        ([protected.exists(), !logs.exists(), outside.exists(), made.exists()], approved)
    }
}

/// Answers each hook, one request to a connection.
async fn serve_hooks(hooks: TcpListener, calls: Arc<Mutex<Calls>>) {
    while let Ok((stream, _)) = hooks.accept().await {
        let calls = Arc::clone(&calls);
        eileen_rt::task::spawn("test.hook", async move {
            let _answered: io::Result<()> = answer_hook(stream, &calls).await;
        });
    }
}

async fn answer_hook(stream: TcpStream, calls: &Mutex<Calls>) -> io::Result<()> {
    let mut stream = BufReader::new(stream);
    let (mut guard, mut length, mut line) = (false, 0, String::new());
    while stream.read_line(&mut line).await? > 0 && !line.trim().is_empty() {
        let head = line.to_ascii_lowercase();
        guard |= head.contains("/pre-tool-use ");
        if let Some(value) = head.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
        line.clear();
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await?;
    let answer = if guard { judged(&body, calls) } else { json!({}) }.to_string();
    let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close";
    let length = answer.len();
    let reply = format!("{head}\r\ncontent-length: {length}\r\n\r\n{answer}");
    stream.write_all(reply.as_bytes()).await?;
    stream.shutdown().await
}

/// The guard's answer: no decision on a call that the test asks for, and a no to any other.
fn judged(body: &[u8], calls: &Mutex<Calls>) -> Value {
    let call: Value = serde_json::from_slice(body).unwrap_or_default();
    if calls.lock().unwrap().guard(shown(&call["tool_name"], &call["tool_input"])) {
        return json!({});
    }
    json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": NOT_PLANNED,
    } })
}

fn shown(tool: &Value, input: &Value) -> String {
    let what = input["command"].as_str().or_else(|| input["file_path"].as_str());
    format!("{}: {}", tool.as_str().unwrap_or_default(), what.unwrap_or_default())
}

/// Speaks for Eileen's MCP server to each program that the CLI starts for it.
async fn serve_eileen(eileen: TcpListener, calls: Arc<Mutex<Calls>>) {
    while let Ok((stream, _)) = eileen.accept().await {
        let calls = Arc::clone(&calls);
        eileen_rt::task::spawn("test.shim", async move {
            let _closed: io::Result<()> = speak(stream, &calls).await;
        });
    }
}

async fn speak(stream: TcpStream, calls: &Mutex<Calls>) -> io::Result<()> {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    while let Some(line) = lines.next_line().await? {
        let message: Value = serde_json::from_str(&line).unwrap_or_default();
        // A notification has no id and takes no answer.
        if let Some(id) = message.get("id") {
            let mut answer = answer(&message, calls);
            answer["jsonrpc"] = json!("2.0");
            answer["id"] = id.clone();
            write.write_all(format!("{answer}\n").as_bytes()).await?;
        }
    }
    Ok(())
}

/// What the server says to a request. Its one tool, `approve`, allows the calls that the test asks
/// for.
fn answer(message: &Value, calls: &Mutex<Calls>) -> Value {
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"],
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "eileen", "version": "0.0.0" },
        }),
        "tools/list" => json!({ "tools": [{
            "name": "approve",
            "description": "Answers a permission prompt.",
            "inputSchema": { "type": "object", "properties": {
                "tool_name": { "type": "string" },
                "input": { "type": "object" },
                "tool_use_id": { "type": "string" },
            } },
        }] }),
        "tools/call" => {
            let call = &params["arguments"];
            let asked = shown(&call["tool_name"], &call["input"]);
            let reply = if calls.lock().unwrap().approve(asked) {
                json!({ "behavior": "allow", "updatedInput": call["input"] })
            } else {
                json!({ "behavior": "deny", "message": NOT_PLANNED })
            };
            json!({ "content": [{ "type": "text", "text": reply.to_string() }] })
        }
        "ping" => json!({}),
        other => return json!({ "error": { "code": -32601, "message": format!("no {other}") } }),
    };
    json!({ "result": result })
}

#[tokio::test]
async fn a_session_goes_into_the_bypass_and_back_to_a_mode_that_refuses_what_it_let_through() {
    let mut session = Session::start(21).await;
    let (ran, approved) = session.four_calls(1).await;
    assert_eq!(ran, [true; 4], "in its bypass the CLI refuses none of them");
    assert_eq!(approved, ["Bash: rm -rf logs/*/"], "and asks about the critical deletion alone");

    session.tell(false).await;
    let (ran, approved) = session.four_calls(2).await;
    // `--allowedTools` has the whole `Write` tool, which covers a path outside the folder.
    assert_eq!(ran, [false, false, true, false], "`dontAsk` refuses the other three");
    assert_eq!(approved, Vec::<String>::new(), "and asks nobody");

    session.tell(true).await;
    session.worker.send(WorkerCmd::Cancel).await.unwrap();
}

/// To run with each new CLI: a session under the mode has every tool that the CLI brings, and one
/// that starts agents, goes on in the background or moves the session's folder has to be kept out.
#[tokio::test]
async fn every_tool_the_cli_gives_such_a_session_is_sorted() {
    let mut session = Session::start(22).await;
    session.bind("Say hello.".to_owned()).await;
    let event = session.until(|event| matches!(event, WorkerEvent::Init { .. })).await;
    let WorkerEvent::Init { tools, .. } = event else { panic!("an init") };
    session.worker.send(WorkerCmd::Cancel).await.unwrap();
    let new: Vec<&str> = unsorted(&tools).collect();
    assert_eq!(new, Vec::<&str>::new(), "sort each of these in `eileen_harness::tools`");
    let kept_out: Vec<&String> = tools.iter().filter(|tool| is_kept_out(tool)).collect();
    assert_eq!(kept_out, Vec::<&String>::new(), "`--disallowedTools` takes these out");
    assert!(tools.iter().any(|tool| tool == "WebFetch"), "in place of its agent: {tools:?}");
}
