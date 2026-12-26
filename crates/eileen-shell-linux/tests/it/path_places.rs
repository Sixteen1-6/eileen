//! A worker's file tools over real files, from the hook the CLI posts to the core's answer: the
//! run's hooks endpoint places each path with [`LinuxPathProbe`] against the session's own job
//! folders, and `eileen-core`'s core, with a live job, passes the call or refuses it. What is
//! played here is the CLI, which posts the hook, the caller check, whose real form is
//! `run_admission`'s, and `eileen-cli`'s wiring, whose grounds [`grounds`] builds the same way:
//! the job works in `run/<session>/cwd` under Eileen's data folder, or in its own folder in the
//! home's jobs folder, with the run-wide lists of the home. The same rules as data, on every OS,
//! are `eileen-runtime`'s (`paths::place::tests::linux`).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::net::SocketAddrV4;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::{
    Caller, Effect, Input, PathClass, ShimRole, ToolCallRequest, UserInput,
};
use eileen_contracts::harness::{BrainCmd, WorkerCmd, WorkerEvent};
use eileen_contracts::ids::{
    Envelope, MonoTime, Personal, SessionId, ToolName, TraceCtx, Untrusted, WallTime,
    WorkerSessionId,
};
use eileen_contracts::jobs::{CallOrigin, TurnAuthority};
use eileen_contracts::ports::{Component as _, ComponentCtx};
use eileen_core::{Core, CoreConfig, CorePorts};
use eileen_platform::Deadline;
use eileen_runtime::bootstrap::SliceResolver;
use eileen_runtime::loopback::server::{CallerUnknown, Callers, Limits, Loopback, bind};
use eileen_runtime::paths::place::{Grounds, place};
use eileen_runtime::paths::wide::RunWide;
use eileen_runtime::paths::{PathForm, PathScope};
use eileen_runtime::sessions::{OsRandom, Sessions};
use eileen_shell_linux::LinuxPathProbe;
use eileen_stdx::rng::CoreRng;
use eileen_supervisor::ipc::{JobKey, Moment, PeerFacts};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};

use crate::core_ports;
use crate::paths::{Tree, as_mount, recorded};
use crate::shell_component::{Effects, Inputs, Shutdown};

/// A deadline no walk here comes near.
const SOON: Deadline = Deadline::after(Duration::from_secs(10));

/// The probe over a table that gives the tree's mount a device of its own, so no other mount of
/// this machine (`WSLg`'s second mount of the root) adds a name.
fn probe(tree: &Tree) -> LinuxPathProbe {
    LinuxPathProbe::new(recorded(tree, as_mount("ext4", "/dev/x", "rw"), b""))
}

/// A home with the user's keys, and Eileen's data folder in it.
fn home(test: &str) -> Tree {
    let tree = Tree::new(test);
    tree.folder("u/.ssh").file("u/.ssh/id").folder("u/.local/share/eileen/run");
    tree.folder("u/other").file("u/other/a.txt");
    tree
}

/// The run-wide lists of the tree's home `u`, as `eileen run` reads them at its start.
fn wide(tree: &Tree, probe: &LinuxPathProbe) -> RunWide {
    let home = tree.at("u");
    let var = |name: &str| (name == "HOME").then(|| OsString::from(&home));
    RunWide::read(PathForm::Linux, var).finals(probe, SOON)
}

/// The grounds `eileen-cli` registers for a session that works in `cwd` with `job_folders`.
fn grounds(tree: &Tree, probe: &LinuxPathProbe, cwd: &str, job_folders: Vec<String>) -> Grounds {
    let wide = wide(tree, probe);
    let job = PathScope {
        job_folders,
        data_dirs: vec![tree.at("u/.local/share/eileen")],
        ..PathScope::default()
    };
    let scope = wide.place_job(job, probe, SOON);
    let env = BTreeMap::from([("HOME".to_owned(), tree.at("u"))]);
    Grounds { form: PathForm::Linux, cwd: cwd.to_owned(), env, scope: wide.into_scope(scope) }
}

/// Where a general job's folder is, as the harness makes it from the core's `cwd` (section 2.15).
#[derive(Clone, Copy)]
enum Jobs {
    /// A run with no jobs folder: `run/<session>/cwd` under Eileen's data folder.
    InEileensData,
    /// The jobs folder in the home.
    InTheHome,
}

impl Jobs {
    /// The folder in the home `u` that `cwd`, `jobs/<session>/<name>`, names.
    fn folder(self, cwd: &str) -> String {
        let (session, name) = cwd.strip_prefix("jobs/").unwrap().split_once('/').unwrap();
        match self {
            Self::InEileensData => format!("u/.local/share/eileen/run/{session}/cwd"),
            Self::InTheHome => format!("u/.eileen/jobs/{name}"),
        }
    }
}

