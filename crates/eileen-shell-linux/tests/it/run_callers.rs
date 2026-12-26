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
//! The test starts this binary again as the run: `eileen_runtime::cli::run`, the function behind
//! `eileen run`, with those servers over the registry it hands its wiring, and a component of the
//! test's own beside them ([`Calls`]). So the run adopts what its descendants orphan by its own
//! call of `eileen_supervisor::ipc::adopt_orphans`, without which it could not say that row (e)'s
//! caller is outside and would refuse it. No other run could show that row: only the servers know
//! the owner's token, which `eileen` writes nowhere yet, so no caller of the real binary's owner's
//! pipe is welcome. The run opens `ws(1)` and `ws(2)` as workers and starts every other process
//! through `eileen_supervisor::spawn`, from an empty environment: first this binary in each
//! session's job under its key, as a session's CLI is, which holds the job until the run ends, so
//! every caller is checked while both jobs are live, then its callers. A caller makes three calls,
//! each on a connection of its own, and says what each answered: `ws(1)`'s shim's hello on the
//! sessions' pipe with its token, the owner's hello on the owner's pipe with the owner's token,
//! and `ws(1)`'s `Stop` hook with its bearer token.
//!
//! | Place | Sessions' pipe | Owner's pipe | Hooks |
//! |---|---|---|---|
//! | (a) in `ws(1)`'s job, as its leader | welcome | closed | 2xx |
//! | (b) in `ws(2)`'s job, with `ws(1)`'s tokens | closed | closed | 403 |
//! | (c) a child of the run in no registry | closed | closed | 403 |
//! | (d) started from `ws(1)`'s job, in a session of its own | welcome | closed | 2xx |
//! | (e) outside the run, started by the test | closed | welcome | 403 |
//! | (f) in a job with no key | closed | closed | 403 |
//! | (g) left by a command of `ws(1)`'s job that has ended | closed | closed | 403 |
//!
//! Row (a)'s caller leads its job, as the claude CLI does, which posts every hook from its own
//! process (WP10's record, point 44). Row (d)'s is below the leader and in a session of its own, as
//! `spawn` gives every child and the claude CLI gives each Bash command: it is in `ws(1)`'s job by
//! its parents, so `ws(1)`'s own endpoints take it and the owner's pipe does not, as on Windows,
//! whose Job Objects hold it. A shim, one of the CLI's MCP servers, is below the leader too, in its
//! session, which no caller here is, since nothing else may start a process; `eileen-supervisor`'s
//! `tests::jobs::linux::a_descendant_that_leaves_its_session_is_still_in_its_job` has both.
//!
//! The rows are MACOS.md section 6's: a job is what descends from its leader by living parents
//! (LINUX.md section 5). Row (c)'s caller is the run's own child, which no job's leader is above, so
//! which job it is in cannot be shown and all three refuse it. Row (g)'s is too, once the shell
//! that started it with `setsid` has exited (a double fork) and the run has adopted it: it is
//! refused as what a job left, though its leader runs on, and never taken for a process outside.
//! Once it exits, the run reaps it, and has no child left but the two sessions' processes.
//!
//! Every wait has a deadline: the test's by [`WITHIN`], short of the default profile's
//! slow-timeout, and each of the run's and the callers' by [`HANG`] or less, so a caller that
//! hangs or panics shows as its row's reason, with its stderr, and the test's own deadline names
//! the rows said so far. A guard removes the runtime folder even when the test panics, and every
//! process dies with its parent (the supervisor's parent-death signal) but row (g)'s, which has
//! lost its parent and ends by its own deadlines. Once #734 merges, its
//! `callers.rs` in `eileen-runtime`, widened to Linux by an amendment of that crate, replaces
//! this copy, which can drift from the run's servers.

use std::env::{current_exe, var, var_os};
use std::ffi::OsStr;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::id;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::{EffectFamily, ShimRole};
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError};
use eileen_contracts::tools::DISPATCH_VERSION;
use eileen_core::CoreConfig;
use eileen_runtime::cli::{NoOrigins, NoProbe, RunArgs, Wired, run};
use eileen_runtime::dispatch::server::{self as dispatch, Dispatcher, Pipes, Setup};
use eileen_runtime::loopback::server::{self as loopback, Loopback, OsCallers};
use eileen_runtime::paths::place::Grounds;
use eileen_runtime::pipes::{Image, OsPipe};
use eileen_runtime::sessions::{OsRandom, Sessions};
use eileen_stdx::clock::SystemClock;
use eileen_supervisor::ipc::{JobKey, Jobs, PipeConn, PipeServer};
use eileen_supervisor::{Child, ChildSpec, spawn};
use rustix::process::{Signal, child_subreaper, getpid, getppid, kill_process};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::net::TcpStream;
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout, timeout_at};

use crate::core_ports::ports;

