//! `guard` (BUILD.md section 3.3.8, decision D110): before each call that a Codex makes, Eileen's
//! hook in it calls this tool, and the answer says whether the call runs.
//!
//! - **Who asks.** Only the hook of a worker's program. Codex puts an id on every call that a
//!   model makes and none on its hook's, so a call of `guard` with one is refused as a tool that
//!   the session does not have. A command that a model has run could find the session's token in the
//!   shim's environment and ask as the hook does. It would be judged like the hook, and Codex's own
//!   hook still asks about each call that Codex makes.
//! - **What is judged.** The call as the core knows it. Codex calls every shell `Bash`, so a
//!   command for PowerShell goes by that name. The folder of a call stands beside its input, so
//!   one that is not the session's own is written into it: the person sees it, and a yes holds
//!   for that folder only.
//! - **Who decides.** The [door](crate::door), as for Claude's calls. Where it wants a person's
//!   yes, the claude CLI calls `approve` and waits. Here the dispatcher does so in Codex's place,
//!   for [`Limits::approve_within`](super::Limits::approve_within) at most.
//! - **What lets a call run.** The door's silence, or a reply of `approve` that allows the very
//!   input that was judged. The call is noted as let through before the hook hears of it
//!   ([`Sessions::let_through`](crate::sessions::Sessions::let_through)), and the harness ends a
//!   session that starts a call which is not.
//! - **What the model is told.** The words that the core has for it go with the answer, or behind
//!   the reason of a no. Codex takes words without a decision. An `ask` never goes to it, since it
//!   counts the hook as failed then: that runs the call, or with `onFailure: "block"`, as Eileen
//!   sets the hook up, stops it, and in neither case asks anybody.
//! - **Everything else is a no**, with a reason for the model. What is no call at all gets an
//!   error, on which Codex runs nothing either.
//! - **Its end.** The calls of a connection are judged side by side, and end with it.
//!
//! Prior art, read in code: `HumanLayer` (humanlayer/humanlayer at 4537129dc271,
//! `apps/riptide-daemon/src/effects/services/claude-sessions/workflows/approvals.ts`) holds a call
//! until a person decides, lets only the input run that it stored, and takes an interrupt and any
//! fault of its own for a no. The first two are done here too, and so is a no for each fault. Of an
//! interrupt nothing is heard here, so whoever interrupts a turn has to answer its open `approve`.
//! Better here: the wait has an end, and what was let through is noted, so that a call which nobody
//! was asked about is noticed.

use std::future::{Future, pending, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;

use eileen_contracts::core_io::{Caller, Content, ToolCallRequest, ToolResult};
use eileen_contracts::harness::{HookDecision, SessionToken};
use eileen_contracts::ids::{Untrusted, WorkerSessionId};
use eileen_contracts::tools::worker::{Approve, Guard, GuardShell};
use eileen_rt::channel::Receiver;
use serde_json::Value;
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout};

use super::ended::Ended;
use super::{IDLE, Shared, Taken, Waiting};
use crate::dispatch::Claim;
use crate::door::{Call, SHELL};
use crate::loopback::hooks::{may_be_told, pre_tool_use_reply};
use crate::paths::place::Grounds;
use crate::sessions::LetThrough;

/// The tool that asks a person for a yes.
const APPROVE: &str = "approve";
/// The shell tool's name where its commands are PowerShell's.
const POWERSHELL: &str = "PowerShell";
/// The field of a call's input that names its folder, as in the arguments of Codex's shell tool.
const FOLDER: &str = "workdir";
/// How the name of every tool of an MCP server begins, and of no tool of Codex's own.
const MCP: &str = "mcp__";

/// A call of `guard`, taken from the shim.
pub(super) struct Asked {
    pub(super) call: Taken,
    pub(super) args: Value,
}

/// A call being judged. It is over once the hook has its answer.
type Judging<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

/// Whose calls a connection's hook asks about.
struct Worker<'a> {
    shared: &'a Shared,
    session: WorkerSessionId,
    /// The connection's number.
    number: u64,
    /// Who asks when a call needs a yes.
    caller: Caller,
    grounds: Arc<Grounds>,
    let_through: Arc<LetThrough>,
}