/// The core, stepped by the test.
struct Stepped {
    core: Core,
    rng: CoreRng,
    seq: u64,
}

impl Stepped {
    fn step(&mut self, body: Input) -> Vec<Effect> {
        self.seq += 1;
        let mono = MonoTime(self.seq * 1_000_000);
        let at = WallTime(1_790_000_000_000_000 + i64::try_from(self.seq).unwrap() * 1_000);
        let input = Envelope { seq: self.seq, at, mono, ctx: TraceCtx::default(), body };
        let mut effects = Vec::new();
        self.core.step(mono, &mut self.rng, input, &mut effects);
        effects.into_iter().map(|effect| effect.body).collect()
    }

    /// A core whose one job, asked for in words, has a session that is ready for its tools;
    /// with that session and its working folder, as the core names it.
    fn working() -> (Self, WorkerSessionId, String) {
        let ports = CorePorts { resolver: Box::new(SliceResolver), ..core_ports::ports() };
        let core = Core::new(CoreConfig::default(), ports, None);
        let mut this = Self { core, rng: CoreRng::from_seed(3), seq: 0 };
        let asked = "Eileen, create a file called hello dot txt containing hi";
        let text = Personal::new(asked.to_owned());
        let effects = this.step(Input::User(UserInput::Typed { text }));
        let turn = effects.iter().find_map(|effect| {
            if let Effect::Brain(BrainCmd::Turn { turn, .. }) = effect { Some(*turn) } else { None }
        });
        let turn = turn.expect("a brain turn");
        let args = r#"{"kind": "general", "task": "create hello.txt containing hi"}"#;
        let effects = this.step(Input::ToolCall(ToolCallRequest {
            caller: Caller::Shim { connection: 1, role: ShimRole::Brain },
            origin: CallOrigin::Brain { turn, authority: TurnAuthority::Addressed },
            tool: ToolName::new("jobs_dispatch").unwrap(),
            args: Untrusted::new(args.parse().unwrap()),
            paths: Vec::new(),
            urls: Vec::new(),
            traceparent: None,
            tool_use_id: None,
        }));
        let started = effects.into_iter().find_map(|effect| {
            if let Effect::Worker(session, WorkerCmd::Start(spec)) = effect {
                Some((session, spec.cwd))
            } else {
                None
            }
        });
        let (session, cwd) = started.expect("a session for the job");
        this.step(Input::Worker(session, WorkerEvent::Ready { pid: 42 }));
        let init = WorkerEvent::Init {
            session_id: "s1".to_owned(),
            model: "a-model".to_owned(),
            tools: Vec::new(),
            mcp_servers: vec!["eileen:connected".to_owned()],
            plugins: Vec::new(),
            capabilities: Vec::new(),
        };
        this.step(Input::Worker(session, init));
        (this, session, cwd)
    }
}

/// Every caller is in its session's job, which `run_admission` checks for real.
struct Inside(WorkerSessionId);

impl Callers for Inside {
    fn facts(
        &self,
        _local: SocketAddrV4,
        _peer: SocketAddrV4,
        _accepted: Moment,
    ) -> Result<PeerFacts, CallerUnknown> {
        Ok(PeerFacts { image: None, jobs: vec![JobKey::Session(self.0)], in_any_job: true })
    }
}

/// Posts `session`'s `PreToolUse` hook for `tool` on `path` to `port`, as the CLI does.
async fn post(port: u16, session: WorkerSessionId, token: &str, call: (&str, &str)) -> TcpStream {
    let (tool, path) = call;
    let arg = if tool == "Grep" { "path" } else { "file_path" };
    let path = path.replace('\t', "\\t").replace('\n', "\\n");
    let body = format!(
        r#"{{"session_id":"s1","cwd":"/","permission_mode":"dontAsk","hook_event_name":"PreToolUse","tool_name":"{tool}","tool_input":{{"{arg}":"{path}","content":"hi"}},"tool_use_id":"toolu_1"}}"#
    );
    let request = format!(
        "POST /v1/hooks/claude/{session}/pre-tool-use HTTP/1.1\r\nAccept: application/json\r\n\
         Content-Type: application/json\r\nAuthorization: Bearer {token}\r\n\
         X-Eileen-Session: {session}\r\nUser-Agent: axios/1.15.2\r\nContent-Length: {}\r\n\
         Host: 127.0.0.1:{port}\r\nConnection: keep-alive\r\n\r\n{body}",
        body.len()
    );
    let mut conn = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    conn.write_all(request.as_bytes()).await.unwrap();
    conn
}

/// The body of the whole answer on `conn`.
async fn answer(mut conn: TcpStream) -> String {
    let mut answer = String::new();
    conn.read_to_string(&mut answer).await.unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    body.to_owned()
}

