//! The requests behind the Mesh tools of D91 and their answers, typed: list a machine's agents,
//! start one with a named engine, follow its start, give it words, answer its question, read
//! its recaps, watch it and close it.
//!
//! Each request builds its payload as upstream's own clients do (`agentClient/commands.ts`,
//! `lib/newCommand.ts` and `core/wifiAgents.ts` at upstream e03f8ba3) and is refused before it is
//! sent when the daemon would refuse it for its form. Each answer is read from a reply's
//! [`Outcome::Answer`] in the shape the daemon's handler sends; a refusal stays a
//! [`wire::Outcome::Refused`] for the caller. What an answer holds is untrusted: every text is
//! cut to its limit, an id that does not fit is dropped rather than cut, and every list is
//! bounded.
//!
//! [`Outcome::Answer`]: wire::Outcome::Answer

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::wire::{
    self, Activity, AgentId, Code, EncodeError, Kind, MAX_ID_BYTES, RequestId, RequestIds,
};

/// The most agents one `agents_list` answer may hold; a larger answer is refused, not cut.
pub const MAX_AGENTS: usize = 1024;
/// The longest agent name or title kept.
pub const MAX_NAME_BYTES: usize = 200;
/// The longest recap, ask, reason or detail kept.
pub const MAX_TEXT_BYTES: usize = 4096;
/// The most recaps or asks `agent_recent` returns: the daemon's own ceiling.
pub const MAX_RECENT: u8 = 5;
/// The most agents one watch may name: the daemon's `TOOL_WATCH_MAX_AGENTS`.
pub const MAX_WATCHED: usize = 8;
/// The most questions one answer may answer, within the daemon's 14 steps.
pub const MAX_ANSWERS: usize = 8;
/// The longest answer to one question: the daemon's `ANSWER_BYTES_MAX`.
pub const MAX_ANSWER_BYTES: usize = 4096;
/// The longest first task, in UTF-16 code units once trimmed, as the daemon counts it
/// (`MAX_FIRST_PROMPT_CHARS`).
pub const MAX_PROMPT_UNITS: usize = 2000;
/// The shortest wait an input may name, in milliseconds (`deliveries.ts` `ACK_MIN_MS`).
pub const MIN_WAIT_MS: u32 = 1_000;
/// The longest wait an input may name, in milliseconds (`ACK_MAX_MS`). The daemon moves a
/// wait outside these bounds to the nearer one, so a caller's own deadline would no longer
/// match its answer; such a request is not built.
pub const MAX_WAIT_MS: u32 = 120_000;

/// The engines upstream starts, without its plain terminal (`engines/types.ts` `ENGINES`).
const ENGINES: [&str; 16] = [
    "claude",
    "codex",
    "cursor",
    "opencode",
    "pi",
    "omp",
    "hermes",
    "commandcode",
    "devin",
    "muse",
    "amp",
    "kilo",
    "grok",
    "agy",
    "copilot",
    "openclaw",
];

