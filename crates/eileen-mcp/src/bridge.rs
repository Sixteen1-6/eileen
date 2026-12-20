//! What `eileen-shim` does between the claude CLI's stdio and the dispatcher's pipe (BUILD.md
//! section 3.3.9), with no I/O and no clock of its own: the shim tells a [`Bridge`] each line it
//! read, each change of the pipe and the time, and writes the lines it gets back.
//!
//! - **Handshake.** [`handshake`] answers it at once, with or without a pipe, so the CLI never
//!   waits for Eileen to start a session.
//! - **Tools.** `tools/list` waits for the dispatcher's welcome up to [`Limits::list_within`],
//!   then gets an empty list. Whenever a welcome brings other tools than the client was last
//!   given, the client is told that the list changed, so it asks again.
//! - **Calls.** Each goes to the dispatcher under a number of the bridge's own, and its result
//!   comes back under the client's id. With no pipe it waits up to [`Limits::call_within`] for
//!   one, then gets an error result.
//! - **A lost pipe.** Every call already sent gets an error result at once, saying that it may
//!   have run. It is never sent again: a call can have an effect, and only the caller can look.
//! - **Cancelled calls** are forgotten, so the client gets nothing more for them. The dispatcher
//!   has no line for it, so a call already sent still runs.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use eileen_contracts::core_io::Content;
use eileen_contracts::ids::{MonoTime, ToolName, Untrusted};
use eileen_contracts::tools::{CallLine, CallMeta, ResultLine, ShimLine, ToolSpec, Welcome};
use serde_json::{Map, Value, json};

use crate::handshake::{self, INVALID_PARAMS, failure, success};

/// How long and how many requests a [`Bridge`] holds while it has no pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How long `tools/list` waits for the first welcome, well inside the CLI's own wait for a
    /// server to start (`MCP_TIMEOUT`, 30 s).
    pub list_within: Duration,
    /// How long a call waits for a pipe.
    pub call_within: Duration,
    /// The most requests held at once; one more is answered as if its time had passed.
    pub held: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            list_within: Duration::from_secs(10),
            call_within: Duration::from_secs(10),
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

/// A request waiting for a pipe.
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

/// The shim's state between its two ends.
#[derive(Default)]
pub struct Bridge {
    limits: Limits,
    /// The tools of the last welcome, `None` before the first.
    tools: Option<Vec<ToolSpec>>,
    /// The tools the client was last given, `None` before it asked.
    given: Option<Vec<ToolSpec>>,
    /// Whether the dispatcher has welcomed the pipe now open.
    up: bool,
    held: VecDeque<Held>,
    /// The calls the dispatcher has not answered, each with the client's id for it.
    sent: BTreeMap<u64, Value>,
    /// The number of the last call sent. It goes on from one pipe to the next, so no result
    /// can be taken for another call's.
    last: u64,
}

