//! The hook requests a Claude session posts to the loopback endpoint (BUILD.md sections 2.5
//! and 3.3.8, `worker_hook_payload`): the route each path names, the body each event sends,
//! read into the core's `HookRequest`, and the replies the CLI reads.
//!
//! - **Route.** `/v1/hooks/claude/<ws_id>/<event in kebab case>`, matched as written: the
//!   session comes from the path before the body is read, and an event outside section 2.5's
//!   list is no route: the two gating hooks, the bus hooks, and the receipt hooks `PostToolUse`
//!   and `InstructionsLoaded`, which the harness's settings file does not register yet.
//! - **Body.** A JSON object whose `hook_event_name` is the path's event, or it is refused.
//!   A gating hook (`PreToolUse`, `PermissionRequest`) must carry the tool's name and input,
//!   and `PreToolUse` its `tool_use_id`; a refused body blocks the call, since every gating hook
//!   is registered with `onFailure: "block"`. Every text the model or a tool wrote stays
//!   `Untrusted`. `PostToolUse` and `InstructionsLoaded` have no `HookRequest`; they are taken
//!   and acknowledged. The folder that a shell line starts in is no part of the `HookRequest`:
//!   [`working_folder`] reads it for the runtime, which looks the line's paths up from there.
//! - **Replies.** A `PreToolUse` reply is `{}` for no decision, or `ask` or `deny` with a
//!   reason; there is no way to write `allow`. Beside it can stand Eileen's own words for the
//!   model (`additionalContext`), which reads them with the result of the call. The
//!   `PermissionRequest` tripwire is always `deny`. Every other hook is acknowledged with `{}`.

use eileen_contracts::harness::{HookDecision, HookRequest, MAX_HOOK_WORDS};
use eileen_contracts::ids::{Untrusted, WorkerSessionId};
use serde_json::{Map, Value, json};

/// The path prefix every hook route starts with.
const PREFIX: &str = "/v1/hooks/claude/";

/// The hooks a session's settings file registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEvent {
    /// The tier guard.
    PreToolUse,
    /// The tripwire.
    PermissionRequest,
    /// The CLI denied a tool.
    PermissionDenied,
    /// A tool on the memory folders ran (receipts).
    PostToolUse,
    /// A tool failed.
    PostToolUseFailure,
    /// A notification.
    Notification,
    /// A subagent started.
    SubagentStart,
    /// A subagent stopped.
    SubagentStop,
    /// The session stopped.
    Stop,
    /// The session failed to stop cleanly.
    StopFailure,
    /// An instruction file loaded (receipts).
    InstructionsLoaded,
}

impl HookEvent {
    /// Every event, in the order above.
    pub const ALL: [Self; 11] = [
        Self::PreToolUse,
        Self::PermissionRequest,
        Self::PermissionDenied,
        Self::PostToolUse,
        Self::PostToolUseFailure,
        Self::Notification,
        Self::SubagentStart,
        Self::SubagentStop,
        Self::Stop,
        Self::StopFailure,
        Self::InstructionsLoaded,
    ];

    /// The CLI's name for it, as a body's `hook_event_name` gives it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::PreToolUse => "PreToolUse",
            Self::PermissionRequest => "PermissionRequest",
            Self::PermissionDenied => "PermissionDenied",
            Self::PostToolUse => "PostToolUse",
            Self::PostToolUseFailure => "PostToolUseFailure",
            Self::Notification => "Notification",
            Self::SubagentStart => "SubagentStart",
            Self::SubagentStop => "SubagentStop",
            Self::Stop => "Stop",
            Self::StopFailure => "StopFailure",
            Self::InstructionsLoaded => "InstructionsLoaded",
        }
    }

    /// Its last path segment, the name in kebab case.
    #[must_use]
    pub const fn segment(self) -> &'static str {
        match self {
            Self::PreToolUse => "pre-tool-use",
            Self::PermissionRequest => "permission-request",
            Self::PermissionDenied => "permission-denied",
            Self::PostToolUse => "post-tool-use",
            Self::PostToolUseFailure => "post-tool-use-failure",
            Self::Notification => "notification",
            Self::SubagentStart => "subagent-start",
            Self::SubagentStop => "subagent-stop",
            Self::Stop => "stop",
            Self::StopFailure => "stop-failure",
            Self::InstructionsLoaded => "instructions-loaded",
        }
    }

    /// Whether the CLI waits on its answer before a tool runs.
    #[must_use]
    pub const fn gating(self) -> bool {
        matches!(self, Self::PreToolUse | Self::PermissionRequest)
    }
}

/// The session and event a hook path names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookRoute {
    /// The session, from the path.
    pub session: WorkerSessionId,
    /// The event, from the path.
    pub event: HookEvent,
}

/// The hook route `path` names, if it names one.
#[must_use]
pub fn route(path: &str) -> Option<HookRoute> {
    let (written, segment) = path.strip_prefix(PREFIX)?.split_once('/')?;
    let event = HookEvent::ALL.into_iter().find(|event| event.segment() == segment)?;
    let session: WorkerSessionId = written.parse().ok()?;
    // A ULID parses whatever its case; only the spelling the registry wrote is a route.
    (session.to_string() == written).then_some(HookRoute { session, event })
}

/// Why a hook body was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BodyError {
    /// Not a JSON object.
    #[error("the body is not a JSON object")]
    NotAnObject,
    /// Its `hook_event_name` is missing or is not the path's event.
    #[error("the body's event is not the path's")]
    WrongEvent,
    /// A field the event needs is missing or has the wrong type.
    #[error("the body has no valid {0}")]
    Field(&'static str),
}

