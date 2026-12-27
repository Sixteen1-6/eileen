//! The part of MCP the shim answers on its own (BUILD.md section 3.3.9): the claude CLI's
//! `server/discover` probe gets method-not-found, `initialize` gets [`PROTOCOL_VERSION`] with
//! the tools capability and `ping` an empty result. Notifications get no answer. The
//! [`bridge`](crate::bridge) answers `tools/list` and `tools/call`.

use serde::Deserialize;
use serde_json::{Value, json};

/// The MCP server name Claude sees, as `mcp__eileen__<tool>`.
pub const SERVER_NAME: &str = "eileen";

/// The protocol version the shim speaks: the CLI falls back to `initialize` with it when its
/// `server/discover` probe fails with method-not-found.
pub const PROTOCOL_VERSION: &str = "2025-11-25";

/// What a session that the user started is told of this server in `initialize`. A client may load
/// tools only when it looks for them, so this says when to, and says it first: Codex shows its
/// model only the first line, and of that 250 characters. Which tools there are depends on the
/// Eileen that runs, and none may run yet: `eileen run` may serve the session, and no Mesh node.
pub const USER_SESSION: &str = "\
Use the mesh_* tools when the person names another of their computers, or wants something done, \
checked or stopped on one: these run coding agents there. Start with mesh_list, which shows each \
computer, what it can start and its agents.
Without mesh_* tools, no Mesh node serves this session: say so, and that `eileen mesh serve` \
starts one.";

/// JSON-RPC's code for a line that is not JSON.
const PARSE_ERROR: i64 = -32_700;
/// JSON-RPC's code for JSON that is not a request.
const INVALID_REQUEST: i64 = -32_600;
/// JSON-RPC's code for a method the server does not have.
const METHOD_NOT_FOUND: i64 = -32_601;
/// JSON-RPC's code for a request whose parameters make no sense.
pub(crate) const INVALID_PARAMS: i64 = -32_602;

/// The id of a line that is JSON and yet no message this reads: one with half a surrogate pair
/// in a string, or nested too deeply. Skipping the rest of it checks neither.
#[derive(Deserialize)]
struct OnlyId {
    id: Value,
}

/// Reads one line from the client: the message, or the error reply a line that is not one gets,
/// under its id whenever it has one, so the client's request does not wait for ever.
/// A message has a method, or is a response, and its id, if any, is a string, a number or null.
pub(crate) fn read(line: &str) -> Result<Value, String> {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Err(match serde_json::from_str(line) {
            Ok(OnlyId { id }) if id.is_string() || id.is_number() => {
                failure(&id, INVALID_REQUEST, "text that is not Unicode, or nested too deeply")
            }
            _ => failure(&Value::Null, PARSE_ERROR, "parse error"),
        });
    };
    let has_method = message.get("method").is_some_and(Value::is_string);
    if !has_method && (message.get("result").is_some() || message.get("error").is_some()) {
        return Ok(message);
    }
    let id = message.get("id").unwrap_or(&Value::Null);
    if matches!(id, Value::Bool(_) | Value::Array(_) | Value::Object(_)) {
        return Err(failure(&Value::Null, INVALID_REQUEST, "invalid request"));
    }
    if !has_method {
        return Err(failure(id, INVALID_REQUEST, "invalid request"));
    }
    Ok(message)
}

/// The answer to a message [`read`] gave, or `None` when it needs none (a notification, or a
/// response to a request the shim never sends). `instructions` go to the client with the server's
/// name.
pub(crate) fn answer(message: &Value, instructions: Option<&str>) -> Option<String> {
    let method = message.get("method").and_then(Value::as_str)?;
    let id = message.get("id")?;
    Some(match method {
        "initialize" => {
            let mut server = json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": { "listChanged": true } },
                "serverInfo": { "name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION") },
            });
            if let (Some(text), Some(server)) = (instructions, server.as_object_mut()) {
                server.insert("instructions".to_owned(), text.into());
            }
            success(id, &server)
        }
        "ping" => success(id, &json!({})),
        _ => failure(id, METHOD_NOT_FOUND, "method not found"),
    })
}

pub(crate) fn success(id: &Value, result: &Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

pub(crate) fn failure(id: &Value, code: i64, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::{PROTOCOL_VERSION, SERVER_NAME};

    /// The reply to `line`, as the shim gives it.
    fn answer(line: &str) -> Option<String> {
        super::read(line).map_or_else(Some, |message| super::answer(&message, None))
    }

    fn reply(line: &str) -> Value {
        serde_json::from_str(&answer(line).expect("an answer")).expect("JSON")
    }

    #[test]
    fn initialize_names_the_server_and_the_protocol_version() {
        let reply = reply(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"claude-code","version":"2.1.304"}}}"#,
        );
        assert_eq!(reply["id"], 1, "the request's id");
        assert_eq!(reply["result"]["protocolVersion"], PROTOCOL_VERSION, "the version");
        assert_eq!(reply["result"]["serverInfo"]["name"], SERVER_NAME, "the server name");
        assert!(reply["result"]["capabilities"]["tools"].is_object(), "the tools capability");
    }

    #[test]
    fn the_discover_probe_gets_method_not_found() {
        let reply = reply(r#"{"jsonrpc":"2.0","id":0,"method":"server/discover"}"#);
        assert_eq!(reply["error"]["code"], -32_601, "method not found");
        assert!(reply.get("result").is_none(), "no result");
    }

    #[test]
    fn malformed_ids_get_invalid_request_with_a_null_id() {
        for line in [
            r#"{"jsonrpc":"2.0","id":true,"method":"ping"}"#,
            r#"{"jsonrpc":"2.0","id":[],"method":"initialize"}"#,
            r#"{"jsonrpc":"2.0","id":{},"method":"server/discover"}"#,
            r#"{"id":[]}"#,
        ] {
            let reply = reply(line);
            assert_eq!(reply["error"]["code"], -32_600, "{line}");
            assert_eq!(reply.get("id"), Some(&Value::Null), "{line}");
            assert!(reply.get("result").is_none(), "{line}");
        }
    }

    #[test]
    fn an_explicit_null_id_still_gets_a_reply() {
        let reply = reply(r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#);
        assert_eq!(reply.get("id"), Some(&Value::Null), "an explicit null id");
        assert_eq!(reply["result"], serde_json::json!({}), "ping succeeds");
    }

    #[test]
    fn notifications_and_responses_get_no_answer() {
        let initialized = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        assert_eq!(answer(initialized), None, "a notification");
        assert_eq!(answer(r#"{"jsonrpc":"2.0","id":3,"result":{}}"#), None, "a response");
    }

    #[test]
    fn json_that_cannot_be_read_is_refused_under_its_own_id() {
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        for args in [r#""\ud83d""#, &deep] {
            let reply = reply(&format!(
                r#"{{"jsonrpc":"2.0","method":"tools/call","params":{{"of":{args}}},"id":7}}"#
            ));
            assert_eq!(reply["id"], 7, "{args}");
            assert_eq!(reply["error"]["code"], -32_600, "{args}");
        }
        let reply = reply(r#"{"id":[],"params":"\ud83d"}"#);
        assert_eq!(reply["error"]["code"], -32_700, "an id no request can have");
        assert!(reply["id"].is_null(), "{reply}");
    }

    #[test]
    fn a_line_that_is_not_json_gets_a_parse_error() {
        let reply = reply("{not json");
        assert_eq!(reply["error"]["code"], -32_700, "parse error");
        assert!(reply["id"].is_null(), "no id to answer");
    }
}