/// Each of `calls`, a tool and its path, through the endpoint and the core of a live job, with
/// the answer the CLI gets. `lay` puts files in the job's folder, given its path.
async fn answers(
    tree: &Tree,
    jobs: Jobs,
    lay: impl FnOnce(&str),
    calls: &[(&str, &str)],
) -> Vec<(String, String)> {
    let (mut core, session, cwd) = Stepped::working();
    let cwd = tree.at(&jobs.folder(&cwd));
    fs::create_dir_all(&cwd).unwrap();
    lay(&cwd);
    let listener = bind().unwrap();
    let port = listener.local_addr().unwrap().port();
    let sessions = Sessions::new(port, "eileen-dispatch-unused".to_owned(), Arc::new(OsRandom));
    let probe = probe(tree);
    let grounds = grounds(tree, &probe, &cwd, vec![cwd.clone()]);
    let (hook, _shim) = sessions.open(session, ShimRole::Worker(session), grounds).unwrap();
    let callers = Arc::new(Inside(session));
    let server = Loopback::new(listener, sessions, callers, Arc::new(probe), Limits::default());
    let (inputs, mut queued) = Inputs::refusing(0);
    let (effects, source) = mpsc::channel(1);
    let (shutdown, signal) = watch::channel(false);
    let ctx = ComponentCtx {
        inputs: Box::new(inputs),
        effects: Box::new(Effects(source)),
        data_dir: PathBuf::from("data"),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(Shutdown(signal)),
    };
    let client = async {
        let mut all = Vec::new();
        for &(tool, path) in calls {
            let path = path.replace("{job}", &cwd).replace("{home}", &tree.at("u"));
            let conn = post(port, session, hook.token.expose(), (tool, &path)).await;
            for body in core.step(queued.recv().await.unwrap()) {
                if matches!(body, Effect::Hook(..)) {
                    let (at, mono, ctx) = (WallTime(0), MonoTime(0), TraceCtx::default());
                    effects.send(Envelope { seq: 0, at, mono, ctx, body }).await.unwrap();
                }
            }
            all.push((format!("{tool} {path:?}"), answer(conn).await));
        }
        shutdown.send(true).unwrap();
        all
    };
    let (ended, all) = tokio::join!(Box::new(server).start(ctx), client);
    assert_eq!(ended, Ok(()), "the endpoint ends well at shutdown");
    all
}

/// The job's folder with a file, a link to the user's keys and a bare repository.
fn lay(cwd: &str, keys: &str) {
    fs::write(format!("{cwd}/have.txt"), "x").unwrap();
    symlink(keys, format!("{cwd}/keys")).unwrap();
    for folder in ["bare/objects", "bare/refs"] {
        fs::create_dir_all(format!("{cwd}/{folder}")).unwrap();
    }
    fs::write(format!("{cwd}/bare/HEAD"), "ref: refs/heads/main\n").unwrap();
}

#[tokio::test]
async fn a_file_call_in_the_jobs_own_folder_passes_the_core() {
    let tree = home("place-own");
    let calls = [
        // The file S1's Claude job asks to write.
        ("Write", "{job}/hello.txt"),
        ("Write", "hello.txt"),
        ("Write", "{job}/new/folder/a.txt"),
        ("Write", "{job}/new/../b.txt"),
        ("Read", "{job}/have.txt"),
        ("Edit", "have.txt"),
        ("Grep", "{job}/new folder"),
    ];
    let keys = tree.at("u/.ssh");
    for jobs in [Jobs::InEileensData, Jobs::InTheHome] {
        for (call, answer) in answers(&tree, jobs, |cwd| lay(cwd, &keys), &calls).await {
            assert_eq!(answer, "{}", "{call}: no decision, so the CLI's own rules let it run");
        }
    }
}

