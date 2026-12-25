//! Slice S1's Claude job (BUILD.md section 6.4) in the real `eileen run`: a spoken request that the
//! brain hands to a worker, the worker's file, and the job's end said aloud. The programs, the
//! recording and the stop are those of `tests/common/conversation.rs`.
//!
//! - **What is real**: `eileen`, `eileen-speech` with its stub engines, `eileen-shim`, the files
//!   and the environment that Eileen gives each session, its hooks endpoint, its dispatcher, the
//!   check of who calls both, and the path probe. What is played is the claude CLI.
//! - **The CLI** is `eileen-stub-harness`, which writes what a model says and uses no tool. So a
//!   script in its place ([`CLAUDE`]) becomes this test binary again, as [`as_the_cli`], in the
//!   same process, the one Eileen started and the root of the session's job. That runs the stub
//!   below it, passes the two sides' lines on, and starts the shim that the session's MCP file
//!   names, whose tools it lists. For each `tool_use` the stub writes, it expects the command line
//!   to give the session that tool (`--tools`, `--allowedTools`, `--disallowedTools`,
//!   `--permission-mode`), posts the `PreToolUse` hook that the session's settings name, with the
//!   variables that the hook's `allowedEnvVars` lists, and only when the answer is `{}` uses the
//!   tool: one of Eileen's own through the shim, and `Write` by writing the file.
//! - **What the stand-in leaves out**: the CLI's other flags, settings and hooks, and the
//!   `server/discover` it opens the shim with. That the real CLI reads the rest as this does is
//!   not shown here.
//! - **The turn stays open for the tool.** After a `tool_use` the stub's script waits for a user's
//!   line (`await_user`), which here is the tool's result: the helper writes that line to Eileen
//!   and to the stub alike. So nothing waits for a length of time, and a tool that never answers
//!   holds its turn open, as it does in the CLI.
//! - **Two scripts.** Every process of a run is given the one script of `--stub-harness`, so the
//!   helper names the session's own by `--stub-script`, which the stub takes first: the worker's
//!   where the MCP file has the shim say `worker`. The harness's question for its models comes with
//!   no MCP file, and goes to the stub as it is.
//! - **Where the file is.** In `run/<session>/cwd` of the data folder: a run with a data folder of
//!   its own makes nothing in the home, where a general job of a usual run has its folder.

use std::env::{current_dir, var, var_os, vars};
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::PathBuf;

use eileen_supervisor::{Child, ChildSpec, spawn};
use rustix::process::Signal;
use serde_json::{Value, json};
use tokio::io::{
    AsyncBufReadExt as _, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader, Lines,
};
use tokio::net::TcpStream;
use tokio::net::unix::pipe;
use tokio::process::{ChildStdin, ChildStdout};
use tokio::time::timeout;

use crate::conversation::{BRAIN, HANG};

/// The run's folder, where [`CLAUDE`] stands in its `bin`, for [`as_the_cli`].
const PLACE: &str = "EILEEN_JOB_TEST_PLACE";
/// The MCP file and the settings file of the session, by the command line Eileen gave it.
const MCP: &str = "EILEEN_JOB_TEST_MCP";
const SETTINGS: &str = "EILEEN_JOB_TEST_SETTINGS";
/// What that command line says of the session's tools: the built-in ones it has, the ones it may
/// use unasked, the ones it may not, and what becomes of the rest.
const TOOLS: &str = "EILEEN_JOB_TEST_TOOLS";
const ALLOWED: &str = "EILEEN_JOB_TEST_ALLOWED";
const DISALLOWED: &str = "EILEEN_JOB_TEST_DISALLOWED";
const MODE: &str = "EILEEN_JOB_TEST_MODE";
/// The name beside `eileen` of this test binary.
const HELPER: &str = "as-the-cli";
/// Stands beside `eileen` for the stub (the module doc). The CLI's stdout goes on as descriptor 3,
/// since libtest writes lines of its own to the helper's.
const CLAUDE: &str = r#"#!/bin/sh
bin="${0%/*}"
flag=
for arg; do
  case "$flag" in
    --mcp-config) export EILEEN_JOB_TEST_MCP="$arg" ;;
    --settings) export EILEEN_JOB_TEST_SETTINGS="$arg" ;;
    --tools) export EILEEN_JOB_TEST_TOOLS="$arg" ;;
    --allowedTools) export EILEEN_JOB_TEST_ALLOWED="$arg" ;;
    --disallowedTools) export EILEEN_JOB_TEST_DISALLOWED="$arg" ;;
    --permission-mode) export EILEEN_JOB_TEST_MODE="$arg" ;;
  esac
  flag="$arg"
