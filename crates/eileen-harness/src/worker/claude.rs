//! The Claude worker (sections 2.5, 3.3.8 and 6.5): one `claude -p` session in stream-json that
//! runs one job, without the warm pool, which comes later.
//!
//! - `start` refuses a spec whose snapshot, worktree, build slot or memory limit it does not
//!   carry out yet, registers the session's hook and shim tokens with the redactor for the
//!   session's life, writes the session's run folder (the settings file and the MCP config of
//!   `session_files`, and the working folder when it is the session's scratch folder there; a
//!   repository named as the working folder must already exist), and spawns the located
//!   executable through `eileen_supervisor` in the Claude class (a kill-on-close Job Object at
//!   below-normal priority) with exactly the session's environment. The CLI writes nothing on
//!   stdout, `system/init` included, until its first user line (CLI 2.1.316), so readiness
//!   comes from the stdio control protocol, which it answers before any user line:
//!   `initialize`, then `mcp_status` until `eileen` is `connected`, all within
//!   `HarnessConfig::init_deadline`. A session whose `eileen` is `failed` (or any status but
//!   `pending`) is killed and never bound (section 2.5), with a `worker.refused` log; any other
//!   start that fails (the deadline, an exit, an error reply) logs `worker.fault`.
//! - `bind` writes the first user line: the task, then `Follow skill eileen-learned:<id>`, or
//!   the skill's text instead when the session's snapshot lacks it (section 2.10), then the
//!   facts block.
//! - `send` writes later user turns, the interrupt as a `control_request` once the first turn's
//!   init offers it, and cancels by killing the Job Object and waiting for the job to empty. A
//!   write that fails or passes its deadline may have left part of a line on the CLI's stdin,
//!   so it ends the session.
//! - `next_event` gives the first turn's `Init`, then each line's worker events, and `Exited`
//!   with the exit code once stdout closes, or after a cancel. Every init, the first included,
//!   is checked: one that does not list `eileen` as connected, or reports an auto-memory folder
//!   (D77: every session runs with memory off), kills the session at that line, which the CLI
//!   writes before the model's first message. That alone does not stop a tool when the reader
//!   falls behind; the core's hold on a worker's `PreToolUse` until its `Init` does (section
//!   3.3.8). Later inits are not passed on. A crash, or any exit before the turn's `TurnDone`,
//!   is how the core learns the job failed.
//! - Control requests still open when the next turn's init arrives are abandoned, so a CLI that
//!   drops a reply never fills `stream::control::MAX_OPEN_REQUESTS`, while a reply written
//!   after its turn's `result` still settles its request.
//! - Its stdout is read without a deadline: a turn's tool call can run for minutes with
//!   nothing to say, so a session that stalls is ended by the core's cancel, not here.
//! - `next_event` is cancel-safe: a partly read line stays buffered, and a session being ended
//!   stays in `ending`, with the deadline of the wait it is in, until its exit and its last
//!   stderr lines are seen. A cancel kills it there too.
//! - A session's tokens stay registered until its stderr forwarding has ended, so its last
//!   stderr lines are logged redacted.

use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::path::{Component, Path};
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::harness::{JobBinding, SessionSpec, SessionToken, WorkerCmd, WorkerEvent};
use eileen_contracts::ids::{Untrusted, WorkerSessionId};
use eileen_contracts::jobs::Route;
use eileen_contracts::speech::LanguageSupport;
use eileen_supervisor::watch::with_deadline;
use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use eileen_trace::Redactor;
use eileen_trace::names;
use eileen_trace::redact::LiteralGuard;
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::task::{JoinError, JoinHandle};
use tokio::time::Instant;

use super::{WorkerDriver, WorkerSession};
use crate::session::{EILEEN_SERVER, SessionFiles, session_files};
use crate::stream::control::{Message, Reply, Requests, SendError};
use crate::stream::{self, Init, Line, MAX_LINE_BYTES};
use crate::{DriverError, HarnessConfig};

/// How long one write to the session's stdin may take. A CLI that stops reading its stdin
/// would otherwise hold the driver once the pipe fills.
const WRITE_DEADLINE: Duration = Duration::from_secs(10);

/// How long the session's processes have to exit after its stdout closed, or after the kill,
/// and how long its stderr forwarding then has to log its last lines.
const EXIT_DEADLINE: Duration = Duration::from_secs(10);

/// The most buffer a session keeps between stdout lines. A line can run to megabytes (a
/// screenshot's tool result), and its buffer is given back once the line is read.
const KEPT_LINE_CAPACITY: usize = 64 * 1024;

