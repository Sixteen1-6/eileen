//! What the driver asks of a session over the CLI's control protocol, and what it makes of the
//! answers: an interrupt, and the permission mode the session is to be in (sections 2.5 and
//! 2.20).
//!
//! - A session that starts under the user's bypass mode is asked into the CLI's own bypass as the
//!   last step of its readiness, before its job's first line, and is not ready without it.
//! - What counts is the mode the CLI names, never the one it was asked for: the two can differ
//!   (<https://code.claude.com/docs/en/agent-sdk/typescript>).
//! - A CLI that refuses to enter its bypass has changed nothing. The session goes on in `dontAsk`,
//!   and the caller hears that it does.
//! - A session that was to go back to `dontAsk` and is not known to have done so is ended: its CLI
//!   refused, named another mode or none, or did not answer within [`MODE_DEADLINE`]. Asking again
//!   would leave it running in the bypass meanwhile, and telling the caller would leave the caller
//!   to end it. So whoever hears `on: false` can rely on it, and hears of an end otherwise.
//! - A CLI that names neither of the two modes ends the session whichever way it was to go: nobody
//!   then knows what it lets through.
//! - Of several requests the last one that the CLI carried out counts, in whatever order its
//!   answers come: a success settles the earlier ones with it ([`Requests::settle`]). While one is
//!   still to be answered, the caller hears nothing.
//! - Requests are written only where the caller sends a command. Written while `next` reads, one
//!   could be torn in the middle, since a caller may drop that call at any time.

use std::time::Duration;

use eileen_contracts::harness::WorkerRefusal;
use eileen_contracts::ids::Untrusted;
use eileen_trace::names;
use tokio::io::{AsyncBufRead, AsyncWrite};
use tokio::time::Instant;

use super::{Asked, ClaudeSession, Output, Pipes, Session};
use crate::DriverError;
use crate::stream::Init;
use crate::stream::control::{self, Ask, Mode, Reply, Requests, SET_MODE, SendError};

/// How long the CLI has to answer a request for a permission mode: half of what the vendor's own
/// SDK waits for it. The guard goes by Eileen's mode from the moment that ends, so meanwhile only
/// the CLI's own checks are missing, and a CLI slowed down by a busy computer is not worth a job.
pub(super) const MODE_DEADLINE: Duration = Duration::from_secs(30);

/// The permission mode of one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Modes {
    /// Whether it was started so that it may enter the CLI's own bypass.
    may_bypass: bool,
    /// The one the CLI last named.
    known: Mode,
    /// The one it is to be in: the last it was asked for, until the CLI says otherwise.
    wanted: Mode,
}

impl Modes {
    /// Those of a session that is ready for its job, under the user's bypass mode or not.
    pub(super) const fn ready(bypass: bool) -> Self {
        let mode = if bypass { Mode::Bypass } else { Mode::DontAsk };
        Self { may_bypass: bypass, known: mode, wanted: mode }
    }

    /// Whether the session is in the CLI's bypass after `reply`, its answer to a request for a
    /// mode: `None` while another of `requests` for one is still to be answered, and an error when
    /// the session cannot be left running.
    fn answered(
        &mut self,
        reply: &Reply,
        requests: &Requests,
    ) -> Result<Option<bool>, WorkerRefusal> {
        // A request that was refused changed nothing.
        let named = if reply.error.is_some() { Some(self.known) } else { reply.mode };
        let now = named.ok_or(WorkerRefusal::PermissionMode)?;
        self.known = now;
        if requests.mode_by().is_some() {
            return Ok(None);
        }
        if now == Mode::Bypass && self.wanted == Mode::DontAsk {
            return Err(WorkerRefusal::PermissionMode);
        }
        self.wanted = now;
        Ok(Some(now == Mode::Bypass))
    }
}

impl ClaudeSession {
    /// Asks the CLI to stop the turn in progress.
    pub(crate) async fn interrupt(&mut self) -> Result<(), DriverError> {
        let session = self.session_mut()?;
        // Before the first turn's init nothing says the CLI takes an interrupt.
        let init = session.init.as_ref().ok_or(SendError::NotBegun)?;
        let line = session.requests.interrupt(init)?;
        self.write(&line).await
    }

    /// Whether the session was started so that it may enter the CLI's own bypass.
    pub(in crate::worker) fn may_bypass(&self) -> Result<bool, DriverError> {
        self.session.as_ref().map(|session| session.modes.may_bypass).ok_or(DriverError::NoSession)
    }

