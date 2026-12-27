//! Asking an installed MCP server for its tools (BUILD.md section 2.5, "Accepting an MCP server"),
//! and what `cache\mcp-tools.json` holds of the answer.
//!
//! A worker's session starts the server itself, so Eileen hears its tool names only here, right
//! after the install. A skill may then name such a tool without the user's approval, and a server
//! that gives a session no tools is not installed. So what counts is what a session would get, and
//! `Talk` asks and listens as the claude CLI does. It neither starts nor reads anything itself: it
//! gives the first line to write, is told what the server writes to stdout, and gives what to
//! write back.
//!
//! A server can tell one client more than another. The reference server "everything" has 20 tools
//! in the older protocols and 23 in the newest, and 16 for a client that can neither name folders
//! nor ask the user. So it is asked:
//!
//! - In both ways (`Way`), and what it names in either counts. A session asks in the newest
//!   protocol, and goes on in the older ones when that is refused or takes longer than about 3 s.
//!   So which list it gets can depend on how fast the server starts that time.
//! - With what the claude CLI says that it can do: name the folders to work in, and ask the user
//!   something. The reference server for files ends if a client cannot name any. Here there is
//!   neither a folder nor a user, and a server that asks hears that.
//! - By the ids that the claude CLI gives its requests. The first number is 0, and a server that
//!   takes 0 for no id never answers a session.
//!
//! And a session puts up with some mistakes, but not with others:
//!
//! - A line that is no message is skipped, since some servers log to stdout. An answer that breaks
//!   MCP's rules counts as a refusal.
//! - A tool without a name, or without a schema for what it takes, is left out. The others stay.
//! - A list that breaks off, on whichever page, counts for nothing.

mod message;

use std::collections::{BTreeMap, BTreeSet};
use std::mem;

use eileen_contracts::config::McpServerConfig;
use eileen_contracts::tools::apps::{McpToolName, McpToolsCache};
use serde_json::{Map, Value, json};

/// The protocol of `Way::Newest`.
const NEWEST: &str = "2026-07-28";
/// Those of `Way::Older`. The first is asked for, and the claude CLI takes no others.
const OLDER: [&str; 5] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05", "2024-10-07"];
/// The most that is read of a server in one talk, and answered to it. The longest list of those
/// that this was tried with has 80 KB.
pub(crate) const MAX_BYTES: usize = 8 * 1024 * 1024;
/// The most names that are kept of one talk, and the most items that are read of a list. The SDK
/// for Go lists 1,000 tools on a page.
pub(crate) const MAX_NAMES: usize = 1_000;
/// The most pages of a list that are read. The server decides how many there are, and could go on
/// for ever. The claude CLI stops here too.
pub(crate) const MAX_PAGES: usize = 20;

/// How a server is talked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// In the older protocols: the two say who they are once, at the beginning.
    Older,
    /// In the newest one: each request says who asks, and in which protocol.
    Newest,
}

/// A talk with a server, up to the last of its tools.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Talk {
    way: Way,
    /// The start of a line that has not ended yet.
    line: Vec<u8>,
    /// How much more is read of the server, and answered to it.
    room: usize,
    /// The id of the last request.
    asked: Value,
    /// The id of the next one.
    next: u32,
    /// Whether the server answered the first request, which is to begin.
    begun: bool,
    /// The cursors that were sent, the last of them with the last request.
    cursors: Vec<String>,
    /// The names on the pages so far. `None` while no tool was on them.
    names: Option<BTreeSet<McpToolName>>,
    /// Whether there is nothing more to ask.
    over: bool,
    /// What is told of it: the names, once the server gave the last page.
    told: Option<BTreeSet<McpToolName>>,
}