/// How long `start` waits between two `mcp_status` requests while `eileen` is still pending.
const STATUS_POLL: Duration = Duration::from_millis(250);

/// The name the supervisor logs the session under.
const CHILD_NAME: &str = "claude.worker";

/// The Claude worker driver: `claude -p` in stream-json, one session at a time.
#[derive(Debug)]
pub struct ClaudeWorker {
    cfg: HarnessConfig,
    redactor: Arc<Redactor>,
    session: Option<Session>,
    /// A session being ended, kept here while its exit is awaited, so a dropped `next_event` or
    /// `send` loses neither the process nor its `Exited`: the next call finishes it.
    ending: Option<Ending>,
    /// Events read and not yet given out: those of one stdout line, or the init, or the exit.
    /// A line's events are given out before the next line is read, so this holds at most one
    /// line's blocks and an exit.
    pending: VecDeque<WorkerEvent>,
}

impl ClaudeWorker {
    /// A driver with no session yet. Its `claude` is `cfg.claude_exe`, which the runtime fills
    /// from `locate`, and `redactor`, the process's shared one, redacts every line it parses;
    /// each session's tokens are registered with it from the session's start until its last
    /// stderr line is logged.
    #[must_use]
    pub const fn new(cfg: HarnessConfig, redactor: Arc<Redactor>) -> Self {
        Self { cfg, redactor, session: None, ending: None, pending: VecDeque::new() }
    }

    fn session_mut(&mut self) -> Result<&mut Session, DriverError> {
        self.session.as_mut().ok_or(DriverError::NoSession)
    }

    /// Kills the session, if there is one, and queues its `Exited`.
    async fn kill(&mut self) {
        self.end(true).await;
    }

    /// Moves the session to `ending`, killing it when `kill` is set or waiting for its exit
    /// otherwise, and queues its `Exited`. A kill also reaches a session already in `ending`,
    /// whose wait for its own exit an earlier, dropped call began.
    async fn end(&mut self, kill: bool) {
        if let Some(session) = self.session.take() {
            let Session { id, process, _secrets: secrets, .. } = session;
            self.ending = Some(Ending::new(id, process, secrets));
        }
        if kill && let Some(ending) = self.ending.as_mut() {
            ending.kill();
        }
        self.finish_ending().await;
    }

    /// Finishes the session in `ending`, if there is one (`Ending::finish`), then queues its
    /// `Exited`. Cancel-safe: the session stays in `ending` until it is finished.
    async fn finish_ending(&mut self) {
        let Some(ending) = self.ending.as_mut() else { return };
        let code = ending.finish().await;
        self.ending = None;
        self.pending.push_back(WorkerEvent::Exited { code });
    }

    /// Writes one line to the session. A write that fails or passes its deadline may have left
    /// part of the line on the CLI's stdin, where the next line would join it, so it ends the
    /// session; a write after one that was dropped partway does the same.
    async fn write(&mut self, line: &str) -> Result<(), DriverError> {
        let session = self.session_mut()?;
        let id = session.id;
        if let Err(error) = session.process.write_line(line).await {
            tracing::warn!(name: names::WORKER_FAULT, ws_id = %id, fault = %error);
            self.kill().await;
            return Err(error);
        }
        Ok(())
    }

    /// Kills the session for a policy reason (section 2.5, D77) and logs why.
    async fn refuse(&mut self, reason: DriverError) {
        if let Some(session) = &self.session {
            tracing::warn!(name: names::WORKER_REFUSED, ws_id = %session.id, reason = %reason);
        }
        // FIXME(#5): `wp3/worker-ready` queues `WorkerEvent::Refused` with the reason before the
        // `Exited` (section 3.3.8), so the core fails the job with the refusal's sentence or
        // starts it again with memory off (section 3.3.3).
        self.kill().await;
    }

    /// Acts on one parsed stdout line of the session.
    async fn on_line(&mut self, line: Line) {
        let Some(session) = self.session.as_mut() else { return };
        match line {
            // The CLI writes init at each user turn: every one is checked, the first given out.
            Line::Init(init) => {
                abandon_open(&mut session.requests, session.id);
                if let Err(reason) = check_init(&init) {
                    self.refuse(reason).await;
                    return;
                }
                if session.init.is_none() {
                    let event = Line::Init(init.clone());
                    self.pending.extend(stream::worker_events(event, session.process.pid));
                }
                session.init = Some(*init);
            }
            Line::Control(Message::Response { request_id, error }) => {
                settle(&mut session.requests, session.id, &request_id, error);
            }
            // v0.1 answers no request the CLI makes.
            Line::Control(
                Message::Interrupt { .. }
                | Message::CanUseTool(_)
                | Message::Request { .. }
                | Message::Cancel { .. },
            ) => {}
            other @ (Line::Assistant(_)
            | Line::ToolResults(_)
            | Line::TextDelta(_)
            | Line::Partial
            | Line::RateLimit(_)
            | Line::HookStarted(_)
            | Line::HookResponse(..)
            | Line::PermissionDenied(_)
            | Line::Result(_)
            | Line::Unknown { .. }
            | Line::Malformed { .. }) => {
                self.pending.extend(stream::worker_events(other, session.process.pid));
            }
        }
    }
}

