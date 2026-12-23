//! The hooks' loopback endpoint of `eileen run` on Linux, with the real caller check behind it:
//! `eileen-runtime`'s `Loopback`, made as the run's servers make it (`OsCallers` over the run's
//! `Jobs`, tokens from `OsRandom`, `NoProbe` and the default limits), run as a component under a
//! `ComponentCtx` of the test's own (`shell_component`'s parts). The client is this test binary
//! started again through `eileen_supervisor::spawn`, from an empty environment and in the Claude
//! session class, as the harness starts a session's CLI, inside the registry under a session's
//! key or in no registry at all. It posts a worker's `Stop` hook for session `ws(1)` as the CLI does,
//! with the session's header and its bearer token, and says each answer's status line and body.
//!
//! - From inside `ws(1)`'s own job the hook is acknowledged and reaches the core as one
//!   `Input::Hook` naming `ws(1)`.
//! - From a child of the run in no registry, whose job cannot be shown, and from inside `ws(2)`'s
//!   job with `ws(1)`'s token, it is refused with 403: first with its head alone, so before any
//!   body is read, then whole, and nothing reaches the core.
//!
//! So a hook rests on the owner of its connection that `sock_diag` names and on that process's
//! parents, as `/proc` names them, up to the registry's entry for the session, through `OsCallers`
//! and `hook_caller`, and a client started before the accept passes the start check against the
//! accept's moment (`eileen-supervisor`'s `ipc::linux`, whose own tests refuse a peer too new).
//! It is tested here, not beside the endpoint, since D86's Linux forms are WP10's: the endpoint's
//! own tests use a fake caller check, and `eileen-supervisor`, which has the real one, cannot
//! depend on `eileen-runtime`, which depends on it. The hook is a `Stop`, since a `PostToolUse`
//! is acknowledged and reaches no core (`eileen-runtime`'s `loopback::hooks`). Every wait is for
//! something the test caused: the endpoint's own deadlines answer every request, the client's
//! reads give up after [`PATIENCE`], past those deadlines, the profile's slow-timeout ends a test
//! that never ends, and the client dies with the test (the supervisor's parent-death signal).

use std::env::{current_exe, var, var_os};
use std::future::Future;
use std::io::{Read as _, Write as _};
use std::iter::from_fn;
use std::net::TcpStream;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::{Effect, Input, ShimRole};
use eileen_contracts::harness::HookRequest;
use eileen_contracts::ids::{Envelope, SessionId, Untrusted, WorkerSessionId};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError};
use eileen_runtime::cli::NoProbe;
use eileen_runtime::loopback::server::{Limits, Loopback, OsCallers, bind};
use eileen_runtime::paths::place::Grounds;
use eileen_runtime::sessions::{OsRandom, Sessions};
use eileen_supervisor::ipc::{JobKey, Jobs};
use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use tokio::io::{AsyncBufReadExt as _, BufReader, Lines};
use tokio::process::ChildStdout;
use tokio::sync::{mpsc, watch};

use crate::shell_component::{Effects, Inputs, Shutdown};

/// Marks a run of this binary as the client, and names its posts, in order: `head` sends the
/// request's head alone, `whole` the head and the body.
const CLIENT: &str = "EILEEN_RUN_ADMISSION_TEST_POSTS";
/// The endpoint's port, the session the hook names and the token it presents.
const PORT: &str = "EILEEN_RUN_ADMISSION_TEST_PORT";
const SESSION: &str = "EILEEN_RUN_ADMISSION_TEST_SESSION";
const TOKEN: &str = "EILEEN_RUN_ADMISSION_TEST_TOKEN";
/// The test the client runs.
const HELPER: &str = "run_admission::helper";
/// What starts each line the client says, which the test finds among libtest's own.
const SAID: &str = "said: ";
/// The longest the client waits for an answer, past the endpoint's own deadlines.
const PATIENCE: Duration = Duration::from_secs(30);

/// The session's last message, as the `Stop` hook's body carries it.
const LAST: &str = "Done: the tests passed.";
/// A worker's `Stop` hook as the CLI posts it, in the shape of WP3's recorded one, ending with
/// [`LAST`].
const BODY: &str = concat!(
    r#"{"session_id":"a3b57c79-73b3-485d-8511-c5ae9b1cdac5","cwd":"/home/owner/project","#,
    r#""permission_mode":"dontAsk","hook_event_name":"Stop","stop_hook_active":false,"#,
    r#""last_assistant_message":"Done: the tests passed."}"#,
);

