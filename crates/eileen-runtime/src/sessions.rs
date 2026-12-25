//! The session registry (BUILD.md sections 2.12 and 3.3.8, "Session endpoints" to "Hooks by
//! role"): the tokens of every Claude session Eileen starts, under its `ws_` id and role, which
//! the loopback endpoint and the dispatcher check every caller against.
//!
//! - **Open.** [`Sessions::open`] mints a session's hook and shim tokens, 32 bytes each from the
//!   [`TokenSource`] written as 64 lowercase hex digits, and registers them with the role its
//!   spec gives, all or nothing: a role no spec gives, a `ws_` id that already holds tokens or a
//!   failed generator leaves nothing registered. The session's [`Grounds`], what its paths are
//!   placed against, are kept beside its tokens. `eileen-cli` implements the harness's
//!   `SessionEndpoints` over it.
//! - **Close.** [`Sessions::close`] forgets a session's tokens, so they open nothing once its
//!   process has ended; closing a session that holds nothing does nothing.
//! - **Check.** [`Sessions::hook_role`] answers the role of the session a hook request names
//!   only when its token is that session's hook token, and [`Sessions::shim_session`] the
//!   session and role a shim token belongs to, each compared in constant time; a shim token
//!   never opens a hook, nor a hook token the dispatcher.
//! - **Let through.** Beside a session's tokens stand the ids of the calls that its guard let run:
//!   at most [`LET_THROUGH`] of them, the oldest given up first. [`Sessions::let_through`] tells
//!   the harness of each once, so that it notices a call that the guard was never asked about. A
//!   call that never starts, since the person interrupts or Codex's own rules refuse it, leaves its
//!   id behind. Such ids push out no call that is about to start, because the oldest go first.
//! - **Callers.** [`hook_caller`] and [`other_caller`] decide over the facts
//!   `eileen_supervisor::ipc` reports about the calling process, and decide nothing else:
//!   a hook only from a process inside that session's own job, every other endpoint only from
//!   a process outside every job Eileen started.
//!
//! The registry reads no clock and holds no OS handle, so it works the same on every OS.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::{self, Write as _};
use std::sync::{Arc, Mutex, PoisonError};

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::{HookEndpoint, SessionToken, ShimEndpoint};
use eileen_contracts::ids::WorkerSessionId;
use eileen_supervisor::ipc::{JobKey, PeerFacts};
use tokio::sync::watch;

use crate::paths::place::Grounds;

/// How many random bytes make one token.
pub const TOKEN_BYTES: usize = 32;

/// How many calls that its guard let through a session's record holds: twice as many as can wait at
/// the guard at once, over all of the session's connections. Codex starts a call as soon as its
/// hook has the answer, so the harness asks about it long before that many others follow.
pub const LET_THROUGH: usize = 256;

/// The longest id that a call can be let through under, in bytes. The vendors' are about 30.
pub const CALL_ID_BYTES: usize = 128;

/// The path every hook of a session posts under, before its `ws_` id and the event.
pub const HOOK_PATH: &str = "v1/hooks/claude";

/// Where tokens come from: the OS's generator in a running Eileen, a fixed sequence in tests.
pub trait TokenSource: Send + Sync {
    /// Fills `bytes` with fresh random bytes.
    ///
    /// # Errors
    ///
    /// [`RandomFailed`] when no random bytes could be had.
    fn fill(&self, bytes: &mut [u8; TOKEN_BYTES]) -> Result<(), RandomFailed>;
}

/// The OS's random generator could not give any bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the OS's random generator failed")]
pub struct RandomFailed;

/// The OS's random generator (`getrandom`, section 4.1).
#[derive(Debug, Clone, Copy, Default)]
pub struct OsRandom;

impl TokenSource for OsRandom {
    fn fill(&self, bytes: &mut [u8; TOKEN_BYTES]) -> Result<(), RandomFailed> {
        getrandom::fill(bytes).map_err(|_| RandomFailed)
    }
}

/// The role a session was registered with, which routes its hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// A brain instance: the endpoint answers its hooks itself.
    Brain,
    /// A worker: its hooks reach the core.
    Worker,
    /// The librarian: its hooks reach the core.
    Librarian,
}

/// Why [`Sessions::open`] registered nothing. `eileen-cli` maps each to the harness's
/// `EndpointError` of the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    /// A role no `SessionSpec` gives: `Session`, `Dev`, or `Worker` naming another `ws_` id.
    #[error("no session spec gives that role")]
    Role,
    /// The `ws_` id already holds open endpoints.
    #[error("the session already holds open endpoints")]
    AlreadyOpen,
    /// The OS's random generator failed, so no token was minted.
    #[error("the OS's random generator failed, so no token was minted")]
    Random,
}

