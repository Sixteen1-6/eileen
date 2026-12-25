//! What the fuzz target `tool_list` checks of a talk with a server that was just installed.

use std::collections::BTreeSet;

use eileen_contracts::tools::apps::McpToolName;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

use crate::install::tools::{MAX_PAGES, Talk, Way};

/// What a server can write between two of its messages.
const ASIDE: &[u8] = br#"Listening on stdio
{"level":"info","id":0,"msg":"ready"}
["2.0",1,{"tools":[]}]
{"jsonrpc":"2.0","method":"notifications/message","params":{}}
{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}
{"jsonrpc":"2.0","id":"never asked","result":{"tools":[]}}
"#;
/// How a server answers that has tools, in either way.
const HAS_TOOLS: &str = r#"{"supportedVersions":["2026-07-28"],"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"a","version":"1"}}"#;
/// A page of a tool that is on no other.
const LAST: &str = r#"{"tools":[{"name":"eileen-j7","inputSchema":{"type":"object"}}]}"#;

/// A talk so far.
struct Heard {
    talk: Talk,
    /// All that Eileen wrote.
    written: String,
    /// Whether there is more to hear.
    more: bool,
}

impl Heard {
    /// A talk in which the server wrote these pieces.
    fn of<'a>(way: Way, pieces: impl Iterator<Item = &'a [u8]>) -> Result<Self, &'static str> {
        let (talk, written) = Talk::begin(way);
        let mut heard = Self { talk, written, more: true };
        for piece in pieces {
            heard.hear(piece)?;
        }
        Ok(heard)
    }

    fn hear(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        let back = self.talk.hear(bytes);
        if back.is_some() && !self.more {
            return Err("a talk that was over went on");
        }
        self.more = back.is_some();
        self.written.push_str(&back.unwrap_or_default());
        Ok(())
    }

    /// The server answers this request.
    fn answer(&mut self, id: Option<&Value>, result: &str) -> Result<(), &'static str> {
        let id = id.ok_or("a server was asked nothing")?;
        let line = format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result}}}\n");
        self.hear(line.as_bytes())
    }

    /// The ids of Eileen's requests. The first is to begin, the next one has a 0 or a 1, and each
    /// one after that has the next number. All else that Eileen wrote is an answer to one of the
    /// server's requests, or tells it that the talk can begin.
    fn asked(&self, said: Option<&[Value]>) -> Result<Vec<Value>, &'static str> {
        let mut ids = Vec::new();
        for line in self.written.lines() {
            let message = serde_json::from_str::<Value>(line).unwrap_or_default();
            let id = message.get("id");
            let next = ids.last().map(|last: &Value| json!(last.as_u64().map_or(0, |n| n + 1)));
            let answers = |said: &Value| said.get("id") == id && said.get("method").is_some();
            match message.get("method").and_then(Value::as_str) {
                Some("notifications/initialized") if id.is_none() => {}
                Some(_) if next.is_none() || id == next.as_ref() => ids.extend(id.cloned()),
                None if id.is_some() && said.is_none_or(|said| said.iter().any(answers)) => {}
                _ => return Err("Eileen wrote something that the talk does not call for"),
            }
        }
        if ids.len() > MAX_PAGES + 1 { Err("a server was asked too often") } else { Ok(ids) }
    }
}

/// Checks both ways to talk to a server that writes `data`, and what was kept of it.
pub(super) fn holds(data: &[u8]) -> Result<(), &'static str> {
    let said = said(data);
    [Way::Older, Way::Newest].into_iter().try_for_each(|way| in_way(way, data, said.as_deref()))
}

fn in_way(way: Way, data: &[u8], said: Option<&[Value]>) -> Result<(), &'static str> {
    let whole = Heard::of(way, [data].into_iter())?;
    whole.asked(said)?;
    let more = whole.more;
    let told = whole.talk.end();
    let pieces = Heard::of(way, data.chunks(data.len() % 61 + 1))?;
    pieces.asked(said)?;
    if pieces.more != more || pieces.talk.end() != told {
        return Err("a server that writes in pieces is not understood as one that does not");
    }
    let lines = data.split_inclusive(|byte| *byte == b'\n').flat_map(|line| [line, ASIDE]);
    if Heard::of(way, lines)?.talk.end() != told {
        return Err("a line that is no answer changes what a server is taken to have said");
    }
    if let (Some(names), Some(said)) = (&told, said) {
        let listed = listed(said);
        if !names.iter().all(|name| listed.contains(name.as_str())) {
            return Err("a tool has a name that the server did not give it");
        }
    }
    if more && told.is_some() {
        return Err("a talk goes on although the server gave its last page");
    }
    heard_at_last(way, data, said)
}

/// Whatever a server wrote so far, it is heard when it answers at last.
fn heard_at_last(way: Way, data: &[u8], said: Option<&[Value]>) -> Result<(), &'static str> {
    let mut late = Heard::of(way, [data, b"\n"].into_iter())?;
    let mut asked = late.asked(said)?;
    if late.more && asked.len() == 1 {
        late.answer(asked.last(), HAS_TOOLS)?;
        asked = late.asked(said)?;
        if !late.more || asked.len() != 2 {
            return Err("a server that began at last was not asked for its tools");
        }
    }
    if late.more {
        late.answer(asked.last(), LAST)?;
        let last = McpToolName::new("eileen-j7").map_err(|_| "a name was refused")?;
        if late.more || late.talk.end().is_none_or(|names| !names.contains(&last)) {
            return Err("a server that named its tools at last was not heard");
        }
    }
    Ok(())
}

/// The lines that are JSON. `None` if one is JSON that this cannot read and Eileen can, such as one
/// with half of an emoji.
fn said(data: &[u8]) -> Option<Vec<Value>> {
    let mut said = Vec::new();
    for line in String::from_utf8_lossy(data).split('\n') {
        if let Ok(value) = serde_json::from_str(line) {
            said.push(value);
        } else if serde_json::from_str::<IgnoredAny>(line).is_ok() {
            return None;
        }
    }
    Some(said)
}

/// The name of every tool on a page that the server wrote, whether or not it was asked for.
fn listed(said: &[Value]) -> BTreeSet<&str> {
    let pages = said.iter().filter_map(|said| said.get("result")?.get("tools")?.as_array());
    pages.flatten().filter_map(|tool| tool.get("name")?.as_str()).collect()
}