/// Why an answer could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AnswerError {
    /// A field the answer needs is missing or malformed.
    #[error("the answer's {0} is missing or malformed")]
    Field(&'static str),
    /// A list past its limit.
    #[error("the answer's {0} holds more than its limit")]
    TooMany(&'static str),
}

/// Why a request could not be built.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RequestError {
    /// A value outside what the daemon accepts.
    #[error("the request's {0} is out of range")]
    Range(&'static str),
    /// The encoded request is past the daemon's limit.
    #[error(transparent)]
    Encode(#[from] EncodeError),
}

/// An engine upstream can start, such as `claude` or `codex`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Engine(&'static str);

impl Engine {
    /// Claude Code, the route Claude.
    pub const CLAUDE: Self = Self("claude");
    /// Codex, the route Codex.
    pub const CODEX: Self = Self("codex");

    /// The engine upstream knows by `name`, never its plain terminal.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        ENGINES.iter().find(|known| **known == name).map(|known| Self(known))
    }

    /// The engine's name as upstream writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

/// The id that makes a start idempotent and follows it: 16 to 96 of `A-Z`, `a-z`, `0-9`, `_`
/// and `-`, the daemon's rule (`agentCreationReceipt.ts` `validCreationId`). The daemon keeps a
/// receipt of every start across restarts of either side, and a known id answers with that
/// start's outcome instead of starting another, so an id is never reused.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CreationId(String);

impl CreationId {
    /// The id, when it fits the daemon's rule.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let fits = (16..=96).contains(&text.len())
            && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
        fits.then(|| Self(text.to_owned()))
    }

    /// A new id, `eileen-` and 32 hex digits of `nonce`: sixteen bytes the caller draws from the
    /// OS's generator for this start alone.
    #[must_use]
    pub fn from_nonce(nonce: [u8; 16]) -> Self {
        Self(format!("eileen-{}", hex(&nonce)))
    }

    /// The id as it is sent.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An input's own id: `program:` and a UUID, the only form the daemon keeps
/// (`deliveries.ts` `PROGRAM_INPUT_ID`). With any other it picks an id of its own, and an
/// input whose answer was lost could not be followed.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InputId(String);

impl InputId {
    /// A new id from `nonce`, sixteen bytes the caller draws from the OS's generator for this
    /// input alone, as a version 4 UUID.
    #[must_use]
    pub fn from_nonce(mut nonce: [u8; 16]) -> Self {
        nonce[6] = nonce[6] & 0x0f | 0x40;
        nonce[8] = nonce[8] & 0x3f | 0x80;
        let digits = hex(&nonce);
        let part = |from: usize, to: usize| digits.get(from..to).unwrap_or_default();
        Self(format!(
            "program:{}-{}-{}-{}-{}",
            part(0, 8),
            part(8, 12),
            part(12, 16),
            part(16, 20),
            part(20, 32)
        ))
    }

    /// The id as it is sent.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Lowercase hex, two digits a byte.
fn hex(bytes: &[u8]) -> String {
    let digit =
        |nibble: u8| char::from(if nibble < 10 { b'0' + nibble } else { b'a' + nibble - 10 });
    bytes.iter().flat_map(|byte| [digit(byte >> 4), digit(byte & 0x0f)]).collect()
}

/// Where a new agent works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A folder on that machine, absolute as that machine writes it.
    Folder(String),
    /// A new project folder the daemon makes and trusts, named or not, so the engine asks no
    /// one to trust it.
    NewProject(Option<String>),
}

/// One request, as Eileen asks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// `agents_list`: the machine's agents, the stopped ones too when asked.
    ListAgents {
        /// Whether stopped agents are listed.
        include_stopped: bool,
    },
    /// `agent_create`: start an agent. The answer can come before the start ends; follow it
    /// with [`Request::CreateStatus`] by the same creation id.
    Create {
        /// What to start.
        engine: Engine,
        /// Where it works.
        place: Place,
        /// Its name, when Eileen gives one.
        name: Option<String>,
        /// Its first task, at most [`MAX_PROMPT_UNITS`] once trimmed.
        prompt: Option<String>,
        /// The id that makes the start idempotent and follows it.
        creation: CreationId,
    },
    /// `agent_create_status`: what became of a start.
    CreateStatus {
        /// The start's creation id.
        creation: CreationId,
    },
    /// `input_ack`: type words into an agent and say whether it took them.
    Tell {
        /// The agent.
        agent: AgentId,
        /// The words, not blank.
        text: String,
        /// The id the input is followed by, even when no answer comes.
        input: InputId,
        /// How long the daemon may wait for the words to be typed, in milliseconds, from
        /// [`MIN_WAIT_MS`] to [`MAX_WAIT_MS`].
        ack_ms: u32,
        /// How long it may then wait for the turn to start, in the same bounds.
        taken_ms: u32,
    },
    /// `question_response`: answer the question an agent asked. Its request id is the
    /// question's own. It never answers a permission prompt: the daemon refuses those from
    /// here and the person answers them on that machine.
    Answer {
        /// The agent.
        agent: AgentId,
        /// The question's id, from its `commander_question`.
        question: RequestId,
        /// Each question's words, exactly as the daemon gave them, and the answer chosen. The
        /// daemon matches an answer to a question by those words.
        answers: BTreeMap<String, String>,
    },
    /// `agent_recent`: an agent's last recaps and the person's last asks.
    Recent {
        /// The agent.
        agent: AgentId,
        /// How many of each, 1 to [`MAX_RECENT`].
        count: u8,
    },
    /// `agents_watch`: push changes of these agents to this connection, in place of what it
    /// watched; none ends the watch.
    Watch {
        /// At most [`MAX_WATCHED`] agents.
        agents: Vec<AgentId>,
    },
    /// `agent_close`: stop an agent and keep its conversation.
    Close {
        /// The agent.
        agent: AgentId,
        /// Its session and start, as its row gave them ([`AgentRow::row`]), so the daemon
        /// closes that one only.
        row: (String, String),
        /// Close it even while it works.
        now: bool,
    },
}

impl Request {
    /// The request's type.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::ListAgents { .. } => "agents_list",
            Self::Create { .. } => "agent_create",
            Self::CreateStatus { .. } => "agent_create_status",
            Self::Tell { .. } => "input_ack",
            Self::Answer { .. } => "question_response",
            Self::Recent { .. } => "agent_recent",
            Self::Watch { .. } => "agents_watch",
            Self::Close { .. } => "agent_close",
        }
    }

    /// Encodes the request with its id: the next of `ids`, or the question's for an answer.
    pub fn encode(&self, ids: &mut RequestIds) -> Result<(RequestId, String), RequestError> {
        let Value::Object(payload) = self.payload()? else {
            return Err(RequestError::Range("payload"));
        };
        let id =
            if let Self::Answer { question, .. } = self { question.clone() } else { ids.next_id() };
        let kind = Kind::parse(self.kind()).ok_or(RequestError::Range("kind"))?;
        let text = wire::request(&kind, &id, payload)?;
        Ok((id, text))
    }

    fn payload(&self) -> Result<Value, RequestError> {
        Ok(match self {
            Self::ListAgents { include_stopped } => json!({ "includeStopped": include_stopped }),
            Self::Create { engine, place, name, prompt, creation } => {
                create(*engine, place, name.as_deref(), prompt.as_deref(), creation)?
            }
            Self::CreateStatus { creation } => json!({ "creationId": creation.as_str() }),
            Self::Tell { agent, text, input, ack_ms, taken_ms } => {
                if text.trim().is_empty() {
                    return Err(RequestError::Range("text"));
                }
                for (wait, name) in [(ack_ms, "ack_ms"), (taken_ms, "taken_ms")] {
                    if !(MIN_WAIT_MS..=MAX_WAIT_MS).contains(wait) {
                        return Err(RequestError::Range(name));
                    }
                }
                json!({
                    "agentId": agent.as_str(), "text": text, "ackMs": ack_ms,
                    "takenMs": taken_ms, "inputId": input.as_str(),
                })
            }
            Self::Answer { agent, answers, .. } => {
                let too_long = answers.values().any(|answer| answer.len() > MAX_ANSWER_BYTES);
                if answers.is_empty() || answers.len() > MAX_ANSWERS || too_long {
                    return Err(RequestError::Range("answers"));
                }
                // Missing, the daemon reads `allowPermissions` as true and would key an answer
                // into an engine's permission prompt; upstream's own automated client sends
                // false, and so does Eileen, always.
                json!({ "agentId": agent.as_str(), "answers": answers, "allowPermissions": false })
            }
            Self::Recent { agent, count } => {
                if !(1..=MAX_RECENT).contains(count) {
                    return Err(RequestError::Range("count"));
                }
                json!({ "agentId": agent.as_str(), "n": count })
            }
            Self::Watch { agents } => {
                if agents.len() > MAX_WATCHED {
                    return Err(RequestError::Range("agents"));
                }
                let ids: Vec<&str> = agents.iter().map(AgentId::as_str).collect();
                json!({ "agentIds": ids })
            }
            Self::Close { agent, row: (session, created), now } => json!({
                "agentId": agent.as_str(), "sessionId": session, "createdAt": created,
                "mode": if *now { "now" } else { "idle" },
            }),
        })
    }
}

