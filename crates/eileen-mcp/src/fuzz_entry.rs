//! Entry points for the MCP fuzz targets (BUILD.md section 4.7). The shim's handshake corpus
//! replays through [`mcp_handshake`] in `it::fuzz_corpus`. Only a broken invariant returns
//! `Err`. The other three entries stay stubs until WP2 builds their parsers.

use serde_json::Value;

use crate::handshake::{self, PROTOCOL_VERSION, SERVER_NAME};

/// Read the client's lines as the shim does, including lossy UTF-8 and a final line cut short.
/// A bad request still needs one error reply. Notifications and responses need none.
pub fn mcp_handshake(data: &[u8]) -> Result<(), &'static str> {
    for line in String::from_utf8_lossy(data).lines() {
        let line = line.trim_end();
        if !line.is_empty() {
            check_reply(line, handshake::answer(line).as_deref())?;
        }
    }
    Ok(())
}

fn check_reply(line: &str, answer: Option<&str>) -> Result<(), &'static str> {
    let parsed = serde_json::from_str::<Value>(line);
    let message = parsed.as_ref().unwrap_or(&Value::Null);
    let method = message.get("method").and_then(Value::as_str);
    let id = message.get("id");
    let silent = match method {
        Some(_) => id.is_none(),
        None => message.get("result").is_some() || message.get("error").is_some(),
    };
    let text = match (answer, silent) {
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
        (None, _) if parsed.is_err() => code == Some(-32_700),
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
        (Some("ping"), _) => {
            reply.get("result").and_then(Value::as_object).is_some_and(serde_json::Map::is_empty)
        }
        (Some(_), _) => code == Some(-32_601),
    };
    if valid { Ok(()) } else { Err("the shim returned the wrong handshake result or error code") }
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

/// One line on the shim's pipe. The stub accepts every input.
#[expect(
    clippy::missing_const_for_fn,
    clippy::unnecessary_wraps,
    reason = "a stub until WP2's pipe server, whose checks can fail"
)]
pub fn dispatch_line(_data: &[u8]) -> Result<(), &'static str> {
    Ok(())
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
