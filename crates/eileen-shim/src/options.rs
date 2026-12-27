//! What the shim is started with. A session Eileen started (BUILD.md section 2.5) gives the
//! pipe, the role and, for a worker, its session as arguments, and the token and the core's
//! process id in the environment. One the user started, by the plugin (section 2.9), gives the
//! role `session` and the path of the session file, which says the rest.

use std::ffi::OsString;
use std::path::PathBuf;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::tools::{DISPATCH_VERSION, ShimHello};

use crate::pipe::Core;

/// The shim's token for the dispatcher pipe.
pub(crate) const SHIM_TOKEN: &str = "EILEEN_SHIM_TOKEN";
/// The process id of the core that started the session.
pub(crate) const CORE_PID: &str = "EILEEN_CORE_PID";

/// How the shim is told which Eileen its session belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Options {
    /// Eileen started the session, and there is no other to look for.
    Given(Core),
    /// The user started it, and the file at this path says which Eileen is running.
    SessionFile(PathBuf),
}

/// Why the shim cannot start. No text here holds a value, which may be a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum UsageError {
    /// An argument the shim does not have, one given twice, one without its value, a pipe
    /// given as a path, or a session file by a path that is not absolute.
    #[error(
        "usage: eileen-shim --pipe <name> --role brain|worker|librarian|dev [--session <id>], or \
         eileen-shim --role session --file <absolute path>"
    )]
    Arguments,
    /// A role the shim does not have, or one with other arguments than it takes.
    #[error(
        "the role is not brain, librarian, dev, worker with its session, or session with its \
         file and nothing else"
    )]
    Role,
    /// A variable is missing, empty or not what it should be.
    #[error("the environment variable {0} is not set as the session sets it")]
    Variable(&'static str),
}

impl Options {
    /// Reads the arguments after the program's name, and the variables through `var`, which the
    /// role `session` needs none of.
    ///
    /// # Errors
    ///
    /// [`UsageError`], naming what is wrong.
    pub(crate) fn read(
        args: impl IntoIterator<Item = OsString>,
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, UsageError> {
        let (mut pipe, mut role, mut session, mut file) = (None, None, None, None);
        let mut args = args.into_iter();
        while let Some(name) = args.next() {
            let slot = match &*name.to_string_lossy() {
                "--pipe" => &mut pipe,
                "--role" => &mut role,
                "--session" => &mut session,
                "--file" => &mut file,
                _ => return Err(UsageError::Arguments),
            };
            let value = args.next().ok_or(UsageError::Arguments)?;
            if slot.replace(value).is_some() {
                return Err(UsageError::Arguments);
            }
        }
        let text = |value: OsString| value.to_string_lossy().into_owned();
        let (pipe, session) = (pipe.map(text), session.map(text));
        let role = role.map(text).ok_or(UsageError::Arguments)?;
        if role == "session" {
            let (Some(file), None, None) = (file, pipe, session) else {
                return Err(UsageError::Role);
            };
            let file = PathBuf::from(file);
            // A relative path starts where the CLI was started, which can be any project's folder.
            if !file.is_absolute() {
                return Err(UsageError::Arguments);
            }
            return Ok(Self::SessionFile(file));
        }
        let pipe = pipe.ok_or(UsageError::Arguments)?;
        // The name alone, as `PipeConn::connect` takes it. With a path in its place every
        // connect would fail, and the session would only ever hear that Eileen is not running.
        if pipe.contains(['\\', '/']) {
            return Err(UsageError::Arguments);
        }
        let role = match (role.as_str(), session, file) {
            ("brain", None, None) => ShimRole::Brain,
            ("librarian", None, None) => ShimRole::Librarian,
            ("dev", None, None) => ShimRole::Dev,
            ("worker", Some(session), None) => {
                let session: WorkerSessionId = session.parse().map_err(|_| UsageError::Role)?;
                ShimRole::Worker(session)
            }
            _ => return Err(UsageError::Role),
        };
        let set = |name| var(name).filter(|value| !value.is_empty());
        let token = set(SHIM_TOKEN).ok_or(UsageError::Variable(SHIM_TOKEN))?;
        let pid = set(CORE_PID).and_then(|pid| pid.parse().ok());
        let pid = pid.ok_or(UsageError::Variable(CORE_PID))?;
        let hello = ShimHello { v: DISPATCH_VERSION, token: SessionToken::new(token), role };
        Ok(Self::Given(Core { pipe, hello, pid }))
    }
}

#[cfg(test)]
mod tests;