/// An `agent_create` payload, refused when the daemon would refuse its form.
fn create(
    engine: Engine,
    place: &Place,
    name: Option<&str>,
    prompt: Option<&str>,
    creation: &CreationId,
) -> Result<Value, RequestError> {
    let mut payload = Map::new();
    payload.insert("engine".to_owned(), json!(engine.as_str()));
    match place {
        Place::Folder(folder) if absolute(folder) => {
            payload.insert("cwd".to_owned(), json!(folder));
        }
        Place::Folder(_) => return Err(RequestError::Range("place")),
        Place::NewProject(project) => {
            payload.insert("projectSource".to_owned(), json!("new"));
            if let Some(project) = project {
                payload.insert("projectName".to_owned(), json!(project));
            }
        }
    }
    // No permission mode: the agent starts with its owner's own settings on that machine, as
    // upstream's `harness new` does when none is typed.
    payload.insert("bypassPermission".to_owned(), json!(false));
    if let Some(prompt) = prompt {
        if prompt.trim().encode_utf16().count() > MAX_PROMPT_UNITS {
            return Err(RequestError::Range("prompt"));
        }
        payload.insert("prompt".to_owned(), json!(prompt));
    }
    if let Some(name) = name {
        payload.insert("name".to_owned(), json!(name));
    }
    payload.insert("creationId".to_owned(), json!(creation.as_str()));
    Ok(Value::Object(payload))
}

