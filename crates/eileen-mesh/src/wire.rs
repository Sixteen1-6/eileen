//! The frames of the Mesh daemon's local socket, local protocol version 1: one JSON object per
//! WebSocket text message, `{"type": ..., "agentId"?: ..., "payload"?: {...}}`.
//!
//! Eileen connects as a tool, as the daemon's own agent verbs do (upstream's
//! `cli/src/agentClient/daemon.ts`): a [`machine_select`] first, then requests that carry a
//! `requestId` in their payload and are answered by `<type>_result` with the same id. A watch
//! (`agents_watch`) makes the daemon push small events about the agents it names (upstream's
//! `cli/src/core/toolWatches.ts`): names and states only, never what an agent wrote.
//!
//! Everything the daemon sends is untrusted. [`parse`] refuses a frame past the daemon's own
//! limit before reading it, bounds every id and message it keeps, and names other types
//! without reading them. Typed bodies of each request's answer arrive with the tools that need
//! them; until then an answer is its payload as JSON.

use serde_json::{Map, Value};
use thiserror::Error;

/// The largest frame Eileen sends: the daemon's `LOCAL_JSON_MAX_BYTES` (512 KiB). A larger
/// request makes the daemon answer `frame_too_large` and close the line.
pub const MAX_FRAME_BYTES: usize = 512 * 1024;
/// The largest frame Eileen reads. The daemon bounds only what it reads, not what it sends: an
/// `agents_list` with the stopped agents of a machine that kept 391 comes close to
/// [`MAX_FRAME_BYTES`] on its own.
pub const MAX_DAEMON_FRAME_BYTES: usize = 8 * 1024 * 1024;
/// The longest frame type the daemon reads (`localWsServer.ts` `jsonFrame`).
pub const MAX_TYPE_BYTES: usize = 100;
/// The longest id kept: the daemon's own bound on an agent id (`toolWatches.ts`).
pub const MAX_ID_BYTES: usize = 128;
/// The longest refusal message kept; a longer one is cut at a character boundary.
pub const MAX_MESSAGE_BYTES: usize = 1024;
/// The most open questions one `commander_questions_open` may list.
pub const MAX_OPEN_QUESTIONS: usize = 256;
/// The most tool features one `connected` may name; the rest are dropped.
pub const MAX_FEATURES: usize = 32;
/// The local protocol version Eileen speaks (`LOCAL_WS_PROTOCOL_VERSION`).
pub const PROTOCOL_VERSION: u64 = 1;

/// The suffix of a reply's type.
const RESULT_SUFFIX: &str = "_result";
/// The code a `machine_select_error` without one stands for, as the daemon's own client reads it.
const MACHINE_UNAVAILABLE: &str = "MACHINE_UNAVAILABLE";
/// The code of a refusal whose own `error` is not a usable code: the reply still settles its
/// request.
pub const UNREADABLE_ERROR: &str = "UNREADABLE_ERROR";

/// Why a frame from the daemon was refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ParseError {
    /// Past [`MAX_DAEMON_FRAME_BYTES`]; nothing of it was read.
    #[error("a frame of {bytes} bytes is past the {MAX_DAEMON_FRAME_BYTES}-byte limit")]
    TooLarge {
        /// The frame's size.
        bytes: usize,
    },
    /// Not UTF-8 JSON.
    #[error("the frame is not UTF-8 JSON")]
    NotJson,
    /// JSON, but not an object.
    #[error("the frame is not a JSON object")]
    NotObject,
    /// No `type`, or one that is not a string of 1 to [`MAX_TYPE_BYTES`] printable bytes, or
    /// a reply that names no request.
    #[error("the frame has no usable type")]
    Type,
    /// A `connected` that names a local protocol version other than [`PROTOCOL_VERSION`].
    #[error("the daemon does not speak local protocol version {PROTOCOL_VERSION}")]
    Version,
    /// A field the frame's type needs is missing or malformed.
    #[error("the frame's {0} is missing or malformed")]
    Field(&'static str),
}

/// Why a request was not encoded.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EncodeError {
    /// The encoded request is past [`MAX_FRAME_BYTES`]; the daemon would close the line.
    #[error("the request is {bytes} bytes, past the {MAX_FRAME_BYTES}-byte limit")]
    TooLarge {
        /// The encoded size.
        bytes: usize,
    },
    /// The payload did not serialize.
    #[error("the request did not serialize: {0}")]
    Json(String),
}

