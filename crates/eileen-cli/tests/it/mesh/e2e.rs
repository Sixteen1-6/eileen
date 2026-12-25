//! A person's Claude runs an agent on their other computer: both computers are processes on this
//! one, joined over loopback. The home is `eileen mesh serve` itself. The other one is this test's
//! executable as `eileen`, since its claude CLI plays a script. The test is the person's Claude,
//! which starts `eileen mesh mcp`.
//!
//! This is an `e2e` module, whose tests nextest runs one by one (`.config/nextest.toml`): on
//! Windows the home takes the owner's one pipe, as `eileen run` does.

use std::env::{current_exe, var, var_os};
use std::fs;
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};

use eileen_cli::mesh::MeshError;
use eileen_cli::mesh::folder::Folder;
use eileen_cli::mesh::serve::{Served, Setup};
use eileen_cli::mesh::talk::Talk;
use eileen_cli::wiring::routes;
use eileen_mesh::tools;
use eileen_runtime::cli::{Process, RunArgs};
use eileen_supervisor::ipc::refuses_what_other_runs_started;
use eileen_supervisor::{Child, ChildSpec, spawn};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::time::timeout;

use super::pairing::{computer, pair};
use super::{Folder as Place, HANG, HELLO, HELLO_ENDS, program};
use crate::support;

/// Names the test's folder to [`as_the_laptop`], and where the home listens.
const LAPTOP: &str = "EILEEN_MESH_TEST_LAPTOP";
const HOME_AT: &str = "EILEEN_MESH_TEST_HOME_AT";
/// What the agent says at the end of its second turn.
const SECOND: &str = "It says hi.";

/// One of the two computers' `eileen`, running. Dropping it kills it and what it started.
struct Eileen {
    child: Child,
    lines: Lines<BufReader<ChildStdout>>,
    stderr: ChildStderr,
}

impl Eileen {
    fn start(spec: ChildSpec, place: &Path) -> Self {
        let mut child = spawn(&alone(spec, place)).unwrap();
        let lines = BufReader::new(child.take_stdout().unwrap()).lines();
        let stderr = child.take_stderr().unwrap();
        Self { child, lines, stderr }
    }

    /// The home, which listens `at` this address.
    fn desk(place: &Path, at: SocketAddr) -> Self {
        let spec = ChildSpec::new("test.desk", env!("CARGO_BIN_EXE_eileen"));
        Self::start(spec.args(["mesh", "serve", "--listen", &at.to_string()]), place)
    }

    /// The computer that joined the home at `at`.
    fn laptop(place: &Path, at: SocketAddr) -> Self {
        let bin = place.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let built = Path::new(env!("CARGO_BIN_EXE_eileen")).parent().unwrap();
        fs::copy(program(built, "eileen-shim"), program(&bin, "eileen-shim")).unwrap();
        fs::copy(current_exe().unwrap(), program(&bin, "eileen")).unwrap();
        let spec = ChildSpec::new("test.laptop", program(&bin, "eileen"))
            .args(["mesh::e2e::as_the_laptop", "--exact", "--nocapture"])
            .envs([(LAPTOP, place)])
            .envs([(HOME_AT, at.to_string())]);
        Self::start(spec, place)
    }

    /// Reads until a line ends with `end`, and gives all of them.
    async fn until(&mut self, end: &str) -> String {
        let mut read = Vec::new();
        loop {
            let line = timeout(HANG, self.lines.next_line()).await.expect("a hang").unwrap();
            let Some(line) = line else {
                let mut why = String::new();
                self.stderr.read_to_string(&mut why).await.unwrap();
                panic!("no {end:?} in {read:?}: {why}");
            };
            let last = line.ends_with(end);
            read.push(line);
            if last {
                return read.join("\n");
            }
        }
    }

    /// Stops it as Ctrl+C in its terminal does, and expects it to end well.
    #[cfg(unix)]
    async fn stops(mut self) {
        use rustix::process::{Pid, Signal, kill_process};

        let pid = self.child.id().and_then(|id| Pid::from_raw(id.try_into().unwrap())).unwrap();
        kill_process(pid, Signal::INT).unwrap();
        let mut why = String::new();
        timeout(HANG, self.stderr.read_to_string(&mut why)).await.expect("a hang").unwrap();
        let status = timeout(HANG, self.child.wait()).await.expect("it did not end").unwrap();
        assert!(status.success(), "{status:?}: {why}");
    }

    /// Kills it: Windows sends Ctrl+C to a whole console, the test runner's processes included.
    #[cfg(windows)]
    async fn stops(mut self) {
        self.child.start_kill().unwrap();
        timeout(HANG, self.child.wait()).await.expect("it did not end").unwrap();
    }
}

