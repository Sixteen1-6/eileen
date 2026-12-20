//! The shim binary against a real pipe and the OS's own word on who serves it. This test's
//! executable is copied beside the shim, once as `eileen` and once under another name, and the
//! copy is both the core and the claude CLI: it serves the pipe, starts the shim and talks to
//! both its ends.

use std::env::{consts::EXE_SUFFIX, current_exe, temp_dir, var_os};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::id;
use std::time::Duration;

use eileen_contracts::core_io::{Content, ShimRole};
use eileen_contracts::ids::Untrusted;
use eileen_contracts::tools::{DispatcherLine, ResultLine, ShimLine, Welcome};
use eileen_mcp::dispatch::{encode, parse};
use eileen_supervisor::ipc::{PipeConn, PipeServer};
use eileen_supervisor::{ChildSpec, spawn};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);
/// Names the folder of the copies, for the copy that runs as the core.
const FOLDER: &str = "EILEEN_SHIM_TEST_FOLDER";
/// Where Linux's sockets go, in that folder.
const RUN: &str = "run";
const TOKEN: &str = "the-token-of-this-session";

/// A folder with the shim and this test's executable as `name`, removed at the end.
struct Install(PathBuf);

impl Install {
    fn new(name: &str) -> Self {
        // Short, since a Linux socket's path under it holds 108 bytes.
        let dir = temp_dir().join(format!("e-shim-{}-{name}", id()));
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

    /// Runs the copy `name` as the core, through the test `entry`, and expects it to pass.
    async fn runs(&self, name: &str, entry: &str) {
        let spec = ChildSpec::new("test.core", self.0.join(format!("{name}{EXE_SUFFIX}")))
            .args([entry, "--exact", "--nocapture"])
            .envs([(FOLDER, &self.0), ("XDG_RUNTIME_DIR", &self.0.join(RUN))]);
        let mut child = spawn(&spec).unwrap();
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
    Install::new("eileen").runs("eileen", "core::as_the_core").await;
}

#[tokio::test]
async fn the_shim_tells_a_server_that_is_not_the_core_nothing() {
    Install::new("other").runs("other", "core::as_another_program").await;
}

/// The shim beside this copy, told that this process is the core.
fn shim(folder: &Path, pipe: &str) -> ChildSpec {
    ChildSpec::new("eileen-shim", folder.join(format!("eileen-shim{EXE_SUFFIX}")))
        .args(["--pipe", pipe, "--role", "brain"])
        .envs([("EILEEN_SHIM_TOKEN", TOKEN.to_owned()), ("EILEEN_CORE_PID", id().to_string())])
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

/// The other program's side of the second test; nothing unless that test started it.
#[tokio::test]
async fn as_another_program() {
    let Some(folder) = var_os(FOLDER) else { return };
    let name = format!("eileen-shim-test-{}", id());
    let mut server = PipeServer::bind(&name).unwrap();
    let _child = spawn(&shim(Path::new(&folder), &name)).unwrap();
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