impl WorkerDriver for ClaudeWorker {
    fn route(&self) -> Route {
        Route::Claude
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    async fn start(&mut self, spec: SessionSpec) -> Result<WorkerSession, DriverError> {
        if self.session.is_some() {
            return Err(DriverError::AlreadyStarted);
        }
        preflight(&self.cfg, &spec)?;
        // An earlier session's exit and its unread events belong to it, not to this one.
        self.finish_ending().await;
        self.pending.clear();
        let (process, secrets) = launch(&self.cfg, &self.redactor, &spec, CHILD_NAME).await?;
        let pid = process.pid;
        self.session = Some(Session {
            id: spec.session,
            process,
            init: None,
            requests: Requests::default(),
            bound: false,
            _secrets: secrets,
        });
        // FIXME(#5): `wp3/worker-ready` queues `WorkerEvent::Ready { pid }` here (section
        // 3.3.8). The core binds on it; until then it binds on `Init`, which the CLI writes
        // only after the first user line, so a live job does not bind.
        Ok(WorkerSession { session: spec.session, pid })
    }

    async fn bind(&mut self, binding: JobBinding) -> Result<(), DriverError> {
        if self.session_mut()?.bound {
            return Err(DriverError::AlreadyBound);
        }
        self.write(&user_line(&first_turn(&binding)?)).await?;
        self.session_mut()?.bound = true;
        Ok(())
    }

    async fn send(&mut self, cmd: WorkerCmd) -> Result<(), DriverError> {
        match cmd {
            WorkerCmd::Start(spec) => self.start(*spec).await.map(drop),
            WorkerCmd::Bind(binding) => self.bind(binding).await,
            WorkerCmd::Prompt { text } => {
                if !self.session_mut()?.bound {
                    return Err(DriverError::NotBound);
                }
                self.write(&user_line(&text)).await
            }
            WorkerCmd::Interrupt => {
                let session = self.session_mut()?;
                // Before the first turn's init nothing says the CLI takes an interrupt.
                let Some(init) = &session.init else {
                    return Err(SendError::NotOffered.into());
                };
                let line = session.requests.interrupt(init)?;
                self.write(&line).await
            }
            WorkerCmd::Cancel => {
                self.kill().await;
                Ok(())
            }
            WorkerCmd::Recycle => Err(DriverError::Unsupported { command: "recycle" }),
            WorkerCmd::RemoveWorktree => {
                Err(DriverError::Unsupported { command: "remove_worktree" })
            }
            WorkerCmd::RestoreSnapshot { .. } => {
                Err(DriverError::Unsupported { command: "restore_snapshot" })
            }
        }
    }

    async fn next_event(&mut self) -> Option<WorkerEvent> {
        loop {
            if let Some(event) = self.pending.pop_front() {
                return Some(event);
            }
            if self.ending.is_some() {
                self.finish_ending().await;
                continue;
            }
            let session = self.session.as_mut()?;
            let redactor = &self.redactor;
            let parsed =
                session.process.io.stdout.next().await.map(|body| stream::parse(body, redactor));
            let Some(line) = parsed else {
                self.end(false).await;
                continue;
            };
            self.on_line(line).await;
        }
    }
}

/// A started session.
#[derive(Debug)]
struct Session {
    /// Eileen's id for it, for the logs.
    id: WorkerSessionId,
    process: Process,
    /// The newest `system/init`, `None` before the first turn's: its capabilities say whether
    /// an interrupt may be sent.
    init: Option<Init>,
    requests: Requests,
    /// Whether the job's first user line was written.
    bound: bool,
    /// The session's tokens, registered with the redactor while it lives, and in `Ending`
    /// until its last stderr line is logged.
    _secrets: Vec<LiteralGuard>,
}

/// A session being ended. The wait it is in keeps its deadline here, so a dropped
/// `next_event` or `send` resumes that wait where it stopped instead of starting it again.
#[derive(Debug)]
pub(crate) struct Ending {
    id: WorkerSessionId,
    process: Process,
    step: Step,
    /// The session's tokens, still registered until its stderr forwarding has ended: the file
    /// and console logs redact a line when it is logged, and the CLI's last stderr lines can
    /// still be on their way after its exit.
    _secrets: Vec<LiteralGuard>,
}

/// Where a session being ended stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Its stdout closed, so it is waited for until `until`, then killed.
    Closing { until: Instant },
    /// It was killed, and its job (on Linux its process group) is waited for until `until`.
    Killed { until: Instant },
    /// It exited, with `code` when it had one; its stderr forwarding is waited for until
    /// `until`, so its last lines are logged while its tokens are still redacted.
    Draining { code: Option<i32>, until: Instant },
}

