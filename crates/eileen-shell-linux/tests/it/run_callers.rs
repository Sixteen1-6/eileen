//! The run's three servers on Linux, each called with the right token by a real process from
//! every place a caller can stand: MACOS.md section 6's table of callers, on Linux. The servers
//! are the dispatcher's two pipes and the hooks' loopback endpoint, made from `eileen-runtime`'s
//! public parts as `eileen run`'s servers make them (`cli/run/servers.rs`, `make`): one `Jobs`
//! registry and one `Sessions` behind all three, each pipe an `OsPipe`, the hooks' callers
//! through `OsCallers`, `NoOrigins` and the default limits, with pipe names of the test's own in a
//! runtime folder of the test's own, and `NoProbe` for the run's path probe, which no check of a
//! caller reads. The one image the dispatcher admits is this test binary, which every caller runs,
//! so each refusal below is the caller's place alone.
//!
//! The test starts this binary again as the run, a plain test that builds its runtime itself.
//! The run opens `ws(1)` and `ws(2)` as workers and starts every other process through
//! `eileen_supervisor::spawn`, each this binary run again from an empty environment: first a
//! process in each session's job under its key, as a session's CLI is, which holds the job until
//! the run ends, so every caller is checked while both jobs are live, then its callers. A caller
//! makes three calls, each on a connection of its own, and says what each answered: `ws(1)`'s
//! shim's hello on the sessions' pipe with its token, the owner's hello on the owner's pipe with
//! the owner's token, and `ws(1)`'s `Stop` hook with its bearer token.
//!
//! | Place | Sessions' pipe | Owner's pipe | Hooks |
//! |---|---|---|---|
//! | (a) in `ws(1)`'s job, as its leader | welcome | closed | 2xx |
//! | (b) in `ws(2)`'s job, with `ws(1)`'s tokens | closed | closed | 403 |
//! | (c) a child of the run in no registry | closed | welcome | 403 |
//! | (d) started from `ws(1)`'s job, in a session of its own | closed | welcome | 403 |
//! | (e) outside the run, started by the test | closed | welcome | 403 |
//! | (f) in a job with no key | closed | closed | 403 |
//!
//! Row (a)'s caller leads its job's session, as the claude CLI does, which posts every hook from
//! its own process (WP10's record, point 44). A shim, one of the CLI's MCP servers, is a member
//! of the CLI's session and not its leader, and no caller here is: `spawn` gives every child a
//! session of its own, and nothing else may start a process. For a leader the process, its group
//! and its session have one number, so this table cannot tell a check of the session from one of
//! the process or its group; `eileen-supervisor`'s test
//! `tests::jobs::linux::a_grandchild_is_in_its_job_until_it_leaves_the_session` does, for a member.
//!
//! Rows (c) and (d) are where Linux differs from macOS. #734's test asserts (c) on macOS, a caller
//! whose membership is unknown, refused by all three, as MACOS.md section 6's table has it; (d) is
//! in `ws(1)`'s job there by its parents (MACOS.md section 1), which #734 does not test. On Linux
//! a job is the session its child leads (LINUX.md section 5), `Peer::facts` compares only the
//! session (`eileen-supervisor`'s `ipc::linux`), and `spawn` gives every child a session of its
//! own, as the claude CLI gives each Bash command (point 44). So (c) and (d) are outside every
//! job, and the owner's pipe welcomes them. Linux jobs by proven parents, the proposal of
//! `wp10/jobs-by-parents-proposal`, would flip both rows to macOS's answers.
//!
//! Every wait has a deadline: the test's by [`WITHIN`], short of the default profile's
//! slow-timeout, and each of the run's and the callers' by [`HANG`], so a caller that hangs or
//! panics shows as its row's reason, with its stderr, and the test's own deadline names the rows
//! said so far. A guard removes the runtime folder even when the test panics, and every process
//! dies with its parent (the supervisor's parent-death signal). Once #734 merges, its
//! `callers.rs` in `eileen-runtime`, widened to Linux by an amendment of that crate, replaces
//! this copy, which can drift from the run's servers.

