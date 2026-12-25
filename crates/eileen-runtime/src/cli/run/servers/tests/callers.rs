//! MACOS.md section 6's table of callers over the run's real servers: the dispatcher's two pipes
//! and the hook endpoint, each called with the right token by a real process from every place a
//! caller can stand. A copy of this test binary named `eileen` is the run, and one named
//! `eileen-shim` beside it plays every caller: started by the run in a job, in another's, in one
//! with no key and in none, and by the test itself, which is outside the run. A caller of the
//! owner's pipe has its name and its token from the run's session file.

use std::env::{current_exe, temp_dir, var, var_os};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::id;
use std::time::Duration;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{SessionId, WorkerSessionId};
use eileen_contracts::ports::ComponentCtx;
use eileen_contracts::tools::{DISPATCH_VERSION, DispatcherLine, SessionFile, ShimHello, ShimLine};
use eileen_mcp::dispatch::{encode, parse};
use eileen_rt::channel;
use eileen_supervisor::ipc::{JobKey, Jobs, PipeConn, adopt_orphans, end_run};
use eileen_supervisor::{ChildSpec, spawn};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::TcpStream;
use tokio::time::timeout;

use super::parts;
use crate::cli::run::servers::{ServerParts, Servers, servers};
use crate::cli::run::tests::with_root;
use crate::driver::Shutdown;
use crate::paths::place::Grounds;
use crate::pipes::fakes::{Inputs, Queue};

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);
/// The folder of the copy, for the test's own copies of itself.
const FOLDER: &str = "EILEEN_CALLERS_TEST_FOLDER";
/// What a caller calls: [`Doors::said`]'s text.
const CALL: &str = "EILEEN_CALLERS_TEST_CALL";
const EILEEN: &str = "eileen";
const SHIM: &str = "eileen-shim";
/// The bodies the CLI posted in WP3's approval contract test.
const RECORDED: &str =
    include_str!("../../../../../../../docs/research/fixtures/wp3-approval/hooks.json");

fn ws(n: u128) -> WorkerSessionId {
    WorkerSessionId::from_parts(1_790_000_000_000, n)
}

/// What a caller needs to reach each server as session 1's shim, as the owner's and as session
/// 1's hook, each with its own token.
struct Doors([String; 3]);

impl Doors {
    /// What each of the three servers answers a caller started now in `jobs`' job under a key,
    /// or in no registry's.
    async fn answer(&self, folder: &Path, jobs: Option<(&Jobs, Option<JobKey>)>) -> Vec<String> {
        let mut answers = Vec::new();
        for call in &self.0 {
            let spec = ChildSpec {
                jobs: jobs.map(|(jobs, _)| jobs.clone()),
                job_key: jobs.and_then(|(_, key)| key),
                ..ChildSpec::new("test.caller", folder.join(SHIM))
                    .args(["cli::run::servers::tests::callers::as_a_caller", "--exact"])
                    .args(["--nocapture"])
                    .envs([(CALL, call)])
            };
            let mut child = spawn(&spec).unwrap();
            let mut said = String::new();
            let mut stdout = child.take_stdout().unwrap();
            timeout(HANG, stdout.read_to_string(&mut said)).await.expect("a hang").unwrap();
            let _status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
            let answer = said.lines().find_map(|line| line.strip_prefix("answer "));
            answers.push(answer.unwrap_or_else(|| panic!("no answer: {said}")).to_owned());
        }
        answers
    }
}

#[tokio::test]
async fn each_server_takes_a_caller_only_from_its_own_place() {
    let folder = temp_dir().join(format!("e-callers-{}", id()));
    let _left_by_a_crash = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    for name in [EILEEN, SHIM] {
        fs::copy(current_exe().unwrap(), folder.join(name)).unwrap();
    }
    let spec = ChildSpec::new("test.run", folder.join(EILEEN))
        .args(["cli::run::servers::tests::callers::as_the_run", "--exact", "--nocapture"])
        .envs([(FOLDER, &folder)]);
    let mut run = spawn(&spec).unwrap();
    let stdin = run.take_stdin().unwrap();
    let mut lines = BufReader::new(run.take_stdout().unwrap()).lines();
    let mut doors = Vec::new();
    while doors.len() < 3 {
        let line = timeout(HANG * 3, lines.next_line()).await.expect("a hang").unwrap();
        let line = line.expect("the run's own callers were answered as they should be");
        doors.extend(line.strip_prefix("door ").map(ToOwned::to_owned));
    }
    let doors = Doors(doors.try_into().unwrap());
    let outside = doors.answer(&folder, None).await;
    drop(stdin);
    let status = timeout(HANG, run.wait()).await.expect("a hang").unwrap();
    let _best_effort = fs::remove_dir_all(&folder);
    assert_eq!(outside, ["closed", "welcome", "403"], "outside every job: only the owner's pipe");
    assert!(status.success(), "{status:?}");
}