impl Ending {
    /// A session whose stdout closed, waited for until [`EXIT_DEADLINE`] from now.
    pub(crate) fn new(id: WorkerSessionId, process: Process, secrets: Vec<LiteralGuard>) -> Self {
        Self { id, process, step: Step::Closing { until: exit_deadline() }, _secrets: secrets }
    }

    /// Kills the Job Object (on Linux the process group), unless it was killed already or has
    /// been seen to exit.
    pub(crate) fn kill(&mut self) {
        if matches!(self.step, Step::Closing { .. }) {
            // It may have exited already, which leaves nothing to kill.
            let _killed: io::Result<()> = self.process.child.start_kill();
            self.step = Step::Killed { until: exit_deadline() };
        }
    }

    /// Waits for the session to exit, killing it if its wait passes its deadline, then for
    /// its stderr forwarding to end; gives its exit code. Cancel-safe: each step keeps its
    /// deadline in `step`. A session not seen to exit after its kill gives `None` at once,
    /// with a `worker.fault` log: its stderr stays open while it runs, and dropping its child
    /// kills its job once more.
    pub(crate) async fn finish(&mut self) -> Option<i32> {
        loop {
            match self.step {
                Step::Closing { until } => {
                    match by_deadline("claude.exit", until, self.process.child.wait()).await {
                        Some(exited) => self.drain(exit_code(exited)),
                        None => self.kill(),
                    }
                }
                Step::Killed { until } => {
                    let Some(exited) =
                        by_deadline("claude.kill", until, self.process.child.wait()).await
                    else {
                        let fault = "the session was not seen to exit after its kill";
                        tracing::warn!(name: names::WORKER_FAULT, ws_id = %self.id, fault);
                        return None;
                    };
                    self.drain(exit_code(exited));
                }
                Step::Draining { code, until } => {
                    if let Some(forwarding) = self.process.stderr.as_mut() {
                        // Past the deadline, dropping the handle leaves the forwarding running:
                        // on Linux a descendant that left the group keeps the pipe open.
                        let _ended: Option<Result<(), JoinError>> =
                            by_deadline("claude.stderr", until, forwarding).await;
                        self.process.stderr = None;
                    }
                    return code;
                }
            }
        }
    }

    /// Moves to waiting for the stderr forwarding of a session that exited with `code`.
    fn drain(&mut self, code: Option<i32>) {
        self.step = Step::Draining { code, until: exit_deadline() };
    }
}

/// [`EXIT_DEADLINE`] from now.
fn exit_deadline() -> Instant {
    Instant::now() + EXIT_DEADLINE
}

/// The exit code of a wait for the session's exit, when it had one.
fn exit_code(exited: io::Result<ExitStatus>) -> Option<i32> {
    exited.ok().and_then(|status| status.code())
}

/// `future`'s output if it is ready by `until`, the end of a wait that an earlier, dropped call
/// may have begun; `None` past it, logged as `with_deadline` logs a missed deadline, with what
/// was left of the wait.
async fn by_deadline<F: Future>(
    call: &'static str,
    until: Instant,
    future: F,
) -> Option<F::Output> {
    with_deadline(call, until.saturating_duration_since(Instant::now()), future).await.ok()
}

/// The CLI's process and its stdio.
#[derive(Debug)]
pub(crate) struct Process {
    child: Child,
    pub(crate) io: Pipes<ChildStdin, BufReader<ChildStdout>>,
    pub(crate) pid: u32,
    /// The task forwarding its stderr into tracing, until `Ending::finish` has seen it end.
    stderr: Option<JoinHandle<()>>,
}

impl Process {
    fn spawn(files: &SessionFiles, exe: &Path, name: &'static str) -> Result<Self, DriverError> {
        let spec = ChildSpec {
            env_clear: true,
            cwd: Some(files.cwd.clone()),
            ..ChildSpec::new(name, exe)
                .args(&files.argv)
                .envs(files.env.vars())
                .class(ChildClass::ClaudeSession)
        };
        Self::start(&spec)
    }