/// The answer to a hook from a process outside its session's job.
const REFUSED: &str = r#"HTTP/1.1 403 Forbidden {"error":"the caller is not this session's"}"#;

fn ws(n: u128) -> WorkerSessionId {
    WorkerSessionId::from_parts(1_790_000_000_000, n)
}

/// Where the client is started: in no registry, or in the run's registry under a session's key.
#[derive(Debug, Clone, Copy)]
enum Placed {
    Unregistered,
    In(WorkerSessionId),
}

#[tokio::test]
async fn a_hook_from_inside_its_sessions_job_reaches_the_core() {
    let (said, offered, taken) = Endpoint::new().serve(Placed::In(ws(1)), "whole").await;
    assert_eq!(said, ["HTTP/1.1 200 OK {}"], "acknowledged");
    let stop = HookRequest::Stop { last_message: Some(Untrusted::new(LAST.to_owned())) };
    assert_eq!(taken, [Input::Hook(ws(1), stop)], "the hook reached the core, naming its session");
    assert_eq!(offered, 1, "once");
}

#[tokio::test]
async fn the_same_hook_from_a_child_in_no_registry_is_refused() {
    let (said, offered, taken) = Endpoint::new().serve(Placed::Unregistered, "head,whole").await;
    assert_eq!(said, [REFUSED, REFUSED], "refused before its body, and with it");
    assert_eq!(offered, 0, "the endpoint offered the core nothing");
    assert_eq!(taken, [], "so the core's queue took nothing");
}

#[tokio::test]
async fn the_hook_from_another_sessions_job_with_this_sessions_token_is_refused() {
    let (said, offered, taken) = Endpoint::new().serve(Placed::In(ws(2)), "head,whole").await;
    assert_eq!(said, [REFUSED, REFUSED], "refused before its body, and with it");
    assert_eq!(offered, 0, "the endpoint offered the core nothing");
    assert_eq!(taken, [], "so the core's queue took nothing");
}

/// The client's side: nothing unless a test started this binary as the client. It makes each
/// post its environment names on a connection of its own and says the answer.
#[test]
fn helper() {
    let Some(posts) = var_os(CLIENT) else { return };
    let (port, session, token) = (var(PORT).unwrap(), var(SESSION).unwrap(), var(TOKEN).unwrap());
    for post in posts.to_str().unwrap().split(',') {
        let whole = match post {
            "head" => false,
            "whole" => true,
            other => panic!("no post {other:?}"),
        };
        println!("{SAID}{}", post_hook(&port, &session, &token, whole));
    }
}

/// Posts `session`'s `Stop` hook with `token` to the endpoint on `port`, its body only when
/// `whole`, and answers the answer's status line and body.
fn post_hook(port: &str, session: &str, token: &str, whole: bool) -> String {
    let mut conn = TcpStream::connect(("127.0.0.1", port.parse::<u16>().unwrap())).unwrap();
    conn.set_read_timeout(Some(PATIENCE)).unwrap();
    let mut request = format!(
        "POST /v1/hooks/claude/{session}/stop HTTP/1.1\r\nAccept: application/json\r\n\
         Content-Type: application/json\r\nAuthorization: Bearer {token}\r\n\
         X-Eileen-Session: {session}\r\nUser-Agent: axios/1.15.2\r\nContent-Length: {}\r\n\
         Host: 127.0.0.1:{port}\r\nConnection: keep-alive\r\n\r\n",
        BODY.len()
    );
    if whole {
        request.push_str(BODY);
    }
    conn.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    conn.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    format!("{} {body}", head.lines().next().unwrap())
}

/// The endpoint as `eileen run` makes it, with `ws(1)` and `ws(2)` open as workers, ready to
/// run.
struct Endpoint {
    run: Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>>,
    port: u16,
    jobs: Jobs,
    /// `ws(1)`'s hook token.
    token: String,
    shutdown: watch::Sender<bool>,
    /// Held while the endpoint runs: it ends when its effect queue closes.
    effects: mpsc::Sender<Envelope<Effect>>,
    inputs: Inputs,
    /// What the core's queue took.
    queued: mpsc::Receiver<Input>,
}

