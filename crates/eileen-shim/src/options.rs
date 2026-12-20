//! What the shim is started with (BUILD.md section 2.5): the pipe, the role and, for a worker,
//! its session as arguments, and the token and the core's process id in the environment.

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::tools::{DISPATCH_VERSION, ShimHello};

/// The shim's token for the dispatcher pipe.
pub(crate) const SHIM_TOKEN: &str = "EILEEN_SHIM_TOKEN";
/// The process id of the core that started the session.
pub(crate) const CORE_PID: &str = "EILEEN_CORE_PID";

/// What a shim of a session Eileen started needs to reach the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Options {
    /// The dispatcher pipe's name.
    pub(crate) pipe: String,
    /// The first line to send on it.
    pub(crate) hello: ShimHello,
    /// The core's process id.
    pub(crate) core: u32,
}

/// Why the shim cannot start. No text here holds a value, which may be a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum UsageError {
    /// An argument the shim does not have, one given twice, one without its value, or a pipe
    /// given as a path.
    #[error("usage: eileen-shim --pipe <name> --role brain|worker|librarian|dev [--session <id>]")]
    Arguments,
    /// A role the shim does not have, or a worker's without its session, or another's with one.
    #[error("the role is not brain, librarian, dev, or worker with its session")]
    Role,
    /// A variable is missing, empty or not what it should be.
    #[error("the environment variable {0} is not set as the session sets it")]
    Variable(&'static str),
}

impl Options {
    /// Reads the arguments after the program's name, and the variables through `var`.
    ///
    /// # Errors
    ///
    /// [`UsageError`], naming what is wrong.
    pub(crate) fn read(
        args: impl IntoIterator<Item = String>,
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, UsageError> {
        let (mut pipe, mut role, mut session) = (None, None, None);
        let mut args = args.into_iter();
        while let Some(name) = args.next() {
            let slot = match name.as_str() {
                "--pipe" => &mut pipe,
                "--role" => &mut role,
                "--session" => &mut session,
                _ => return Err(UsageError::Arguments),
            };
            let value = args.next().ok_or(UsageError::Arguments)?;
            if slot.replace(value).is_some() {
                return Err(UsageError::Arguments);
            }
        }
        let (Some(pipe), Some(role)) = (pipe, role) else { return Err(UsageError::Arguments) };
        // The name alone, as `PipeConn::connect` takes it. With a path in its place every
        // connect would fail, and the session would only ever hear that Eileen is not running.
        if pipe.contains(['\\', '/']) {
            return Err(UsageError::Arguments);
        }
        let role = match (role.as_str(), session) {
            ("brain", None) => ShimRole::Brain,
            ("librarian", None) => ShimRole::Librarian,
            ("dev", None) => ShimRole::Dev,
            ("worker", Some(session)) => {
                let session: WorkerSessionId = session.parse().map_err(|_| UsageError::Role)?;
                ShimRole::Worker(session)
            }
            _ => return Err(UsageError::Role),
        };
        let set = |name| var(name).filter(|value| !value.is_empty());
        let token = set(SHIM_TOKEN).ok_or(UsageError::Variable(SHIM_TOKEN))?;
        let core = set(CORE_PID).and_then(|pid| pid.parse().ok());
        let core = core.ok_or(UsageError::Variable(CORE_PID))?;
        let hello = ShimHello { v: DISPATCH_VERSION, token: SessionToken::new(token), role };
        Ok(Self { pipe, hello, core })
    }
}

#[cfg(test)]
mod tests;