impl Talk {
    /// Begins a talk. Gives the first line to write too.
    pub(crate) fn begin(way: Way) -> (Self, String) {
        let (id, method, params) = match way {
            Way::Older => {
                let [version, ..] = OLDER;
                let (client, can) = (client(), abilities());
                let params = json!({ "protocolVersion": version, "capabilities": can, "clientInfo": client });
                (json!(0), "initialize", params)
            }
            Way::Newest => {
                let params = json!({ "_meta": envelope() });
                (json!("server-discover-probe-1"), "server/discover", params)
            }
        };
        let first = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let talk = Self {
            way,
            line: Vec::new(),
            room: MAX_BYTES,
            next: u32::from(id.is_number()),
            asked: id,
            begun: false,
            cursors: Vec::new(),
            names: None,
            over: false,
            told: None,
        };
        (talk, line(&first))
    }

    /// How this server is talked to.
    pub(crate) const fn way(&self) -> Way {
        self.way
    }

    /// The server wrote this next, which can end in the middle of a line. Gives what to write back,
    /// which can be nothing, or `None` when there is no more to hear.
    pub(crate) fn hear(&mut self, bytes: &[u8]) -> Option<String> {
        let bytes = bytes.get(..self.room).unwrap_or(bytes);
        self.room = self.room.saturating_sub(bytes.len());
        let mut back = String::new();
        for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
            if self.over {
                break;
            }
            self.line.extend_from_slice(piece);
            if piece.ends_with(b"\n") {
                let line = mem::take(&mut self.line);
                back.push_str(&self.read(&line));
            }
        }
        (!self.over && self.room > 0).then_some(back)
    }

    /// Ends the talk, whether or not there was more to hear. Gives the names of the server's tools
    /// if it listed all of them and there are any. Those that MCP does not allow are not among
    /// them, so a server with no others gives an empty set.
    pub(crate) fn end(self) -> Option<BTreeSet<McpToolName>> {
        self.told
    }

    /// Reads a line. Gives what to write back.
    fn read(&mut self, line: &[u8]) -> String {
        let Some(mut message) = message::read(line) else { return String::new() };
        let version = message.remove("jsonrpc");
        let id = message.remove("id").filter(|id| id.is_number() || id.is_string());
        let Some(id) = id.filter(|_| version.is_some_and(|version| version == "2.0")) else {
            return String::new();
        };
        if let Some(method) = message.get("method") {
            let reply = method.as_str().map(|method| reply(method, &id)).unwrap_or_default();
            self.room = self.room.saturating_sub(reply.len());
            return reply;
        }
        if !same(&id, &self.asked) {
            return String::new();
        }
        // One that breaks MCP's rules counts as none: there will be no better one.
        let result = message.remove("result").filter(|_| message.is_empty());
        let next = result
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|result| if self.begun { self.page(result) } else { self.meet(result) });
        self.over = next.is_none();
        next.unwrap_or_default()
    }

    /// The server answered the first request. Gives what to write next, if anything.
    fn meet(&mut self, answer: &Map<String, Value>) -> Option<String> {
        self.begun = match self.way {
            Way::Older => {
                let (version, who) = (answer.get("protocolVersion")?, answer.get("serverInfo")?);
                let named = |key| who.get(key).is_some_and(Value::is_string);
                OLDER.iter().any(|known| version == known) && named("name") && named("version")
            }
            Way::Newest => {
                answer.get("supportedVersions")?.as_array()?.iter().any(|known| known == NEWEST)
            }
        };
        let can = answer.get("capabilities").filter(|_| self.begun)?;
        // A server that has tools says so.
        can.get("tools")?.as_object()?;
        let list = self.ask(None);
        Some(match self.way {
            Way::Older => {
                line(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })) + &list
            }
            Way::Newest => list,
        })
    }

    /// The server answered with this page of its tools. Gives what to write next, if anything.
    fn page(&mut self, page: &Map<String, Value>) -> Option<String> {
        for tool in page.get("tools")?.as_array()? {
            let takes = tool.pointer("/inputSchema/type").is_some_and(|takes| takes == "object");
            let Some(name) = tool.get("name").and_then(Value::as_str).filter(|_| takes) else {
                continue;
            };
            let names = self.names.get_or_insert_default();
            if names.len() < MAX_NAMES
                && let Ok(name) = McpToolName::new(name)
            {
                names.insert(name);
            }
        }
        let next = match page.get("nextCursor") {
            None | Some(Value::Null) => "",
            Some(next) => next.as_str()?,
        };
        let full = self.names.as_ref().is_some_and(|names| names.len() >= MAX_NAMES);
        // Some servers give a cursor on the last page too, which leads back.
        let more = !next.is_empty() && self.cursors.iter().all(|sent| sent != next);
        if more && !full && self.cursors.len() + 1 < MAX_PAGES {
            return Some(self.ask(Some(next)));
        }
        self.told = self.names.take();
        None
    }

    /// Asks for the tools from this cursor on.
    fn ask(&mut self, cursor: Option<&str>) -> String {
        self.asked = json!(self.next);
        self.next = self.next.saturating_add(1);
        let mut params = Map::new();
        if let Some(cursor) = cursor {
            self.cursors.push(cursor.to_owned());
            params.insert("cursor".to_owned(), json!(cursor));
        }
        if self.way == Way::Newest {
            params.insert("_meta".to_owned(), envelope());
        }
        let mut request = json!({ "jsonrpc": "2.0", "id": self.asked, "method": "tools/list" });
        if let Some(request) = request.as_object_mut().filter(|_| !params.is_empty()) {
            request.insert("params".to_owned(), Value::Object(params));
        }
        line(&request)
    }
}

