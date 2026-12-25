//! Entry points for the MCP fuzz targets (BUILD.md section 4.7). The corpora of the shim's
//! stdio requests and of the dispatcher pipe's lines replay through [`mcp_handshake`] and
//! [`dispatch_line`] in `it::fuzz_corpus`. Only a broken invariant returns `Err`. The other two
//! entries stay stubs until WP2 builds their parsers.

use std::num::NonZeroUsize;

use eileen_contracts::ids::MonoTime;
use eileen_contracts::tools::{DispatcherLine, ResultLine, ShimLine, Welcome};
use serde::Serialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::Value;

use crate::bridge::{Bridge, Limits, Out};
use crate::dispatch::{self, HELLO_MAX_LINE_BYTES, LineError, Lines};
use crate::handshake::{PROTOCOL_VERSION, SERVER_NAME};

/// Reads the client's lines as the shim does, including lossy UTF-8 and a final line cut short.
/// A bad request still needs one error reply. Notifications and responses need none. Each line
/// alone gets the right reply, with a pipe and without one, and all of them together get one
/// each while the pipe comes and goes.
pub fn mcp_handshake(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data);
    let lines: Vec<&str> =
        text.lines().map(str::trim_end).filter(|line| !line.is_empty()).collect();
    for line in &lines {
        for piped in [false, true] {
            let mut session = Session::default();
            if piped {
                session.bridge.welcomed(
                    MonoTime(0),
                    Welcome { tools: Vec::new() },
                    &mut session.out,
                );
            }
            session.bridge.client(MonoTime(0), line, &mut session.out);
            let replies = session.end();
            if replies.len() > 1 {
                return Err("the shim answered a request more than once");
            }
            check_reply(line, replies.first().map(String::as_str))?;
        }
    }
    check_session(&lines)
}

/// A bridge and what it wrote.
#[derive(Default)]
struct Session {
    bridge: Bridge,
    out: Vec<Out>,
}

impl Session {
    /// Every line for the client, once all waiting is over.
    fn end(mut self) -> Vec<String> {
        self.bridge.expire(MonoTime(u64::MAX), &mut self.out);
        let to_client = |out| if let Out::Client(line) = out { Some(line) } else { None };
        self.out.into_iter().filter_map(to_client).collect()
    }
}

/// Plays `lines` as one session, whose pipe comes and goes and whose dispatcher answers every
/// other call. Every request gets one reply, unless it was cancelled.
fn check_session(lines: &[&str]) -> Result<(), &'static str> {
    let limits = Limits { held: 2, sent: NonZeroUsize::MIN, ..Limits::default() };
    let mut session = Session { bridge: Bridge::new(limits), out: Vec::new() };
    let (mut asked, mut cancels) = (0_usize, false);
    for (second, line) in (0_u64..).zip(lines) {
        let now = MonoTime(second.saturating_mul(1_000_000_000));
        let message = serde_json::from_str::<Value>(line).unwrap_or_default();
        let method = message.get("method").and_then(Value::as_str);
        cancels |= method == Some("notifications/cancelled");
        asked += usize::from(!is_silent(&message));
        let mut out = Vec::new();
        session.bridge.expire(now, &mut out);
        session.bridge.client(now, line, &mut out);
        match second % 7 {
            1 => session.bridge.welcomed(now, Welcome { tools: Vec::new() }, &mut out),
            4 => session.bridge.absent(now, &mut out),
            5 => session.bridge.lost(&mut out),
            _ => {}
        }
        for id in out.iter().filter_map(numbered).filter(|id| id % 2 == 0) {
            let result = ResultLine { id, content: Vec::new(), is_error: false };
            session.bridge.answered(now, result, &mut session.out);
        }
        session.out.append(&mut out);
    }
    let replies = session.end().iter().filter(|line| has_id(line)).count();
    if replies == asked || (cancels && replies < asked) {
        Ok(())
    } else {
        Err("a session's requests did not get one reply each")
    }
}

/// The number of a call for the dispatcher.
const fn numbered(out: &Out) -> Option<u64> {
    if let Out::Dispatcher(ShimLine::Call(call)) = out { Some(call.id) } else { None }
}