/// Whether `text` is 1 to `max` bytes of printable ASCII, with no space. Upstream's ids are
/// UUIDs and its codes and types ASCII words, and ASCII leaves no room for a bidirectional
/// override or a zero-width character to change how an id reads.
fn printable(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && text.bytes().all(|byte| byte.is_ascii_graphic())
}

/// The value under `key`, with JSON `null` read as absent, as upstream's optional fields are.
fn present<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    map.get(key).filter(|value| !value.is_null())
}

macro_rules! bounded_id {
    ($(#[$doc:meta])* $name:ident, $max:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            /// The id, when it is 1 to its limit's bytes with no control character.
            #[must_use]
            pub fn parse(text: &str) -> Option<Self> {
                printable(text, $max).then(|| Self(text.to_owned()))
            }

            /// The id as the daemon wrote it.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

bounded_id!(
    /// A machine as the daemon names it (`machineId`).
    MachineId,
    MAX_ID_BYTES
);
bounded_id!(
    /// An agent, a harness in upstream's words (`agentId`).
    AgentId,
    MAX_ID_BYTES
);
bounded_id!(
    /// A request's id: Eileen's own for its requests, the daemon's for a question.
    RequestId,
    MAX_ID_BYTES
);
bounded_id!(
    /// A refusal's code, such as `SPAWN_LIMIT` or `STALE_QUESTION`.
    Code,
    MAX_ID_BYTES
);

impl Code {
    /// [`UNREADABLE_ERROR`]: the code of a refusal whose own code is missing or unusable.
    #[must_use]
    pub fn unreadable() -> Self {
        Self(UNREADABLE_ERROR.to_owned())
    }
}

bounded_id!(
    /// A frame or request type, such as `agents_list`, or a tool feature's name.
    Kind,
    MAX_TYPE_BYTES
);

/// What an agent is doing, as a watch says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    /// A turn is running.
    Working,
    /// Its turn ended and it waits for input.
    Idle,
    /// The daemon cannot tell, or said a state this version does not know.
    Unknown,
}

impl Activity {
    /// The activity a state word names; a word this version does not know is [`Self::Unknown`].
    #[must_use]
    pub fn from_word(word: &str) -> Self {
        match word {
            "working" => Self::Working,
            "idle" => Self::Idle,
            _ => Self::Unknown,
        }
    }
}

/// How the daemon answered a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The payload, without its `requestId`.
    Answer(Map<String, Value>),
    /// The payload's `error`, with its `message` or `detail` cut to [`MAX_MESSAGE_BYTES`].
    Refused {
        /// The refusal's code.
        code: Code,
        /// What the daemon said about it, when it said anything.
        message: Option<String>,
    },
}

/// A `<type>_result` frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// The request it answers, its type without `_result`.
    pub request: Kind,
    /// The request's id.
    pub id: RequestId,
    /// The answer or the refusal.
    pub outcome: Outcome,
}

/// One frame from the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// `connected`: the daemon took the `machine_select`, at [`PROTOCOL_VERSION`], or with no
    /// version when the line reaches another machine, whose relay makes its own `connected`.
    Connected {
        /// The machine the line reaches.
        machine: MachineId,
        /// What a tool may ask of this daemon that an older one would ignore.
        features: Vec<Kind>,
    },
    /// `machine_select_error`: the machine named is not reachable now.
    MachineUnavailable {
        /// Why, `MACHINE_UNAVAILABLE` when the daemon did not say.
        code: Code,
    },
    /// `frame_too_large`: the daemon refused a request past its limit and closes the line.
    TooLarge {
        /// The request's size.
        bytes: u64,
        /// The daemon's limit.
        limit: u64,
    },
    /// The answer to a request.
    Reply(Reply),
    /// `agent_activity`: an agent's activity changed.
    Activity {
        /// The agent.
        agent: AgentId,
        /// Its activity now.
        state: Activity,
    },
    /// `turn_ended`: an agent's turn ended.
    TurnEnded {
        /// The agent.
        agent: AgentId,
        /// Its activity now, idle when the daemon did not say.
        state: Activity,
        /// A turn no one asked for, such as a specialist's.
        subagent: bool,
    },
    /// `commander_question`: an agent asks the person something.
    QuestionOpened {
        /// The agent.
        agent: AgentId,
        /// The question's id, which an answer names.
        request: RequestId,
    },
    /// `commander_question_close`: the question was answered or went away.
    QuestionClosed {
        /// The agent.
        agent: AgentId,
        /// The question's id.
        request: RequestId,
    },
    /// `commander_questions_open`: every question still open, after the ones just sent.
    QuestionsOpen {
        /// Their ids, at most [`MAX_OPEN_QUESTIONS`].
        requests: Vec<RequestId>,
    },
    /// `agent_synced`: an agent started, failed to start, or its hold changed.
    Synced {
        /// The agent.
        agent: AgentId,
    },
    /// `agent_deleted`: the agent is gone.
    Deleted {
        /// The agent.
        agent: AgentId,
    },
    /// Any other type, named and not read.
    Other {
        /// The frame's type.
        kind: Kind,
    },
}