/// Names the role a run of this binary plays: `run`, `session`, `call`, `orphan`, a caller that
/// first waits until its parent has exited, or `relay`, a caller in a job that starts a caller in
/// a session of its own and says what that one said.
const ROLE: &str = "EILEEN_RUN_CALLERS_TEST_ROLE";
/// The parent an `orphan` waits to lose, by its process id.
const PARENT: &str = "EILEEN_RUN_CALLERS_TEST_PARENT";
/// What a job's leader does to leave the program that is its first argument without a parent: on a
/// line on stdin it runs a command, a shell that starts the program in a session of its own and
/// exits at once, and it lives on until its stdin closes.
const LEAVES: &str = concat!(
    "read -r _; ",
    r#"/bin/sh -c 'EILEEN_RUN_CALLERS_TEST_PARENT=$$ /usr/bin/setsid "$0" "$@" &' "$0" "$@"; "#,
    "read -r _; exit 0",
);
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
/// How long the run has to reap what a job left once that has said its answers, short of
/// [`HANG`], so that a run that does not reap shows as its row's reason.
const REAPS_WITHIN: Duration = Duration::from_secs(8);

/// A worker's `Stop` hook as the CLI posts it, in the shape of WP3's recorded one.
const BODY: &str = concat!(
    r#"{"session_id":"a3b57c79-73b3-485d-8511-c5ae9b1cdac5","cwd":"/home/owner/project","#,
    r#""permission_mode":"dontAsk","hook_event_name":"Stop","stop_hook_active":false,"#,
    r#""last_assistant_message":"Done: the tests passed."}"#,
);

/// The table, a row a place: what the sessions' pipe, the owner's pipe and the hooks
/// endpoint answered a caller there, as the module's doc lists them.
const LINUX: [&str; 8] = [
    "(a) welcome closed 2xx",
    "(b) closed closed 403",
    "(c) closed closed 403",
    "(d) welcome closed 2xx",
    "(e) closed welcome 403",
    "(f) closed closed 403",
    "(g) closed closed 403",
    "(g) reaped",
];

fn ws(n: u128) -> WorkerSessionId {
    WorkerSessionId::from_parts(1_790_000_000_000, n)
}

#[tokio::test]
async fn each_server_takes_a_caller_by_its_place_in_jobs_by_proven_parents() {
    let by = Instant::now() + WITHIN;
    let folder = Folder::new();
    let mut run = Started::new(&spec("run", "", folder.path().as_os_str(), None));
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
    drop(run.stdin);
    let status = timeout_at(by, run.child.wait()).await;
    let status = status
        .unwrap_or_else(|_| panic!("a hang at the run's end, with {table:?}: {:?}", run.printed));
    let status = status.unwrap();
    assert!(status.success(), "the run ended with {status:?}: {:?}", run.printed);
    assert_eq!(
        table, LINUX,
        "a caller in no registry is unknown, so refused everywhere, as is one that a job left \
         behind, and one that a job started is in that job in whatever session it is"
    );
}

/// Each role's side: nothing unless a test started this binary in one. A plain test, since
/// `eileen run` builds its runtime itself. A session's process holds its job until its stdin
/// closes, and a caller waits for a line there, which comes once it is entered in the registry.
#[test]
fn helper() {
    let Some(role) = var_os(ROLE) else { return };
    match role.to_str().unwrap() {
        "run" => serve(),
        "session" => {
            let _read = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        }
        role => {
            let _go = std::io::stdin().read_line(&mut String::new()).unwrap();
            let runtime =
                tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            match role {
                "call" => runtime.block_on(call()),
                "orphan" => runtime.block_on(orphan()),
                "relay" => runtime.block_on(relay()),
                other => panic!("no role {other:?}"),
            }
        }
    }
}

/// The run: `eileen run`'s own function, its data folder in the test's runtime folder, with the
/// three servers and [`Calls`] as its components, until that one sends the process the SIGINT of a
/// Ctrl+C.
fn serve() {
    let data_dir = PathBuf::from(var_os(RUNTIME_DIR).unwrap()).join("data");
    let args = RunArgs { data_dir: Some(data_dir), ..RunArgs::default() };
    let ran = run(&args, |_args, root| {
        let adopts = child_subreaper().unwrap().is_some();
        assert!(adopts, "the run adopts orphans before its wiring can start a child");
        let ([dispatcher, hooks], doors) = servers(root.jobs);
        let calls = Box::new(Calls { jobs: root.jobs.clone(), doors });
        let components: Vec<Box<dyn Component>> = vec![dispatcher, hooks, calls];
        Ok(Wired { config: CoreConfig::default(), ports: ports(), components })
    });
    assert_eq!(ran, Ok(()), "the run and both servers ended well at Ctrl+C");
}

/// Starts a process in each session's job, as a session's CLI is, says how the run's own callers
/// fared, then what a caller needs, and stops the run once the test closes its stdin.
struct Calls {
    jobs: Jobs,
    doors: String,
}

