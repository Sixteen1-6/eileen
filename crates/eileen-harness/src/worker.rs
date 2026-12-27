//! Worker drivers (section 3.3.8): one session of a vendor CLI that runs one job at a time.
//! Claude's is built ([`ClaudeWorker`]); Codex and ACP are designed slots.

pub(crate) mod claude;

use std::collections::VecDeque;
use std::future::{Future, ready};
use std::sync::Arc;

use eileen_contracts::harness::{JobBinding, SessionSpec, WorkerCmd, WorkerEvent, WorkerRefusal};
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::jobs::Route;
use eileen_contracts::speech::LanguageSupport;
use eileen_trace::Redactor;
use tokio::time::Instant;

use self::claude::{ClaudeSession, Output};
use crate::session::endpoints::StartError;
use crate::stream::service::News;
use crate::stream::{self, Line};
use crate::{DriverError, HarnessConfig};

/// A vendor CLI that runs worker sessions.
pub trait WorkerDriver: Send {
    /// The route this driver serves.
    fn route(&self) -> Route;
    /// The languages its resolved model handles.
    fn languages(&self) -> LanguageSupport;
    /// Spawns a session (pooled, or for one job) and waits until it is ready for its job.
    fn start(
        &mut self,
        spec: SessionSpec,
    ) -> impl Future<Output = Result<WorkerSession, DriverError>> + Send;
    /// Gives a started session its job: the first user turn.
    fn bind(&mut self, binding: JobBinding)
    -> impl Future<Output = Result<(), DriverError>> + Send;
    /// Sends a command to the session. For Claude, sending `Start` reports the start result
    /// through `next_event`. Calling `start` directly returns the result instead. What came of a
    /// `SetBypass` comes through `next_event` too, once the CLI has answered; for a session that
    /// was not started under the bypass mode at once, and nothing is written.
    fn send(&mut self, cmd: WorkerCmd) -> impl Future<Output = Result<(), DriverError>> + Send;
    /// The next event; `None` once the session has ended and every event was delivered.
    /// Cancel-safe: a call dropped before it answers (in a `select!`, say) loses no event and
    /// no part of a line.
    fn next_event(&mut self) -> impl Future<Output = Option<WorkerEvent>> + Send;
}

/// A session ready for its job. The vendor's id for it and the model it resolved come with
/// its first turn's `WorkerEvent::Init`, which the CLI writes only after the first user line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerSession {
    /// Eileen's id for the session.
    pub session: WorkerSessionId,
    /// The process id of the CLI.
    pub pid: u32,
}

/// The Claude worker driver, one session at a time.
#[derive(Debug)]
pub struct ClaudeWorker {
    cfg: HarnessConfig,
    redactor: Arc<Redactor>,
    cli: ClaudeSession,
    /// When the session was given its job.
    bound: Option<Instant>,
    /// The job has begun: its first init was passed on.
    gave_init: bool,
    /// One start result (at most two events) or one stdout line's blocks, drained before
    /// the next line is read, and at most one answer to a `SetBypass` that wrote nothing.
    pending: VecDeque<WorkerEvent>,
}

impl ClaudeWorker {
    /// A driver with no session yet. Each session registers its tokens with the shared
    /// redactor until its last stderr line is logged.
    #[must_use]
    pub const fn new(cfg: HarnessConfig, redactor: Arc<Redactor>) -> Self {
        Self {
            cfg,
            redactor,
            cli: ClaudeSession::new(),
            bound: None,
            gave_init: false,
            pending: VecDeque::new(),
        }
    }
}

