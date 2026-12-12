//! The Claude brain (sections 2.3, 3.3.8 and 6.5): one warm `claude -p` session in stream-json
//! that answers turns, without the hot spare, recycle and the fallback, which come with the
//! harness component.
//!
//! - `start` spawns one brain instance the way a worker's session is spawned (`worker::claude`'s
//!   `launch`: the same files, readiness check and deadline) and queues `BrainEvent::Ready` with
//!   the model the spec named. The CLI writes `system/init` only after a turn's user line, so
//!   `Ready` cannot come from it. A start that fails, or is dropped before it returns, queues
//!   `Exited` for its instance, which the core handles as a crash (section 2.3).
//! - `turn` writes one user line. The CLI writes `system/init` at the start of every user turn,
//!   so each init makes the oldest turn still waiting the one in progress, and the turn's
//!   `result` ends it: a turn that was interrupted and wrote no `result` cannot pass its id on to
//!   the next turn's text.
//! - Every init is checked as a worker's is: one that does not list `eileen` as connected, or
//!   reports an auto-memory folder (D77: the brain runs with vendor memory off), kills the
//!   instance at that line, before the model's first message, and gives `Exited`.
//! - `interrupt` writes a `control_request` once an init has offered it. `stop` kills the Job
//!   Object and waits for the job to empty.
//! - `next_event` is cancel-safe in the way the worker's is: a partly read line stays buffered,
//!   and an instance being ended stays in `ending` until its exit is seen.
//! - Its stdout is read without a deadline: the core swaps a brain that stays silent (section
//!   2.3), so the wait is bounded there.

use std::collections::VecDeque;
use std::future::{Future, ready};
use std::sync::Arc;

use eileen_contracts::harness::{BrainEvent, BrainSlot, SessionSpec};
use eileen_contracts::ids::{TurnId, WorkerSessionId};
use eileen_contracts::jobs::Route;
use eileen_contracts::speech::LanguageSupport;
use eileen_trace::redact::LiteralGuard;
use eileen_trace::{Redactor, names};

use super::BrainBackend;
use crate::session::is_brain;
use crate::stream::control::{Message, Requests, SendError};
use crate::stream::{self, BrainAt, Init, Line};
use crate::worker::claude::{
    Ending, Process, abandon_open, check_init, launch, preflight, settle, user_line,
};
use crate::{DriverError, HarnessConfig};

/// The name the supervisor logs a brain instance under.
const CHILD_NAME: &str = "claude.brain";

/// The most turns written to an instance whose `system/init` has not arrived yet. The core
/// sends one turn at a time, and a steer adds one behind the turn it interrupts.
pub(crate) const MAX_WAITING_TURNS: usize = 4;

/// The most exits of earlier instances a backend keeps unread before it refuses another start.
const MAX_UNREAD_EXITS: usize = 4;

/// What one brain instance starts with. The harness component builds the spec, since the
/// core's brain commands carry none (section 3.3.8), and numbers the instance.
#[derive(Debug, Clone, PartialEq)]
pub struct BrainStart {
    /// The instance's session: its own `ws_` id, the brain toolset, the constructed allowlist,
    /// and its endpoints filled in.
    pub spec: SessionSpec,
    /// The slot the instance fills.
    pub which: BrainSlot,
    /// The instance's number, which stamps every event it gives.
    pub instance: u32,
}

/// The Claude brain backend: `claude -p` in stream-json, one instance at a time.
#[derive(Debug)]
pub struct ClaudeBrain {
    cfg: HarnessConfig,
    session: Option<Session>,
    /// An instance being ended, kept here while its exit is awaited, so a dropped call loses
    /// neither the process nor its `Exited`: the next call finishes it.
    ending: Option<(Ending, Stamp)>,
    /// The instance a `start` is waiting on. A start dropped before it returns leaves it here,
    /// and its process went with the dropped future, so the next call gives its `Exited`.
    starting: Option<Stamp>,
    /// Events not yet given out: one stdout line's, a `Ready`, and at most
    /// [`MAX_UNREAD_EXITS`] exits.
    pending: VecDeque<BrainEvent>,
}

/// The slot and number of one instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    which: BrainSlot,
    instance: u32,
}

impl Stamp {
    const fn exited(self, code: Option<i32>) -> BrainEvent {
        BrainEvent::Exited { which: self.which, instance: self.instance, code }
    }
}

/// A started instance.
#[derive(Debug)]
struct Session {
    /// Eileen's id for it, for the logs.
    id: WorkerSessionId,
    stamp: Stamp,
    process: Process,
    /// The process's redactor, which each line is parsed with.
    redactor: Arc<Redactor>,
    /// The newest `system/init`, `None` before the first turn's: its capabilities say whether
    /// an interrupt may be sent.
    init: Option<Init>,
    requests: Requests,
    turns: Turns,
    /// The instance's tokens, registered with the redactor while it lives, and in `Ending`
    /// until its last stderr line is logged.
    _secrets: Vec<LiteralGuard>,
}