use std::env::{current_exe, var, var_os};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::id;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{SessionId, WorkerSessionId};
use eileen_contracts::ports::{Component, ComponentCtx};
use eileen_contracts::tools::DISPATCH_VERSION;
use eileen_runtime::cli::{NoOrigins, NoProbe};
use eileen_runtime::dispatch::server::{self as dispatch, Dispatcher, Pipes, Setup};
use eileen_runtime::loopback::server::{self as loopback, Loopback, OsCallers};
use eileen_runtime::paths::place::Grounds;
use eileen_runtime::pipes::{Image, OsPipe};
use eileen_runtime::sessions::{OsRandom, Sessions};
use eileen_stdx::clock::SystemClock;
use eileen_supervisor::ipc::{JobKey, Jobs, PipeConn, PipeServer};
use eileen_supervisor::{Child, ChildSpec, spawn};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::net::TcpStream;
use tokio::process::ChildStdout;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, timeout, timeout_at};

use crate::shell_component::{Effects, Inputs, Shutdown};

/// Names the role a run of this binary plays: `run`, `session`, `call`, or `relay`, a caller in
/// a job that starts a caller in a session of its own and says what that one said.
const ROLE: &str = "EILEEN_RUN_CALLERS_TEST_ROLE";
/// What a caller calls, separated by spaces: the sessions' pipe, the owner's pipe and the hooks'
/// port, then `ws(1)`'s shim token, the owner's token and `ws(1)`'s hook token.
const DOORS: &str = "EILEEN_RUN_CALLERS_TEST_DOORS";
/// The runtime folder every process of the test finds the pipes in.
const RUNTIME_DIR: &str = "XDG_RUNTIME_DIR";
/// The test each role runs.
const HELPER: &str = "run_callers::helper";
/// What starts each line a run of this binary says, which the test finds among libtest's own.
const SAID: &str = "said: ";
/// The two pipes, in the test's own runtime folder.
const SESSIONS_PIPE: &str = "eileen-dispatch-callers";
const OWNER_PIPE: &str = "eileen-dispatch-callers-owner";

/// How long the test may take, past ten starts of this binary on a loaded runner, and short of
/// the default profile's slow-timeout (`.config/nextest.toml`, 30 s).
const WITHIN: Duration = Duration::from_secs(25);
/// A guard against a hang in the run or a caller, never a measurement: past the dispatcher's 5 s
/// for a hello and 5 s for its check, and the hooks endpoint's 2 s for a head and 5 s for a
/// body.
const HANG: Duration = Duration::from_secs(20);

/// A worker's `Stop` hook as the CLI posts it, in the shape of WP3's recorded one.
const BODY: &str = concat!(
    r#"{"session_id":"a3b57c79-73b3-485d-8511-c5ae9b1cdac5","cwd":"/home/owner/project","#,
    r#""permission_mode":"dontAsk","hook_event_name":"Stop","stop_hook_active":false,"#,
    r#""last_assistant_message":"Done: the tests passed."}"#,
);

/// Linux's table, a row a place: what the sessions' pipe, the owner's pipe and the hooks
/// endpoint answered a caller there, as the module's doc lists them.
const LINUX: [&str; 6] = [
    "(a) welcome closed 2xx",
    "(b) closed closed 403",
    "(c) closed welcome 403",
    "(d) closed welcome 403",
    "(e) closed welcome 403",
    "(f) closed closed 403",
];

fn ws(n: u128) -> WorkerSessionId {
    WorkerSessionId::from_parts(1_790_000_000_000, n)
}

