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
            handshake_line(line)?;
        }
    }
    Ok(())
}

fn handshake_line(line: &str) -> Result<(), &'static str> {
    let answer = handshake::answer(line);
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
        serde_json::from_str::<Value>(&text).map_err(|_| "a handshake reply was not JSON")?;
    if reply.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || reply.get("id") != Some(id.unwrap_or(&Value::Null))
    {
        return Err("a handshake reply lost the JSON-RPC version or request id");
    }
    if reply.get("result").is_some() == reply.get("error").is_some() {
        return Err("a handshake reply needs exactly one of result and error");
    }

    // The CLI falls back to initialize only on method-not-found for server/discover.
    let code = reply.pointer("/error/code").and_then(Value::as_i64);
    let valid = match method {
        Some("initialize") => {
            reply.pointer("/result/protocolVersion").and_then(Value::as_str)
                == Some(PROTOCOL_VERSION)
                && reply.pointer("/result/serverInfo/name").and_then(Value::as_str)
                    == Some(SERVER_NAME)
                && reply.pointer("/result/capabilities/tools").is_some_and(Value::is_object)
        }
        Some("tools/list") => {
            reply.pointer("/result/tools").and_then(Value::as_array).is_some_and(Vec::is_empty)
        }
        Some("ping") => {
            reply.get("result").and_then(Value::as_object).is_some_and(serde_json::Map::is_empty)
        }
        Some(_) => code == Some(-32_601),
        None if parsed.is_ok() => code == Some(-32_600),
        None => code == Some(-32_700),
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

    use super::mcp_handshake;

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