/// Which turn an instance's lines belong to.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Turns {
    /// The turn whose init has arrived and whose `result` has not.
    current: Option<TurnId>,
    /// Turns written whose init has not arrived, oldest first.
    waiting: VecDeque<TurnId>,
}

impl Turns {
    /// Whether another turn may be written.
    pub(crate) fn has_room(&self) -> bool {
        self.waiting.len() < MAX_WAITING_TURNS
    }

    /// A turn's user line was written.
    pub(crate) fn sent(&mut self, turn: TurnId) {
        self.waiting.push_back(turn);
    }

    /// A `system/init` arrived: the oldest waiting turn is now in progress. A turn still in
    /// progress then wrote no `result` (it was interrupted), and gives nothing more.
    pub(crate) fn began(&mut self) {
        self.current = self.waiting.pop_front();
    }

    /// The turn in progress.
    pub(crate) const fn current(&self) -> Option<TurnId> {
        self.current
    }

    /// A `result` arrived: the turn in progress, which it ends.
    pub(crate) const fn ended(&mut self) -> Option<TurnId> {
        self.current.take()
    }
}

impl ClaudeBrain {
    /// A backend with no instance yet. Its `claude` is `cfg.claude_exe`, which the runtime
    /// fills from `locate`.
    #[must_use]
    pub const fn new(cfg: HarnessConfig) -> Self {
        Self { cfg, session: None, ending: None, starting: None, pending: VecDeque::new() }
    }

    /// Starts one brain instance and waits until it is ready: `initialize` answered and
    /// `mcp_status` reporting `eileen` connected, within `HarnessConfig::init_deadline`. Then
    /// `next_event` gives its `Ready`. `redactor` is the process's own, with which the
    /// instance's tokens are registered until its last stderr line is logged.
    ///
    /// A start that fails leaves no process, queues `Exited` for the instance and returns the
    /// reason; so does a start dropped before it returns, whose `Exited` the next call gives.
    /// Two refusals queue nothing, because no instance was started: `AlreadyStarted` while an
    /// instance runs, and `ExitsUnread` when the exits of [`MAX_UNREAD_EXITS`] earlier instances
    /// were never read. A spec refused before a spawn leaves the earlier instance's unread
    /// events as they are; a start that gets as far as a spawn drops all of them but the exits.
    pub async fn start(
        &mut self,
        start: BrainStart,
        redactor: &Arc<Redactor>,
    ) -> Result<(), DriverError> {
        if self.session.is_some() {
            return Err(DriverError::AlreadyStarted);
        }
        self.give_dropped_start();
        let exits = self.pending.iter().filter(|event| matches!(event, BrainEvent::Exited { .. }));
        if exits.count() + usize::from(self.ending.is_some()) >= MAX_UNREAD_EXITS {
            return Err(DriverError::ExitsUnread);
        }
        let BrainStart { spec, which, instance } = start;
        let stamp = Stamp { which, instance };
        if let Err(error) = self.check(&spec) {
            self.pending.push_back(stamp.exited(None));
            return Err(error);
        }
        self.starting = Some(stamp);
        self.finish_ending().await;
        self.pending.retain(|event| matches!(event, BrainEvent::Exited { .. }));
        let launched = launch(&self.cfg, redactor, &spec, CHILD_NAME).await;
        self.starting = None;
        match launched {
            Ok((process, secrets)) => {
                self.pending.push_back(BrainEvent::Ready {
                    which,
                    instance,
                    route: Route::Claude,
                    model: spec.model,
                });
                self.session = Some(Session {
                    id: spec.session,
                    stamp,
                    process,
                    redactor: Arc::clone(redactor),
                    init: None,
                    requests: Requests::default(),
                    turns: Turns::default(),
                    _secrets: secrets,
                });
                Ok(())
            }
            Err(error) => {
                let code =
                    if let DriverError::EndedBeforeReady { code } = error { code } else { None };
                self.pending.push_back(stamp.exited(code));
                Err(error)
            }
        }
    }

    /// Kills the instance, if there is one, and queues its `Exited`.
    pub async fn stop(&mut self) {
        self.end(true).await;
    }

    /// Refuses a spec before anything of an earlier instance is touched: one that is not a
    /// brain's, asks for what the driver does not carry out yet, or finds no located CLI.
    fn check(&self, spec: &SessionSpec) -> Result<(), DriverError> {
        if !is_brain(spec) {
            return Err(DriverError::NotABrain);
        }
        preflight(&self.cfg, spec)
    }