#[tokio::test]
async fn each_server_takes_a_caller_by_its_place_as_linux_jobs_by_session_do() {
    let by = Instant::now() + WITHIN;
    let folder = Folder::new();
    let mut run = Started::new(&spec("run", "", folder.path().as_os_str(), None));
    let stdin = run.child.take_stdin().unwrap();
    let mut table = Vec::new();
    let doors = loop {
        let said = timeout_at(by, run.said()).await;
        let said =
            said.unwrap_or_else(|_| panic!("a hang, with {table:?} so far: {:?}", run.printed));
        let said = said.unwrap_or_else(|| panic!("the run ended, printing {:?}", run.printed));
        match said.strip_prefix("doors ") {
            Some(doors) => break doors.to_owned(),
            None => table.push(said),
        }
    };
    let outside = Started::caller(spec("call", &doors, folder.path().as_os_str(), None)).answers();
    let outside = timeout_at(by, outside).await;
    let outside =
        outside.unwrap_or_else(|_| panic!("a hang in (e), with {table:?}: {:?}", run.printed));
    table.push(format!("(e) {outside}"));
    table.sort();
    drop(stdin);
    let status = timeout_at(by, run.child.wait()).await;
    let status = status
        .unwrap_or_else(|_| panic!("a hang at the run's end, with {table:?}: {:?}", run.printed));
    let status = status.unwrap();
    assert!(status.success(), "the run ended with {status:?}: {:?}", run.printed);
    assert_eq!(
        table, LINUX,
        "Linux's callers, jobs by session; rows (c) and (d) differ from MACOS.md section 6's, \
         where (c) is unknown, so refused everywhere, and (d) is in its job by its parents"
    );
}