/// Whether an answer with this id is to the request with that one. Some servers give a number back
/// as a text, or as `1.0`.
fn same(id: &Value, asked: &Value) -> bool {
    let number = |id: &Value| id.as_f64().or_else(|| id.as_str()?.parse().ok());
    let both = asked.as_f64().and_then(|asked| Some(number(id)? - asked));
    id == asked || both == Some(0.0)
}

/// Who asks.
fn client() -> Value {
    json!({ "name": "eileen", "version": env!("CARGO_PKG_VERSION") })
}

/// What a session's client says that it can do.
fn abilities() -> Value {
    json!({ "roots": { "listChanged": true }, "elicitation": { "form": {}, "url": {} } })
}

/// What each request of the newest protocol says besides its own.
fn envelope() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": NEWEST,
        "io.modelcontextprotocol/clientInfo": client(),
        "io.modelcontextprotocol/clientCapabilities": abilities(),
    })
}

/// The answer to what a server asks for.
fn reply(method: &str, id: &Value) -> String {
    let result = match method {
        "ping" => json!({}),
        "roots/list" => json!({ "roots": [] }),
        "elicitation/create" => json!({ "action": "cancel" }),
        _ => {
            let error = json!({ "code": -32601, "message": "Method not found" });
            return line(&json!({ "jsonrpc": "2.0", "id": id, "error": error }));
        }
    };
    line(&json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// A message as a line.
fn line(message: &Value) -> String {
    format!("{message}\n")
}

/// Puts the names of the tools that `app`'s `server` listed into what `cache\mcp-tools.json` holds.
///
/// The file is written before the setting that names the server, and is replaced as a whole or not
/// at all. So it has the names of every server that a setting names, whatever is broken off, unless
/// the file itself is lost ([`tidy`]).
pub fn record(
    cache: &mut McpToolsCache,
    app: &str,
    server: &McpServerConfig,
    tools: BTreeSet<McpToolName>,
) {
    cache.servers.entry(app.to_owned()).or_default().insert(server.registry_id.clone(), tools);
}

/// Drops the names of every server that none of the `settings` names: one that another took the
/// place of, or whose install was broken off. Gives the apps whose server the file does not know,
/// because it was deleted or cannot be read, which counts as an empty one: [`super::run::ask`]
/// asks those servers again.
///
/// As with the folders of such installs, that is for when Eileen starts, before the first install,
/// and only if the settings could be read.
pub fn tidy(
    cache: &mut McpToolsCache,
    settings: &BTreeMap<String, McpServerConfig>,
) -> Vec<String> {
    cache.servers.retain(|app, servers| {
        let named = settings.get(app).map(|server| &server.registry_id);
        servers.retain(|server, _| Some(server) == named);
        !servers.is_empty()
    });
    settings.keys().filter(|app| !cache.servers.contains_key(*app)).cloned().collect()
}

#[cfg(test)]
mod tests;
