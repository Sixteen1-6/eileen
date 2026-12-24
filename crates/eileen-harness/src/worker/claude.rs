//! One Claude stream-json session (sections 2.5, 3.3.8 and 6.5). The worker and brain share
//! startup, control messages, init checks and shutdown. Each maps checked lines to its events.
//!
//! - `start` refuses a spec whose snapshot, worktree, build slot or memory limit it does not
//!   carry out yet, registers the session's hook and shim tokens with the redactor for the
//!   session's life, writes the session's run folder (the settings file and the MCP config of
//!   `session_files`, and the working folder when it is the session's scratch folder there; a
//!   repository named as the working folder must already exist), and spawns the located
//!   executable through `eileen_supervisor` in the Claude class (a kill-on-close Job Object at
//!   below-normal priority) with exactly the session's environment, in the run's registry of
//!   jobs under the session's key while it lives (`SessionFiles::job`). The CLI writes nothing on
//!   stdout, `system/init` included, until its first user line (CLI 2.1.316), so readiness
//!   comes from the stdio control protocol, which it answers before any user line:
//!   `initialize`, then `mcp_status` until `eileen` is `connected`, all within
//!   `HarnessConfig::init_deadline`. A session whose `eileen` is `failed` (or any status but
//!   `pending`) is killed and never bound (section 2.5), with a `worker.refused` log; any other
//!   start that fails, before its process exists too, logs `worker.fault`.
//! - `prompt` writes one user line. An interrupt needs a capability from a checked init.
//!   A failed or timed out write ends the session because it can leave a partial line on stdin.
//! - `next` checks every init before handing it to either driver. A CLI under
//!   `locate::MIN_CLI`, a missing connection or a reported auto-memory folder (D77) kills the
//!   session at that line (`init::check_init`). Only the worker sends the first init on to the core. Section 3.3.8 also requires the core to hold the worker's
//!   `PreToolUse` until then, since the stdout reader can fall behind the CLI.
//! - Control requests still open when the next turn's init arrives are abandoned, so a CLI that
//!   drops a reply never fills `stream::control::MAX_OPEN_REQUESTS`, while a reply written
//!   after its turn's `result` still settles its request.
//! - An active brain turn supplies its silence deadline for stdout. An idle session can
//!   wait for its next prompt, and the core controls cancellation of long worker jobs.
//! - Dropping `next` is safe. A partly read line stays buffered, and a session being ended
//!   stays in `ending`, with the deadline of the wait it is in, until its exit and its last
//!   stderr lines are seen. A cancel kills it there too.
//! - A session's tokens stay registered until its stderr forwarding has ended, so its last
//!   stderr lines are logged redacted.

mod init;

use std::future::Future;
use std::io;
use std::path::{Component, Path};
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::harness::{SessionSpec, SessionToken, WorkerRefusal};
use eileen_contracts::ids::WorkerSessionId;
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

use crate::session::{EILEEN_SERVER, SessionFiles, is_brain, session_files};
use crate::stream::control::{Message, Reply, Requests, SendError};
use crate::stream::{self, Init, Line, MAX_LINE_BYTES};
use crate::{DriverError, HarnessConfig};

use self::init::{check_init, log_compaction, log_load_errors};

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

/// The shared driver passes on checked lines and exactly one exit per started session, with
/// the refusal of an init it held back just before that exit. The exit carries the error the
/// session was ended for, none when it exited by itself or was told to stop.
pub(crate) enum Output {
    Line(Line),
    Refused(WorkerRefusal),
    Exited { code: Option<i32>, fault: Option<DriverError> },
}

#[derive(Debug)]
struct Exit {
    code: Option<i32>,
}

#[derive(Debug)]
pub(crate) struct ClaudeSession {
    session: Option<Session>,
    /// A dropped call must lose neither the process nor the deadline for its exit.
    ending: Option<Ending>,
    /// Set before awaiting the kill so a dropped read cannot lose the reason for the exit.
    refusal: Option<WorkerRefusal>,
    /// The error the session was ended for, set as `refusal` is.
    fault: Option<DriverError>,
    exit: Option<Exit>,
}

impl ClaudeSession {
    pub(crate) const fn new() -> Self {
        Self { session: None, ending: None, refusal: None, fault: None, exit: None }
    }

    pub(crate) const fn running(&self) -> bool {
        self.session.is_some()
    }

    /// Finish a stopped worker before discarding its exit with the worker's unread blocks.
    pub(super) async fn discard_exit(&mut self) {
        self.finish_ending().await;
        self.refusal = None;
        self.fault = None;
        self.exit = None;
    }

    fn session_mut(&mut self) -> Result<&mut Session, DriverError> {
        self.session.as_mut().ok_or(DriverError::NoSession)
    }