/// Whether `folder` is absolute on macOS, Linux or Windows, whichever the machine runs: the
/// daemon refuses a relative `cwd`.
const fn absolute(folder: &str) -> bool {
    match folder.as_bytes() {
        [b'/' | b'\\', ..] => true,
        [drive, b':', b'\\' | b'/', ..] => drive.is_ascii_alphabetic(),
        _ => false,
    }
}

/// The value under `key`, `null` read as absent.
fn present<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    map.get(key).filter(|value| !value.is_null())
}

/// The text under `key`, cut to `max` bytes.
fn text(map: &Map<String, Value>, key: &str, max: usize) -> Option<String> {
    present(map, key).and_then(Value::as_str).map(|text| clip(text, max).to_owned())
}

/// The text under `key` when it is at most `max` bytes: an id, which cut would name another.
fn whole(map: &Map<String, Value>, key: &str, max: usize) -> Option<String> {
    present(map, key).and_then(Value::as_str).filter(|text| text.len() <= max).map(str::to_owned)
}

fn clip(text: &str, max: usize) -> &str {
    text.get(..text.floor_char_boundary(max)).unwrap_or_default()
}

/// One agent as `agents_list` lists it, the fields the Mesh tools read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRow {
    /// Its id.
    pub id: AgentId,
    /// Its name.
    pub name: String,
    /// What it runs, as upstream names the engine; an engine this version does not know is
    /// kept by its word.
    pub engine: String,
    /// The registry's status word, such as `active` or `stopped`.
    pub status: String,
    /// What it is doing.
    pub activity: Activity,
    /// Its session and start, which a close names; none when either is missing or longer
    /// than an id.
    pub row: Option<(String, String)>,
    /// Still starting.
    pub starting: bool,
}