done
[ -n "$EILEEN_JOB_TEST_MCP" ] || exec "$bin/eileen-brain" "$@"
export EILEEN_JOB_TEST_PLACE="${bin%/*}"
exec "$bin/as-the-cli" run_job::as_the_cli --exact --nocapture 3>&1 >/dev/null 2>>"$bin/said-wrong"
"#;
/// What the helpers write to stderr, beside [`CLAUDE`]: the run's log keeps only its length.
const WRONG: &str = "bin/said-wrong";
/// What starts the names of Eileen's own tools in a session.
const EILEENS: &str = "mcp__eileen__";

/// The session of the CLI that this process stands in for.
struct Cli {
    /// The run's folder.
    place: PathBuf,
    /// `eileen` in the session's MCP file.
    server: Value,
    /// The `PreToolUse` hook in its settings file.
    hook: Value,
}

impl Cli {
    /// The one whose files [`CLAUDE`] names, or `None` in a run of the tests.
    fn new() -> Option<Self> {
        let place = PathBuf::from(var_os(PLACE)?);
        let read = |name| -> Value {
            serde_json::from_str(&fs::read_to_string(var(name).unwrap()).unwrap()).unwrap()
        };
        let server = read(MCP)["mcpServers"]["eileen"].take();
        let hook = read(SETTINGS)["hooks"]["PreToolUse"][0]["hooks"][0].take();
        Some(Self { place, server, hook })
    }

    /// `worker` or `brain`, as the session's shim is to say it.
    fn role(&self) -> &str {
        let args = self.server["args"].as_array().unwrap();
        args[args.iter().position(|arg| arg == "--role").unwrap() + 1].as_str().unwrap()
    }

    /// Plays the role's script, and uses each tool that it names.
    async fn plays(&self) {
        let mut shim = Shim::starts(&self.server).await;
        let script = self.place.join(format!("{}.ndjson", self.role()));
        let stub = ChildSpec::new("test.stub", self.place.join("bin").join(BRAIN));
        let stub = stub.args(["--stub-script".into(), script.into_os_string()]);
        let mut stub = spawn(&ChildSpec { raw_stderr: true, ..stub }).unwrap();
        let mut says = BufReader::new(stub.take_stdout().unwrap()).lines();
        let mut to_stub = stub.take_stdin();
        // Opened again, so that nothing blocks on them: a thread in a read would outlive the
        // runtime.
        let stdin = pipe::OpenOptions::new().open_receiver("/proc/self/fd/0").unwrap();
        let mut told = BufReader::new(stdin).lines();
        let mut stdout = pipe::OpenOptions::new().open_sender("/proc/self/fd/3").unwrap();
        loop {
            tokio::select! {
                line = told.next_line(), if to_stub.is_some() => match line.unwrap() {
                    Some(line) => write(to_stub.as_mut().unwrap(), &line).await,
                    // Eileen has no more to say, and so neither has the stub's stdin.
                    None => to_stub = None,
                },
                line = says.next_line() => {
                    let Some(line) = line.unwrap() else { break };
                    write(&mut stdout, &line).await;
                    let Some(used) = tool_use(&line) else { continue };
                    let result = self.uses(&used, &mut shim).await.to_string();
                    write(&mut stdout, &result).await;
                    if let Some(to_stub) = &mut to_stub {
                        write(to_stub, &result).await;
                    }
                }
            }
        }
        let mut why = String::new();
        stub.take_stderr().unwrap().read_to_string(&mut why).await.unwrap();
        let ended = stub.wait().await.unwrap();
        // A session that Eileen kills loses what is below its root first, and on a busy machine the
        // root may run on for a moment (`crates/eileen-supervisor/src/linux/tree.rs`).
        let killed = ended.signal() == Some(Signal::KILL.as_raw());
        assert!(ended.success() || killed, "the stub: {ended:?}: {why}");
    }