    /// Starts `spec` through the supervisor with its stdin and stdout piped, keeping the task
    /// that forwards its stderr.
    fn start(spec: &ChildSpec) -> Result<Self, DriverError> {
        let mut child = spawn(spec).map_err(|error| match error {
            eileen_supervisor::SupervisorError::Spawn { source, .. } => {
                DriverError::Spawn { kind: source.kind() }
            }
        })?;
        let pid = child.id().unwrap_or_default();
        let stderr = child.forward_stderr();
        let (Some(stdin), Some(stdout)) = (child.take_stdin(), child.take_stdout()) else {
            return Err(DriverError::Spawn { kind: io::ErrorKind::BrokenPipe });
        };
        Ok(Self { child, io: Pipes::new(stdin, BufReader::new(stdout)), pid, stderr })
    }

    /// Waits, within `deadline`, until the session is ready for its job (`Pipes::ready`).
    async fn wait_ready(&mut self, deadline: Duration) -> Result<(), Asked> {
        let missed = Err(Asked::Failed(DriverError::ReadyDeadline { secs: deadline.as_secs() }));
        with_deadline("claude.ready", deadline, self.io.ready()).await.unwrap_or(missed)
    }

    /// Writes one line to the session's stdin. A write after one that was dropped partway is
    /// refused, since part of that line may still be on the CLI's stdin, where this one would
    /// join it; the caller ends the session on any error.
    pub(crate) async fn write_line(&mut self, line: &str) -> Result<(), DriverError> {
        if self.io.torn {
            return Err(DriverError::Write { kind: io::ErrorKind::Interrupted });
        }
        self.io.write(line).await
    }
}

/// Refuses a session before anything of an earlier one is touched: a spec asking for what the
/// drivers do not carry out yet, or a CLI that was never located.
pub(crate) fn preflight(cfg: &HarnessConfig, spec: &SessionSpec) -> Result<(), DriverError> {
    unsupported(spec)?;
    if !cfg.claude_exe.is_absolute() {
        return Err(DriverError::NoExecutable);
    }
    Ok(())
}

/// Starts the session in `spec` and waits until it is ready (the module doc's `start`), for a
/// worker and for a brain instance alike: its tokens registered with `redactor`, its run folder
/// written, the CLI spawned under `name` and found ready within `cfg.init_deadline`. A session
/// that is not ready in time is killed and its exit waited for before this returns, and the
/// failure is logged with the session's id.
pub(crate) async fn launch(
    cfg: &HarnessConfig,
    redactor: &Arc<Redactor>,
    spec: &SessionSpec,
    name: &'static str,
) -> Result<(Process, Vec<LiteralGuard>), DriverError> {
    let files = session_files(spec, cfg, &cfg.host)?;
    let secrets = register_tokens(redactor, spec)?;
    write_files(&files).await?;
    let mut process = Process::spawn(&files, &cfg.claude_exe, name)?;
    let Err(asked) = process.wait_ready(cfg.init_deadline).await else {
        return Ok((process, secrets));
    };
    let id = spec.session;
    // Ended like any session, so its tokens stay registered to its last stderr line.
    let mut ending = Ending::new(id, process, secrets);
    let error = match asked {
        // Its own exit code says why, so it is waited for before any kill.
        Asked::Ended => DriverError::EndedBeforeReady { code: ending.finish().await },
        Asked::Failed(error) => {
            ending.kill();
            ending.finish().await;
            error
        }
    };
    if error == DriverError::EileenNotConnected {
        tracing::warn!(name: names::WORKER_REFUSED, ws_id = %id, reason = %error);
    } else {
        tracing::warn!(name: names::WORKER_FAULT, ws_id = %id, fault = %error);
    }
    Err(error)
}

/// A session's stdin and stdout, kept apart from its process so the readiness exchange runs
/// over an in-memory pipe in the unit tests.
#[derive(Debug)]
pub(crate) struct Pipes<W, R> {
    stdin: W,
    pub(crate) stdout: Lines<R>,
    /// Whether a write was dropped partway, which may have left part of a line on stdin.
    torn: bool,
    /// The number of the last readiness request written.
    asked: u32,
}

impl<W: AsyncWrite + Unpin, R: AsyncBufRead + Unpin> Pipes<W, R> {
    const fn new(stdin: W, stdout: R) -> Self {
        Self { stdin, stdout: Lines::new(stdout), torn: false, asked: 0 }
    }