    /// Kills the session, if there is one, and queues its `Exited`.
    pub(crate) async fn kill(&mut self) {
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
        self.exit = Some(Exit { code });
    }

    /// Writes one line to the session. A write that fails or passes its deadline may have left
    /// part of the line on the CLI's stdin, where the next line would join it, so it ends the
    /// session; a write after one that was dropped partway does the same.
    async fn write(&mut self, line: &str) -> Result<(), DriverError> {
        let session = self.session_mut()?;
        let written = if session.process.io.torn {
            Err(DriverError::Write { kind: io::ErrorKind::Interrupted })
        } else {
            session.process.io.write(line).await
        };
        if let Err(error) = written {
            self.fail(error).await;
            return Err(error);
        }
        Ok(())
    }

    /// Kills the session for what the CLI reported (sections 2.5 and 3.3.8, D77) and logs why.
    pub(crate) async fn refuse(&mut self, reason: DriverError) {
        if let Some(session) = &self.session {
            tracing::warn!(name: names::WORKER_REFUSED, ws_id = %session.id, reason = %reason);
            self.fault = Some(reason);
        }
        self.kill().await;
    }

    /// Kills the session for a fault in it, and logs the fault.
    async fn fail(&mut self, fault: DriverError) {
        if let Some(session) = &self.session {
            tracing::warn!(name: names::WORKER_FAULT, ws_id = %session.id, fault = %fault);
            self.fault = Some(fault);
        }
        self.kill().await;
    }

    /// Handles control replies and validates every init before the driver sees the line.
    async fn on_line(&mut self, line: Line) -> Option<Output> {
        let session = self.session.as_mut()?;
        match line {
            Line::Init(init) => {
                abandon_open(session);
                // Before the check, which these errors can explain.
                log_load_errors(session.id, session.init.as_ref(), &init);
                if let Err(refusal) = check_init(&init) {
                    // Set before awaiting the kill so a dropped read cannot lose the reason.
                    self.refusal = Some(refusal);
                    self.refuse(super::refusal_error(refusal)).await;
                    return None;
                }
                session.init = Some((*init).clone());
                Some(Output::Line(Line::Init(init)))
            }
            Line::Control(Message::Response { request_id, error }) => {
                let fault = match session.requests.settle(&request_id, error) {
                    Ok(Reply { error: None, .. }) => None,
                    Ok(Reply { error: Some(_), .. }) => {
                        Some("an interrupt was answered with an error")
                    }
                    Err(_) => Some("a control reply to a request that is not open"),
                };
                if let Some(fault) = fault {
                    tracing::warn!(name: names::WORKER_FAULT, ws_id = %session.id, fault);
                }
                None
            }
            Line::Compacted(compaction) => {
                log_compaction(session.id, compaction);
                Some(Output::Line(Line::Compacted(compaction)))
            }
            // v0.1 answers no request the CLI makes.
            Line::Control(_) => None,
            line @ (Line::Assistant(_)
            | Line::ToolResults(_)
            | Line::TextDelta(_)
            | Line::Partial
            | Line::RateLimit(_)
            | Line::HookStarted(_)
            | Line::HookResponse(..)
            | Line::PermissionDenied(_)
            | Line::ApiRetry(_)
            | Line::Result(_)
            | Line::Unknown { .. }
            | Line::Malformed { .. }) => Some(Output::Line(line)),
        }
    }

    /// Starts the session `spec` describes, waits until it is ready and gives its process id.
    /// A start that fails is logged here, whatever failed.
    pub(crate) async fn start(
        &mut self,
        spec: &SessionSpec,
        cfg: &HarnessConfig,
        redactor: &Arc<Redactor>,
    ) -> Result<u32, DriverError> {
        if self.session.is_some() {
            return Err(DriverError::AlreadyStarted);
        }
        let session = Session::start(spec, cfg, redactor)
            .await
            .map_err(|error| start_failed(spec.session, error))?;
        let pid = session.process.pid;
        self.session = Some(session);
        Ok(pid)
    }

    pub(crate) async fn prompt(&mut self, text: &str) -> Result<(), DriverError> {
        self.write(&user_line(text)).await
    }

    pub(crate) async fn interrupt(&mut self) -> Result<(), DriverError> {
        let session = self.session_mut()?;
        // Before the first turn's init nothing says the CLI takes an interrupt.
        let init = session.init.as_ref().ok_or(SendError::NotOffered)?;
        let line = session.requests.interrupt(init)?;
        self.write(&line).await
    }