impl Component for Calls {
    fn name(&self) -> &'static str {
        "test_calls"
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[]
    }

    fn start(
        self: Box<Self>,
        _ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(async move {
            let Self { jobs, doors } = *self;
            let runtime_dir = var_os(RUNTIME_DIR).unwrap();
            let open =
                |n| spawn(&spec("session", "", &runtime_dir, Some(keyed(&jobs, n)))).unwrap();
            let mut sessions = [open(1), open(2)];
            own_callers(&jobs, &doors, &runtime_dir).await;
            println!("{SAID}(g) {}", left_beside(&sessions).await);
            println!("{SAID}doors {doors}");
            stdin_closed().await;
            for session in &mut sessions {
                drop(session.take_stdin());
                let status = timeout(HANG, session.wait()).await.expect("a hang").unwrap();
                assert!(status.success(), "a session's process ended with {status:?}");
            }
            kill_process(getpid(), Signal::INT).unwrap();
            Ok(())
        })
    }
}

/// Waits until the run has no child but its `sessions`' processes, so until it has reaped the
/// orphan of row (g), the one other whose exit nothing here waits for. Answers `reaped`, or which
/// children are left, each by its id and its state.
async fn left_beside(sessions: &[Child]) -> String {
    let ours: Vec<u32> = sessions.iter().filter_map(Child::id).collect();
    let mut left = Vec::new();
    let reaped = async {
        loop {
            left = children().into_iter().filter(|(child, _)| !ours.contains(child)).collect();
            if left.is_empty() {
                return;
            }
            tokio::task::yield_now().await;
        }
    };
    match timeout(REAPS_WITHIN, reaped).await {
        Ok(()) => "reaped".to_owned(),
        Err(_) => format!("left {left:?}"),
    }
}

/// This process's children, each with its state, `Z` for a zombie, from every `/proc/<pid>/stat`.
fn children() -> Vec<(u32, String)> {
    let mut children = Vec::new();
    for entry in fs::read_dir("/proc").unwrap() {
        let name = entry.unwrap().file_name();
        let Some(pid) = name.to_str().and_then(|name| name.parse().ok()) else { continue };
        // A process can end between the listing and the read.
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        let Some((_name, fields)) = stat.rsplit_once(") ") else { continue };
        let mut fields = fields.split(' ');
        let (state, parent) = (fields.next().unwrap(), fields.next().unwrap());
        if parent == id().to_string() {
            children.push((pid, state.to_owned()));
        }
    }
    children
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
    let callers = Arc::new(OsCallers(jobs.clone()));
    let limits = loopback::Limits::default();
    let hooks = Loopback::new(listener, sessions.clone(), callers, Arc::new(NoProbe), limits);
    let setup = Setup {
        sessions,
        owner,
        shim: Image::new(image),
        origins: Arc::new(NoOrigins),
        door: hooks.door(),
        tools: Vec::new(),
        clock: Arc::new(SystemClock::new()),
        random,
        limits: dispatch::Limits::default(),
    };
    let dispatcher =
        Dispatcher::new(Pipes { sessions: pipe(SESSIONS_PIPE), owner: pipe(OWNER_PIPE) }, setup);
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
        ('g', "orphan", Some(keyed(jobs, 1))),
    ] {
        let mut spec = spec(role, doors, runtime_dir, place);
        if role == "orphan" {
            spec = left_by_a_command(spec);
        }
        let answers = Started::caller(spec).answers().await;
        println!("{SAID}({row}) {answers}");
    }
}

/// `spec`, started by a command of a job's leader that ends at once ([`LEAVES`]): the leader is
/// then what is started where `spec` says.
fn left_by_a_command(spec: ChildSpec) -> ChildSpec {
    let program = spec.program.clone().into_os_string();
    let args = [OsStr::new("-c").to_owned(), OsStr::new(LEAVES).to_owned(), program];
    ChildSpec {
        program: PathBuf::from("/bin/sh"),
        args: args.into_iter().chain(spec.args).collect(),
        ..spec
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

/// A caller that a job left: makes its calls once its parent has exited, and so has another.
async fn orphan() {
    let parent = var(PARENT).unwrap();
    let left = async {
        while getppid().is_some_and(|now| now.as_raw_pid().to_string() == parent) {
            tokio::task::yield_now().await;
        }
    };
    timeout(HANG, left).await.expect("a hang");
    call().await;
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
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    printed: Vec<String>,
}

impl Started {
    fn new(spec: &ChildSpec) -> Self {
        let mut child = spawn(spec).unwrap();
        let stdin = child.take_stdin().unwrap();
        let lines = BufReader::new(child.take_stdout().unwrap()).lines();
        Self { child, stdin, lines, printed: Vec::new() }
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
    /// with what it printed and its stderr, which the test's table then shows. The caller starts
    /// at the line written here, and its stdin closes once it has said its own.
    async fn answers(mut self) -> String {
        let by = Instant::now() + HANG;
        let mut stderr = self.child.take_stderr().unwrap();
        let mut errors = Vec::new();
        // One that has ended already says so by its status.
        let _gone = self.stdin.write_all(b"go\n").await;
        let said = timeout_at(by, self.said()).await;
        drop(self.stdin);
        let _read = timeout_at(by, stderr.read_to_end(&mut errors)).await;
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
