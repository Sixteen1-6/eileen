//! The `mesh_daemon_line` fuzz target: one frame from the Mesh daemon's local socket through
//! [`wire::parse`], and the same bytes as text inside a request through [`wire::request`]. The
//! seed corpus under `fuzz/corpus/mesh_daemon_line/` replays through [`mesh_daemon_line`] in
//! `it::fuzz_corpus`. It returns `Err` naming a broken invariant and never panics, because
//! `eileen-mesh` runs in the core.

use serde_json::{Map, Value};

use crate::wire::{
    self, AgentId, EncodeError, Frame, Kind, MAX_FEATURES, MAX_FRAME_BYTES, MAX_MESSAGE_BYTES,
    MAX_OPEN_QUESTIONS, MachineId, Outcome, ParseError, Reply, RequestId,
};

/// The types [`wire::parse`] reads; any other is [`Frame::Other`] or a reply.
const READ_TYPES: [&str; 10] = [
    "connected",
    "machine_select_error",
    "frame_too_large",
    "agent_activity",
    "turn_ended",
    "commander_question",
    "commander_question_close",
    "commander_questions_open",
    "agent_synced",
    "agent_deleted",
];

/// Parse `data` as a daemon frame and check what was kept against the JSON itself; then send
/// `data` as text in a request and read the request back.
pub fn mesh_daemon_line(data: &[u8]) -> Result<(), &'static str> {
    let parsed = wire::parse(data);
    if wire::parse(data) != parsed {
        return Err("the same frame parsed two ways");
    }
    if data.len() > MAX_FRAME_BYTES {
        return match parsed {
            Err(ParseError::TooLarge { bytes }) if bytes == data.len() => Ok(()),
            _ => Err("a frame past the limit was read"),
        };
    }
    if let Ok(frame) = &parsed {
        let value: Value =
            serde_json::from_slice(data).map_err(|_| "a frame that is not JSON was read")?;
        frame_holds(frame, &value)?;
    }
    request_holds(data)?;
    machine_select_holds(data)
}

/// Everything `frame` kept is in `value`, within its bounds.
fn frame_holds(frame: &Frame, value: &Value) -> Result<(), &'static str> {
    let kind =
        value.get("type").and_then(Value::as_str).ok_or("a frame without a type was read")?;
    let empty = Map::new();
    let payload = value.get("payload").and_then(Value::as_object).unwrap_or(&empty);
    let field = |key: &str| payload.get(key).and_then(Value::as_str);
    let agent_holds = |agent: &AgentId| {
        let top = value.get("agentId").and_then(Value::as_str);
        let named = top.or_else(|| field("agentId"));
        if AgentId::parse(agent.as_str()).as_ref() == Some(agent) && named == Some(agent.as_str()) {
            Ok(())
        } else {
            Err("an agent was kept that the frame does not name")
        }
    };
    match frame {
        Frame::Connected { machine, features } => {
            if features.len() > MAX_FEATURES || field("machineId") != Some(machine.as_str()) {
                return Err("a connected frame kept a machine or features it does not hold");
            }
            Ok(())
        }
        Frame::Reply(reply) => reply_holds(reply, kind, payload),
        Frame::Activity { agent, .. }
        | Frame::TurnEnded { agent, .. }
        | Frame::Synced { agent }
        | Frame::Deleted { agent } => agent_holds(agent),
        Frame::QuestionOpened { agent, request } | Frame::QuestionClosed { agent, request } => {
            agent_holds(agent)?;
            id_holds(request, field("requestId"))
        }
        Frame::QuestionsOpen { requests } => {
            if requests.len() > MAX_OPEN_QUESTIONS {
                return Err("more open questions were kept than the limit");
            }
            Ok(())
        }
        Frame::Other { kind: other } => {
            if other.as_str() != kind || READ_TYPES.contains(&kind) || kind.ends_with("_result") {
                return Err("a frame of a type that is read was passed over");
            }
            Ok(())
        }
        Frame::MachineUnavailable { .. } | Frame::TooLarge { .. } => Ok(()),
    }
}