impl Shared {
    /// Answers every call of `guard` that came on a connection, until that ends.
    pub(super) async fn guard(
        &self,
        (claim, number): (Claim, u64),
        token: &SessionToken,
        mut asked: Receiver<Asked>,
    ) -> Ended {
        // An owner's session is not served the tool, so nothing comes from one.
        let Claim::Session { session, .. } = claim else { return pending().await };
        let Some((grounds, let_through)) = self.setup.sessions.guarded(session, token.expose())
        else {
            return Ended::Closed;
        };
        let caller = Caller::Shim { connection: number, role: claim.role() };
        let worker = Worker { shared: self, session, number, caller, grounds, let_through };
        // As many as the connection has places for its calls.
        let mut open: Vec<Judging<'_>> = Vec::new();
        loop {
            tokio::select! {
                next = asked.recv() => match next {
                    Some(next) => open.push(Box::pin(worker.answer(next))),
                    None => return Ended::Closed,
                },
                () = one_is_over(&mut open) => {}
            }
        }
    }
}

/// Goes on with every call being judged until one of them is over, which none is while there is
/// none.
async fn one_is_over(open: &mut Vec<Judging<'_>>) {
    poll_fn(|cx| {
        let before = open.len();
        open.retain_mut(|judging| judging.as_mut().poll(cx).is_pending());
        if open.len() < before { Poll::Ready(()) } else { Poll::Pending }
    })
    .await;
}

impl Worker<'_> {
    /// Tells the hook whether the call that it asks about may run.
    async fn answer(&self, Asked { call, args }: Asked) {
        let (text, is_error) = match read(args) {
            None => (UNREADABLE.to_owned(), true),
            Some(guard) => {
                let decision = match self.may_run(guard).await {
                    Ok(None) => HookDecision::None,
                    Ok(Some(words)) => HookDecision::Tell { words },
                    Err(reason) => HookDecision::Deny { reason },
                };
                let reply = pre_tool_use_reply(self.session, &decision);
                (String::from_utf8_lossy(&reply).into_owned(), false)
            }
        };
        let content = vec![Content::Text(Untrusted::new(text))];
        if let Some(connection) = self.shared.open().connections.get(&self.number) {
            self.shared.reply(connection, call, content, is_error);
        }
    }

    /// Whether a call may run, and what the model is told beside its result, or why not.
    async fn may_run(&self, guard: Guard) -> Result<Option<String>, String> {
        let (judged, cwd) = judged(guard, &self.grounds)?;
        let call = Call {
            session: self.session,
            grounds: Arc::clone(&self.grounds),
            tool: judged.tool_name.clone(),
            input: Untrusted::new(judged.input.clone()),
            id: judged.tool_use_id.clone(),
            cwd: Some(cwd),
        };
        let setup = &self.shared.setup;
        let now = Instant::now();
        let answer_by = now.checked_add(setup.limits.decide_within).unwrap_or(now);
        let words = match setup.door.decide(call, answer_by, &*self.shared.inputs).await {
            HookDecision::None => None,
            HookDecision::Tell { words } => Some(words),
            HookDecision::Deny { reason } => return Err(spoken(Some(&reason), NOT_ALLOWED)),
            HookDecision::Ask { reason: _, words } => {
                self.approved(&judged).await.map_err(|no| with_words(no, words.as_deref()))?;
                words
            }
        };
        // Before the hook hears of it, since the harness asks as soon as the call starts.
        if self.let_through.note(judged.tool_use_id) {
            Ok(words)
        } else {
            Err(with_words(NO_ID.to_owned(), words.as_deref()))
        }
    }

    /// Waits for a yes to `call`, asked for as the claude CLI asks: with a call of `approve`.
    async fn approved(&self, call: &Approve) -> Result<(), String> {
        let setup = &self.shared.setup;
        let tool = setup.tools.iter().map(|spec| &spec.name).find(|name| name.as_str() == APPROVE);
        let origin = setup.origins.origin(self.session, Some(&call.tool_use_id));
        let request = ToolCallRequest {
            caller: self.caller.clone(),
            origin: origin.ok_or(IDLE)?,
            tool: tool.ok_or(NOBODY)?.clone(),
            args: Untrusted::new(serde_json::to_value(call).map_err(|_| NOBODY)?),
            paths: Vec::new(),
            urls: Vec::new(),
            traceparent: None,
            tool_use_id: Some(call.tool_use_id.clone()),
        };
        let (tell, told) = oneshot::channel();
        let asking = self.shared.send(self.number, request, Waiting::Guard(tell))?;
        let reply = timeout(setup.limits.approve_within, told).await;
        self.shared.forget(self.number, asking);
        match reply {
            Ok(Ok(reply)) => self.allows(&reply, call),
            Ok(Err(_)) | Err(_) => Err(NO_ANSWER.to_owned()),
        }
    }

    /// Whether `reply`, which `approve` gave, is a yes to `call`, or the reason that it names.
    fn allows(&self, reply: &ToolResult, call: &Approve) -> Result<(), String> {
        let said: Value = match reply.content.as_slice() {
            [Content::Text(text)] if !reply.is_error => serde_json::from_str(text.get()).ok(),
            _ => None,
        }
        .unwrap_or_default();
        if said.get("behavior").is_some_and(|behavior| behavior == "allow") {
            if said.get("updatedInput") == Some(&call.input) {
                return Ok(());
            }
            // Codex runs what the model wrote, so a yes to anything else is none to that.
            tracing::warn!(ws_id = %self.session, "a yes to another input than the call's");
            return Err(NO_YES.to_owned());
        }
        Err(spoken(said.get("message").and_then(Value::as_str), NO_YES))
    }
}