    /// Asks the CLI to put a session that may enter its bypass there, or back into `dontAsk`.
    /// `next` gives what came of it.
    pub(in crate::worker) async fn set_bypass(&mut self, on: bool) -> Result<(), DriverError> {
        let session = self.session_mut()?;
        let mode = if on { Mode::Bypass } else { Mode::DontAsk };
        session.modes.wanted = mode;
        match session.requests.set_mode(mode, Instant::now() + MODE_DEADLINE) {
            Ok(line) => self.write(&line).await,
            // The CLI left as many requests unanswered as may be open, so its mode is not known.
            Err(_full) => {
                self.refuse_as(WorkerRefusal::PermissionMode).await;
                Err(DriverError::PermissionMode)
            }
        }
    }

    /// Handles the CLI's answer to a request, and gives what the caller hears of it.
    pub(super) async fn on_reply(
        &mut self,
        request_id: &str,
        mode: Option<Mode>,
        error: Option<Untrusted<String>>,
    ) -> Option<Output> {
        let session = self.session.as_mut()?;
        let reply = session.requests.settle(request_id, mode, error);
        let fault = match &reply {
            Ok(Reply { ask: Ask::Interrupt, error, .. }) => {
                error.as_ref().map(|_| "an interrupt was answered with an error")
            }
            Ok(Reply { ask: Ask::Mode { .. }, error: Some(_), .. }) => {
                Some("a request for a permission mode was answered with an error")
            }
            // The user's organization may forbid the bypass, say.
            Ok(Reply { ask: Ask::Mode { mode: asked, .. }, mode, error: None, .. }) => (*mode
                != Some(*asked))
            .then_some("a request for a permission mode was not answered with that mode"),
            Err(_) => Some("a control reply to a request that is not open"),
        };
        if let Some(fault) = fault {
            tracing::warn!(name: names::WORKER_FAULT, ws_id = %session.id, fault);
        }
        let Ok(reply @ Reply { ask: Ask::Mode { .. }, .. }) = reply else { return None };
        match session.modes.answered(&reply, &session.requests) {
            Ok(on) => on.map(Output::Bypass),
            Err(refusal) => {
                self.refuse_as(refusal).await;
                None
            }
        }
    }
}

impl<W: AsyncWrite + Unpin, R: AsyncBufRead + Unpin> Pipes<W, R> {
    /// Asks for the CLI's own bypass, and takes only an answer that names it.
    pub(super) async fn enter_bypass(&mut self) -> Result<(), Asked> {
        let ask = |request_id: &str| control::set_mode(request_id, Mode::Bypass);
        let answer = self.request(SET_MODE, ask).await?;
        if control::mode_in(&answer) == Some(Mode::Bypass) {
            Ok(())
        } else {
            Err(Asked::Failed(DriverError::PermissionMode))
        }
    }
}

/// Abandons every interrupt still open on `session`: once the next turn's init arrives its reply
/// is no longer coming.
pub(super) fn abandon_interrupts(session: &mut Session) {
    if session.requests.abandon_interrupts() > 0 {
        let fault = "control requests were left unanswered until the next turn";
        tracing::warn!(name: names::WORKER_FAULT, ws_id = %session.id, fault);
    }
}

/// When the session is ended for a mode that its CLI did not answer for, and with what.
pub(super) fn mode_due(requests: &Requests) -> Option<(Instant, WorkerRefusal, DriverError)> {
    let fault = DriverError::ControlDeadline { request: SET_MODE };
    requests.mode_by().map(|until| (until, WorkerRefusal::PermissionMode, fault))
}

/// Whether the session may run on in the permission mode that `init` names.
pub(super) fn check_mode(session: &Session, init: &Init) -> Result<(), WorkerRefusal> {
    let Modes { may_bypass, wanted, .. } = session.modes;
    let named = init.permission_mode.as_deref();
    // The CLI may have written this before it took a request still open, whose answer will tell.
    if named == Some(wanted.as_str()) || session.requests.mode_by().is_some() {
        return Ok(());
    }
    // Without the flag for it a CLI cannot be in its bypass, so one that names no mode may run.
    if named.is_none() && !may_bypass {
        return Ok(());
    }
    // An agent in the bypass can go into plan mode by itself, and every mode lets through less
    // than the bypass, so no later turn is worth ending the session for.
    if wanted == Mode::Bypass && session.init.is_some() {
        let fault = "a turn began outside the CLI's bypass, which the session was to be in";
        tracing::warn!(name: names::WORKER_FAULT, ws_id = %session.id, fault);
        return Ok(());
    }
    Err(WorkerRefusal::PermissionMode)
}

#[cfg(test)]
mod tests;