/// Reads one frame the daemon sent.
pub fn parse(bytes: &[u8]) -> Result<Frame, ParseError> {
    if bytes.len() > MAX_DAEMON_FRAME_BYTES {
        return Err(ParseError::TooLarge { bytes: bytes.len() });
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|_| ParseError::NotJson)?;
    let Value::Object(object) = value else { return Err(ParseError::NotObject) };
    let kind = present(&object, "type").and_then(Value::as_str).ok_or(ParseError::Type)?;
    let kind = Kind::parse(kind).ok_or(ParseError::Type)?;
    let empty = Map::new();
    let payload = match present(&object, "payload") {
        None => &empty,
        Some(Value::Object(payload)) => payload,
        Some(_) => return Err(ParseError::Field("payload")),
    };
    let agent = || agent_of(&object, payload);
    let frame = match kind.as_str() {
        "connected" => connected(payload)?,
        "machine_select_error" => {
            Frame::MachineUnavailable { code: code_or(payload, "error", MACHINE_UNAVAILABLE)? }
        }
        "frame_too_large" => Frame::TooLarge {
            bytes: present(payload, "bytes")
                .and_then(Value::as_u64)
                .ok_or(ParseError::Field("bytes"))?,
            limit: present(payload, "limit")
                .and_then(Value::as_u64)
                .ok_or(ParseError::Field("limit"))?,
        },
        "agent_activity" => Frame::Activity { agent: agent()?, state: activity(payload)? },
        "turn_ended" => Frame::TurnEnded {
            agent: agent()?,
            state: activity(payload).unwrap_or(Activity::Idle),
            subagent: present(payload, "subagent").and_then(Value::as_bool).unwrap_or(false),
        },
        "commander_question" => {
            Frame::QuestionOpened { agent: agent()?, request: request_id(payload)? }
        }
        "commander_question_close" => {
            Frame::QuestionClosed { agent: agent()?, request: request_id(payload)? }
        }
        "commander_questions_open" => Frame::QuestionsOpen { requests: open_questions(payload)? },
        "agent_synced" => Frame::Synced { agent: agent()? },
        "agent_deleted" => Frame::Deleted { agent: agent()? },
        other => match other.strip_suffix(RESULT_SUFFIX) {
            Some(request) => reply(request, payload)?,
            None => Frame::Other { kind },
        },
    };
    Ok(frame)
}

fn connected(payload: &Map<String, Value>) -> Result<Frame, ParseError> {
    let version = present(payload, "localProtocolVersion");
    if version.is_some_and(|version| version.as_u64() != Some(PROTOCOL_VERSION)) {
        return Err(ParseError::Version);
    }
    let machine = present(payload, "machineId")
        .and_then(Value::as_str)
        .and_then(MachineId::parse)
        .ok_or(ParseError::Field("machineId"))?;
    let features = present(payload, "features")
        .and_then(Value::as_array)
        .map(|names| {
            names
                .iter()
                .filter_map(Value::as_str)
                .filter_map(Kind::parse)
                .take(MAX_FEATURES)
                .collect()
        })
        .unwrap_or_default();
    Ok(Frame::Connected { machine, features })
}

/// The agent a pushed frame is about: its top-level `agentId`, else its payload's. Two that
/// differ are malformed.
fn agent_of(
    object: &Map<String, Value>,
    payload: &Map<String, Value>,
) -> Result<AgentId, ParseError> {
    let read = |value: Option<&Value>| -> Result<Option<AgentId>, ParseError> {
        value
            .map(|value| {
                value.as_str().and_then(AgentId::parse).ok_or(ParseError::Field("agentId"))
            })
            .transpose()
    };
    match (read(present(object, "agentId"))?, read(present(payload, "agentId"))?) {
        (Some(top), Some(inner)) if top != inner => Err(ParseError::Field("agentId")),
        (Some(agent), _) | (None, Some(agent)) => Ok(agent),
        (None, None) => Err(ParseError::Field("agentId")),
    }
}

