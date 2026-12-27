//! What `eileen-shim` does between the claude CLI's stdio and the dispatcher's pipe (BUILD.md
//! section 3.3.9), with no I/O and no clock of its own: the shim tells a [`Bridge`] each line it
//! read, each change of the pipe and the time, and writes the lines it gets back.
//!
//! - **Handshake.** [`handshake`] answers it at once, with or without a pipe, so the CLI never
//!   waits for Eileen to start a session. A session that the user started is also told when to look
//!   for the tools ([`Bridge::instructed`]).
//! - **Tools.** `tools/list` waits for the dispatcher's welcome up to [`Limits::list_within`],
//!   then gets an empty list, and waits for nothing while no Eileen is running
//!   ([`Bridge::absent`]). Whenever a welcome brings other tools than the client was last given,
//!   the client is told that the list changed, so it asks again. The list leaves out [`GUARD`],
//!   which no model may call and the hook of a Codex calls without a look at the list. A tool's
//!   schema is served without the keys only Eileen reads (`served`), since the list is in every
//!   turn.
//! - **Calls.** Each goes to the dispatcher under a number of the bridge's own, and its result
//!   comes back under the client's id. The vendor's id for it goes along: by that the dispatcher
//!   tells a model's call of [`GUARD`] from the hook's, which has none. With no pipe, or while
//!   [`Limits::sent`] others are unanswered, a call waits up to [`Limits::call_within`], then
//!   gets an error result. Once sent it has the time its tool declares and [`Limits::grace`]
//!   more, then gets one too.
//! - **A lost pipe.** Every call already sent gets an error result at once, saying that it may
//!   have run. It is never sent again: a call can have an effect, and only the caller can look.
//! - **Cancelled calls** get no reply. The dispatcher has no line for it, so one already sent
//!   still runs, and keeps its place until it ends.

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroUsize;
use std::time::Duration;

use eileen_contracts::core_io::Content;
use eileen_contracts::ids::{MonoTime, ToolName, Untrusted};
use eileen_contracts::tools::{CallLine, CallMeta, GUARD, ResultLine, ShimLine, ToolSpec, Welcome};
use serde_json::{Map, Value, json};

use crate::handshake::{self, INVALID_PARAMS, failure, success};

/// How many requests a [`Bridge`] holds and sends, and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How long `tools/list` waits for the first welcome, well inside the CLI's own wait for a
    /// server to start (`MCP_TIMEOUT`, 30 s).
    pub list_within: Duration,
    /// How long a call waits to be sent.
    pub call_within: Duration,
    /// How long a sent call may go unanswered past the time its tool declares. Nothing else
    /// ends a call that runs longer, and what it then brings back is dropped, so a tool declares
    /// the longest it may take, a wait for the user included.
    pub grace: Duration,
    /// The most calls sent and unanswered at once: what the dispatcher takes from one
    /// connection before it answers that it is busy.
    pub sent: NonZeroUsize,
    /// The most requests held at once; one more is answered as if its time had passed.
    pub held: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            list_within: Duration::from_secs(10),
            call_within: Duration::from_secs(10),
            grace: Duration::from_secs(30),
            sent: const { NonZeroUsize::new(32).expect("32 is not zero") },
            held: 64,
        }
    }
}

/// A line for the shim to write.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// To the client, on stdout, without its newline.
    Client(String),
    /// To the dispatcher, on the pipe.
    Dispatcher(ShimLine),
}

/// A request waiting for a pipe, or for a call before it to be answered.
struct Held {
    id: Value,
    ask: Ask,
    until: MonoTime,
}

enum Ask {
    List,
    Call(Call),
}

/// A tool call, still without its number.
struct Call {
    tool: ToolName,
    args: Value,
    meta: CallMeta,
}

/// A call the dispatcher has not answered.
struct Sent {
    /// The client's id for it, `None` once the client wants no reply.
    id: Option<Value>,
    until: MonoTime,
}

/// The dispatcher's end, as the shim last told of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Far {
    /// The dispatcher welcomed the pipe now open.
    Up,
    /// There is no pipe, which says nothing of why.
    #[default]
    Down,
    /// There is no pipe because no Eileen is running.
    Absent,
}