/// The run's side of the test above; nothing unless that test started it.
#[tokio::test]
async fn as_the_run() {
    let Some(folder) = var_os(FOLDER).map(PathBuf::from) else { return };
    // As `eileen run` does before its first child, and at its end.
    adopt_orphans().unwrap();
    let file = folder.join("session.json");
    let owner_pipe = format!("eileen-callers-owner-{}", id());
    let parts = ServerParts { session_file: Some(file.clone()), ..parts(&owner_pipe) };
    let session = SessionId::from_parts(1_790_000_000_000, u128::from(id()));
    let (jobs, made) = with_root(session, |root| (root.jobs.clone(), servers(root, parts)));
    let Servers { sessions, components } = made.unwrap();

    let shutdown = Shutdown::new();
    let mut held = Vec::new();
    let mut tasks = Vec::new();
    for server in components {
        let one = std::num::NonZeroUsize::MIN;
        let (to_core, inputs) = channel::bounded("test.inputs", one);
        let (effects, queue) = channel::bounded("test.effects", one);
        held.push((inputs, effects));
        let ctx = ComponentCtx {
            inputs: Box::new(Inputs(to_core)),
            effects: Box::new(Queue(queue)),
            data_dir: PathBuf::from("data"),
            session,
            shutdown: Box::new(shutdown.clone()),
        };
        tasks.push(eileen_rt::task::spawn("test.server", server.start(ctx)));
    }

    let (hook, shim) = sessions.open(ws(1), ShimRole::Brain, Grounds::default()).unwrap();
    let _another = sessions.open(ws(2), ShimRole::Brain, Grounds::default()).unwrap();
    let owner = SessionFile::read(&fs::read(&file).unwrap()).unwrap();
    let doors = Doors([
        format!("brain {} {}", shim.pipe, shim.token.expose()),
        format!("session {} {}", owner.pipe, owner.token.expose()),
        format!("hook {} {}", hook.port, hook.token.expose()),
    ]);
    let refused = ["closed", "closed", "403"];
    for (place, caller, expected) in [
        ("its own job", Some((&jobs, Some(JobKey::Session(ws(1))))), ["welcome", "closed", "200"]),
        ("another session's job", Some((&jobs, Some(JobKey::Session(ws(2))))), refused),
        ("a job with no key", Some((&jobs, None)), refused),
        ("a child of the run's in no registry", None, refused),
    ] {
        assert_eq!(doors.answer(&folder, caller).await, expected, "from {place}");
    }

    // Now the test's own callers, until it closes this process's stdin.
    for door in &doors.0 {
        println!("door {door}");
    }
    let closed = eileen_rt::task::spawn_blocking("test.stdin", || {
        std::io::copy(&mut std::io::stdin(), &mut std::io::sink())
    });
    timeout(HANG * 3, closed).await.expect("a hang").unwrap().unwrap();
    shutdown.trigger();
    for task in tasks {
        timeout(HANG, task).await.expect("a hang").unwrap().unwrap();
    }
    assert!(!file.exists(), "the run is over");
    end_run();
}

/// A caller: says what the server its environment names answered it.
#[tokio::test]
async fn as_a_caller() {
    let Ok(call) = var(CALL) else { return };
    let [what, place, token] = call.split(' ').collect::<Vec<_>>().try_into().unwrap();
    let answer = match what {
        "hook" => hook(place.parse().unwrap(), token).await,
        "brain" => hello(place, token, ShimRole::Brain).await,
        "session" => hello(place, token, ShimRole::Session).await,
        other => panic!("unknown call {other}"),
    };
    println!("answer {answer}");
}

/// Says hello on `pipe`, and answers with what came back: a welcome, or the connection's end.
async fn hello(pipe: &str, token: &str, role: ShimRole) -> String {
    let mut conn = BufReader::new(PipeConn::connect(pipe).unwrap());
    let hello = ShimHello { v: DISPATCH_VERSION, token: SessionToken::new(token.to_owned()), role };
    conn.get_mut().write_all(&encode(&ShimLine::Hello(hello)).unwrap()).await.unwrap();
    let mut line = Vec::new();
    match timeout(HANG, conn.read_until(b'\n', &mut line)).await.expect("a hang") {
        Ok(0) | Err(_) => "closed".to_owned(),
        Ok(_) => match parse(&line).unwrap() {
            DispatcherLine::Welcome(_) => "welcome".to_owned(),
            DispatcherLine::Result(result) => format!("{result:?}"),
        },
    }
}

/// Posts session 1's stop hook, and answers with the status.
async fn hook(port: u16, token: &str) -> String {
    let session = ws(1);
    let recorded: serde_json::Value = serde_json::from_str(RECORDED).unwrap();
    let body = recorded["stop"]["body"].to_string();
    let request = format!(
        "POST /v1/hooks/claude/{session}/stop HTTP/1.1\r\nContent-Type: application/json\r\n\
         Authorization: Bearer {token}\r\nX-Eileen-Session: {session}\r\nContent-Length: {}\r\n\
         Host: 127.0.0.1:{port}\r\n\r\n{body}",
        body.len()
    );
    let mut conn = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    conn.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    timeout(HANG, conn.read_to_string(&mut answer)).await.expect("a hang").unwrap();
    answer.get(9..12).unwrap().to_owned()
}