/// One open session's tokens.
struct Entry {
    role: Role,
    hook: SessionToken,
    shim: SessionToken,
    grounds: Arc<Grounds>,
    let_through: Arc<LetThrough>,
}

/// The calls that a session's guard let through and that nobody has asked about yet, by the
/// vendor's ids.
#[derive(Debug, Default)]
pub(crate) struct LetThrough(Mutex<VecDeque<String>>);

impl LetThrough {
    /// Notes that `call` may run. `false` for an id that is too long to keep: then nobody could
    /// tell that the guard was asked, so the call must not run.
    #[must_use]
    pub(crate) fn note(&self, call: String) -> bool {
        if call.len() > CALL_ID_BYTES {
            return false;
        }
        let mut calls = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if calls.len() >= LET_THROUGH {
            calls.pop_front();
        }
        calls.push_back(call);
        true
    }

    /// Takes `call` out, if it is there.
    fn take(&self, call: &str) -> bool {
        let mut calls = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = calls.iter().position(|noted| noted == call);
        let taken = at.and_then(|at| calls.remove(at));
        drop(calls);
        taken.is_some()
    }
}

/// The registry of every open session. Clones share it.
#[derive(Clone)]
pub struct Sessions {
    open: Arc<Mutex<BTreeMap<WorkerSessionId, Entry>>>,
    hook_port: u16,
    pipe: String,
    random: Arc<dyn TokenSource>,
    /// Told at every close, for whoever waits in [`Sessions::shim_closed`].
    closes: watch::Sender<()>,
}

impl fmt::Debug for Sessions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sessions")
            .field("open", &self.len())
            .field("hook_port", &self.hook_port)
            .field("pipe", &self.pipe)
            .finish_non_exhaustive()
    }
}

impl Sessions {
    /// An empty registry whose sessions post their hooks to the loopback endpoint on
    /// `hook_port` and connect their shims to the dispatcher pipe `pipe`, with tokens from
    /// `random`.
    #[must_use]
    pub fn new(hook_port: u16, pipe: String, random: Arc<dyn TokenSource>) -> Self {
        Self { open: Arc::default(), hook_port, pipe, random, closes: watch::Sender::new(()) }
    }

    /// Mints `session`'s two tokens and registers them under `role`, all or nothing, and
    /// returns the endpoints the harness writes into the session's files and environment.
    ///
    /// # Errors
    ///
    /// [`OpenError::Role`] for a role no spec gives, [`OpenError::AlreadyOpen`] when `session`
    /// already holds tokens, [`OpenError::Random`] when the generator failed.
    pub fn open(
        &self,
        session: WorkerSessionId,
        role: ShimRole,
        grounds: Grounds,
    ) -> Result<(HookEndpoint, ShimEndpoint), OpenError> {
        let role = match role {
            ShimRole::Brain => Role::Brain,
            ShimRole::Librarian => Role::Librarian,
            ShimRole::Worker(named) if named == session => Role::Worker,
            ShimRole::Worker(_) | ShimRole::Session | ShimRole::Dev => return Err(OpenError::Role),
        };
        let hook = self.mint()?;
        let shim = self.mint()?;
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if open.contains_key(&session) {
            return Err(OpenError::AlreadyOpen);
        }
        let (grounds, let_through) = (Arc::new(grounds), Arc::default());
        let entry = Entry { role, hook: hook.clone(), shim: shim.clone(), grounds, let_through };
        open.insert(session, entry);
        drop(open);
        let hook = HookEndpoint {
            port: self.hook_port,
            path: format!("{HOOK_PATH}/{session}"),
            token: hook,
        };
        let shim = ShimEndpoint { pipe: self.pipe.clone(), token: shim };
        Ok((hook, shim))
    }