    /// Waits until the session is ready for its job: `initialize` answered, then `mcp_status`
    /// asked until `eileen` is connected. The caller bounds the wait.
    async fn ready(&mut self) -> Result<(), Asked> {
        // The reply carries the signed-in account (section 3.3.8): only its success counts,
        // and it is dropped here, never logged, traced, recorded or kept.
        drop(self.ask("initialize").await?);
        loop {
            match eileen_status(&self.ask("mcp_status").await?) {
                Status::Connected => return Ok(()),
                Status::Pending => tokio::time::sleep(STATUS_POLL).await,
                Status::Refused => return Err(Asked::Failed(DriverError::EileenNotConnected)),
            }
        }
    }

    /// Writes the control request `subtype` and reads stdout to its reply, whose `response`
    /// it returns. Nothing else the CLI writes before the job belongs to one, so it is passed
    /// over unread. An error reply becomes `ControlRefused`, which names only the request.
    async fn ask(&mut self, subtype: &'static str) -> Result<Value, Asked> {
        self.asked = self.asked.saturating_add(1);
        let request_id = format!("eileen_ready_{}", self.asked);
        let line = json!({
            "type": "control_request",
            "request_id": request_id,
            "request": { "subtype": subtype },
        });
        self.write(&line.to_string()).await.map_err(Asked::Failed)?;
        loop {
            let body = self.stdout.next().await.ok_or(Asked::Ended)?;
            match reply_to(body, &request_id) {
                Some(Ok(response)) => return Ok(response),
                Some(Err(())) => {
                    return Err(Asked::Failed(DriverError::ControlRefused { request: subtype }));
                }
                None => {}
            }
        }
    }

    /// Writes `line` and its line ending, within [`WRITE_DEADLINE`]. `torn` is set while the
    /// write runs, so a write dropped partway is known to the next one.
    async fn write(&mut self, line: &str) -> Result<(), DriverError> {
        self.torn = true;
        let write = async {
            self.stdin.write_all(line.as_bytes()).await?;
            self.stdin.write_all(b"\n").await?;
            self.stdin.flush().await
        };
        let written = match with_deadline("claude.write", WRITE_DEADLINE, write).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(DriverError::Write { kind: error.kind() }),
            Err(_) => Err(DriverError::WriteDeadline),
        };
        self.torn = written.is_err();
        written
    }
}

/// Why a readiness request got no reply.
#[derive(Debug)]
enum Asked {
    /// Stdout closed first.
    Ended,
    /// The write failed, or the CLI answered with an error.
    Failed(DriverError),
}

/// The session's stdout, line by line.
#[derive(Debug)]
pub(crate) struct Lines<R> {
    reader: R,
    /// The line being read. It keeps what was read across calls until the line is whole, so a
    /// dropped `next` loses nothing.
    line: Vec<u8>,
    /// How many bytes of the line being read were passed over at the cap.
    cut: usize,
    /// Whether `line` holds a whole line already given out, to be cleared by the next call.
    done: bool,
}

impl<R: AsyncBufRead + Unpin> Lines<R> {
    const fn new(reader: R) -> Self {
        Self { reader, line: Vec::new(), cut: 0, done: false }
    }

    /// The next line that is not blank, without its line ending, or `None` once stdout closed
    /// or failed. A line longer than [`MAX_LINE_BYTES`] is read to its end and kept only to one
    /// byte past the cap, line ending included, so a runaway line costs no more memory than the
    /// cap; it is given as it was kept, one byte past the cap, which the parser takes as
    /// malformed. The next call gives back what a long line grew the buffer to, down to
    /// [`KEPT_LINE_CAPACITY`]. Cancel-safe: bytes are consumed from the reader only once they
    /// are in `line` or counted in `cut`, and both are kept until the line is whole.
    pub(crate) async fn next(&mut self) -> Option<&[u8]> {
        let end = loop {
            if self.done {
                self.line.clear();
                self.line.shrink_to(KEPT_LINE_CAPACITY);
                self.cut = 0;
                self.done = false;
            }
            let newline = loop {
                let Ok(buf) = self.reader.fill_buf().await else { return None };
                if buf.is_empty() {
                    break false;
                }
                let at = buf.iter().position(|&byte| byte == b'\n');
                let take = at.map_or(buf.len(), |at| at + 1);
                let room = (MAX_LINE_BYTES + 1).saturating_sub(self.line.len());
                let kept = take.min(room);
                let wanted = self.line.len() + kept;
                if wanted > self.line.capacity() {
                    // Doubling, as a `Vec` grows, but never past one byte over the cap.
                    let grown = self.line.capacity().saturating_mul(2).max(wanted);
                    self.line.reserve_exact(grown.min(MAX_LINE_BYTES + 1) - self.line.len());
                }
                self.line.extend_from_slice(buf.get(..kept).unwrap_or_default());
                self.cut = self.cut.saturating_add(take - kept);
                self.reader.consume(take);
                if at.is_some() {
                    break true;
                }
            };
            self.done = true;
            if !newline && self.line.is_empty() {
                return None;
            }
            let end = self.body_len(newline);
            if !self.line.get(..end).unwrap_or_default().trim_ascii().is_empty() {
                break end;
            }
            if !newline {
                return None;
            }
        };
        self.line.get(..end)
    }