    /// Queues the `Exited` of a start that was dropped before it returned. Its process, if one
    /// was spawned, was killed when the future holding it was dropped; its exit code was not
    /// seen.
    fn give_dropped_start(&mut self) {
        if let Some(stamp) = self.starting.take() {
            self.pending.push_back(stamp.exited(None));
        }
    }

    fn session_mut(&mut self) -> Result<&mut Session, DriverError> {
        self.session.as_mut().ok_or(DriverError::NoSession)
    }

    /// Moves the instance to `ending`, killing it when `kill` is set or waiting for its exit
    /// otherwise, and queues its `Exited`. A kill also reaches an instance already in `ending`,
    /// whose wait for its own exit an earlier, dropped call began.
    async fn end(&mut self, kill: bool) {
        if let Some(session) = self.session.take() {
            let Session { id, stamp, process, _secrets: secrets, .. } = session;
            self.ending = Some((Ending::new(id, process, secrets), stamp));
        }
        if kill && let Some((ending, _)) = self.ending.as_mut() {
            ending.kill();
        }
        self.finish_ending().await;
    }

    /// Finishes the instance in `ending`, if there is one, then queues its `Exited`.
    /// Cancel-safe: the instance stays in `ending` until it is finished.
    async fn finish_ending(&mut self) {
        let Some((ending, stamp)) = self.ending.as_mut() else { return };
        let stamp = *stamp;
        let code = ending.finish().await;
        self.ending = None;
        self.pending.push_back(stamp.exited(code));
    }

    /// Writes one line to the instance. A write that fails or passes its deadline may have left
    /// part of the line on the CLI's stdin, so it ends the instance.
    async fn write(&mut self, line: &str) -> Result<(), DriverError> {
        let session = self.session_mut()?;
        let id = session.id;
        if let Err(error) = session.process.write_line(line).await {
            tracing::warn!(name: names::WORKER_FAULT, ws_id = %id, fault = %error);
            self.end(true).await;
            return Err(error);
        }
        Ok(())
    }

    /// Acts on one parsed stdout line of the instance.
    async fn on_line(&mut self, line: Line) {
        let Some(session) = self.session.as_mut() else { return };
        let Stamp { which, instance } = session.stamp;
        match line {
            Line::Init(init) => {
                let id = session.id;
                abandon_open(&mut session.requests, id);
                if let Err(reason) = check_init(&init) {
                    tracing::warn!(name: names::WORKER_REFUSED, ws_id = %id, reason = %reason);
                    self.end(true).await;
                    return;
                }
                session.turns.began();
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
            result @ Line::Result(_) => {
                let at = BrainAt { which, instance, turn: session.turns.ended() };
                self.pending.extend(stream::brain_events(result, at));
            }
            other @ (Line::Assistant(_)
            | Line::ToolResults(_)
            | Line::TextDelta(_)
            | Line::Partial
            | Line::RateLimit(_)
            | Line::HookStarted(_)
            | Line::HookResponse(..)
            | Line::PermissionDenied(_)
            | Line::Unknown { .. }
            | Line::Malformed { .. }) => {
                let at = BrainAt { which, instance, turn: session.turns.current() };
                self.pending.extend(stream::brain_events(other, at));
            }
        }
    }
}

impl BrainBackend for ClaudeBrain {
    fn route(&self) -> Route {
        Route::Claude
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    async fn turn(&mut self, turn: TurnId, message: String) -> Result<(), DriverError> {
        if !self.session_mut()?.turns.has_room() {
            return Err(DriverError::TurnsWaiting);
        }
        self.write(&user_line(&message)).await?;
        self.session_mut()?.turns.sent(turn);
        Ok(())
    }

    async fn interrupt(&mut self) -> Result<(), DriverError> {
        let session = self.session_mut()?;
        // Before the first turn's init nothing says the CLI takes an interrupt.
        let Some(init) = &session.init else {
            return Err(SendError::NotOffered.into());
        };
        let line = session.requests.interrupt(init)?;
        self.write(&line).await
    }

    fn recycle(
        &mut self,
        _summary: String,
    ) -> impl Future<Output = Result<(), DriverError>> + Send {
        // A recycle is a new instance with fresh endpoints and a new number, which only the
        // harness component can give it.
        ready(Err(DriverError::Unsupported { command: "recycle" }))
    }

    async fn next_event(&mut self) -> Option<BrainEvent> {
        self.give_dropped_start();
        loop {
            if let Some(event) = self.pending.pop_front() {
                return Some(event);
            }
            if self.ending.is_some() {
                self.finish_ending().await;
                continue;
            }
            let session = self.session.as_mut()?;
            let redactor = &session.redactor;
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

#[cfg(test)]
mod tests;