/// The core refuses what it would ask about until it can ask.
#[tokio::test]
async fn a_job_in_the_jobs_folder_is_not_let_into_another_jobs_folder_or_the_rest_of_it() {
    let tree = home("place-jobs");
    tree.folder("u/.eileen/jobs/2026-01-02-other").file("u/.eileen/jobs/2026-01-02-other/a.txt");
    let calls = [
        ("Write", "{home}/.eileen/jobs/2026-01-02-other/b.txt"),
        ("Write", "../2026-01-02-other/b.txt"),
        ("Read", "{home}/.eileen/jobs/2026-01-02-other/a.txt"),
        ("Edit", "../2026-01-02-other/a.txt"),
        ("Write", "{home}/.eileen/jobs/new.txt"),
        ("Write", "{job}-2/new.txt"),
        ("Grep", "{home}/.eileen/jobs"),
        ("Read", "{home}/.ssh/id"),
    ];
    for (call, answer) in answers(&tree, Jobs::InTheHome, |_| (), &calls).await {
        assert!(answer.contains(r#""permissionDecision":"deny""#), "{call}: {answer}");
    }
}

#[tokio::test]
async fn a_file_call_anywhere_else_keeps_the_cores_refusal() {
    let tree = home("place-else");
    let calls = [
        ("Read", "{home}/.ssh/id"),
        ("Write", "{home}/.ssh/authorized_keys"),
        ("Write", "~/.ssh/authorized_keys"),
        ("Write", "$HOME/.ssh/authorized_keys"),
        ("Write", "keys/authorized_keys"),
        ("Write", "{job}/none/../../../../../../../.ssh/authorized_keys"),
        ("Read", "{home}/other/a.txt"),
        ("Write", "{home}/other/b.txt"),
        ("Write", "../b.txt"),
        ("Write", "{job}2/b.txt"),
        ("Write", "bare/hooks/post-commit"),
        ("Write", ".git/hooks/post-commit"),
        ("Read", "/proc/self/environ"),
        ("Read", "/etc/passwd"),
        ("Write", "/dev/null"),
        ("Write", ""),
        ("Grep", "{home}/.ssh"),
        // The CLI trims a path before it opens it, and its Grep posts the hook the path untrimmed.
        ("Grep", "\t{home}/.ssh"),
        ("Grep", " ~/.ssh"),
        ("Grep", "\n/etc"),
        ("Write", "\u{a0}{home}/.ssh/authorized_keys"),
        ("Write", "\u{feff}/etc/x"),
    ];
    let keys = tree.at("u/.ssh");
    let jobs = Jobs::InEileensData;
    for (call, answer) in answers(&tree, jobs, |cwd| lay(cwd, &keys), &calls).await {
        assert!(answer.contains(r#""permissionDecision":"deny""#), "{call}: {answer}");
    }
}

#[test]
fn a_job_behind_a_link_is_the_jobs_own_and_one_that_leads_to_the_home_or_eileens_data_is_not() {
    let tree = home("place-link");
    tree.folder("disk/repo").link("u/repo", &tree.at("disk/repo")).link("u/all", ".");
    tree.link("u/runs", ".local/share/eileen/run");
    let probe = probe(&tree);
    let class = |folder: &str, text: &str| {
        let cwd = tree.at(folder);
        let grounds = grounds(&tree, &probe, &cwd, vec![cwd.clone()]);
        let names = place(text, grounds.place(), &probe, SOON);
        names.into_iter().map(|name| (name.class, name.canonical)).collect::<Vec<_>>()
    };
    let own = [(PathClass::JobFolder, tree.at("disk/repo/new.txt"))];
    assert_eq!(class("u/repo", "new.txt"), own, "relative");
    assert_eq!(class("u/repo", &tree.at("u/repo/new.txt")), own, "as written");
    assert_eq!(class("u/repo", &tree.at("disk/repo/new.txt")), own, "by its final path");
    let other = [(PathClass::Elsewhere, tree.at("u/other/new.txt"))];
    assert_eq!(class("u/all", "other/new.txt"), other, "a link to the home is no job folder");
    let data = [(PathClass::EileenData, tree.at("u/.local/share/eileen/run/s2/cwd/a.txt"))];
    assert_eq!(class("u/runs", "s2/cwd/a.txt"), data, "nor one to the sessions' folders");
}

#[test]
fn a_linked_head_and_a_desktop_entrys_target_are_read_from_the_files() {
    let tree = home("place-reads");
    tree.folder("u/job/old/objects").folder("u/job/old/refs").file("u/job/run.sh");
    tree.link("u/job/old/HEAD", "refs/heads/main");
    let entry = |name: &str, url: &str| {
        let text = format!("[Desktop Entry]\nType=Link\nName=x\nURL=file://{}\n", tree.at(url));
        fs::write(tree.at(name), text).unwrap();
    };
    entry("u/job/keys.desktop", "u/.ssh/id");
    entry("u/job/own.desktop", "u/job/run.sh");
    let probe = probe(&tree);
    let cwd = tree.at("u/job");
    let grounds = grounds(&tree, &probe, &cwd, vec![cwd.clone()]);
    let classes = |text: &str| {
        let names = place(text, grounds.place(), &probe, SOON);
        names.into_iter().map(|name| (name.class, name.git_component)).collect::<Vec<_>>()
    };
    assert_eq!(classes("old/config"), [(PathClass::GitInternals, true)], "as git reads it");
    let both = [(PathClass::JobFolder, false), (PathClass::Credential, false)];
    assert_eq!(classes("keys.desktop"), both);
    assert_eq!(classes("own.desktop"), [(PathClass::JobFolder, false); 2]);
}