/// Shows counts, never a tool's arguments.
impl std::fmt::Debug for Bridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bridge")
            .field("up", &self.up)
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
            tools: None,
            given: None,
            up: false,
            held: VecDeque::new(),
            sent: BTreeMap::new(),
            last: 0,
        }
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
                    self.sent.retain(|_, of| of != id);
                }
            }
            _ => out.extend(handshake::answer(&message).map(Out::Client)),
        }
    }

    /// The dispatcher welcomed the pipe: everything held goes out, in the order it came.
    pub fn welcomed(&mut self, welcome: Welcome, out: &mut Vec<Out>) {
        self.up = true;
        self.tools = Some(welcome.tools);
        for Held { id, ask, .. } in std::mem::take(&mut self.held) {
            self.pass(id, ask, out);
        }
        if self.given.is_some() && self.given != self.tools {
            let changed = json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" });
            out.push(Out::Client(changed.to_string()));
        }
    }

    /// The dispatcher answered a call. A number nobody waits for is a cancelled call's.
    pub fn answered(&mut self, result: ResultLine, out: &mut Vec<Out>) {
        let ResultLine { id, content, is_error } = result;
        if let Some(id) = self.sent.remove(&id) {
            out.push(Out::Client(called(&id, &content, is_error)));
        }
    }

    /// The pipe is gone, or none could be opened.
    pub fn lost(&mut self, out: &mut Vec<Out>) {
        self.up = false;
        for id in std::mem::take(&mut self.sent).into_values() {
            out.push(Out::Client(failed(&id, MAY_HAVE_RUN)));
        }
    }

    /// When [`Bridge::expire`] next has something to do.
    #[must_use]
    pub fn deadline(&self) -> Option<MonoTime> {
        self.held.iter().map(|held| held.until).min()
    }

    /// Answers every request that has waited its time for a pipe.
    pub fn expire(&mut self, now: MonoTime, out: &mut Vec<Out>) {
        for held in std::mem::take(&mut self.held) {
            if held.until > now {
                self.held.push_back(held);
            } else {
                self.give_up(&held.id, &held.ask, out);
            }
        }
    }

    /// Passes a request on, or holds it until there is a pipe. `tools/list` needs none once a
    /// welcome has named the tools.
    fn ask(&mut self, now: MonoTime, id: Value, ask: Ask, out: &mut Vec<Out>) {
        let within = match ask {
            Ask::List if self.tools.is_some() => return self.pass(id, ask, out),
            Ask::List => self.limits.list_within,
            Ask::Call(_) if self.up => return self.pass(id, ask, out),
            Ask::Call(_) => self.limits.call_within,
        };
        if self.held.len() >= self.limits.held {
            return self.give_up(&id, &ask, out);
        }
        let within = u64::try_from(within.as_nanos()).unwrap_or(u64::MAX);
        self.held.push_back(Held { id, ask, until: MonoTime(now.0.saturating_add(within)) });
    }

    fn pass(&mut self, id: Value, ask: Ask, out: &mut Vec<Out>) {
        match ask {
            Ask::List => self.list(&id, out),
            Ask::Call(Call { tool, args, meta }) => {
                self.last = self.last.wrapping_add(1);
                self.sent.insert(self.last, id);
                let args = Untrusted::new(args);
                let call = CallLine { id: self.last, tool, args, meta };
                out.push(Out::Dispatcher(ShimLine::Call(call)));
            }
        }
    }

    fn give_up(&mut self, id: &Value, ask: &Ask, out: &mut Vec<Out>) {
        match ask {
            Ask::List => self.list(id, out),
            Ask::Call(_) => out.push(Out::Client(failed(id, NOT_REACHED))),
        }
    }

    /// Gives the client the tools known now, none before the first welcome.
    fn list(&mut self, id: &Value, out: &mut Vec<Out>) {
        let given = self.tools.clone().unwrap_or_default();
        let tools: Vec<Value> = given.iter().map(shown).collect();
        self.given = Some(given);
        out.push(Out::Client(success(id, &json!({ "tools": tools }))));
    }
}

/// The call a `tools/call` request makes, or `None` when it names no tool there could be.
fn call(message: &Value) -> Option<Call> {
    let params = message.get("params")?;
    let tool = ToolName::new(params.get("name")?.as_str()?).ok()?;
    let args = params.get("arguments").cloned().unwrap_or_else(|| Value::Object(Map::new()));
    let traceparent = params.pointer("/_meta/traceparent").and_then(Value::as_str);
    Some(Call { tool, args, meta: CallMeta { traceparent: traceparent.map(str::to_owned) } })
}

/// A tool as MCP shows it.
fn shown(tool: &ToolSpec) -> Value {
    json!({
        "name": tool.name.as_str(),
        "description": tool.description,
        "inputSchema": tool.input_schema,
        "annotations": {
            "readOnlyHint": !tool.ops.is_empty() && tool.ops.iter().all(|op| op.read_only),
        },
    })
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

const NOT_REACHED: &str = "Eileen is not running or not answering, so this call was not made.";
const MAY_HAVE_RUN: &str = "The connection to Eileen was lost during this call. It may have run \
                            or not: check its effect before you make it again.";

#[cfg(test)]
mod tests;
