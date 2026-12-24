//! The session file (BUILD.md sections 2.15 and 3.3.9), where the sessions the user starts find
//! the run that wrote it: the name of the owner's pipe, this process's id and the token that
//! pipe takes. [`Announced`] is the owner's pipe of such a run.
//!
//! - **When it is there.** It is written last, once both of the dispatcher's pipes exist and
//!   nothing else of the servers can fail, so whoever reads it can connect. It goes when the
//!   owner's pipe is served no more, before the pipe's name is free for the next run, so no run
//!   can remove a file the next one wrote.
//! - **Whose it is.** Only the user can open it (`write_user_only`), in a folder the caller has
//!   made. A run removes it only while it holds the run's own token. The one name of the owner's
//!   pipe keeps two runs apart: runs with pipes of other names need files of their own.
//! - **After a crash** it stays until the next run writes over it, whatever is in it. What it
//!   names meanwhile gets nothing from a shim, which first asks the OS who serves the pipe.
//! - **What reading it gives.** Not the tools by itself: the dispatcher takes the token only from
//!   `eileen-shim` outside every job of the run, so a worker that has read it is refused. The
//!   log never shows the token, though a worker may say what it read.
//! - **What another run started** is in no job of this one's, so there is no file where it would
//!   pass for the user's own ([`allowed`]): on Linux, and on Windows for a run whose owner's pipe
//!   has not the one name that keeps a second run from starting beside it.
//!
//! Prior art read on 2026-12-24: Bazel's server (`CommandServer.java`, `ShutdownHooks.java` and
//! `PidFileWatcher.java`, 20e2e12) also writes its files once it listens. It deletes them at its
//! end without a look, so a server whose files another has written over halts at once to keep
//! them. Here the file is read first, and another run's stays.

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use eileen_contracts::harness::SessionToken;
use eileen_contracts::tools::{SESSION_FILE_FORMAT, SESSION_FILE_MAX_BYTES, SessionFile};
use eileen_supervisor::ipc::{
    IpcError, read_at_most, refuses_what_other_runs_started, write_user_only,
};
use eileen_trace::Redactor;
use eileen_trace::redact::LiteralGuard;

use super::OWNER_PIPE;
use crate::cli::CliError;
use crate::pipes::{Incoming, Listener};

/// What keeps a process that another run of Eileen started from passing for the user's own at the
/// owner's pipe (`ipc::refuses_what_other_runs_started`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OtherRuns {
    /// The check of the caller refuses it: macOS.
    Refused,
    /// The one name of the owner's pipe: while this run has it no second one starts, and what an
    /// earlier one started ended with that run. Windows.
    KeptOutByTheName,
    /// Nothing: Linux.
    LetIn,
}

impl OtherRuns {
    /// What does so on this OS.
    pub(super) const fn here() -> Self {
        if !refuses_what_other_runs_started() {
            Self::LetIn
        } else if cfg!(windows) {
            Self::KeptOutByTheName
        } else {
            Self::Refused
        }
    }
}

/// Lets a run whose owner's pipe is named `owner_pipe` write a session file, or says why not.
///
/// # Errors
///
/// [`CliError::Wiring`] when what another run started could use the token in the file.
pub(super) fn allowed(owner_pipe: &str, others: OtherRuns) -> Result<(), CliError> {
    let unless = match others {
        OtherRuns::Refused => return Ok(()),
        OtherRuns::KeptOutByTheName if owner_pipe == OWNER_PIPE => return Ok(()),
        OtherRuns::KeptOutByTheName => format!(" unless the owner's pipe is named {OWNER_PIPE}"),
        OtherRuns::LetIn => String::new(),
    };
    Err(CliError::Wiring(format!(
        "the session file: on this OS a process that another run of Eileen started would pass for \
         the user's own{unless}, so none may be written"
    )))
}

/// The owner's pipe of a run whose session file names it, for as long as it is served.
pub(super) struct Announced<L> {
    /// Dropped before the pipe, so the file is gone before another run can take the name.
    _file: Written,
    pipe: L,
}

impl<L: Listener> Announced<L> {
    /// `pipe`, once the file at `path` says that this process serves it under `name` to a shim
    /// with `token`, which `redactor` keeps out of the log.
    ///
    /// # Errors
    ///
    /// [`CliError::Wiring`] when the file cannot be written.
    pub(super) fn new(
        pipe: L,
        name: String,
        token: SessionToken,
        path: PathBuf,
        redactor: &Arc<Redactor>,
    ) -> Result<Self, CliError> {
        let failed = |why: String| CliError::Wiring(format!("the session file: {why}"));
        let hidden = redactor.add_literal(token.expose()).ok();
        let pid = std::process::id();
        let file = SessionFile { format: SESSION_FILE_FORMAT, pipe: name, pid, token };
        let bytes = serde_json::to_vec(&file).map_err(|error| failed(error.to_string()))?;
        write_user_only(&path, &bytes).map_err(|error| failed(error.to_string()))?;
        Ok(Self { _file: Written { path, token: file.token, _hidden: hidden }, pipe })
    }
}

impl<L: Listener> Listener for Announced<L> {
    fn accept(&mut self) -> Pin<Box<dyn Future<Output = Result<Incoming, IpcError>> + Send + '_>> {
        self.pipe.accept()
    }
}

/// The file of the run whose token is `token`, removed when this is dropped.
struct Written {
    path: PathBuf,
    token: SessionToken,
    _hidden: Option<LiteralGuard>,
}

impl Drop for Written {
    fn drop(&mut self) {
        if token_in(&self.path).as_ref() != Some(&self.token) {
            tracing::info!("the session file is not this run's any more, so it was left");
        } else if let Err(error) = fs::remove_file(&self.path) {
            tracing::warn!(kind = ?error.kind(), "the session file was not removed");
        }
    }
}

/// The token that the session file at `path` holds, if it is one this build can read. Whatever is
/// in its place does not hold the run at its end.
fn token_in(path: &Path) -> Option<SessionToken> {
    let bytes = read_at_most(path, SESSION_FILE_MAX_BYTES).ok()?;
    SessionFile::read(&bytes).ok().map(|file| file.token)
}