/// The shim's state between its two ends.
#[derive(Default)]
pub struct Bridge {
    limits: Limits,
    /// What the client is told of the server.
    instructions: Option<&'static str>,
    /// The tools of the last welcome, `None` before the first.
    tools: Option<Vec<ToolSpec>>,
    /// The tools the client was last given, `None` before it asked.
    given: Option<Vec<ToolSpec>>,
    far: Far,
    held: VecDeque<Held>,
    /// The calls the dispatcher has not answered, by the bridge's number.
    sent: BTreeMap<u64, Sent>,
    /// The number of the last call sent. It goes on from one pipe to the next, so no result
    /// can be taken for another call's.
    last: u64,
}

/// Shows counts, never a tool's arguments.
impl std::fmt::Debug for Bridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bridge")
            .field("far", &self.far)
            .field("tools", &self.tools.as_ref().map(Vec::len))
            .field("held", &self.held.len())
            .field("sent", &self.sent.len())
            .finish_non_exhaustive()
    }
}

impl Bridge {
    /// A bridge with no pipe yet.
    #[must_use]
    pub const fn new(limits: Limits) -> Self {
        Self {
            limits,
            instructions: None,
            tools: None,
            given: None,
            far: Far::Down,
            held: VecDeque::new(),
            sent: BTreeMap::new(),
            last: 0,
        }
    }

    /// The same, which tells the client `text` of the server as it starts.
    #[must_use]
    pub const fn instructed(mut self, text: &'static str) -> Self {
        self.instructions = Some(text);
        self
    }

    /// The client wrote `line`, which is not blank.
    pub fn client(&mut self, now: MonoTime, line: &str, out: &mut Vec<Out>) {
        let message = match handshake::read(line) {
            Ok(message) => message,
            Err(reply) => return out.push(Out::Client(reply)),
        };
        let method = message.get("method").and_then(Value::as_str);
        match (method, message.get("id")) {
            (Some("tools/list"), Some(id)) => self.ask(now, id.clone(), Ask::List, out),
            (Some("tools/call"), Some(id)) => match call(&message) {
                Some(call) => self.ask(now, id.clone(), Ask::Call(call), out),
                None => out.push(Out::Client(failure(id, INVALID_PARAMS, "unknown tool"))),
            },
            (Some("notifications/cancelled"), None) => {
                if let Some(id) = message.pointer("/params/requestId") {
                    self.held.retain(|held| held.id != *id);
                    for sent in self.sent.values_mut().filter(|sent| sent.id.as_ref() == Some(id)) {
                        sent.id = None;
                    }
                }
            }
            _ => out.extend(handshake::answer(&message, self.instructions).map(Out::Client)),
        }
    }

    /// The dispatcher welcomed the pipe: what is held goes out, in the order it came.
    pub fn welcomed(&mut self, now: MonoTime, welcome: Welcome, out: &mut Vec<Out>) {
        self.far = Far::Up;
        self.tools = Some(welcome.tools);
        self.release(now, out);
        if self.given.is_some() && self.given != self.tools {
            let changed = json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" });
            out.push(Out::Client(changed.to_string()));
        }
    }

    /// The dispatcher answered a call, or the shim does in its place, when the call has no line
    /// short enough to send. A number nobody waits for is a call's whose time had passed.
    pub fn answered(&mut self, now: MonoTime, result: ResultLine, out: &mut Vec<Out>) {
        let ResultLine { id, content, is_error } = result;
        if let Some(Sent { id: Some(id), .. }) = self.sent.remove(&id) {
            out.push(Out::Client(called(&id, &content, is_error)));
        }
        self.release(now, out);
    }

    /// The pipe is gone, or none could be opened. Every line for the dispatcher that is not
    /// written yet, in `out` or queued by the shim, has to be dropped: its call is answered as
    /// one that may have run, so on the next pipe it could run twice.
    pub fn lost(&mut self, out: &mut Vec<Out>) {
        self.far = Far::Down;
        out.retain(|out| matches!(out, Out::Client(_)));
        for sent in std::mem::take(&mut self.sent).into_values() {
            out.extend(sent.id.map(|id| Out::Client(failed(&id, LOST))));
        }
    }

    /// The pipe is gone or could not be opened, as in [`Bridge::lost`], and the shim can tell
    /// that no Eileen is running. Until it says otherwise a list waits for nothing, so a session
    /// is not held up by an Eileen that is off. A call still waits its time, since one may be
    /// starting again, and is then told plainly.
    pub fn absent(&mut self, now: MonoTime, out: &mut Vec<Out>) {
        self.lost(out);
        self.far = Far::Absent;
        self.release(now, out);
    }