    /// Forgets `session`'s tokens; nothing when it holds none.
    pub fn close(&self, session: WorkerSessionId) {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).remove(&session);
        self.closes.send_replace(());
    }

    /// Waits until the session whose shim token `token` is has closed, so a connection that
    /// token opened ends with it; at once when no open session holds it.
    pub async fn shim_closed(&self, token: &str) {
        // Subscribed before the first look, so no close between the two is missed.
        let mut closes = self.closes.subscribe();
        while self.shim_session(token).is_some() {
            if closes.changed().await.is_err() {
                return;
            }
        }
    }

    /// The role `session` was registered with, when `token` is its hook token.
    #[must_use]
    pub fn hook_role(&self, session: WorkerSessionId, token: &str) -> Option<Role> {
        self.hook_session(session, token).map(|(role, _)| role)
    }

    /// The role `session` was registered with and what its paths are placed against, when
    /// `token` is its hook token: read together, so a request's paths are placed against the
    /// grounds of the session its token opened, even if that session closes and opens again.
    #[must_use]
    pub fn hook_session(
        &self,
        session: WorkerSessionId,
        token: &str,
    ) -> Option<(Role, Arc<Grounds>)> {
        self.open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&session)
            .filter(|entry| same(entry.hook.expose(), token))
            .map(|entry| (entry.role, Arc::clone(&entry.grounds)))
    }

    /// The session whose shim token `token` is, with the role it was registered with, for the
    /// dispatcher: a brain's or the librarian's hello names no `ws_` id, so the token finds
    /// the session, and the dispatcher then holds the hello's role and the caller's job to
    /// it. Every open session's token is compared, each in constant time.
    #[must_use]
    pub fn shim_session(&self, token: &str) -> Option<(WorkerSessionId, Role)> {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let mut found = None;
        for (session, entry) in open.iter() {
            if same(entry.shim.expose(), token) {
                found = Some((*session, entry.role));
            }
        }
        drop(open);
        found
    }

    /// What `session`'s paths are placed against and the record of what its guard lets through,
    /// when `token` is its shim token: read together, as [`Self::hook_session`] reads its two.
    pub(crate) fn guarded(
        &self,
        session: WorkerSessionId,
        token: &str,
    ) -> Option<(Arc<Grounds>, Arc<LetThrough>)> {
        self.open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&session)
            .filter(|entry| same(entry.shim.expose(), token))
            .map(|entry| (Arc::clone(&entry.grounds), Arc::clone(&entry.let_through)))
    }

    /// Whether `session`'s guard let the call with this id run, which it says once: an id counts
    /// for one call, and a second one with it needs a yes of its own. Also `false` for a session
    /// that holds no tokens.
    #[must_use]
    pub fn let_through(&self, session: WorkerSessionId, call: &str) -> bool {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.get(&session).is_some_and(|entry| entry.let_through.take(call))
    }

    /// How many sessions hold tokens.
    #[must_use]
    pub fn len(&self) -> usize {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// Whether no session holds tokens.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn mint(&self) -> Result<SessionToken, OpenError> {
        mint(&*self.random).map_err(|RandomFailed| OpenError::Random)
    }
}

/// A fresh token of `random`'s.
pub(crate) fn mint(random: &dyn TokenSource) -> Result<SessionToken, RandomFailed> {
    let mut bytes = [0_u8; TOKEN_BYTES];
    random.fill(&mut bytes)?;
    Ok(SessionToken::new(hex(&bytes)))
}

/// `bytes` as lowercase hex digits.
fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing to a String cannot fail.
        let _infallible = write!(text, "{byte:02x}");
    }
    text
}

/// Whether two tokens are equal, in a time that depends only on their lengths.
pub(crate) fn same(expected: &str, given: &str) -> bool {
    let (expected, given) = (expected.as_bytes(), given.as_bytes());
    if expected.len() != given.len() {
        return false;
    }
    // `black_box` keeps the compiler from ending the loop at the first difference.
    expected.iter().zip(given).fold(0_u8, |diff, (a, b)| std::hint::black_box(diff | (a ^ b))) == 0
}

/// Why a caller check refused the calling process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CallerRefusal {
    /// A hook came from a process outside the session's own job.
    #[error("the caller is not inside the session's job")]
    NotInSessionJob,
    /// A status or control request came from a process inside a job Eileen started.
    #[error("the caller is inside a job Eileen started")]
    InsideEileenJob,
}

/// Whether a hook request naming `session` may come from the process `facts` describes: only
/// from inside that session's own job, so a worker holding another session's token is still
/// refused.
///
/// # Errors
///
/// [`CallerRefusal::NotInSessionJob`] for any other process.
pub fn hook_caller(facts: &PeerFacts, session: WorkerSessionId) -> Result<(), CallerRefusal> {
    if facts.jobs.contains(&JobKey::Session(session)) {
        Ok(())
    } else {
        Err(CallerRefusal::NotInSessionJob)
    }
}

/// Whether a request to any other endpoint (state, control, `say`, `handoff`) may come from
/// the process `facts` describes: only from outside every job Eileen started.
///
/// # Errors
///
/// [`CallerRefusal::InsideEileenJob`] for a process inside one.
pub const fn other_caller(facts: &PeerFacts) -> Result<(), CallerRefusal> {
    if facts.in_any_job { Err(CallerRefusal::InsideEileenJob) } else { Ok(()) }
}

#[cfg(test)]
mod tests;