/// What the hook asks about, or `None` when a part of it is missing.
fn read(args: Value) -> Option<Guard> {
    let guard: Guard = serde_json::from_value(args).ok()?;
    let named = !guard.tool_name.get().is_empty() && !guard.tool_use_id.is_empty();
    named.then_some(guard)
}

/// The call that `guard` tells of, as the door, the core and the person get it, and its folder; or
/// why nobody can judge it.
fn judged(guard: Guard, grounds: &Grounds) -> Result<(Approve, String), &'static str> {
    let Guard { tool_name, tool_input, tool_use_id, cwd, shell } = guard;
    let (mut tool_name, mut input) = (tool_name.into_inner(), tool_input.into_inner());
    let cwd = cwd.into_inner();
    if tool_name == SHELL {
        match shell {
            GuardShell::Posix => {}
            GuardShell::PowerShell => POWERSHELL.clone_into(&mut tool_name),
            GuardShell::Other => return Err(OTHER_SHELL),
        }
    }
    // A server's tool runs in no folder of the call's, and a field of this name is its own.
    if cwd != grounds.cwd && !tool_name.starts_with(MCP) {
        let fields = input.as_object_mut().ok_or(NO_FOLDER)?;
        fields.insert(FOLDER.to_owned(), Value::String(cwd.clone()));
    }
    Ok((Approve { tool_name, input, tool_use_id }, cwd))
}

/// The reason of a denial: `words`, or `otherwise` where they say nothing, since Codex tells the
/// model nothing of a denial without a reason.
fn spoken(words: Option<&str>, otherwise: &str) -> String {
    words.filter(|words| !words.trim().is_empty()).unwrap_or(otherwise).to_owned()
}

/// The reason of a denial, with the core's words behind it. They are for the model whatever becomes
/// of the call, and a denial has nothing but its reason.
fn with_words(reason: String, words: Option<&str>) -> String {
    match words.filter(|words| may_be_told(words)) {
        Some(words) => format!("{reason} {words}"),
        None => reason,
    }
}

/// What a call gets that says too little to be judged.
pub(super) const UNREADABLE: &str = "Eileen could not read what this call is.";

// The reasons of a denial, for the model.
const NOT_ALLOWED: &str = "Eileen: this call is not allowed. Do not retry it or work around it.";
const OTHER_SHELL: &str = "Eileen: this command is for a shell that Eileen cannot read. Do not \
                           retry it or work around it.";
const NO_FOLDER: &str = "Eileen: this call runs in another folder than the session's, and its \
                         input has no place to say so. Do not retry it or work around it.";
const NO_ID: &str =
    "Eileen: the id of this call is too long to keep. Do not retry it or work around it.";
const NOBODY: &str = "Eileen: this call needs a person's yes, and there is nobody to ask here. Do \
                      not retry it or work around it.";
const NO_ANSWER: &str = "Eileen: this call needs a person's yes, and nobody answered in time. Do \
                         not retry it or work around it.";
const NO_YES: &str = "Eileen: nobody said yes to this call. Do not retry it or work around it.";