    /// Uses the tool that `used` names, when its hook lets it, notes both, and answers the line
    /// that gives the model the result.
    async fn uses(&self, used: &Value, shim: &mut Shim) -> Value {
        let (tool, input) = (used["name"].as_str().unwrap(), &used["input"]);
        expects_given(tool);
        let answer = self.asks(used).await;
        let (result, is_error) = if answer != json!({}) {
            (text(&answer["hookSpecificOutput"]["permissionDecisionReason"]), true)
        } else if let Some(own) = tool.strip_prefix(EILEENS) {
            let result = shim.calls(own, used).await;
            (text(&result["content"][0]["text"]), result["isError"] != false)
        } else {
            assert_eq!(tool, "Write", "the one tool of the CLI's that a script here uses");
            let file = current_dir().unwrap().join(input["file_path"].as_str().unwrap());
            fs::write(file, input["content"].as_str().unwrap()).unwrap();
            ("The file has been created.".to_owned(), false)
        };
        let note = json!({"session": var("EILEEN_SESSION_ID").unwrap(), "tool": tool,
            "input": input, "answer": answer, "result": result, "is_error": is_error});
        let notes = self.place.join(format!("{}.notes", self.role()));
        let mut notes = OpenOptions::new().create(true).append(true).open(notes).unwrap();
        writeln!(notes, "{note}").unwrap();
        let block = json!({"type": "tool_result", "tool_use_id": used["id"], "content": result,
            "is_error": is_error});
        json!({"type": "user", "message": {"role": "user", "content": [block]},
            "parent_tool_use_id": null})
    }

    /// Posts the session's `PreToolUse` hook for `used`, and answers what it is answered.
    async fn asks(&self, used: &Value) -> Value {
        let url = self.hook["url"].as_str().unwrap();
        let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let body = json!({"session_id": "a3b57c79-73b3-485d-8511-c5ae9b1cdac5",
            "cwd": current_dir().unwrap(), "permission_mode": var(MODE).unwrap(),
            "hook_event_name": "PreToolUse", "tool_name": used["name"],
            "tool_input": used["input"], "tool_use_id": used["id"]})
        .to_string();
        let allowed = self.hook["allowedEnvVars"].as_array().unwrap();
        let mut headers = String::new();
        for (name, value) in self.hook["headers"].as_object().unwrap() {
            // One that the hook does not allow stays unread, and Eileen refuses the request.
            let value = allowed.iter().fold(text(value), |value, name| {
                let name = name.as_str().unwrap();
                let is = var(name).unwrap();
                value.replace(&format!("${{{name}}}"), &is).replace(&format!("${name}"), &is)
            });
            headers = format!("{headers}{name}: {value}\r\n");
        }
        let request = format!(
            "POST /{path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n{headers}\r\n{body}",
            body.len()
        );
        let mut conn = TcpStream::connect(host).await.unwrap();
        conn.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        timeout(HANG, conn.read_to_string(&mut answer)).await.expect("a hang").unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        serde_json::from_str(body).unwrap()
    }
}

/// Eileen's MCP server, which runs as long as its session.
struct Shim {
    /// Its stdin, with whose end it ends.
    asks: ChildStdin,
    replies: Lines<BufReader<ChildStdout>>,
    /// The number of the last request.
    last: u64,
    /// The names of the tools it lists.
    tools: Vec<String>,
    _process: Child,
}