fn id_holds(id: &RequestId, raw: Option<&str>) -> Result<(), &'static str> {
    if RequestId::parse(id.as_str()).as_ref() == Some(id) && raw == Some(id.as_str()) {
        Ok(())
    } else {
        Err("a request id was kept that the frame does not hold")
    }
}

fn reply_holds(
    reply: &Reply,
    kind: &str,
    payload: &Map<String, Value>,
) -> Result<(), &'static str> {
    if kind.strip_suffix("_result") != Some(reply.request.as_str()) {
        return Err("a reply names a request its type does not");
    }
    id_holds(&reply.id, payload.get("requestId").and_then(Value::as_str))?;
    match &reply.outcome {
        Outcome::Answer(answer) => {
            let kept = answer.iter().all(|(key, value)| payload.get(key) == Some(value));
            if answer.contains_key("requestId") || !kept || answer.len() + 1 != payload.len() {
                return Err("an answer is not its payload without the request id");
            }
            Ok(())
        }
        Outcome::Refused { code, message } => {
            if payload.get("error").and_then(Value::as_str) != Some(code.as_str()) {
                return Err("a refusal kept a code the payload does not hold");
            }
            let said = ["message", "detail"].iter().find_map(|key| payload.get(*key)?.as_str());
            match (message, said) {
                (None, None) => Ok(()),
                (Some(kept), Some(said))
                    if kept.len() <= MAX_MESSAGE_BYTES && said.starts_with(kept.as_str()) =>
                {
                    Ok(())
                }
                _ => Err("a refusal's message is not the start of what the daemon said"),
            }
        }
    }
}

/// The bytes as text in a request's payload come back unchanged, or the request is refused
/// for its size alone.
fn request_holds(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data).into_owned();
    let (Some(kind), Some(id)) = (Kind::parse("message"), RequestId::parse("eileen-1")) else {
        return Err("the fixed request type or id is not valid");
    };
    let mut payload = Map::new();
    payload.insert("text".to_owned(), Value::String(text.clone()));
    match wire::request(&kind, &id, payload) {
        Err(EncodeError::TooLarge { bytes }) if bytes > MAX_FRAME_BYTES => Ok(()),
        Err(_) => Err("a request within the limit was refused"),
        Ok(encoded) => {
            let value: Value =
                serde_json::from_str(&encoded).map_err(|_| "a request did not read back")?;
            let payload = value.get("payload");
            let round_trips = encoded.len() <= MAX_FRAME_BYTES
                && value.get("type").and_then(Value::as_str) == Some("message")
                && payload.and_then(|p| p.get("text")?.as_str()) == Some(text.as_str())
                && payload.and_then(|p| p.get("requestId")?.as_str()) == Some("eileen-1");
            if round_trips { Ok(()) } else { Err("a request changed what it carries") }
        }
    }
}

/// When the bytes are a machine id, `machine_select` names exactly that machine.
fn machine_select_holds(data: &[u8]) -> Result<(), &'static str> {
    let Some(machine) = str::from_utf8(data).ok().and_then(MachineId::parse) else { return Ok(()) };
    let value: Value = serde_json::from_str(&wire::machine_select(&machine))
        .map_err(|_| "a machine_select did not read back")?;
    if value.pointer("/payload/machineId").and_then(Value::as_str) == Some(machine.as_str()) {
        Ok(())
    } else {
        Err("a machine_select named another machine")
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::mesh_daemon_line;

    #[test]
    fn every_seed_holds_at_every_byte_prefix() {
        let corpus =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/mesh_daemon_line");
        let mut seeds: Vec<_> =
            std::fs::read_dir(&corpus).unwrap().map(|entry| entry.unwrap().path()).collect();
        seeds.sort();
        assert!(!seeds.is_empty(), "fuzz/corpus/mesh_daemon_line/ has no seeds");
        for path in seeds {
            let bytes = std::fs::read(&path).unwrap();
            for end in 0..=bytes.len() {
                assert_eq!(mesh_daemon_line(&bytes[..end]), Ok(()), "{} at {end}", path.display());
            }
        }
    }

    #[test]
    fn a_frame_past_the_limit_holds() {
        let bytes = vec![b' '; super::MAX_FRAME_BYTES + 1];
        assert_eq!(mesh_daemon_line(&bytes), Ok(()), "refused before it is read");
    }
}