impl WorkerDriver for ClaudeWorker {
    fn route(&self) -> Route {
        Route::CLAUDE
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    async fn start(&mut self, spec: SessionSpec) -> Result<WorkerSession, DriverError> {
        // Clear both stores together before validation. A duplicate start against a running
        // session leaves that session untouched.
        if !self.cli.running() {
            self.cli.discard_exit().await;
            self.pending.clear();
        }
        let pid = self.cli.start(&spec, &self.cfg, &self.redactor).await?;
        self.bound = None;
        self.gave_init = false;
        Ok(WorkerSession { session: spec.session, pid })
    }

    async fn bind(&mut self, binding: JobBinding) -> Result<(), DriverError> {
        if !self.cli.running() {
            return Err(DriverError::NoSession);
        }
        if self.bound.is_some() {
            return Err(DriverError::AlreadyBound);
        }
        self.cli.prompt(&first_turn(&binding)?).await?;
        self.bound = Some(Instant::now());
        Ok(())
    }

    async fn send(&mut self, cmd: WorkerCmd) -> Result<(), DriverError> {
        match cmd {
            WorkerCmd::Start(spec) => {
                // A duplicate command must not report the live worker as having exited.
                match self.start(*spec).await {
                    Ok(session) => self.pending.push_back(WorkerEvent::Ready { pid: session.pid }),
                    Err(DriverError::AlreadyStarted) => return Err(DriverError::AlreadyStarted),
                    Err(error) => self.pending.extend(StartError::Driver(error).events()),
                }
                Ok(())
            }
            WorkerCmd::Bind(binding) => self.bind(binding).await,
            WorkerCmd::Prompt { text } => {
                if !self.cli.running() {
                    return Err(DriverError::NoSession);
                }
                if self.bound.is_none() {
                    return Err(DriverError::NotBound);
                }
                self.cli.prompt(&text).await
            }
            WorkerCmd::Interrupt => self.cli.interrupt().await,
            WorkerCmd::SetBypass { on } => {
                if self.cli.may_bypass()? {
                    return self.cli.set_bypass(on).await;
                }
                let stays = WorkerEvent::Bypass { on: false };
                // Once, however often it is asked before the caller listens.
                if self.pending.back() != Some(&stays) {
                    self.pending.push_back(stays);
                }
                if on { Err(DriverError::BypassNotAllowed) } else { Ok(()) }
            }
            WorkerCmd::Cancel => {
                self.cli.kill().await;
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
            // Only a job that has not begun has a deadline. A session may wait for its job, and a job
            // be silent while its tools work, for as long as the core lets them.
            let begin_by = self
                .bound
                .filter(|_| !self.gave_init)
                .and_then(|given| given.checked_add(self.cfg.init_deadline));
            match self.cli.next(&self.redactor, begin_by).await? {
                Output::Exited { code, .. } => return Some(WorkerEvent::Exited { code }),
                Output::Refused(reason) => return Some(WorkerEvent::Refused { reason }),
                Output::Bypass(on) => return Some(WorkerEvent::Bypass { on }),
                Output::Service(News(failed)) => return Some(WorkerEvent::Service { failed }),
                Output::Plan(usage) => return Some(WorkerEvent::RateLimit(usage)),
                Output::Line(line) => {
                    if matches!(line, Line::Init(_)) {
                        if self.gave_init {
                            continue;
                        }
                        self.gave_init = true;
                    } else if !self.gave_init && needs_init(&line) {
                        self.cli.refuse(DriverError::MissingInit).await;
                        continue;
                    }
                    self.pending.extend(stream::worker_events(line));
                }
            }
        }
    }
}

/// Whether a session that gave no init it could be checked by ends at `line`: anything of a turn,
/// or a line that may have been that init. A failed `result` passes, since it ends the job and
/// can say why, such as a missing sign-in.
fn needs_init(line: &Line) -> bool {
    match line {
        Line::Assistant(_)
        | Line::ToolResults(_)
        | Line::TextDelta(_)
        | Line::MessageStart
        | Line::Partial
        | Line::PartialEnd
        | Line::Malformed { .. } => true,
        Line::Result(result) => !result.is_error,
        Line::Init(_)
        | Line::CallFailed(_)
        | Line::RateLimit(_)
        | Line::HookStarted(_)
        | Line::HookResponse(..)
        | Line::PermissionDenied(_)
        | Line::ApiRetry(_)
        | Line::Compacted(_)
        | Line::Control(_)
        | Line::Unknown { .. } => false,
    }
}

/// The first turn gives the task, any skill and the facts block (sections 2.10 and 3.3.8).
/// Calling a skill outside the snapshot would mark the trajectory `snapshot_tampered`.
/// In that case the turn carries the steps inline and names the skill as their source.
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

/// The error a worker's refusal is logged with.
const fn refusal_error(refusal: WorkerRefusal) -> DriverError {
    match refusal {
        WorkerRefusal::EileenNotConnected => DriverError::EileenNotConnected,
        WorkerRefusal::MemoryPathReported => DriverError::MemoryPathReported,
        WorkerRefusal::CliNotFound => DriverError::NoExecutable,
        WorkerRefusal::CliTooOld => DriverError::CliTooOld,
        WorkerRefusal::Account(problem) => DriverError::Account(problem),
        WorkerRefusal::TimedOut => DriverError::TurnDeadline,
        WorkerRefusal::PermissionMode => DriverError::PermissionMode,
    }
}

/// Declares a worker driver for a designed slot, whose every call answers `$error`
/// (`RouteUnavailable`).
macro_rules! stub_worker {
    ($(#[$doc:meta])* $name:ident, $route:expr, $languages:expr, $error:expr) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub struct $name;

        impl WorkerDriver for $name {
            fn route(&self) -> Route {
                $route
            }

            fn languages(&self) -> LanguageSupport {
                $languages
            }

            fn start(
                &mut self,
                _spec: SessionSpec,
            ) -> impl Future<Output = Result<WorkerSession, DriverError>> + Send {
                ready(Err($error))
            }

            fn bind(
                &mut self,
                _binding: JobBinding,
            ) -> impl Future<Output = Result<(), DriverError>> + Send {
                ready(Err($error))
            }

            fn send(
                &mut self,
                _cmd: WorkerCmd,
            ) -> impl Future<Output = Result<(), DriverError>> + Send {
                ready(Err($error))
            }

            fn next_event(&mut self) -> impl Future<Output = Option<WorkerEvent>> + Send {
                ready(None)
            }
        }
    };
}

stub_worker!(
    /// The Codex app-server worker, a designed slot.
    CodexWorker,
    Route::CODEX,
    LanguageSupport::Listed(Vec::new()),
    DriverError::RouteUnavailable { route: Route::CODEX }
);

stub_worker!(
    /// The ACP worker, for Grok and other ACP agents, a designed slot.
    AcpWorker,
    Route::GROK,
    LanguageSupport::Listed(Vec::new()),
    DriverError::RouteUnavailable { route: Route::GROK }
);

/// Every worker driver, dispatched by variant.
#[derive(Debug)]
pub enum AnyWorker {
    /// Claude, boxed: its session and config make it far larger than the designed slots.
    Claude(Box<ClaudeWorker>),
    /// The Codex app server.
    Codex(CodexWorker),
    /// An ACP agent.
    Acp(AcpWorker),
}

impl WorkerDriver for AnyWorker {
    fn route(&self) -> Route {
        match self {
            Self::Claude(driver) => driver.route(),
            Self::Codex(driver) => driver.route(),
            Self::Acp(driver) => driver.route(),
        }
    }

    fn languages(&self) -> LanguageSupport {
        match self {
            Self::Claude(driver) => driver.languages(),
            Self::Codex(driver) => driver.languages(),
            Self::Acp(driver) => driver.languages(),
        }
    }

    async fn start(&mut self, spec: SessionSpec) -> Result<WorkerSession, DriverError> {
        match self {
            Self::Claude(driver) => driver.start(spec).await,
            Self::Codex(driver) => driver.start(spec).await,
            Self::Acp(driver) => driver.start(spec).await,
        }
    }

    async fn bind(&mut self, binding: JobBinding) -> Result<(), DriverError> {
        match self {
            Self::Claude(driver) => driver.bind(binding).await,
            Self::Codex(driver) => driver.bind(binding).await,
            Self::Acp(driver) => driver.bind(binding).await,
        }
    }

    async fn send(&mut self, cmd: WorkerCmd) -> Result<(), DriverError> {
        match self {
            Self::Claude(driver) => driver.send(cmd).await,
            Self::Codex(driver) => driver.send(cmd).await,
            Self::Acp(driver) => driver.send(cmd).await,
        }
    }

    async fn next_event(&mut self) -> Option<WorkerEvent> {
        match self {
            Self::Claude(driver) => driver.next_event().await,
            Self::Codex(driver) => driver.next_event().await,
            Self::Acp(driver) => driver.next_event().await,
        }
    }
}

/// The worker driver for `route`; `RouteUnavailable` unless v0.1 builds it, which is Claude
/// alone, so a name no build knows is refused the same way. Claude's runs `cfg.claude_exe` and redacts with `redactor`, the process's own.
pub fn worker_for(
    route: Route,
    cfg: &HarnessConfig,
    redactor: &Arc<Redactor>,
) -> Result<AnyWorker, DriverError> {
    match route {
        Route::CLAUDE => {
            Ok(AnyWorker::Claude(Box::new(ClaudeWorker::new(cfg.clone(), Arc::clone(redactor)))))
        }
        _ => Err(DriverError::RouteUnavailable { route }),
    }
}