/// Reads the body of a hook for `event` into the core's request, numbered `request` when the
/// event is a gating one. `Ok(None)` for an event with no `HookRequest`.
///
/// # Errors
///
/// The [`BodyError`] that refuses it.
pub fn parse_body(
    event: HookEvent,
    request: u64,
    body: &[u8],
) -> Result<Option<HookRequest>, BodyError> {
    let Ok(Value::Object(body)) = serde_json::from_slice::<Value>(body) else {
        return Err(BodyError::NotAnObject);
    };
    if body.get("hook_event_name").and_then(Value::as_str) != Some(event.name()) {
        return Err(BodyError::WrongEvent);
    }
    let parsed = match event {
        HookEvent::PreToolUse => HookRequest::PreToolUse {
            request,
            tool_name: text(&body, "tool_name")?,
            tool_input: Untrusted::new(input(&body)?),
            tool_use_id: text(&body, "tool_use_id")?,
            paths: Vec::new(),
            git: Vec::new(),
            urls: Vec::new(),
        },
        HookEvent::PermissionRequest => HookRequest::PermissionRequest {
            request,
            tool_name: text(&body, "tool_name")?,
            tool_input: Untrusted::new(input(&body)?),
            tool_use_id: optional_text(&body, "tool_use_id")?,
        },
        HookEvent::PermissionDenied => {
            HookRequest::PermissionDenied { tool_name: text(&body, "tool_name")? }
        }
        HookEvent::PostToolUseFailure => HookRequest::PostToolUseFailure {
            tool_name: text(&body, "tool_name")?,
            error: Untrusted::new(loose_text(&body, "error")),
        },
        HookEvent::Notification => HookRequest::Notification {
            kind: optional_text(&body, "notification_type")?.unwrap_or_default(),
            message: Untrusted::new(loose_text(&body, "message")),
        },
        HookEvent::SubagentStart => HookRequest::SubagentStart,
        HookEvent::SubagentStop => HookRequest::SubagentStop,
        HookEvent::Stop => HookRequest::Stop {
            last_message: optional_text(&body, "last_assistant_message")?.map(Untrusted::new),
        },
        HookEvent::StopFailure => {
            HookRequest::StopFailure { error: Untrusted::new(loose_text(&body, "error")) }
        }
        HookEvent::PostToolUse | HookEvent::InstructionsLoaded => return Ok(None),
    };
    Ok(Some(parsed))
}

/// The folder in which the tool of a hook's `body` runs, when the body names one.
#[must_use]
pub fn working_folder(body: &[u8]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).ok()?;
    body.get("cwd")?.as_str().map(str::to_owned)
}

fn text(body: &Map<String, Value>, field: &'static str) -> Result<String, BodyError> {
    match body.get(field) {
        Some(Value::String(text)) if !text.is_empty() => Ok(text.clone()),
        _ => Err(BodyError::Field(field)),
    }
}

fn optional_text(
    body: &Map<String, Value>,
    field: &'static str,
) -> Result<Option<String>, BodyError> {
    match body.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(BodyError::Field(field)),
    }
}

/// A field of a non-gating hook the CLI's documentation does not fix: its text, any other JSON
/// written out, or empty when it is missing.
fn loose_text(body: &Map<String, Value>, field: &str) -> String {
    match body.get(field) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn input(body: &Map<String, Value>) -> Result<Value, BodyError> {
    match body.get("tool_input") {
        Some(input @ Value::Object(_)) => Ok(input.clone()),
        _ => Err(BodyError::Field("tool_input")),
    }
}

/// The reply to a `PreToolUse` of `session`: the decision and its reason, if there is one, and the
/// words for the model, if there are any. `{}` without either.
#[must_use]
pub fn pre_tool_use_reply(session: WorkerSessionId, decision: &HookDecision) -> Vec<u8> {
    let (decided, words) = match decision {
        HookDecision::None => (None, None),
        HookDecision::Tell { words } => (None, Some(words)),
        HookDecision::Ask { reason, words } => (Some(("ask", reason)), words.as_ref()),
        HookDecision::Deny { reason } => (Some(("deny", reason)), None),
    };
    let mut output = Map::new();
    if let Some((verb, reason)) = decided {
        output.insert("permissionDecision".to_owned(), verb.into());
        output.insert("permissionDecisionReason".to_owned(), reason.as_str().into());
    }
    if let Some(words) = words {
        if may_be_told(words) {
            output.insert("additionalContext".to_owned(), words.as_str().into());
        } else {
            tracing::warn!(ws_id = %session, bytes = words.len(), "a hook's answer had no words, or too many");
        }
    }
    if output.is_empty() {
        return b"{}".to_vec();
    }
    output.insert("hookEventName".to_owned(), "PreToolUse".into());
    json!({ "hookSpecificOutput": output }).to_string().into_bytes()
}

/// Whether the words of a decision go to the model: whole or not at all, since a part of them could
/// say something else.
pub(crate) fn may_be_told(words: &str) -> bool {
    (1..=MAX_HOOK_WORDS).contains(&words.chars().count())
}

/// The tripwire's reply to a `PermissionRequest`, from any session: `deny`, with `message`.
#[must_use]
pub fn tripwire_reply(message: &str) -> Vec<u8> {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": { "behavior": "deny", "message": message },
        }
    })
    .to_string()
    .into_bytes()
}

/// The reply to a hook nothing decides: `{}`.
#[must_use]
pub fn acknowledged() -> Vec<u8> {
    b"{}".to_vec()
}