    pub(crate) async fn next(
        &mut self,
        redactor: &Redactor,
        until: Option<Instant>,
    ) -> Option<Output> {
        loop {
            self.finish_ending().await;
            if let Some(reason) = self.refusal.take() {
                return Some(Output::Refused(reason));
            }
            if let Some(Exit { code }) = self.exit.take() {
                return Some(Output::Exited { code, fault: self.fault.take() });
            }
            let session = self.session.as_mut()?;
            let stdout = &mut session.process.io.stdout;
            let body = if let Some(until) = until {
                // Give the deadline priority even if unrelated control lines keep arriving.
                tokio::select! {
                    biased;
                    () = tokio::time::sleep_until(until) => {
                        self.fail(DriverError::SilenceDeadline).await;
                        continue;
                    }
                    body = stdout.next() => body,
                }
            } else {
                stdout.next().await
            };
            let Some(line) = body.map(|body| stream::parse(body, redactor)) else {
                self.end(false).await;
                continue;
            };
            if let Some(output) = self.on_line(line).await {
                return Some(output);
            }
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
    /// The session's tokens, registered with the redactor while it lives, and in `Ending`
    /// until its last stderr line is logged.
    _secrets: Vec<LiteralGuard>,
}

impl Session {
    async fn start(
        spec: &SessionSpec,
        cfg: &HarnessConfig,
        redactor: &Arc<Redactor>,
    ) -> Result<Self, DriverError> {
        unsupported(spec)?;
        if !cfg.claude_exe.is_absolute() {
            return Err(DriverError::NoExecutable);
        }
        let files = session_files(spec, cfg, &cfg.host)?;
        let secrets = register_tokens(redactor, spec)?;
        write_files(&files).await?;
        let name = if is_brain(spec) { "claude.brain" } else { "claude.worker" };
        let mut process = Process::spawn(name, &files, &cfg.claude_exe)?;
        let id = spec.session;
        if let Err(asked) = process.wait_ready(cfg.init_deadline).await {
            // Ended like any session, so its tokens stay registered to its last stderr line.
            let mut ending = Ending::new(id, process, secrets);
            return Err(match asked {
                // Its own exit code says why, so it is waited for before any kill.
                Asked::Ended => DriverError::EndedBeforeReady { code: ending.finish().await },
                Asked::Failed(error) => {
                    ending.kill();
                    ending.finish().await;
                    error
                }
            });
        }
        Ok(Self { id, process, init: None, requests: Requests::default(), _secrets: secrets })
    }
}

/// Logs why a session's start failed, and gives the error back.
pub(crate) fn start_failed(session: WorkerSessionId, error: DriverError) -> DriverError {
    if error == DriverError::EileenNotConnected {
        tracing::warn!(name: names::WORKER_REFUSED, ws_id = %session, reason = %error);
    } else {
        tracing::warn!(name: names::WORKER_FAULT, ws_id = %session, fault = %error);
    }
    error
}

/// A session being ended. The wait it is in keeps its deadline here, so a dropped
/// `next_event` or `send` resumes that wait where it stopped instead of starting it again.
#[derive(Debug)]
struct Ending {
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
    fn new(id: WorkerSessionId, process: Process, secrets: Vec<LiteralGuard>) -> Self {
        Self { id, process, step: Step::Closing { until: exit_deadline() }, _secrets: secrets }
    }

    /// Kills the Job Object (on Linux the process group), unless it was killed already or has
    /// been seen to exit.
    fn kill(&mut self) {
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
    async fn finish(&mut self) -> Option<i32> {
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
struct Process {
    child: Child,
    io: Pipes<ChildStdin, BufReader<ChildStdout>>,
    pid: u32,
    /// The task forwarding its stderr into tracing, until `Ending::finish` has seen it end.
    stderr: Option<JoinHandle<()>>,
}

impl Process {
    fn spawn(name: &'static str, files: &SessionFiles, exe: &Path) -> Result<Self, DriverError> {
        let spec = ChildSpec {
            env_clear: true,
            cwd: Some(files.cwd.clone()),
            jobs: files.job.as_ref().map(|(jobs, _)| jobs.clone()),
            job_key: files.job.as_ref().map(|(_, key)| *key),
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
}

/// A session's stdin and stdout, kept apart from its process so the readiness exchange runs
/// over an in-memory pipe in the unit tests.
#[derive(Debug)]
struct Pipes<W, R> {
    stdin: W,
    stdout: Lines<R>,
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
struct Lines<R> {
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
    async fn next(&mut self) -> Option<&[u8]> {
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

/// Abandons every control request still open on `session`: once the next turn's init arrives
/// its reply is no longer coming.
fn abandon_open(session: &mut Session) {
    if session.requests.abandon_all() > 0 {
        let fault = "control requests were left unanswered until the next turn";
        tracing::warn!(name: names::WORKER_FAULT, ws_id = %session.id, fault);
    }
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

/// One stream-json user line, without its line ending, in the shape WP3's approval contract
/// test wrote to the CLI (`worker-command.json`'s `first_user_line`).
fn user_line(text: &str) -> String {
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