/// Reads an `agents_list` answer. A row that is not an object or has no usable id is left
/// out: no tool could name it.
pub fn agents(answer: &Map<String, Value>) -> Result<Vec<AgentRow>, AnswerError> {
    let rows = present(answer, "agents").and_then(Value::as_array);
    let rows = rows.ok_or(AnswerError::Field("agents"))?;
    if rows.len() > MAX_AGENTS {
        return Err(AnswerError::TooMany("agents"));
    }
    Ok(rows.iter().filter_map(Value::as_object).filter_map(agent_row).collect())
}

fn agent_row(row: &Map<String, Value>) -> Option<AgentRow> {
    let id = present(row, "id").and_then(Value::as_str).and_then(AgentId::parse)?;
    let word = |key| text(row, key, MAX_ID_BYTES).unwrap_or_default();
    let state = present(row, "activity")
        .and_then(Value::as_object)
        .and_then(|activity| present(activity, "state")?.as_str());
    let session = whole(row, "sessionId", MAX_ID_BYTES);
    let created = whole(row, "createdAt", MAX_ID_BYTES);
    Some(AgentRow {
        id,
        name: text(row, "name", MAX_NAME_BYTES).unwrap_or_default(),
        engine: word("engine"),
        status: word("status"),
        activity: state.map_or(Activity::Unknown, Activity::from_word),
        row: session.zip(created),
        starting: present(row, "starting").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// What became of a start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Creation {
    /// It started as this agent.
    Created(AgentId),
    /// It started as this agent, but the daemon no longer finds the agent's row.
    Unavailable(AgentId),
    /// It was refused once the start was recorded, such as `PROJECT_EXISTS`: safe to correct
    /// the choices and start again under a new id.
    Failed {
        /// The daemon's code, or [`wire::UNREADABLE_ERROR`] when it gave no usable one.
        code: Code,
        /// What it said of it, cut to [`MAX_TEXT_BYTES`].
        detail: String,
    },
    /// It waits its turn; `installing` when the machine is installing its engine first.
    Pending {
        /// The machine installs the engine before the start.
        installing: bool,
    },
    /// The daemon cannot say yet whether it started.
    Unconfirmed,
    /// The daemon has no start by that id.
    Missing,
    /// It was cancelled before it started.
    Cancelled,
}

/// Reads an `agent_create` or `agent_create_status` answer. A start refused before it was
/// recorded, for its form, arrives as a refusal instead.
pub fn creation(answer: &Map<String, Value>) -> Result<Creation, AnswerError> {
    let state = present(answer, "state").and_then(Value::as_str);
    let agent_under = |object: Option<&Map<String, Value>>, key| {
        object.and_then(|object| present(object, key)?.as_str()).and_then(AgentId::parse)
    };
    match state.ok_or(AnswerError::Field("state"))? {
        "created" => agent_under(present(answer, "agent").and_then(Value::as_object), "id")
            .map(Creation::Created)
            .ok_or(AnswerError::Field("agent")),
        "unavailable" => agent_under(Some(answer), "createdAgentId")
            .map(Creation::Unavailable)
            .ok_or(AnswerError::Field("createdAgentId")),
        "failed" => {
            let failure = present(answer, "failure").and_then(Value::as_object);
            let code = failure.and_then(|failure| present(failure, "code")?.as_str());
            let detail = failure.and_then(|failure| {
                text(failure, "detail", MAX_TEXT_BYTES)
                    .or_else(|| text(failure, "reason", MAX_TEXT_BYTES))
            });
            Ok(Creation::Failed {
                code: code.and_then(Code::parse).unwrap_or_else(Code::unreadable),
                detail: detail.unwrap_or_default(),
            })
        }
        "pending" => {
            let held = present(answer, "held").and_then(Value::as_object);
            let service = held.and_then(|held| present(held, "service")?.as_str());
            Ok(Creation::Pending { installing: service == Some("install") })
        }
        "unconfirmed" => Ok(Creation::Unconfirmed),
        "missing" => Ok(Creation::Missing),
        "cancelled" => Ok(Creation::Cancelled),
        _ => Err(AnswerError::Field("state")),
    }
}

/// What became of words given to an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// The agent took them and its turn started.
    Taken,
    /// Nothing was taken, for this reason; `may_be_typed` when the words may sit in its box.
    Rejected {
        /// The daemon's reason, such as `agent_gone` or `enter_withheld`.
        reason: String,
        /// The words may be in its box, so they must not be sent again.
        may_be_typed: bool,
    },
    /// Nothing was typed in time, and the daemon cancelled the input.
    Cancelled,
    /// They may have been typed but no turn was seen to start: follow, never send again.
    Unconfirmed,
}

/// Reads an `input_ack` answer.
pub fn input(answer: &Map<String, Value>) -> Result<Input, AnswerError> {
    let state = present(answer, "state").and_then(Value::as_str);
    let reason = text(answer, "reason", MAX_TEXT_BYTES).unwrap_or_default();
    Ok(match state.ok_or(AnswerError::Field("state"))? {
        "taken" => Input::Taken,
        "rejected" => {
            let may_be_typed =
                reason.starts_with("enter_withheld") || reason.starts_with("paste_failed");
            Input::Rejected { reason, may_be_typed }
        }
        "timeout" if present(answer, "cancelled").and_then(Value::as_bool) == Some(true) => {
            Input::Cancelled
        }
        _ => Input::Unconfirmed,
    })
}

/// An agent's last recaps and the person's last asks, each newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Recent {
    /// What each of its last turns did, as the daemon summarised it.
    pub recaps: Vec<String>,
    /// What the person asked last.
    pub asks: Vec<String>,
}

