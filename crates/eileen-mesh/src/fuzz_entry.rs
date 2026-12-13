//! The `mesh_daemon_line` fuzz target: one frame from the Mesh daemon's local socket through
//! [`wire::parse`], and the same bytes as text inside a request through [`wire::request`]. The
//! seed corpus under `fuzz/corpus/mesh_daemon_line/` replays through [`mesh_daemon_line`] in
//! `it::fuzz_corpus`. It returns `Err` naming a broken invariant and never panics, because
//! `eileen-mesh` runs in the core.
//!
//! The oracle reads the JSON itself, with its own rules for ids, states and cut messages, and
//! asks of every frame the parser kept that it has the type, the fields and the values the JSON
//! holds.

use serde_json::{Map, Value};

use crate::wire::{
    self, Activity, EncodeError, Frame, Kind, MAX_FEATURES, MAX_FRAME_BYTES, MAX_ID_BYTES,
    MAX_MESSAGE_BYTES, MAX_OPEN_QUESTIONS, MAX_TYPE_BYTES, MachineId, Outcome, ParseError, Reply,
    RequestId, UNREADABLE_ERROR,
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
    match (&parsed, data.len() > MAX_FRAME_BYTES) {
        (Err(ParseError::TooLarge { bytes }), true) if *bytes == data.len() => return Ok(()),
        (_, true) => return Err("a frame past the limit was read"),
        (Err(ParseError::TooLarge { .. }), false) => {
            return Err("a frame within the limit was refused for its size");
        }
        _ => {}
    }
    if let Ok(frame) = &parsed {
        let value: Value =
            serde_json::from_slice(data).map_err(|_| "a frame that is not JSON was read")?;
        let object = value.as_object().ok_or("a frame that is not an object was read")?;
        frame_holds(frame, object)?;
    }
    request_holds(data)?;
    machine_select_holds(data)
}

/// The value under `key`, `null` read as absent.
fn got<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    map.get(key).filter(|value| !value.is_null())
}

/// The string under `key`.
fn text<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    got(map, key).and_then(Value::as_str)
}

/// The oracle's own rule for an id: 1 to `max` bytes of ASCII from `!` to `~`.
fn id_like(raw: &str, max: usize) -> bool {
    (1..=max).contains(&raw.len()) && raw.bytes().all(|byte| (b'!'..=b'~').contains(&byte))
}

/// The oracle's own reading of an activity word.
fn activity_of(word: &str) -> Activity {
    match word {
        "working" => Activity::Working,
        "idle" => Activity::Idle,
        _ => Activity::Unknown,
    }
}

/// The type each kept frame must have come from.
const fn type_of(frame: &Frame) -> Option<&'static str> {
    match frame {
        Frame::Connected { .. } => Some("connected"),
        Frame::MachineUnavailable { .. } => Some("machine_select_error"),
        Frame::TooLarge { .. } => Some("frame_too_large"),
        Frame::Activity { .. } => Some("agent_activity"),
        Frame::TurnEnded { .. } => Some("turn_ended"),
        Frame::QuestionOpened { .. } => Some("commander_question"),
        Frame::QuestionClosed { .. } => Some("commander_question_close"),
        Frame::QuestionsOpen { .. } => Some("commander_questions_open"),
        Frame::Synced { .. } => Some("agent_synced"),
        Frame::Deleted { .. } => Some("agent_deleted"),
        Frame::Reply(_) | Frame::Other { .. } => None,
    }
}

