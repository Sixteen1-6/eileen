//! The door (BUILD.md sections 2.5, 2.12 and 3.3.8): every call that a worker makes of its own tools
//! passes it before it runs, whichever vendor's program makes the call.
//!
//! - **Who asks.** The server that a vendor's program tells of a call knows whose call it is and
//!   hands it to [`Door::decide`], with its own way to the core and the moment by which it owes the
//!   program an answer: the loopback server for the claude CLI's `PreToolUse` hook
//!   ([`crate::loopback::server`]), the dispatcher for Codex's, which calls the tool `guard`
//!   ([`crate::dispatch::server`]).
//! - **Who decides.** Whoever takes the input queue: the core of `eileen run`, or on a Mesh node
//!   the part that runs its agents. The question is an `Input::Hook` with a `PreToolUse` and the
//!   answer an `Effect::Hook`, which the component that claims that family hands to
//!   [`Door::answer`]. The door weighs nothing itself.
//! - **What it adds.** A `PathFact` for every name that each path argument reaches
//!   ([`crate::paths::place::tool_facts`] over the session's [`Grounds`]). For a `Bash` call one for
//!   every path that its line names, and a `GitFact` for every repository that its git commands use
//!   (`paths::shell`). They are looked up on the blocking pool, for at most [`Limits::placing`]
//!   calls at once while the next ones wait for their turn, and a look-up that nobody waits for any
//!   more fails its next probe call or read. No URL facts yet, so the core treats a call that needs
//!   them as it does one without them.
//! - **No answer is a no.** A call is denied when [`Limits::pending`] others wait, when the input
//!   queue is full, when no turn to be looked up or no decision came in time and when the door is
//!   closed. A decision counts only for the call whose number and session it names, and none can
//!   say `allow` ([`HookDecision`]).
//! - **Nothing stays behind.** A call gives its place back once it has its answer, and also when
//!   whoever asked stops waiting for one.
//!
//! Prior art, read in code: opencode (sst/opencode at 16cf4bee32b7, `packages/core/src/permission.ts`)
//! has one such place for all its tools, and refuses whatever waits once it closes. Codex
//! (openai/codex at 1c48bf80c587, `codex-rs/core/src/state/turn.rs`) takes a call out of its list
//! when whoever asked goes away. Both are done here too. vibe-kanban (BloopAI/vibe-kanban at
//! 09576b3e, `crates/services/src/services/approvals.rs`) has one place for the agents of several
//! vendors. None of the three bounds how many calls wait, and only vibe-kanban gives them a deadline,
//! with one more task for each. Codex lists a call under the vendor's id for it, so a second one with
//! that id takes the first one's place; here the door numbers the calls, and an answer has to name the
//! session as well.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::core_io::Input;
use eileen_contracts::harness::{HookDecision, HookReply, HookRequest};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, Untrusted, WallTime, WorkerSessionId};
use eileen_contracts::ports::InputSink;
use eileen_platform::{Deadline, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind};
use eileen_supervisor::ipc::NotRead;
use serde_json::Value;
use tokio::sync::{Semaphore, oneshot};
use tokio::time::{Instant, timeout_at};

use crate::paths::place::{Grounds, takes_paths, tool_facts};
use crate::paths::repository::GitFiles;
use crate::paths::shell::{Facts, line_facts};

/// The tool that runs a shell line.
pub(crate) const SHELL: &str = "Bash";

/// How long one probe call may take.
const PROBE_CALL: Deadline = Deadline::after(Duration::from_secs(1));

/// The door's bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The most calls waiting for the core at once.
    pub pending: usize,
    /// The most calls whose paths are being placed at once, each on a thread of the blocking
    /// pool. A call past it waits for its turn, and is denied as busy when none comes in time. How
    /// many can wait so is up to the bounds of the servers that ask.
    pub placing: usize,
}

/// A call that a vendor's program is about to run, as the program tells it.
#[derive(Debug)]
pub struct Call {
    /// The session that makes it.
    pub session: WorkerSessionId,
    /// What that session's paths are placed against.
    pub grounds: Arc<Grounds>,
    /// The tool, by the name the core knows it under.
    pub tool: String,
    /// What the tool is given.
    pub input: Untrusted<Value>,
    /// The vendor's own id for the call.
    pub id: String,
    /// The folder that a shell line starts in. A line without one gets no facts.
    pub cwd: Option<String>,
}

/// The one place where a worker's calls wait for a decision.
pub struct Door {
    probe: Arc<dyn PathProbe>,
    files: Arc<dyn GitFiles>,
    limits: Limits,
    placing: Arc<Semaphore>,
    waiting: Mutex<Waiting>,
}

/// Shows its bounds and how many wait, and nothing of any call.
impl std::fmt::Debug for Door {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let waiting = self.waiting().open.len();
        f.debug_struct("Door")
            .field("limits", &self.limits)
            .field("waiting", &waiting)
            .finish_non_exhaustive()
    }
}