    /// When [`Bridge::expire`] next has something to do.
    #[must_use]
    pub fn deadline(&self) -> Option<MonoTime> {
        let held = self.held.iter().map(|held| held.until);
        held.chain(self.sent.values().map(|sent| sent.until)).min()
    }

    /// Answers every request whose time has passed, then sends what that made room for.
    pub fn expire(&mut self, now: MonoTime, out: &mut Vec<Out>) {
        self.release(now, out);
    }

    /// Answers what has waited its time, then passes on what was held while there is a pipe with
    /// room, in the order it came.
    fn release(&mut self, now: MonoTime, out: &mut Vec<Out>) {
        let late = self.sent.extract_if(.., |_, sent| sent.until <= now);
        out.extend(late.filter_map(|(_, sent)| sent.id.map(|id| Out::Client(failed(&id, LATE)))));
        for held in std::mem::take(&mut self.held) {
            if held.until <= now {
                self.give_up(&held.id, &held.ask, out);
            } else if self.passes(&held.ask) {
                self.pass(now, held.id, held.ask, out);
            } else {
                self.held.push_back(held);
            }
        }
    }

    /// Whether `ask` can be passed on now. `tools/list` needs no pipe once a welcome has named
    /// the tools, nor while there is no Eileen to name them.
    fn passes(&self, ask: &Ask) -> bool {
        match ask {
            Ask::List => self.tools.is_some() || self.far == Far::Absent,
            Ask::Call(_) => self.far == Far::Up && self.sent.len() < self.limits.sent.get(),
        }
    }

    /// Passes a request on, or holds it until it can be.
    fn ask(&mut self, now: MonoTime, id: Value, ask: Ask, out: &mut Vec<Out>) {
        // No call is held while one can pass: whatever makes room releases those held first.
        if self.passes(&ask) {
            return self.pass(now, id, ask, out);
        }
        if self.held.len() >= self.limits.held {
            return self.give_up(&id, &ask, out);
        }
        let within = match ask {
            Ask::List => self.limits.list_within,
            Ask::Call(_) => self.limits.call_within,
        };
        self.held.push_back(Held { id, ask, until: after(now, within) });
    }

    fn pass(&mut self, now: MonoTime, id: Value, ask: Ask, out: &mut Vec<Out>) {
        match ask {
            Ask::List => self.list(&id, out),
            Ask::Call(Call { tool, args, meta }) => {
                self.last = self.last.wrapping_add(1);
                let declared = self.tools.iter().flatten().find(|spec| spec.name == tool);
                let takes = declared.map_or(0, |spec| u64::from(spec.timeout_ms));
                let within = self.limits.grace.saturating_add(Duration::from_millis(takes));
                self.sent.insert(self.last, Sent { id: Some(id), until: after(now, within) });
                let args = Untrusted::new(args);
                let call = CallLine { id: self.last, tool, args, meta };
                out.push(Out::Dispatcher(ShimLine::Call(call)));
            }
        }
    }

    fn give_up(&mut self, id: &Value, ask: &Ask, out: &mut Vec<Out>) {
        match (ask, self.far) {
            (Ask::List, _) => self.list(id, out),
            (Ask::Call(_), Far::Absent) => out.push(Out::Client(failed(id, NOT_RUNNING))),
            (Ask::Call(_), Far::Up | Far::Down) => out.push(Out::Client(failed(id, NOT_MADE))),
        }
    }

    /// Gives the client the tools known now, none before the first welcome.
    fn list(&mut self, id: &Value, out: &mut Vec<Out>) {
        let given = self.tools.clone().unwrap_or_default();
        let listed = given.iter().filter(|tool| tool.name.as_str() != GUARD);
        let tools: Vec<Value> = listed.map(shown).collect();
        self.given = Some(given);
        out.push(Out::Client(success(id, &json!({ "tools": tools }))));
    }
}

/// The moment `within` after `now`.
fn after(now: MonoTime, within: Duration) -> MonoTime {
    MonoTime(now.0.saturating_add(u64::try_from(within.as_nanos()).unwrap_or(u64::MAX)))
}