/// A watch's `state`, or a window's `activity.state`.
fn activity(payload: &Map<String, Value>) -> Result<Activity, ParseError> {
    let nested = || present(payload, "activity")?.as_object().and_then(|a| present(a, "state"));
    present(payload, "state")
        .or_else(nested)
        .and_then(Value::as_str)
        .map(Activity::from_word)
        .ok_or(ParseError::Field("state"))
}

fn request_id(payload: &Map<String, Value>) -> Result<RequestId, ParseError> {
    present(payload, "requestId")
        .and_then(Value::as_str)
        .and_then(RequestId::parse)
        .ok_or(ParseError::Field("requestId"))
}

fn open_questions(payload: &Map<String, Value>) -> Result<Vec<RequestId>, ParseError> {
    let field = ParseError::Field("requestIds");
    let ids =
        present(payload, "requestIds").and_then(Value::as_array).ok_or_else(|| field.clone())?;
    if ids.len() > MAX_OPEN_QUESTIONS {
        return Err(field);
    }
    ids.iter()
        .map(|id| id.as_str().and_then(RequestId::parse).ok_or_else(|| field.clone()))
        .collect()
}

/// A code under `key`, else `default` when the key is missing.
fn code_or(
    payload: &Map<String, Value>,
    key: &'static str,
    default: &str,
) -> Result<Code, ParseError> {
    let text = match present(payload, key) {
        None => default,
        Some(value) => value.as_str().ok_or(ParseError::Field(key))?,
    };
    Code::parse(text).ok_or(ParseError::Field(key))
}

/// A reply settles its request whenever it names one: a refusal whose `error` is not a usable
/// code is [`UNREADABLE_ERROR`], so its caller is not left waiting for a deadline.
fn reply(request: &str, payload: &Map<String, Value>) -> Result<Frame, ParseError> {
    let request = Kind::parse(request).ok_or(ParseError::Type)?;
    let id = request_id(payload)?;
    let outcome = if let Some(error) = present(payload, "error") {
        let code = error.as_str().and_then(Code::parse);
        let code = code.unwrap_or_else(Code::unreadable);
        let message = ["message", "detail"]
            .iter()
            .find_map(|key| present(payload, key)?.as_str())
            .map(|text| clip(text, MAX_MESSAGE_BYTES).to_owned());
        Outcome::Refused { code, message }
    } else {
        let mut answer = payload.clone();
        answer.remove("requestId");
        Outcome::Answer(answer)
    };
    Ok(Frame::Reply(Reply { request, id, outcome }))
}

/// The longest start of `text` within `max` bytes that ends on a character boundary.
fn clip(text: &str, max: usize) -> &str {
    text.get(..text.floor_char_boundary(max)).unwrap_or_default()
}

/// The first frame Eileen sends: it selects `machine` and introduces Eileen as a tool, so the
/// daemon never counts it as a person looking.
#[must_use]
pub fn machine_select(machine: &MachineId) -> String {
    let frame = serde_json::json!({
        "type": "machine_select",
        "payload": {
            "machineId": machine.as_str(),
            "localProtocolVersion": PROTOCOL_VERSION,
            "tool": true,
        },
    });
    frame.to_string()
}

/// A request of type `kind` with `id` set as its payload's `requestId`, replacing any there.
pub fn request(
    kind: &Kind,
    id: &RequestId,
    mut payload: Map<String, Value>,
) -> Result<String, EncodeError> {
    payload.insert("requestId".to_owned(), Value::String(id.as_str().to_owned()));
    let mut frame = Map::new();
    frame.insert("type".to_owned(), Value::String(kind.as_str().to_owned()));
    frame.insert("payload".to_owned(), Value::Object(payload));
    let text =
        serde_json::to_string(&frame).map_err(|error| EncodeError::Json(error.to_string()))?;
    if text.len() > MAX_FRAME_BYTES {
        return Err(EncodeError::TooLarge { bytes: text.len() });
    }
    Ok(text)
}

/// Eileen's request ids, `eileen-1`, `eileen-2` and so on, in the order asked: a counter, so
/// a recorded session replays with the same ids.
#[derive(Debug, Default)]
pub struct RequestIds {
    last: u64,
}

impl RequestIds {
    /// The next id.
    pub fn next_id(&mut self) -> RequestId {
        self.last = self.last.wrapping_add(1);
        RequestId(format!("eileen-{}", self.last))
    }
}

#[cfg(test)]
mod tests;