/// Each role's side: nothing unless a test started this binary in one. A plain test, so that
/// each role builds its runtime: a single thread, on which `spawn` has entered a caller in the
/// registry before any server can accept its connection. A session's process holds its job
/// until its stdin closes, and needs no runtime.
#[test]
fn helper() {
    let Some(role) = var_os(ROLE) else { return };
    if role == "session" {
        let _read = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        return;
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    match role.to_str().unwrap() {
        "run" => runtime.block_on(serve()),
        "call" => runtime.block_on(call()),
        "relay" => runtime.block_on(relay()),
        other => panic!("no role {other:?}"),
    }
}

/// The run: starts the three servers and a process in each session's job, as a session's CLI
/// is, says how its own callers fared, then what a caller needs, and serves until the test
/// closes its stdin.
async fn serve() {
    let jobs = Jobs::new();
    let runtime_dir = var_os(RUNTIME_DIR).unwrap();
    let (servers, doors) = servers(&jobs);
    let (shutdown, signal) = watch::channel(false);
    let mut held = Vec::new();
    let [dispatched, hooked] = servers.map(|server| {
        let (inputs, _queued) = Inputs::refusing(0);
        let (effects, source) = mpsc::channel(1);
        // Held while the servers run: each ends when its effect queue closes.
        held.push(effects);
        let ctx = ComponentCtx {
            inputs: Box::new(inputs),
            effects: Box::new(Effects(source)),
            data_dir: PathBuf::from("data"),
            session: SessionId::from_parts(1, 1),
            shutdown: Box::new(Shutdown(signal.clone())),
        };
        server.start(ctx)
    });
    let calls = async {
        let open = |n| spawn(&spec("session", "", &runtime_dir, Some(keyed(&jobs, n)))).unwrap();
        let mut sessions = [open(1), open(2)];
        own_callers(&jobs, &doors, &runtime_dir).await;
        println!("{SAID}doors {doors}");
        stdin_closed().await;
        for session in &mut sessions {
            drop(session.take_stdin());
            let status = timeout(HANG, session.wait()).await.expect("a hang").unwrap();
            assert!(status.success(), "a session's process ended with {status:?}");
        }
        shutdown.send(true).unwrap();
    };
    let (dispatched, hooked, ()) = tokio::join!(dispatched, hooked, calls);
    assert_eq!([dispatched, hooked], [Ok(()), Ok(())], "both servers end well at shutdown");
}

/// The dispatcher and the hooks endpoint as `eileen run` makes them, over `jobs`, with `ws(1)`
/// and `ws(2)` open as workers, and what a caller needs to reach them: [`DOORS`]' value.
fn servers(jobs: &Jobs) -> ([Box<dyn Component>; 2], String) {
    let listener = loopback::bind().unwrap();
    let port = listener.local_addr().unwrap().port();
    let random = Arc::new(OsRandom);
    let sessions = Sessions::new(port, SESSIONS_PIPE.to_owned(), Arc::<OsRandom>::clone(&random));
    let (hook, shim) = sessions.open(ws(1), ShimRole::Worker(ws(1)), Grounds::default()).unwrap();
    let _other = sessions.open(ws(2), ShimRole::Worker(ws(2)), Grounds::default()).unwrap();
    // Any token: the owner's pipe compares a hello's with it.
    let owner = SessionToken::new(format!("owner-{}", id()));
    let doors = format!(
        "{SESSIONS_PIPE} {OWNER_PIPE} {port} {} {} {}",
        shim.token.expose(),
        owner.expose(),
        hook.token.expose()
    );
    let pipe =
        |name| Box::new(OsPipe { server: PipeServer::bind(name).unwrap(), jobs: jobs.clone() });
    let image = current_exe().unwrap().into_os_string().into_string().unwrap();
    let setup = Setup {
        sessions: sessions.clone(),
        owner,
        shim: Image::new(image),
        origins: Arc::new(NoOrigins),
        tools: Vec::new(),
        clock: Arc::new(SystemClock::new()),
        random,
        limits: dispatch::Limits::default(),
    };
    let dispatcher =
        Dispatcher::new(Pipes { sessions: pipe(SESSIONS_PIPE), owner: pipe(OWNER_PIPE) }, setup);
    let callers = Arc::new(OsCallers(jobs.clone()));
    let hooks =
        Loopback::new(listener, sessions, callers, Arc::new(NoProbe), loopback::Limits::default());
    ([Box::new(dispatcher), Box::new(hooks)], doors)
}

/// In `jobs` under `ws(n)`'s key.
fn keyed(jobs: &Jobs, n: u128) -> (&Jobs, Option<JobKey>) {
    (jobs, Some(JobKey::Session(ws(n))))
}

/// Starts a caller from each of the run's places in turn, with `runtime_dir` as its runtime
/// folder, and says what each was answered.
async fn own_callers(jobs: &Jobs, doors: &str, runtime_dir: &OsStr) {
    for (row, role, place) in [
        ('a', "call", Some(keyed(jobs, 1))),
        ('b', "call", Some(keyed(jobs, 2))),
        ('c', "call", None),
        ('d', "relay", Some(keyed(jobs, 1))),
        ('f', "call", Some((jobs, None))),
    ] {
        let answers = Started::caller(spec(role, doors, runtime_dir, place)).answers().await;
        println!("{SAID}({row}) {answers}");
    }
}

/// Waits until the test closes this process's stdin, on a thread of its own, since tokio's
/// stdin is not in the workspace's features.
async fn stdin_closed() {
    let (closed, at_end) = oneshot::channel();
    let _reader = eileen_stdx::thread::spawn_named("test.stdin", move || {
        let _read = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        let _ignored = closed.send(());
    })
    .unwrap();
    timeout(HANG, at_end).await.expect("a hang").unwrap();
}

/// A caller: makes its three calls and says their answers.
async fn call() {
    let doors = var(DOORS).unwrap();
    let [pipe, owners, port, shim, owner, hook] =
        doors.split(' ').collect::<Vec<_>>().try_into().unwrap();
    let worker = format!(r#"{{"worker":"{}"}}"#, ws(1));
    let answers = [
        hello(pipe, shim, &worker).await,
        hello(owners, owner, r#""session""#).await,
        stop_hook(port, hook).await,
    ];
    println!("{SAID}{}", answers.join(" "));
}

/// A caller in a job that starts another caller through `spawn`, in a session of its own as the
/// claude CLI starts each Bash command, and says what that one said.
async fn relay() {
    let (doors, runtime_dir) = (var(DOORS).unwrap(), var_os(RUNTIME_DIR).unwrap());
    let answers = Started::caller(spec("call", &doors, &runtime_dir, None)).answers().await;
    println!("{SAID}{answers}");
}

/// Says a hello naming `role` with `token` on `pipe`, as a shim writes it, and answers what came
/// back: a welcome, or the connection's end.
async fn hello(pipe: &str, token: &str, role: &str) -> String {
    let mut conn = BufReader::new(PipeConn::connect(pipe).unwrap());
    let line = format!(
        "{{\"hello\":{{\"v\":{DISPATCH_VERSION},\"token\":\"{token}\",\"role\":{role}}}}}\n"
    );
    conn.get_mut().write_all(line.as_bytes()).await.unwrap();
    let mut answer = String::new();
    match timeout(HANG, conn.read_line(&mut answer)).await.expect("a hang") {
        Ok(0) | Err(_) => "closed".to_owned(),
        Ok(_) if answer.starts_with(r#"{"welcome":"#) => "welcome".to_owned(),
        Ok(_) => answer.trim_end().to_owned(),
    }
}

/// Posts `ws(1)`'s `Stop` hook with `token` to the endpoint on `port`, as the CLI does, and
/// answers its status: `2xx` for any success, otherwise the code.
async fn stop_hook(port: &str, token: &str) -> String {
    let session = ws(1);
    let request = format!(
        "POST /v1/hooks/claude/{session}/stop HTTP/1.1\r\nAccept: application/json\r\n\
         Content-Type: application/json\r\nAuthorization: Bearer {token}\r\n\
         X-Eileen-Session: {session}\r\nUser-Agent: axios/1.15.2\r\nContent-Length: {}\r\n\
         Host: 127.0.0.1:{port}\r\nConnection: keep-alive\r\n\r\n{BODY}",
        BODY.len()
    );
    let mut conn = TcpStream::connect(("127.0.0.1", port.parse::<u16>().unwrap())).await.unwrap();
    conn.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    timeout(HANG, conn.read_to_string(&mut answer)).await.expect("a hang").unwrap();
    let status = answer.split(' ').nth(1).unwrap_or(&answer);
    if status.starts_with('2') { "2xx".to_owned() } else { status.to_owned() }
}

/// This binary in `role`, calling `doors`, with `runtime_dir` as its runtime folder, from an
/// environment of nothing else, entered in the registry under a key, under none, or in no
/// registry at all.
fn spec(
    role: &str,
    doors: &str,
    runtime_dir: &OsStr,
    place: Option<(&Jobs, Option<JobKey>)>,
) -> ChildSpec {
    let mut spec = ChildSpec {
        jobs: place.map(|(jobs, _)| jobs.clone()),
        job_key: place.and_then(|(_, key)| key),
        ..ChildSpec::new("test.run_callers", current_exe().unwrap())
            .args([HELPER, "--exact", "--nocapture"])
            .envs([(ROLE, OsStr::new(role)), (DOORS, OsStr::new(doors))])
            .envs([(RUNTIME_DIR, runtime_dir)])
    };
    spec.env_clear = true;
    spec
}

/// A run of this binary, and what it has printed that it did not say.
struct Started {
    child: Child,
    lines: Lines<BufReader<ChildStdout>>,
    printed: Vec<String>,
}

impl Started {
    fn new(spec: &ChildSpec) -> Self {
        let mut child = spawn(spec).unwrap();
        let lines = BufReader::new(child.take_stdout().unwrap()).lines();
        Self { child, lines, printed: Vec::new() }
    }

    /// A caller: its stderr kept for [`Started::answers`] to show, since a panic says why there
    /// and nothing in a caller logs what the supervisor forwards into tracing.
    fn caller(spec: ChildSpec) -> Self {
        Self::new(&ChildSpec { raw_stderr: true, ..spec })
    }

    /// The next line it says, or `None` once its stdout ends.
    async fn said(&mut self) -> Option<String> {
        while let Some(line) = self.lines.next_line().await.unwrap() {
            match line.split_once(SAID) {
                Some((_, said)) => return Some(said.to_owned()),
                None => self.printed.push(line),
            }
        }
        None
    }

    /// A caller's one line, once it has exited, all within one [`HANG`]; else what went wrong,
    /// with what it printed and its stderr, which the test's table then shows.
    async fn answers(mut self) -> String {
        let by = Instant::now() + HANG;
        let mut stderr = self.child.take_stderr().unwrap();
        let mut errors = Vec::new();
        let (said, _read) = tokio::join!(
            timeout_at(by, self.said()),
            timeout_at(by, stderr.read_to_end(&mut errors))
        );
        let status = timeout_at(by, self.child.wait()).await;
        match (said, status) {
            (Ok(Some(said)), Ok(Ok(status))) if status.success() => said,
            (said, status) => {
                let errors = String::from_utf8_lossy(&errors);
                format!("no answer ({said:?}, {status:?}): {:?}, stderr {errors:?}", self.printed)
            }
        }
    }
}

/// The runtime folder of the test's own, under the target's, removed when the test ends, even
/// in a panic.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("run-callers-{}", id()));
        let _left_by_a_crash = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _gone = fs::remove_dir_all(&self.0);
    }
}