impl Shim {
    /// Starts `server`, the session's MCP file's, and asks it for its tools.
    async fn starts(server: &Value) -> Self {
        let args = server["args"].as_array().unwrap().iter().map(|arg| arg.as_str().unwrap());
        let env = server["env"].as_object().unwrap().iter();
        let env = env.map(|(name, value)| {
            let value = vars()
                .fold(text(value), |value, (name, is)| value.replace(&format!("${{{name}}}"), &is));
            (name, value)
        });
        let shim = ChildSpec::new("test.shim", server["command"].as_str().unwrap());
        let mut process = spawn(&shim.args(args).envs(env)).unwrap();
        let asks = process.take_stdin().unwrap();
        let replies = BufReader::new(process.take_stdout().unwrap()).lines();
        let mut shim = Self { asks, replies, last: 0, tools: Vec::new(), _process: process };
        let hello = json!({"protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "claude-code", "version": "2.1.304"}});
        let server = shim.asks("initialize", &hello).await;
        assert!(server["capabilities"]["tools"].is_object(), "a server with tools: {server}");
        let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        write(&mut shim.asks, &ready.to_string()).await;
        let listed = shim.asks("tools/list", &json!({})).await;
        shim.tools =
            listed["tools"].as_array().unwrap().iter().map(|tool| text(&tool["name"])).collect();
        shim
    }

    /// Calls Eileen's own `tool` for `used`, and answers the result.
    async fn calls(&mut self, tool: &str, used: &Value) -> Value {
        assert!(self.tools.iter().any(|listed| listed == tool), "no {tool}: {:?}", self.tools);
        let call = json!({"name": tool, "arguments": used["input"],
            "_meta": {"claudecode/toolUseId": used["id"]}});
        self.asks("tools/call", &call).await
    }

    /// The result of one request.
    async fn asks(&mut self, method: &str, params: &Value) -> Value {
        self.last += 1;
        let ask = json!({"jsonrpc": "2.0", "id": self.last, "method": method, "params": params});
        write(&mut self.asks, &ask.to_string()).await;
        loop {
            let line = timeout(HANG, self.replies.next_line()).await.expect("a hang").unwrap();
            let mut reply: Value = serde_json::from_str(&line.expect("the shim ended")).unwrap();
            // Anything else is a notification.
            if reply["id"] == self.last {
                return reply["result"].take();
            }
        }
    }
}

/// Expects the session's command line to give it `tool`: a built-in one is among its tools, and
/// either kind among the ones it may use unasked, without which this mode refuses it.
fn expects_given(tool: &str) {
    let has = |list, tool: &str| var(list).unwrap().split(',').any(|listed| listed == tool);
    let own = tool.starts_with(EILEENS);
    assert!(own || has(TOOLS, tool), "--tools has no {tool}: {:?}", var(TOOLS));
    let allowed = has(ALLOWED, tool) || (own && has(ALLOWED, &format!("{EILEENS}*")));
    assert!(allowed, "--allowedTools has no {tool}: {:?}", var(ALLOWED));
    assert!(!has(DISALLOWED, tool), "--disallowedTools has {tool}");
    assert_eq!(var(MODE).unwrap(), "dontAsk", "--permission-mode");
}

/// The text that `value` is.
fn text(value: &Value) -> String {
    value.as_str().unwrap_or_else(|| panic!("no text: {value}")).to_owned()
}

/// The `tool_use` that the stream's `line` holds, if it holds one.
fn tool_use(line: &str) -> Option<Value> {
    let line: Value = serde_json::from_str(line).unwrap();
    let blocks = line["message"]["content"].as_array()?;
    blocks.iter().find(|block| block["type"] == "tool_use").cloned()
}

async fn write(to: &mut (impl AsyncWrite + Unpin), line: &str) {
    to.write_all(format!("{line}\n").as_bytes()).await.unwrap();
}

/// The CLI's side: nothing unless [`CLAUDE`] started this binary for a session.
#[tokio::test]
async fn as_the_cli() {
    if let Some(cli) = Cli::new() {
        cli.plays().await;
    }
}

mod e2e {
    use std::ffi::OsStr;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::path::{Path, PathBuf};

    use eileen_audio::WavClip;
    use eileen_dbus_linux::testing::PrivateBus;
    use serde_json::{Value, json};
    use tokio::task::yield_now;
    use tokio::time::timeout;

    use super::{CLAUDE, HELPER, WRONG};
    use crate::conversation::{BRAIN, Folder, HANG, Run, SCRIPT, STUB, Sockets, is_talk, programs};

    /// What the speech process hears, slice S1's own words.
    const ASKS: &str = "Eileen, create a file called hello dot txt containing hi.";
    /// What the brain says of the job it started, in the two parts its script writes it in.
    const STARTED: [&str; 2] = ["I started ", "that job."];
    /// The worker's turn, whose one tool is `Bash`, which no job may use yet.
    const HELLO: &str = include_str!("../../../../tests/harness-scripts/worker-hello.ndjson");
    /// How it ends.
    const CREATED: &str = "Created hello.txt containing hi.";
    /// The stub waits here for a user's line.
    const AWAITS: &str = r#"{"kind":"await_user"}"#;

    /// The model uses `tool`, and goes on once it has the result.
    fn uses(id: &str, tool: &str, input: &Value) -> String {
        let block = json!({"type": "tool_use", "id": id, "name": tool, "input": input});
        let used = json!({"kind": "event", "json": {"type": "assistant", "parent_tool_use_id": null,
            "message": {"type": "message", "role": "assistant", "content": [block]}}});
        format!("{used}\n{AWAITS}")
    }

    /// The brain's script: the conversation's, whose first turn starts a job before it answers.
    fn brain() -> String {
        let [first, second] = STARTED;
        let answers = SCRIPT.replace("It is half past three.", &STARTED.concat());
        let answers = answers.replace("It is ", first).replace("half past three.", second);
        let job = json!({"kind": "general", "title_hint": "hello file",
            "task": "Create a file called hello.txt containing hi."});
        let mut lines: Vec<String> = answers.lines().map(str::to_owned).collect();
        // After the wait for the user and the turn's init.
        lines.insert(2, uses("toolu_01JobDispatch", "mcp__eileen__jobs_dispatch", &job));
        lines.join("\n")
    }

    /// The worker's script: the job's file, then one beside the job's folder.
    fn worker() -> String {
        let lines: Vec<&str> = HELLO.lines().collect();
        let [prompt, init, says, _delay, _used, _done, answer, result] = lines[..] else {
            panic!("{HELLO}")
        };
        let write = |id, path| uses(id, "Write", &json!({"file_path": path, "content": "hi"}));
        let (own, other) =
            (write("toolu_01Hello", "hello.txt"), write("toolu_02Other", "../b.txt"));
        [prompt, init, says, &own, &other, answer, result].join("\n")
    }

    /// Puts [`CLAUDE`] in the stub's place, with its two scripts and this test binary beside it.
    fn plays_claude(folder: &Folder) {
        let stub = folder.file("bin").join(STUB);
        fs::write(&stub, CLAUDE).unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
        symlink(std::env::current_exe().unwrap(), folder.file("bin").join(HELPER)).unwrap();
        fs::write(folder.file("brain.ndjson"), brain()).unwrap();
        fs::write(folder.file("worker.ndjson"), worker()).unwrap();
    }

    /// Waits until `there` is so of the run in `folder`, within [`HANG`].
    async fn until(what: &str, folder: &Folder, there: impl Fn() -> bool) {
        let wait = async {
            while !there() {
                yield_now().await;
            }
        };
        let came = timeout(HANG, wait).await.is_ok();
        assert!(came, "not {what} in {HANG:?}, with {:?} running", running(folder));
    }

    /// The console's lines up to `last`, all within [`HANG`].
    async fn lines_to(last: &str, run: &mut Run, folder: &Folder) -> Vec<String> {
        let mut lines = Vec::new();
        let read = async {
            while lines.last().is_none_or(|line| line != last) {
                lines.push(run.line().await.unwrap());
            }
        };
        let read = timeout(HANG, read).await;
        let wrong = fs::read_to_string(folder.file(WRONG)).unwrap_or_default();
        assert!(read.is_ok(), "no {last:?} in {HANG:?}: {lines:#?}\nthe CLI's stderr: {wrong}");
        lines
    }

    /// What each use of a tool by the session that `role` names came to: its tool, its hook's
    /// answer and its result, with the session.
    fn notes(folder: &Folder, role: &str) -> Vec<Value> {
        let notes = fs::read_to_string(folder.file(&format!("{role}.notes"))).unwrap();
        notes.lines().map(|note| serde_json::from_str(note).unwrap()).collect()
    }

    /// Every file named `name` in `folder` and below it.
    fn named(folder: &Path, name: &str) -> Vec<PathBuf> {
        let mut found = Vec::new();
        // Eileen may remove a folder of its own meanwhile.
        for entry in fs::read_dir(folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(named(&path, name));
            } else if path.ends_with(name) {
                found.push(path);
            }
        }
        found
    }

    /// The programs of the run that have not ended, by name: the run's folder is on the command line
    /// of each that Eileen starts, and in the environment that whatever those start is given. One
    /// that has ended has neither.
    fn running(folder: &Folder) -> Vec<String> {
        let place = folder.file("");
        let mut found = Vec::new();
        for entry in fs::read_dir("/proc").unwrap() {
            let process = entry.unwrap().path();
            let read = |name| fs::read(process.join(name)).unwrap_or_default();
            let line = String::from_utf8_lossy(&read("cmdline")).into_owned();
            let told = format!("{line}{}", String::from_utf8_lossy(&read("environ")));
            if told.contains(place.to_str().unwrap()) {
                let program = line.split('\0').next().unwrap();
                found.push(program.rsplit('/').next().unwrap().to_owned());
            }
        }
        found.sort();
        found
    }

    /// Whether the capture so far holds more of a voice than saying `text` makes: the scripted
    /// voice sounds for a fifteenth of a second for each character. A capture's header gives its
    /// samples no length until the run ends, so this reads the file as the 32-bit floats it is, the
    /// header's few among them.
    fn says_more_than(text: &str, folder: &Folder) -> bool {
        let says = folder.file("says.wav");
        let format = WavClip::read(&says).unwrap().format();
        let second = usize::try_from(format.sample_rate_hz).unwrap() * usize::from(format.channels);
        let says = fs::read(says).unwrap();
        let samples = says.as_chunks().0.iter().map(|sample| f32::from_le_bytes(*sample));
        let voiced = samples.filter(|sample| (0.01..=1.0).contains(&sample.abs())).count();
        voiced > text.len() * second / 15
    }

    #[tokio::test]
    async fn a_job_asked_for_by_voice_writes_its_file_and_is_announced() {
        let Some(programs) = programs() else { return };
        let bus = PrivateBus::start();
        let folder = Folder::new("job", &programs);
        folder.hears(&[ASKS]);
        plays_claude(&folder);
        let runtime_dir = folder.file("run");
        let mut sockets = Sockets::before(&runtime_dir);
        let mut run = folder.starts(&[
            ("XDG_RUNTIME_DIR", runtime_dir.as_os_str()),
            ("DBUS_SESSION_BUS_ADDRESS", OsStr::new(bus.address())),
        ]);

        let announcement = format!("says   Hello file is done. Claude says: {CREATED}");
        let lines = lines_to(&announcement, &mut run, &folder).await;
        let talk: Vec<&String> = lines.iter().filter(|line| is_talk(line)).collect();
        let started = format!("says   {}", STARTED.concat());
        assert_eq!(talk, [&format!("heard  {ASKS}"), &started, &announcement], "{lines:#?}");
        // What the worker narrates would come after a colon. The core passes none of it on yet.
        let job: Vec<&String> =
            lines.iter().filter(|line| line.starts_with("job    hello file ")).collect();
        let expected = [
            "job    hello file accepted: a general task on Claude",
            "job    hello file started",
            &format!("job    hello file completed: {CREATED}"),
        ];
        assert_eq!(job, expected, "{lines:#?}");

        uses_were_judged(&folder);
        let of_the_run = [HELPER, "eileen", BRAIN, "eileen-shim", "eileen-speech"];
        until("the worker's processes gone", &folder, || running(&folder) == of_the_run).await;
        // Twice the first answer, so that no short sound beside it passes for the announcement.
        let announced = || says_more_than(&STARTED.concat().repeat(2), &folder);
        until("the announcement in the capture", &folder, announced).await;

        let speech = run.speech().await;
        sockets.found(true, &speech);
        let after = run.stops().await;
        assert!(!after.iter().any(|line| is_talk(line) || line.starts_with("job ")), "{after:#?}");
        sockets.none_left();
        for process in speech {
            process.is_gone();
        }
        until("every process gone", &folder, || running(&folder).is_empty()).await;
        folder.spoke();
        assert_eq!(fs::read_to_string(folder.file(WRONG)).unwrap(), "", "the CLI's stderr");
    }

    /// Expects the brain's one call passed and answered, the worker's `Write` in its own folder
    /// passed, with its file there, and its `Write` beside that folder refused, with no file.
    fn uses_were_judged(folder: &Folder) {
        let [dispatch] = &notes(folder, "brain")[..] else { panic!("one call of the brain's") };
        let passed = (&dispatch["answer"], &dispatch["is_error"]);
        assert_eq!(passed, (&json!({}), &json!(false)), "the brain's call: {dispatch}");
        let said = dispatch["result"].as_str().unwrap();
        assert!(said.starts_with("Started hello file (job_"), "{said}");

        let [own, other] = &notes(folder, "worker")[..] else {
            panic!("two calls of the worker's")
        };
        assert_eq!(own["answer"], json!({}), "a Write in the job's own folder: {own}");
        let decision = &other["answer"]["hookSpecificOutput"]["permissionDecision"];
        assert_eq!(decision, "deny", "a Write outside of it: {other}");
        let cwd = Path::new("run").join(own["session"].as_str().unwrap()).join("cwd");
        let file = folder.file("data").join(cwd).join("hello.txt");
        let written = named(&folder.file("data"), "hello.txt");
        assert_eq!(written, std::slice::from_ref(&file), "the job's file, in its own folder alone");
        assert_eq!(fs::read_to_string(&file).unwrap(), "hi");
        assert!(named(&folder.file(""), "b.txt").is_empty(), "the refused Write made its file");
    }
}