/// `spec` with nothing of this user's in its environment, and its data in `place`.
fn alone(spec: ChildSpec, place: &Path) -> ChildSpec {
    let home = ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA"];
    let spec = spec
        .envs(home.map(|name| (name, place.join("home"))))
        .envs([("EILEEN_DATA_DIR", place.join("desk")), ("XDG_RUNTIME_DIR", place.join("run"))])
        // What Windows itself needs of a process's environment.
        .envs(["SystemRoot", "SystemDrive", "windir", "TEMP", "TMP"].iter().filter_map(|name| {
            var_os(name).map(|value| (*name, value))
        }));
    ChildSpec { env_clear: true, raw_stderr: true, ..spec }
}

/// The computer that joined, until it is stopped; nothing unless a test started it.
#[test]
fn as_the_laptop() {
    let Some(place) = var_os(LAPTOP).map(PathBuf::from) else { return };
    let held = computer(&place, "laptop");
    let data = held.folder().path().to_path_buf();
    let script = place.join("script.ndjson");
    fs::write(&script, [HELLO, &HELLO.replace(HELLO_ENDS, SECOND)].concat()).unwrap();
    let args = RunArgs { stub_harness: Some(script), ..RunArgs::default() };
    let mut routes =
        routes::read(&args, &data, || Ok(env!("CARGO_BIN_EXE_eileen").into())).unwrap();
    routes.make().unwrap();
    let served: Result<(), MeshError> = Process::scope(&data, |process| {
        // The home has this address already, so this fails if the computer that joined it listens.
        let (at, pipe) = (var(HOME_AT).unwrap().parse().unwrap(), "no-door".to_owned());
        let setup = Setup { held: &held, at, pipe, stub: routes.stub.take() };
        let made = process.enter(|root| Served::make(root, setup))?;
        let talk = Talk::nobody(io::stdout());
        process.run("Mesh", |shutdown| made.run(shutdown, talk, None))
    });
    assert_eq!(served, Ok(()));
}

/// The person's Claude, by what it says to the MCP server it started.
struct Claude {
    server: Child,
    asks: ChildStdin,
    replies: Lines<BufReader<ChildStdout>>,
    last: u64,
}

impl Claude {
    async fn start(place: &Path) -> Self {
        let spec = ChildSpec::new("test.mcp", env!("CARGO_BIN_EXE_eileen")).args(["mesh", "mcp"]);
        let mut server = spawn(&alone(spec, place)).unwrap();
        let (asks, replies) = (server.take_stdin().unwrap(), server.take_stdout().unwrap());
        let mut claude = Self { server, asks, replies: BufReader::new(replies).lines(), last: 0 };
        let hello = claude.asks("initialize", json!({})).await;
        assert_eq!(hello["serverInfo"]["name"], "eileen");
        claude
    }

    /// The result of a request. What the server tells unasked is passed over.
    async fn asks(&mut self, method: &str, params: Value) -> Value {
        self.last += 1;
        let ask = json!({"jsonrpc": "2.0", "id": self.last, "method": method, "params": params});
        self.asks.write_all(format!("{ask}\n").as_bytes()).await.unwrap();
        loop {
            let line = timeout(HANG, self.replies.next_line()).await.expect("a hang").unwrap();
            let mut reply: Value = serde_json::from_str(&line.expect("the server ended")).unwrap();
            if reply["id"] == self.last {
                return reply["result"].take();
            }
        }
    }

    /// What the tool `name` answers.
    async fn calls(&mut self, name: &str, args: Value) -> Value {
        let answer = self.asks("tools/call", json!({"name": name, "arguments": args})).await;
        let text = answer["content"][0]["text"].as_str().unwrap();
        assert_eq!(answer["isError"], false, "{name}: {text}");
        serde_json::from_str(text).unwrap()
    }

    /// Ends the session, and expects the server to end with it.
    async fn ends(mut self) {
        drop(self.asks);
        let status = timeout(HANG, self.server.wait()).await.expect("a hang").unwrap();
        assert!(status.success(), "{status:?}");
    }
}