/// Everything `frame` kept is what `object` holds, within its bounds.
fn frame_holds(frame: &Frame, object: &Map<String, Value>) -> Result<(), &'static str> {
    let kind = text(object, "type").ok_or("a frame without a type was read")?;
    if !id_like(kind, MAX_TYPE_BYTES) {
        return Err("a frame with an unusable type was read");
    }
    if type_of(frame).is_some_and(|expected| expected != kind) {
        return Err("a frame was read as another type");
    }
    let empty = Map::new();
    let payload = got(object, "payload").and_then(Value::as_object).unwrap_or(&empty);
    let agent = text(object, "agentId").or_else(|| text(payload, "agentId"));
    let agent_is = |kept: &str| {
        if agent == Some(kept) && id_like(kept, MAX_ID_BYTES) {
            Ok(())
        } else {
            Err("an agent was kept that the frame does not name")
        }
    };
    let state = || {
        let nested =
            got(payload, "activity").and_then(Value::as_object).and_then(|a| text(a, "state"));
        text(payload, "state").or(nested).map(activity_of)
    };
    match frame {
        Frame::Connected { machine, features } => connected_holds(machine, features, payload),
        Frame::MachineUnavailable { code } => {
            let expected = text(payload, "error").unwrap_or("MACHINE_UNAVAILABLE");
            if code.as_str() == expected {
                Ok(())
            } else {
                Err("a machine refusal changed its code")
            }
        }
        Frame::TooLarge { bytes, limit } => {
            let number = |key| got(payload, key).and_then(Value::as_u64);
            if number("bytes") == Some(*bytes) && number("limit") == Some(*limit) {
                Ok(())
            } else {
                Err("a size refusal changed its numbers")
            }
        }
        Frame::Reply(reply) => reply_holds(reply, kind, payload),
        Frame::Activity { agent, state: kept } => {
            agent_is(agent.as_str())?;
            if state() == Some(*kept) { Ok(()) } else { Err("an activity was read as another") }
        }
        Frame::TurnEnded { agent, state: kept, subagent } => {
            agent_is(agent.as_str())?;
            let asked = got(payload, "subagent").and_then(Value::as_bool).unwrap_or(false);
            if state().unwrap_or(Activity::Idle) == *kept && asked == *subagent {
                Ok(())
            } else {
                Err("a turn's end was read with another state or subagent mark")
            }
        }
        Frame::Synced { agent } | Frame::Deleted { agent } => agent_is(agent.as_str()),
        Frame::QuestionOpened { agent, request } | Frame::QuestionClosed { agent, request } => {
            agent_is(agent.as_str())?;
            id_holds(request, text(payload, "requestId"))
        }
        Frame::QuestionsOpen { requests } => {
            let listed: Option<Vec<&str>> = got(payload, "requestIds")
                .and_then(Value::as_array)
                .and_then(|ids| ids.iter().map(Value::as_str).collect());
            let kept: Vec<&str> = requests.iter().map(RequestId::as_str).collect();
            let holds = requests.len() <= MAX_OPEN_QUESTIONS
                && listed.as_deref() == Some(kept.as_slice())
                && kept.iter().all(|id| id_like(id, MAX_ID_BYTES));
            if holds { Ok(()) } else { Err("the open questions are not the ones listed") }
        }
        Frame::Other { kind: other } => {
            if other.as_str() != kind || READ_TYPES.contains(&kind) || kind.ends_with("_result") {
                return Err("a frame of a type that is read was passed over");
            }
            Ok(())
        }
    }
}

fn connected_holds(
    machine: &MachineId,
    features: &[Kind],
    payload: &Map<String, Value>,
) -> Result<(), &'static str> {
    let version = got(payload, "localProtocolVersion").and_then(Value::as_u64);
    let expected: Vec<&str> = got(payload, "features")
        .and_then(Value::as_array)
        .map(|names| {
            let usable = names.iter().filter_map(Value::as_str);
            usable.filter(|name| id_like(name, MAX_TYPE_BYTES)).take(MAX_FEATURES).collect()
        })
        .unwrap_or_default();
    let kept: Vec<&str> = features.iter().map(Kind::as_str).collect();
    let holds = version == Some(wire::PROTOCOL_VERSION)
        && text(payload, "machineId") == Some(machine.as_str())
        && id_like(machine.as_str(), MAX_ID_BYTES)
        && kept == expected;
    if holds {
        Ok(())
    } else {
        Err("a connected frame kept a version, machine or features it does not hold")
    }
}

fn id_holds(id: &RequestId, raw: Option<&str>) -> Result<(), &'static str> {
    if raw == Some(id.as_str()) && id_like(id.as_str(), MAX_ID_BYTES) {
        Ok(())
    } else {
        Err("a request id was kept that the frame does not hold")
    }
}

/// The longest start of `said` within [`MAX_MESSAGE_BYTES`], counted a character at a time.
fn cut(said: &str) -> &str {
    let mut end = 0;
    for (at, character) in said.char_indices() {
        if at + character.len_utf8() > MAX_MESSAGE_BYTES {
            break;
        }
        end = at + character.len_utf8();
    }
    said.get(..end).unwrap_or_default()
}

fn reply_holds(
    reply: &Reply,
    kind: &str,
    payload: &Map<String, Value>,
) -> Result<(), &'static str> {
    if kind.strip_suffix("_result") != Some(reply.request.as_str()) {
        return Err("a reply names a request its type does not");
    }
    id_holds(&reply.id, text(payload, "requestId"))?;
    match &reply.outcome {
        Outcome::Answer(answer) => {
            let kept = answer.iter().all(|(key, value)| payload.get(key) == Some(value));
            let whole = answer.len() + 1 == payload.len() && !answer.contains_key("requestId");
            if got(payload, "error").is_some() || !kept || !whole {
                return Err("an answer is not its payload without the request id");
            }
            Ok(())
        }
        Outcome::Refused { code, message } => {
            let said =
                got(payload, "error").ok_or("a refusal was kept for a payload with no error")?;
            let expected = said.as_str().filter(|raw| id_like(raw, MAX_ID_BYTES));
            if code.as_str() != expected.unwrap_or(UNREADABLE_ERROR) {
                return Err("a refusal kept a code the payload does not hold");
            }
            let words = ["message", "detail"].iter().find_map(|key| text(payload, key));
            if message.as_deref() == words.map(cut) {
                Ok(())
            } else {
                Err("a refusal's message is not the longest start of what the daemon said")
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