    /// The length of the body of the line in `line`, which ended at a `\n` when `newline` is
    /// set and at the end of stdout otherwise: without its line ending, or all that was kept
    /// when it ran past the cap. A line cut at the cap fits under it only when all that was cut
    /// is the `\n` after a `\r`, the ending of a line exactly at the cap.
    fn body_len(&self, newline: bool) -> usize {
        let line = self.line.as_slice();
        let whole = self.cut == 0 || (self.cut == 1 && newline && line.ends_with(b"\r"));
        if !whole {
            return line.len();
        }
        let body = line.strip_suffix(b"\n").unwrap_or(line);
        body.strip_suffix(b"\r").unwrap_or(body).len()
    }
}

/// Where `eileen` stands in an `mcp_status` reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Connected,
    /// Still connecting, or not listed yet.
    Pending,
    /// Any other status: `failed`, `needs-auth` and the like.
    Refused,
}

/// Where `eileen` stands in the `response` of an `mcp_status` reply, `{"mcpServers": [{"name",
/// "status"}, ...]}`. The servers' shape is the one `system/init` lists them in.
pub(crate) fn eileen_status(response: &Value) -> Status {
    let status = response
        .get("mcpServers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|server| server.get("name").and_then(Value::as_str) == Some(EILEEN_SERVER))
        .and_then(|server| server.get("status"))
        .and_then(Value::as_str);
    match status {
        Some("connected") => Status::Connected,
        None | Some("pending") => Status::Pending,
        Some(_) => Status::Refused,
    }
}

/// The reply to the request `request_id` when `line` is one: its `response` (null when it has
/// none) for a success, `Err` for an error.
pub(crate) fn reply_to(line: &[u8], request_id: &str) -> Option<Result<Value, ()>> {
    let value = serde_json::from_slice::<Value>(line).ok()?;
    if value.get("type").and_then(Value::as_str) != Some("control_response") {
        return None;
    }
    let response = value.get("response")?;
    if response.get("request_id").and_then(Value::as_str) != Some(request_id) {
        return None;
    }
    match response.get("subtype").and_then(Value::as_str) {
        Some("success") => Some(Ok(response.get("response").cloned().unwrap_or(Value::Null))),
        Some(_) | None => Some(Err(())),
    }
}

/// Abandons every control request still open on the session `id`: once the next turn's init
/// arrives its reply is no longer coming.
pub(crate) fn abandon_open(requests: &mut Requests, id: WorkerSessionId) {
    if requests.abandon_all() > 0 {
        let fault = "control requests were left unanswered until the next turn";
        tracing::warn!(name: names::WORKER_FAULT, ws_id = %id, fault);
    }
}

/// Settles the open request of the session `id` that a `control_response` answers. A reply
/// that carries an error, or matches no open request, is logged without its text.
pub(crate) fn settle(
    requests: &mut Requests,
    id: WorkerSessionId,
    request_id: &str,
    error: Option<Untrusted<String>>,
) {
    let fault = match requests.settle(request_id, error) {
        Ok(Reply { error: None, .. }) => return,
        Ok(Reply { error: Some(_), .. }) => "an interrupt was answered with an error",
        Err(_) => "a control reply to a request that is not open",
    };
    tracing::warn!(name: names::WORKER_FAULT, ws_id = %id, fault);
}

/// Refuses what the driver does not carry out yet, rather than starting a session without it.
fn unsupported(spec: &SessionSpec) -> Result<(), DriverError> {
    let asked = [
        (spec.snapshot.is_some(), "a plugin snapshot check"),
        (spec.snapshot_ref.is_some(), "a snapshot restore"),
        (spec.worktree.is_some(), "a worktree"),
        (spec.build_slot.is_some(), "a build slot"),
        (spec.memory_limit_mb.is_some(), "a job memory limit"),
    ];
    match asked.into_iter().find(|(set, _)| *set) {
        Some((_, command)) => Err(DriverError::Unsupported { command }),
        None => Ok(()),
    }
}

/// Registers the session's hook and shim tokens with the redactor, so a tool input that quotes
/// one is redacted. An empty token is no secret and is passed over.
fn register_tokens(
    redactor: &Arc<Redactor>,
    spec: &SessionSpec,
) -> Result<Vec<LiteralGuard>, DriverError> {
    [&spec.hook_endpoint.token, &spec.shim.token]
        .into_iter()
        .map(SessionToken::expose)
        .filter(|token| !token.is_empty())
        .map(|token| redactor.add_literal(token).map_err(|_| DriverError::SecretNotRegistered))
        .collect()
}

/// Whether a session may run on: `eileen` connected (section 2.5) and no auto-memory folder
/// reported (D77: every session runs with vendor memory off until the memory gate passes).
pub(crate) fn check_init(init: &Init) -> Result<(), DriverError> {
    if !init.connected(EILEEN_SERVER) {
        return Err(DriverError::EileenNotConnected);
    }
    if init.memory_path.is_some() {
        return Err(DriverError::MemoryPathReported);
    }
    Ok(())
}

/// Writes the session's run folder: the settings file, the MCP config, and the working folder
/// when it is the session's scratch folder there (section 2.5: `run\<session>\cwd`). Any other
/// working folder is the job's repository, which must already be a folder: a missing or
/// mistyped one is refused before anything is written, never created empty in the user's tree.
async fn write_files(files: &SessionFiles) -> Result<(), DriverError> {
    let failed = |what: &'static str| {
        move |error: io::Error| DriverError::Files { what, kind: error.kind() }
    };
    // A `..` could climb out of the run folder while the path still starts with it.
    let scratch = files.cwd.starts_with(&files.run_dir)
        && !files.cwd.components().any(|part| part == Component::ParentDir);
    if !scratch {
        let found = tokio::fs::metadata(&files.cwd).await.map_err(failed("working folder"))?;
        if !found.is_dir() {
            return Err(failed("working folder")(io::ErrorKind::NotADirectory.into()));
        }
    }
    tokio::fs::create_dir_all(&files.run_dir).await.map_err(failed("run folder"))?;
    if scratch {
        tokio::fs::create_dir_all(&files.cwd).await.map_err(failed("working folder"))?;
    }
    for (path, value, what) in [
        (&files.settings_path, &files.settings, "settings file"),
        (&files.mcp_path, &files.mcp_config, "MCP config"),
    ] {
        let text = serde_json::to_vec_pretty(value).map_err(|error| failed(what)(error.into()))?;
        tokio::fs::write(path, text).await.map_err(failed(what))?;
    }
    Ok(())
}