/// The calls waiting for the core, by request number, with the session each came from.
#[derive(Default)]
struct Waiting {
    next: u64,
    open: BTreeMap<u64, (WorkerSessionId, oneshot::Sender<HookDecision>)>,
    /// Set at the end: nothing waits from then on.
    closed: bool,
}

/// A call's place among those that wait, given up when dropped.
struct Place<'a> {
    door: &'a Door,
    number: u64,
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.door.waiting().open.remove(&self.number);
    }
}

impl Door {
    /// A door that places paths through `probe` and reads a repository's own files through
    /// `files`.
    #[must_use]
    pub(crate) fn new(probe: Arc<dyn PathProbe>, files: Arc<dyn GitFiles>, limits: Limits) -> Self {
        let placing = Arc::new(Semaphore::new(limits.placing));
        Self { probe, files, limits, placing, waiting: Mutex::default() }
    }

    /// Asks the core about `call` through `inputs`, and waits for its decision until `answer_by`
    /// at the latest. Without one by then the call is denied, and so it is when the door or the
    /// core has no room for it.
    pub async fn decide(
        &self,
        call: Call,
        answer_by: Instant,
        inputs: &dyn InputSink,
    ) -> HookDecision {
        let Call { session, grounds, tool, input, id, cwd } = call;
        let unplaced = Unplaced { tool: tool.clone(), input: input.get().clone(), cwd };
        let Facts { paths, git } = match self.facts((session, grounds), unplaced, answer_by).await {
            Placing::Done(facts) => facts,
            Placing::Busy => return deny(DENY_BUSY),
            Placing::Late => return deny(DENY_LATE),
        };
        let Some((place, decision)) = self.wait_for_core(session) else { return deny(DENY_BUSY) };
        let request = HookRequest::PreToolUse {
            request: place.number,
            tool_name: tool,
            tool_input: input,
            tool_use_id: id,
            paths,
            git,
            urls: Vec::new(),
        };
        if inputs.send(envelope(Input::Hook(session, request))).is_err() {
            return deny(DENY_BUSY);
        }
        match timeout_at(answer_by, decision).await {
            Ok(Ok(decision)) => decision,
            Ok(Err(_)) | Err(_) => deny(DENY_LATE),
        }
    }

    /// Hands the core's decision to the call waiting for it, when both name the same session.
    /// Nothing here waits for an answer to a `PermissionRequest`.
    pub fn answer(&self, session: WorkerSessionId, reply: HookReply) {
        let HookReply::PreToolUse { request, decision } = reply else { return };
        let mut waiting = self.waiting();
        let waiter = match waiting.open.entry(request) {
            Entry::Occupied(entry) if entry.get().0 == session => Some(entry.remove().1),
            Entry::Occupied(_) => {
                // The request's own deadline denies it.
                tracing::warn!(ws_id = %session, request, "a hook decision named another session's request and was not delivered");
                None
            }
            Entry::Vacant(_) => None,
        };
        drop(waiting);
        if let Some(waiter) = waiter {
            // Whoever asked may have given up already; the deadline answered it.
            let _sent = waiter.send(decision);
        }
    }