fn has_id(line: &str) -> bool {
    serde_json::from_str::<Value>(line).is_ok_and(|reply| reply.get("id").is_some())
}

/// Whether `message` needs no reply: a notification, or a response.
fn is_silent(message: &Value) -> bool {
    if message.get("method").is_some_and(Value::is_string) {
        message.get("id").is_none()
    } else {
        message.get("result").is_some() || message.get("error").is_some()
    }
}

fn check_reply(line: &str, answer: Option<&str>) -> Result<(), &'static str> {
    let parsed = serde_json::from_str::<Value>(line);
    let message = parsed.as_ref().unwrap_or(&Value::Null);
    let method = message.get("method").and_then(Value::as_str);
    let id = message.get("id");
    let text = match (answer, is_silent(message)) {
        (None, true) => return Ok(()),
        (Some(_), true) => return Err("the shim answered a notification or response"),
        (None, false) => return Err("the shim dropped a request"),
        (Some(text), false) => text,
    };
    if text.contains(['\r', '\n']) {
        return Err("a handshake reply spanned more than one line");
    }
    let reply =
        serde_json::from_str::<Value>(text).map_err(|_| "a handshake reply was not JSON")?;
    if parsed.is_err() {
        return check_unread(line, &reply);
    }
    // An explicit null is a request id. A malformed id forces an error with a null id
    // before the method matters (JSON-RPC 2.0 sections 4 and 5).
    let request_id = id.filter(|id| id.is_string() || id.is_number() || id.is_null());
    if reply.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || reply.get("id") != Some(request_id.unwrap_or(&Value::Null))
    {
        return Err("a handshake reply lost the JSON-RPC version or request id");
    }
    if reply.get("result").is_some() == reply.get("error").is_some() {
        return Err("a handshake reply needs exactly one of result and error");
    }

    // The CLI falls back to initialize only on method-not-found for server/discover.
    let code = reply.pointer("/error/code").and_then(Value::as_i64);
    let valid = match (method, request_id) {
        (None, _) | (_, None) => code == Some(-32_600),
        (Some("initialize"), _) => {
            reply.pointer("/result/protocolVersion").and_then(Value::as_str)
                == Some(PROTOCOL_VERSION)
                && reply.pointer("/result/serverInfo/name").and_then(Value::as_str)
                    == Some(SERVER_NAME)
                && reply.pointer("/result/capabilities/tools").is_some_and(Value::is_object)
        }
        (Some("tools/list"), _) => {
            reply.pointer("/result/tools").and_then(Value::as_array).is_some_and(Vec::is_empty)
        }
        // Without a pipe, or when one is lost, a call gets an error result. One that names no
        // possible tool is an error of the protocol.
        (Some("tools/call"), _) => {
            code == Some(-32_602)
                || reply.pointer("/result/isError").and_then(Value::as_bool) == Some(true)
        }
        (Some("ping"), _) => {
            reply.get("result").and_then(Value::as_object).is_some_and(serde_json::Map::is_empty)
        }
        (Some(_), _) => code == Some(-32_601),
    };
    if valid { Ok(()) } else { Err("the shim returned the wrong handshake result or error code") }
}

/// The reply to a line that could not be read: an invalid request under its own id when the line
/// is JSON that holds one, else a parse error under none.
fn check_unread(line: &str, reply: &Value) -> Result<(), &'static str> {
    let code = reply.pointer("/error/code").and_then(Value::as_i64);
    let is_json = serde_json::from_str::<IgnoredAny>(line).is_ok();
    let valid = match reply.get("id") {
        Some(Value::Null) => code == Some(-32_700),
        Some(Value::String(_) | Value::Number(_)) => is_json && code == Some(-32_600),
        _ => false,
    };
    if valid { Ok(()) } else { Err("a line that could not be read got the wrong error") }
}