#[tokio::test]
async fn a_persons_claude_runs_an_agent_on_their_other_computer() {
    let programs = &["eileen-shim", "eileen-stub-harness"];
    if !refuses_what_other_runs_started() || !support::beside_eileen(programs) {
        return;
    }
    let place = Place::new();
    let at = {
        let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
        pair(&desk, &laptop, "laptop").await
    };
    let mut desk = Eileen::desk(&place.0, at);
    let shown = desk.until("`eileen mesh mcp`.").await;
    assert!(shown.contains(&format!("This computer is reached at {at} by laptop.")), "{shown}");
    let mut laptop = Eileen::laptop(&place.0, at);
    let shown = desk.until("laptop is connected.").await;
    // No person is at this terminal, whatever its input is.
    assert!(shown.starts_with("An agent there that needs your yes is told no, since "), "{shown}");
    let shown = laptop.until("desk is connected.").await;
    assert!(shown.contains("Agents started from desk run here"), "{shown}");
    assert!(shown.contains(&format!("This computer looks for desk at {at}.")), "{shown}");
    // Nobody gives orders from the computer that joined, so there is nothing to find it by.
    let door = |name: &str| Folder::of(&place.0.join(name)).unwrap().session_file();
    assert!(door("desk").exists() && !door("laptop").exists());

    let mut claude = Claude::start(&place.0).await;
    let tools = claude.asks("tools/list", json!({})).await["tools"].take();
    let names = tools.as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap());
    let ours = tools::specs().unwrap();
    assert!(names.eq(ours.iter().map(|tool| tool.name.as_str())), "all of them: {tools}");
    let there = claude.calls("mesh_list", json!({})).await["machines"][0].take();
    assert_eq!((&there["machine"], &there["up"]), (&json!("laptop"), &json!(true)));
    assert_eq!(there["routes"][0]["route"], "claude");
    let start = json!({"machine": "laptop", "name": "writer", "task": "Write hi to hello.txt."});
    let started = claude.calls("mesh_start", start).await;
    assert_eq!((&started["name"], &started["machine"]), (&json!("writer"), &json!("laptop")));
    let agent = &started["agent"];
    let done = claude.calls("mesh_wait", json!({"agents": [agent]})).await["ready"][0].take();
    assert_eq!((&done["agent"]["agent"], &done["said"]), (agent, &json!(HELLO_ENDS)));

    // The home's Eileen ends and starts again. The agent never stopped, and Claude's server finds
    // the new one by itself.
    desk.stops().await;
    laptop.until("desk is away.").await;
    let mut desk = Eileen::desk(&place.0, at);
    desk.until("laptop is connected.").await;
    claude.calls("mesh_tell", json!({"agent": agent, "text": "What does it say?"})).await;
    let done = claude.calls("mesh_wait", json!({"agents": [agent]})).await["ready"][0].take();
    assert_eq!((&done["told"], &done["said"]), (&json!("What does it say?"), &json!(SECOND)));
    let stopped = claude.calls("mesh_stop", json!({"agent": agent})).await;
    assert_eq!(stopped["state"], "ended");

    claude.ends().await;
    laptop.stops().await;
    desk.until("laptop is away.").await;
    desk.stops().await;
    assert!(cfg!(windows) || !door("desk").exists(), "nobody looks for an Eileen that ended");
}

/// What `eileen mesh` with `args` prints, in `place`, and whether it ended well.
async fn runs(place: &Path, args: &[&str]) -> (bool, String) {
    let args = ["mesh"].iter().chain(args);
    let spec = ChildSpec::new("test.eileen", env!("CARGO_BIN_EXE_eileen")).args(args);
    let mut child = spawn(&alone(spec, place)).unwrap();
    // Its input stays open, as a terminal's does, so that a question would wait for its answer.
    let _stdin = child.take_stdin();
    let (mut stdout, mut stderr) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    let (mut said, mut why) = (String::new(), String::new());
    let read =
        async { tokio::join!(stdout.read_to_string(&mut said), stderr.read_to_string(&mut why)) };
    let (first, second) = timeout(HANG, read).await.expect("a hang");
    first.and(second).unwrap();
    (timeout(HANG, child.wait()).await.expect("a hang").unwrap().success(), said + &why)
}

#[tokio::test]
async fn a_form_that_cannot_go_on_says_what_to_do() {
    let place = Place::new();
    let (well, shown) = runs(&place.0, &["list"]).await;
    assert!(well && shown.contains("No computer is paired with this one."), "{shown}");
    assert!(!place.0.join("desk").exists(), "a look makes nothing");
    let person = "asks a question that only a person can answer.";
    let pair = if refuses_what_other_runs_started() { person } else { "can only join another." };
    for (args, says) in [
        (&["serve"][..], "Run `eileen mesh pair` on the computer where you work"),
        (&["forget", "laptop"], "No paired computer is called \"laptop\"."),
        (&["pair"], pair),
        (&["join"], person),
        (&["join", "192.0.2.7:46370"], person),
    ] {
        let (well, shown) = runs(&place.0, args).await;
        assert!(!well && shown.contains(says), "{args:?}: {shown}");
    }
}

/// Its computers go on dialling the port at which they paired, so another one alone does not help.
#[tokio::test]
async fn a_home_whose_port_is_taken_says_what_to_do_about_its_computers() {
    let place = Place::new();
    let at = {
        let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
        pair(&desk, &laptop, "laptop").await
    };
    let _another_program = TcpListener::bind(at).unwrap();
    let (well, shown) = runs(&place.0, &["serve", "--listen", &at.to_string()]).await;
    assert!(!well && shown.contains(&format!("uses port {} already.", at.port())), "{shown}");
    let says = "Or choose another port with `--listen ADDRESS:PORT` in both `eileen mesh pair` and \
                `eileen mesh serve`, and pair your other computers once more";
    assert!(shown.contains("End that program.") && shown.contains(says), "{shown}");
}