impl Endpoint {
    /// A `Stop` hook places no path, so the sessions' grounds are empty.
    fn new() -> Self {
        let listener = bind().unwrap();
        let port = listener.local_addr().unwrap().port();
        // No dispatcher runs here, so no shim connects to the pipe the registry names.
        let sessions = Sessions::new(port, "eileen-dispatch-unused".to_owned(), Arc::new(OsRandom));
        let (hook, _shim) =
            sessions.open(ws(1), ShimRole::Worker(ws(1)), Grounds::default()).unwrap();
        let _other = sessions.open(ws(2), ShimRole::Worker(ws(2)), Grounds::default()).unwrap();
        assert_eq!(hook.path, format!("v1/hooks/claude/{}", ws(1)), "where its hooks post");
        let jobs = Jobs::new();
        let callers = Arc::new(OsCallers(jobs.clone()));
        let server =
            Loopback::new(listener, sessions, callers, Arc::new(NoProbe), Limits::default());
        let (inputs, queued) = Inputs::refusing(0);
        let (effects, source) = mpsc::channel(1);
        let (shutdown, signal) = watch::channel(false);
        let ctx = ComponentCtx {
            inputs: Box::new(inputs.clone()),
            effects: Box::new(Effects(source)),
            data_dir: PathBuf::from("data"),
            session: SessionId::from_parts(1, 1),
            shutdown: Box::new(Shutdown(signal)),
        };
        let run = Box::new(server).start(ctx);
        let token = hook.token.expose().to_owned();
        Self { run, port, jobs, token, shutdown, effects, inputs, queued }
    }

    /// Runs the endpoint while a client `placed` so makes `posts`, then shuts it down, and
    /// answers what the client said, how many inputs the endpoint offered the core and every
    /// input the core's queue took.
    async fn serve(self, placed: Placed, posts: &str) -> (Vec<String>, usize, Vec<Input>) {
        let Self { run, port, jobs, token, shutdown, effects: _effects, inputs, mut queued } = self;
        // The client is in `jobs` before the endpoint can check it: the test's runtime has one
        // thread, and `Client::start` blocks it until `spawn` has entered the child, so the
        // endpoint's accept task cannot run before then, however soon the client connects.
        let client = async {
            let said = Client::start(port, &token, &jobs, placed, posts).said().await;
            shutdown.send(true).unwrap();
            said
        };
        let (outcome, said) = tokio::join!(run, client);
        assert_eq!(outcome, Ok(()), "the endpoint ends well at shutdown");
        (said, inputs.count(), from_fn(|| queued.try_recv().ok()).collect())
    }
}

/// A run of this binary as the client, and what it has printed that it did not say.
struct Client {
    child: Child,
    lines: Lines<BufReader<ChildStdout>>,
    printed: Vec<String>,
}

impl Client {
    /// Starts the client for `ws(1)`'s endpoint on `port` with `token`, from an empty
    /// environment, in `jobs` under the key `placed` names, or in no registry.
    fn start(port: u16, token: &str, jobs: &Jobs, placed: Placed, posts: &str) -> Self {
        let (port, session) = (port.to_string(), ws(1).to_string());
        let mut spec = ChildSpec::new("test.run_admission", current_exe().unwrap())
            .args([HELPER, "--exact", "--nocapture"])
            .envs([
                (CLIENT, posts),
                (PORT, port.as_str()),
                (SESSION, session.as_str()),
                (TOKEN, token),
            ])
            .class(ChildClass::ClaudeSession);
        spec.env_clear = true;
        if let Placed::In(key) = placed {
            spec.jobs = Some(jobs.clone());
            spec.job_key = Some(JobKey::Session(key));
        }
        let mut child = spawn(&spec).unwrap();
        let lines = BufReader::new(child.take_stdout().unwrap()).lines();
        Self { child, lines, printed: Vec::new() }
    }

    /// Every line the client says, read until its stdout ends, once it has exited with its test
    /// passed.
    async fn said(mut self) -> Vec<String> {
        let mut said = Vec::new();
        while let Some(line) = self.lines.next_line().await.unwrap() {
            match line.split_once(SAID) {
                Some((_, answer)) => said.push(answer.to_owned()),
                None => self.printed.push(line),
            }
        }
        let status = self.child.wait().await.unwrap();
        assert!(status.success(), "the client ended with {status:?}: {:?}", self.printed);
        said
    }
}