/// The job's first user turn (sections 2.10 and 3.3.8): the task, then `Follow skill
/// eileen-learned:<id>` when a skill is set, then the facts block. When the session's snapshot
/// lacks the skill, its text is carried instead of that line, under a heading that names the
/// skill only to say where the steps came from: a `Skill` call for a skill outside the
/// snapshot's manifest would mark the trajectory `snapshot_tampered` (section 2.10). A skill's
/// text without its skill is refused, since nothing would say where it came from.
fn first_turn(binding: &JobBinding) -> Result<String, DriverError> {
    let mut text = binding.task.clone();
    match (&binding.skill, &binding.inline_skill) {
        (Some(skill), None) => {
            text.push_str("\n\nFollow skill eileen-learned:");
            text.push_str(skill.id.as_str());
        }
        (Some(skill), Some(inline)) => {
            text.push_str("\n\nFollow these steps (Eileen skill ");
            text.push_str(skill.id.as_str());
            text.push_str("):\n\n");
            text.push_str(inline);
        }
        (None, Some(_)) => return Err(DriverError::UnnamedInlineSkill),
        (None, None) => {}
    }
    if !binding.facts.is_empty() {
        text.push_str("\n\nFacts:");
        for fact in &binding.facts {
            text.push_str("\n- ");
            text.push_str(fact);
        }
    }
    Ok(text)
}

/// One stream-json user line, without its line ending, in the shape WP3's approval contract
/// test wrote to the CLI (`worker-command.json`'s `first_user_line`).
pub(crate) fn user_line(text: &str) -> String {
    let line: Value = json!({
        "type": "user",
        "message": { "role": "user", "content": [{ "type": "text", "text": text }] },
        "parent_tool_use_id": null,
        "session_id": "",
    });
    line.to_string()
}

#[cfg(test)]
mod tests;