    /// Denies every call that waits and every later one, for the end of whoever hands in the
    /// answers.
    pub fn close(&self) {
        self.placing.close();
        let mut waiting = self.waiting();
        waiting.closed = true;
        waiting.open.clear();
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place for one more call of `session` and the end its decision arrives at, unless the
    /// door is closed or too many already wait.
    fn wait_for_core(
        &self,
        session: WorkerSessionId,
    ) -> Option<(Place<'_>, oneshot::Receiver<HookDecision>)> {
        let mut waiting = self.waiting();
        if waiting.closed || waiting.open.len() >= self.limits.pending {
            return None;
        }
        waiting.next = waiting.next.wrapping_add(1);
        let number = waiting.next;
        let (tell, decision) = oneshot::channel();
        waiting.open.insert(number, (session, tell));
        drop(waiting);
        Some((Place { door: self, number }, decision))
    }

    /// The facts of a worker's call, placed on the blocking pool, since every probe call can touch
    /// the disk. At most [`Limits::placing`] run at once, the next waiting for the first that ends,
    /// and one the answer stopped waiting for fails its next probe call or read, so none outlives
    /// its request by more than one.
    async fn facts(
        &self,
        (session, grounds): (WorkerSessionId, Arc<Grounds>),
        call: Unplaced,
        answer_by: Instant,
    ) -> Placing {
        if call.tool != SHELL && !takes_paths(&call.tool) {
            return Placing::Done(Facts::default());
        }
        let place = Arc::clone(&self.placing).acquire_owned();
        let Ok(Ok(permit)) = timeout_at(answer_by, place).await else { return Placing::Busy };
        let until = Until {
            probe: Arc::clone(&self.probe),
            files: Arc::clone(&self.files),
            stop: Arc::new(AtomicBool::new(false)),
        };
        let _stop = Stop(Arc::clone(&until.stop));
        let placing = eileen_rt::task::spawn_blocking("door.paths", move || {
            let facts = call.facts(&grounds, &until);
            drop(permit);
            facts
        });
        if let Ok(Ok(facts)) = timeout_at(answer_by, placing).await {
            Placing::Done(facts)
        } else {
            tracing::warn!(ws_id = %session, "a tool call's paths were not placed in time");
            Placing::Late
        }
    }
}

/// A call whose paths are to be placed.
struct Unplaced {
    tool: String,
    input: Value,
    /// The folder that a shell line starts in.
    cwd: Option<String>,
}

impl Unplaced {
    /// Its facts.
    fn facts(&self, grounds: &Grounds, until: &Until) -> Facts {
        let at = grounds.place();
        if self.tool != SHELL {
            let paths = tool_facts(&self.tool, &self.input, at, until, PROBE_CALL);
            return Facts { paths, git: Vec::new() };
        }
        let line = self.input.get("command").and_then(Value::as_str);
        let Some((line, cwd)) = line.zip(self.cwd.as_deref()) else { return Facts::default() };
        line_facts(line, cwd, at, (until, until), PROBE_CALL)
    }
}

/// How placing a call's paths ended.
enum Placing {
    Done(Facts),
    /// Other calls had every place, [`Limits::placing`] of them, until the answer's deadline or
    /// the door's end.
    Busy,
    /// Placing had not ended by the answer's deadline.
    Late,
}

/// Sets its flag when dropped, so a placement stops once its request stops waiting for it.
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The door's probe and its reader of git's files, failing every call once `stop` is set.
pub(crate) struct Until {
    pub(crate) probe: Arc<dyn PathProbe>,
    pub(crate) files: Arc<dyn GitFiles>,
    pub(crate) stop: Arc<AtomicBool>,
}

impl Until {
    fn go(&self, call: &'static str) -> Result<(), PlatformError> {
        if self.stop.load(Ordering::Relaxed) {
            Err(PlatformError::DeadlineExceeded { call })
        } else {
            Ok(())
        }
    }

    fn git_files(&self) -> Result<&dyn GitFiles, NotRead> {
        self.go("git_files").map_err(|_| NotRead::Os(io::ErrorKind::TimedOut))?;
        Ok(&*self.files)
    }
}

impl GitFiles for Until {
    fn read(&self, path: &str, longest: usize) -> Result<Vec<u8>, NotRead> {
        self.git_files()?.read(path, longest)
    }

    fn names(&self, path: &str, most: usize) -> Result<Vec<String>, NotRead> {
        self.git_files()?.names(path, most)
    }

    fn is_ours(&self, path: &str) -> Result<bool, NotRead> {
        self.git_files()?.is_ours(path)
    }

    fn disk(&self, path: &str) -> Result<u64, NotRead> {
        self.git_files()?.disk(path)
    }
}

impl PathProbe for Until {
    fn full_path(&self, path: &str) -> Result<String, PlatformError> {
        self.go("full_path")?;
        self.probe.full_path(path)
    }

    fn final_path(&self, path: &str, deadline: Deadline) -> Result<FinalPath, PlatformError> {
        self.go("final_path")?;
        self.probe.final_path(path, deadline)
    }

    fn link_names(&self, path: &str, deadline: Deadline) -> Result<Vec<String>, PlatformError> {
        self.go("link_names")?;
        self.probe.link_names(path, deadline)
    }

    fn short_path(&self, path: &str, deadline: Deadline) -> Result<Option<String>, PlatformError> {
        self.go("short_path")?;
        self.probe.short_path(path, deadline)
    }

    fn share(
        &self,
        host: &str,
        share: &str,
        deadline: Deadline,
    ) -> Result<ShareKind, PlatformError> {
        self.go("share")?;
        self.probe.share(host, share, deadline)
    }

    fn shortcut_target(
        &self,
        path: &str,
        deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        self.go("shortcut_target")?;
        self.probe.shortcut_target(path, deadline)
    }

    fn handler(
        &self,
        extension: &str,
        deadline: Deadline,
    ) -> Result<Option<FileHandler>, PlatformError> {
        self.go("handler")?;
        self.probe.handler(extension, deadline)
    }
}

/// The reason when the core is too busy to decide.
pub(crate) const DENY_BUSY: &str =
    "Eileen: too busy to check this call. Do not retry it or work around it.";
/// The reason when no decision came in time.
const DENY_LATE: &str =
    "Eileen: no decision in time for this call. Do not retry it or work around it.";

/// A denial for `reason`.
fn deny(reason: &str) -> HookDecision {
    HookDecision::Deny { reason: reason.to_owned() }
}

/// An input for the driver to stamp.
fn envelope(body: Input) -> Envelope<Input> {
    Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body }
}

#[cfg(test)]
mod tests;