/// The call a `tools/call` request makes, or `None` when it names no tool there could be.
fn call(message: &Value) -> Option<Call> {
    let params = message.get("params")?;
    let tool = ToolName::new(params.get("name")?.as_str()?).ok()?;
    let args = params.get("arguments").cloned().unwrap_or_else(|| Value::Object(Map::new()));
    let traceparent =
        params.pointer("/_meta/traceparent").and_then(Value::as_str).map(str::to_owned);
    // The vendor's own id for the call, the claude CLI's or Codex's, which the dispatcher compares
    // with those the harness read. An overlong one, which no vendor sends, is cut: it then fits no
    // other, and the call still counts as one that has an id.
    let tool_use_id = ["/_meta/claudecode~1toolUseId", "/_meta/callId"]
        .into_iter()
        .find_map(|at| params.pointer(at)?.as_str())
        .map(|id| id.get(..id.floor_char_boundary(MAX_TOOL_USE_ID)).unwrap_or_default().to_owned());
    Some(Call { tool, args, meta: CallMeta { traceparent, tool_use_id } })
}

/// A tool as MCP shows it.
fn shown(tool: &ToolSpec) -> Value {
    json!({
        "name": tool.name.as_str(),
        "description": tool.description,
        "inputSchema": served(&tool.input_schema),
        "annotations": {
            "readOnlyHint": !tool.ops.is_empty() && tool.ops.iter().all(|op| op.read_only),
        },
    })
}

/// The copy of a contract schema a model is given, without what only Eileen reads, since every
/// byte of it is in every turn of the session (section 2.6). The contract schema, its hash and
/// the dispatcher's checks are unchanged: they read their own copy, never this one.
///
/// - `$schema`: MCP takes a schema without one as 2020-12, the dialect schemars writes.
/// - `title`: the argument struct's Rust name, which tells the model nothing.
/// - The top level's `description`: the argument struct's doc, written for Eileen's developers
///   about the whole tool (its tier, its section). The tool's own `description`, which
///   [`crate::catalogue::specs`] requires, says it to the model. rmcp drops both the same way.
///   A limit the model must keep (`session_ask`'s 200 characters, say) therefore belongs in the
///   tool's description, not only in the struct's doc.
/// - `x-eileen-*` at any depth: marks for the dispatcher, the privacy walk and the share
///   serializer, which read them from the contracts.
///
/// Everything else stays, `$defs` and every `$ref` into them included.
fn served(schema: &Value) -> Value {
    let mut schema = schema.clone();
    if let Value::Object(top) = &mut schema {
        for key in ["$schema", "title", "description"] {
            top.remove(key);
        }
    }
    unmark(&mut schema);
    schema
}

/// Drops the `x-eileen-*` keywords from a schema and every schema in it.
fn unmark(schema: &mut Value) {
    match schema {
        Value::Object(fields) => {
            fields.retain(|key, _| !key.starts_with("x-eileen-"));
            for (key, value) in fields {
                match key.as_str() {
                    // Values, not schemas: a default or a constant keeps every key it has.
                    "const" | "default" | "enum" | "examples" => {}
                    // Maps from a name to a schema: every name stays, whatever it is.
                    "$defs" | "definitions" | "properties" | "patternProperties"
                    | "dependentSchemas" => {
                        if let Value::Object(named) = value {
                            named.values_mut().for_each(unmark);
                        }
                    }
                    _ => unmark(value),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(unmark),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// A call's result as MCP has it.
fn called(id: &Value, content: &[Content], is_error: bool) -> String {
    let content: Vec<Value> = content
        .iter()
        .map(|block| match block {
            Content::Text(text) => json!({ "type": "text", "text": text }),
            Content::Image { mime, base64 } => {
                json!({ "type": "image", "data": base64, "mimeType": mime })
            }
        })
        .collect();
    success(id, &json!({ "content": content, "isError": is_error }))
}

/// The result of a call the bridge answers itself, in words for the model.
fn failed(id: &Value, why: &str) -> String {
    called(id, &[Content::Text(Untrusted::new(why.to_owned()))], true)
}

/// The longest tool use id passed on. The vendor's are about 30 bytes.
const MAX_TOOL_USE_ID: usize = 128;

const NOT_MADE: &str = "Eileen is not running, or is busy with other calls, so this call was not \
                        made.";
const NOT_RUNNING: &str = "Eileen is not running, so this call was not made.";
const LOST: &str = "The connection to Eileen was lost during this call. It may have run or not: \
                    check its effect before you make it again.";
const LATE: &str = "Eileen did not answer this call in time. It may still run or have run: check \
                    its effect before you make it again.";

#[cfg(test)]
mod tests;
