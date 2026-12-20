//! Which shims the dispatcher admits (BUILD.md sections 2.12 and 3.3.9): two pure decisions, one
//! over the hello a shim sends and one over the facts `eileen_supervisor::ipc` reports about the
//! process that sent it. [`server`] applies them on the two pipes and serves the tools
//! [`catalogue`] lists.
//!
//! - **The hello first.** [`claim`] takes a hello on the sessions' pipe and answers the session
//!   its token was registered with; [`owner_claim`] takes one on the owner's pipe and checks
//!   the per-boot session token. Both hold the hello's role to the token's, so a librarian's
//!   token opens only `librarian`, and a worker names its own `ws_` id.
//! - **Then the process.** [`shim_caller`] admits only Eileen's own `eileen-shim`. A session's
//!   claim needs it inside that session's job, so a worker that copied the brain's token is
//!   still in its own job and refused. The owner's claim needs it outside every job Eileen
//!   started, so no worker reaches the session tools.
//!
//! A [`Refusal`] says what was wrong for the log and holds no text from the hello. The shim is
//! told nothing: the pipe closes.

use std::fmt;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::tools::{DISPATCH_VERSION, ShimHello};
use eileen_supervisor::ipc::{JobKey, PeerFacts};

use crate::sessions::{Role, Sessions, same};

pub mod catalogue;
pub mod server;

/// What a hello proved by its token: whose connection it says it is. It admits nothing until
/// [`shim_caller`] has checked the process that sent it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    /// A session Eileen started, from the sessions' pipe.
    Session {
        /// The session its token belongs to.
        session: WorkerSessionId,
        /// The role that session was registered with.
        role: Role,
    },
    /// The owner's own Claude session, from the owner's pipe.
    Owner,
}

impl Claim {
    /// The role its calls carry.
    #[must_use]
    pub const fn role(self) -> ShimRole {
        match self {
            Self::Session { role: Role::Brain, .. } => ShimRole::Brain,
            Self::Session { session, role: Role::Worker } => ShimRole::Worker(session),
            Self::Session { role: Role::Librarian, .. } => ShimRole::Librarian,
            Self::Owner => ShimRole::Session,
        }
    }
}

/// Why a shim was refused. Every refusal closes the pipe and is logged as a security event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The hello speaks another version of the protocol.
    #[error("the hello speaks another protocol version")]
    Version,
    /// No open session holds the token, or it is not this boot's session token.
    #[error("the token opens nothing on this pipe")]
    Token,
    /// The hello names a role other than the one its token was registered with.
    #[error("the hello's role is not its token's")]
    Role,
    /// The process is not `eileen-shim` from Eileen's install folder, or its image has no name
    /// to compare.
    #[error("the caller is not Eileen's own shim")]
    Image,
    /// The process is outside the job of the session its token belongs to.
    #[error("the caller is not inside its session's job")]
    NotInSessionJob,
    /// The session token came from a process inside a job Eileen started.
    #[error("the caller is inside a job Eileen started")]
    InsideEileenJob,
}

/// Whose connection a hello on the sessions' pipe is, by its token.
///
/// # Errors
///
/// [`Refusal::Version`], [`Refusal::Token`] when no open session holds the token, and
/// [`Refusal::Role`] when the hello names another role than its session's, which `session` and
/// `dev` always are: no session is registered with either.
pub fn claim(hello: &ShimHello, sessions: &Sessions) -> Result<Claim, Refusal> {
    if hello.v != DISPATCH_VERSION {
        return Err(Refusal::Version);
    }
    let (session, role) = sessions.shim_session(hello.token.expose()).ok_or(Refusal::Token)?;
    let claim = Claim::Session { session, role };
    if claim.role() == hello.role { Ok(claim) } else { Err(Refusal::Role) }
}

/// Whose connection a hello on the owner's pipe is: the owner's, when it names the `session`
/// role with this boot's session token, `expected`.
///
/// # Errors
///
/// [`Refusal::Version`], [`Refusal::Token`] for any other token, a brain's or a worker's
/// included, or while `expected` is empty, and [`Refusal::Role`] for any other role.
pub fn owner_claim(hello: &ShimHello, expected: &SessionToken) -> Result<Claim, Refusal> {
    if hello.v != DISPATCH_VERSION {
        return Err(Refusal::Version);
    }
    if expected.expose().is_empty() || !same(expected.expose(), hello.token.expose()) {
        return Err(Refusal::Token);
    }
    if hello.role == ShimRole::Session { Ok(Claim::Owner) } else { Err(Refusal::Role) }
}

/// The full path of the one executable the dispatcher admits: `eileen-shim` in the folder the
/// running `eileen` was installed in.
#[derive(Clone, PartialEq, Eq)]
pub struct ShimImage(String);

impl ShimImage {
    /// `path`, as the OS names the executable of a process that runs it.
    #[must_use]
    pub const fn new(path: String) -> Self {
        Self(path)
    }

    /// Whether a process whose executable is `image` runs this one. Windows paths are compared
    /// without regard to ASCII case, since a process may be started by any spelling of it;
    /// any other difference refuses.
    fn runs(&self, image: &str) -> bool {
        if cfg!(windows) { self.0.eq_ignore_ascii_case(image) } else { self.0 == image }
    }
}

/// Shows no path, which can hold the user's name.
impl fmt::Debug for ShimImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShimImage").finish_non_exhaustive()
    }
}

/// Whether the process `facts` describes may hold the connection `claim` names.
///
/// # Errors
///
/// [`Refusal::Image`] unless it runs `shim`; then [`Refusal::NotInSessionJob`] for a session's
/// claim from outside that session's own job, or [`Refusal::InsideEileenJob`] for the owner's
/// claim from inside any job Eileen started.
pub fn shim_caller(facts: &PeerFacts, claim: Claim, shim: &ShimImage) -> Result<(), Refusal> {
    if !facts.image.as_deref().is_some_and(|image| shim.runs(image)) {
        return Err(Refusal::Image);
    }
    match claim {
        Claim::Session { session, .. } if !facts.jobs.contains(&JobKey::Session(session)) => {
            Err(Refusal::NotInSessionJob)
        }
        Claim::Owner if facts.in_any_job => Err(Refusal::InsideEileenJob),
        Claim::Session { .. } | Claim::Owner => Ok(()),
    }
}

#[cfg(test)]
mod tests;