/// Reads an `agent_recent` answer. A turn with an empty recap is told by its text, as
/// upstream's own listing tells it.
pub fn recent(answer: &Map<String, Value>) -> Result<Recent, AnswerError> {
    let list = |key: &'static str| -> Result<&Vec<Value>, AnswerError> {
        let items =
            present(answer, key).and_then(Value::as_array).ok_or(AnswerError::Field(key))?;
        if items.len() > usize::from(MAX_RECENT) {
            return Err(AnswerError::TooMany(key));
        }
        Ok(items)
    };
    let recaps = list("events")?
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|event| {
            text(event, "recap", MAX_TEXT_BYTES)
                .filter(|recap| !recap.is_empty())
                .or_else(|| text(event, "text", MAX_TEXT_BYTES))
        })
        .filter(|recap| !recap.trim().is_empty())
        .collect();
    let asks = list("asks")?
        .iter()
        .filter_map(Value::as_str)
        .filter(|ask| !ask.trim().is_empty())
        .map(|ask| clip(ask, MAX_TEXT_BYTES).to_owned())
        .collect();
    Ok(Recent { recaps, asks })
}

/// How an agent was closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// Closed, its conversation kept to resume.
    Kept,
    /// Closed, with no conversation to keep.
    WithoutConversation,
}

/// Reads an `agent_close` answer. Only `closed` says it closed: an answer that defers or
/// reports activity, which the modes Eileen sends do not ask for, is not a close.
pub fn closed(answer: &Map<String, Value>) -> Result<Closed, AnswerError> {
    if present(answer, "closed").and_then(Value::as_bool) != Some(true) {
        return Err(AnswerError::Field("closed"));
    }
    let without = present(answer, "withoutConversation").and_then(Value::as_bool) == Some(true);
    Ok(if without { Closed::WithoutConversation } else { Closed::Kept })
}

/// Reads an answer that only says yes, as `agents_watch` and `question_response` do.
pub fn ok(answer: &Map<String, Value>) -> Result<(), AnswerError> {
    if present(answer, "ok").and_then(Value::as_bool) == Some(true) {
        Ok(())
    } else {
        Err(AnswerError::Field("ok"))
    }
}

#[cfg(test)]
mod tests;