/// One JSON-RPC message from a sidecar. The stub accepts every input.
#[expect(
    clippy::missing_const_for_fn,
    clippy::unnecessary_wraps,
    reason = "a stub until WP2's client, whose checks can fail"
)]
pub fn mcp_client_message(_data: &[u8]) -> Result<(), &'static str> {
    Ok(())
}

/// One tool call's arguments from a worker. The stub accepts every input.
#[expect(
    clippy::missing_const_for_fn,
    clippy::unnecessary_wraps,
    reason = "a stub until WP2's dispatcher, whose checks can fail"
)]
pub fn mcp_tool_arguments(_data: &[u8]) -> Result<(), &'static str> {
    Ok(())
}

/// The bytes one end of the dispatcher's pipe reads. Cut into lines they give the same lines, and
/// the same end, whole or one byte at a time; no line passes its bound; and a line either end's
/// type reads is written back as one line that reads the same.
pub fn dispatch_line(data: &[u8]) -> Result<(), &'static str> {
    let (whole, ended) = cut(data, data.len().max(1));
    if cut(data, 1) != (whole.clone(), ended) {
        return Err("the same bytes gave other lines when they came one at a time");
    }
    for line in &whole {
        if line.len() > HELLO_MAX_LINE_BYTES || line.contains(&b'\n') {
            return Err("a line passed its bound or held a newline");
        }
        round_trips::<ShimLine>(line)?;
        round_trips::<DispatcherLine>(line)?;
    }
    Ok(())
}

/// Every line of `data`, pushed `size` bytes at a time, and the error that ended it.
fn cut(data: &[u8], size: usize) -> (Vec<Vec<u8>>, Option<LineError>) {
    let (mut lines, mut out) = (Lines::default(), Vec::new());
    for chunk in data.chunks(size) {
        lines.push(chunk);
        loop {
            match lines.next_line() {
                Ok(Some(line)) => out.push(line),
                Ok(None) => break,
                Err(error) => return (out, Some(error)),
            }
        }
    }
    (out, None)
}

fn round_trips<T: DeserializeOwned + Serialize + PartialEq>(
    line: &[u8],
) -> Result<(), &'static str> {
    let Ok(message) = dispatch::parse::<T>(line) else {
        return Ok(());
    };
    let written = dispatch::encode(&message).map_err(|_| "a line that was read has no form")?;
    let Some((b'\n', text)) = written.split_last() else {
        return Err("a written line has no newline at its end");
    };
    if text.contains(&b'\n') {
        return Err("a written line spans more than one");
    }
    if dispatch::parse::<T>(text) == Ok(message) {
        Ok(())
    } else {
        Err("a line read otherwise once it was written back")
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{check_reply, mcp_handshake};

    #[test]
    fn malformed_ids_require_an_error_before_method_dispatch() {
        let ping = include_str!("../../../fuzz/corpus/mcp_handshake/malformed-id");
        let error =
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"invalid request"}}"#;
        assert_eq!(check_reply(ping, Some(error)), Ok(()), "invalid request");
        assert!(check_reply(ping, None).is_err(), "an invalid id still needs an answer");
        for wrong in [
            r#"{"jsonrpc":"2.0","id":true,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":null,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":true,"error":{"code":-32600,"message":"invalid request"}}"#,
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32601,"message":"method not found"}}"#,
        ] {
            assert!(check_reply(ping, Some(wrong)).is_err(), "accepted {wrong}");
        }
        let null_id = r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#;
        assert!(check_reply(null_id, Some(error)).is_err(), "null is a valid id");
    }

    #[test]
    fn handshake_seeds_can_end_at_any_byte() {
        let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/mcp_handshake");
        let mut seeds: Vec<_> =
            std::fs::read_dir(corpus).unwrap().map(|seed| seed.unwrap().path()).collect();
        seeds.sort();
        assert!(!seeds.is_empty(), "fuzz/corpus/mcp_handshake/ has no seeds");
        for path in seeds {
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.len() <= 4096, "{} is over the seed cap", path.display());
            for end in 0..=bytes.len() {
                assert_eq!(mcp_handshake(&bytes[..end]), Ok(()), "{} at {end}", path.display());
            }
        }
    }
}
