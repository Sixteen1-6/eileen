//! The CLI's stdio control protocol (sections 2.5 and 3.3.8): `control_request`,
//! `control_response` and `control_cancel_request` lines, which travel on the same stdio as
//! stream-json. Eileen sends a running session two requests, the interrupt and the permission
//! mode it is to be in ([`Mode`]), through [`Requests`], which numbers them and matches the CLI's
//! replies to them by `request_id`. A `can_use_tool` request is the approval
//! route WP3's contract test recorded as the fallback (`--permission-prompt-tool stdio`); v0.1
//! never answers one, and parsing it lets a session that sends one be noticed. The protocol is
//! the Agent SDK's own, not a documented interface, so the interrupt is feature-detected from
//! `system/init` before it is sent, and a mode counts only once the CLI's reply names it.

use std::mem::discriminant;

use eileen_contracts::ids::Untrusted;
use eileen_trace::Redactor;
use serde_json::Value;
use tokio::time::Instant;

use super::{
    Init, MAX_KIND_BYTES, MAX_LINE_BYTES, cut, redact_settled, redacted_input, str_at, text,
};

/// The `system/init` capability Eileen requires before it sends an interrupt, taken to mean that
/// the CLI acknowledges an interrupt with a `control_response`, which [`Requests::settle`]
/// matches. The name is chosen from the three interrupt capabilities CLI 2.1.304's `system/init`
/// lists and is not yet verified: acceptance 3's owner-run check (BUILD.md section 6.5) confirms
/// both the name and the reply.
pub const INTERRUPT_CAPABILITY: &str = "interrupt_receipt_v1";

/// The most control requests of one kind Eileen keeps open on one session, so interrupts a CLI
/// left unanswered never keep it from being told its mode. A session runs one turn at a
/// time, so more than a few open interrupts means the CLI stopped answering; the driver's
/// deadline closes each one ([`Requests::abandon`]), or the next turn's start closes them all
/// ([`Requests::abandon_interrupts`]). A request for a mode stays open until its reply or the
/// success of a later one ([`Requests::settle`]), and brings its own deadline
/// ([`Requests::mode_by`]).
pub const MAX_OPEN_REQUESTS: usize = 4;

/// The subtype of the request that puts a session in another permission mode.
pub(crate) const SET_MODE: &str = "set_permission_mode";

/// A permission mode of the CLI that Eileen puts a session in (sections 2.5 and 2.20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The CLI denies what no rule of the session's allows. Every session starts in it.
    DontAsk,
    /// The CLI's own bypass, which denies almost nothing by itself.
    Bypass,
}

impl Mode {
    /// Its name on the command line, in a control message and in `system/init`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DontAsk => "dontAsk",
            Self::Bypass => "bypassPermissions",
        }
    }

    /// The mode `name` is, `None` for one that Eileen never asks for.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        [Self::DontAsk, Self::Bypass].into_iter().find(|mode| mode.as_str() == name)
    }
}

/// The longest `request_id` a control line may carry. The CLI's are UUIDs and Eileen's are
/// `eileen_<n>`; a longer one is malformed.
pub const MAX_REQUEST_ID_BYTES: usize = 128;

/// One control line.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// A request to stop the turn in progress (what Eileen sends).
    Interrupt {
        /// The sender's id for the request.
        request_id: String,
    },
    /// The CLI asks whether a tool may run.
    CanUseTool(Box<CanUseTool>),
    /// A request of another subtype.
    Request {
        /// The sender's id for the request.
        request_id: String,
        /// Its subtype, at most [`MAX_KIND_BYTES`].
        subtype: String,
    },
    /// The answer to a request.
    Response {
        /// The request it answers.
        request_id: String,
        /// The permission mode a success names, as the one to a request for a mode does; `None`
        /// too for a mode Eileen never asks for. Nothing else of a success is kept, since the one
        /// to `initialize` holds the signed-in account.
        mode: Option<Mode>,
        /// The error, when the request failed.
        error: Option<Untrusted<String>>,
    },
    /// The sender withdrew a request it had made.
    Cancel {
        /// The request withdrawn.
        request_id: String,
    },
}

/// A `can_use_tool` request.
#[derive(Debug, Clone, PartialEq)]
pub struct CanUseTool {
    /// The CLI's id for the request.
    pub request_id: String,
    /// The tool.
    pub tool_name: String,
    /// The vendor's id for the call, the one the guard saw.
    pub tool_use_id: Option<String>,
    /// The call's input, redacted, at most [`MAX_TOOL_INPUT_BYTES`](super::MAX_TOOL_INPUT_BYTES).
    pub input: Untrusted<Value>,
    /// Why the CLI asks: the guard's reason, for a guard's `ask`.
    pub reason: Option<Untrusted<String>>,
}

/// Parses one control line.
pub fn parse(line: &[u8], redactor: &Redactor) -> Result<Message, &'static str> {
    if line.len() > MAX_LINE_BYTES {
        return Err("the line is longer than MAX_LINE_BYTES");
    }
    let value = serde_json::from_slice::<Value>(line).map_err(|_| "the line is not JSON")?;
    from_value(&value, redactor)
}

/// The interrupt request line for `request_id`, without its line ending. It checks neither the
/// session's capabilities nor [`MAX_OPEN_REQUESTS`] and records nothing as open, so it stays
/// inside the crate: [`Requests::interrupt`] is the only public way to write one.
#[must_use]
pub(crate) fn interrupt(request_id: &str) -> String {
    serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "interrupt" },
    })
    .to_string()
}

/// The line that asks under `request_id` for the session to be in `mode`, as [`interrupt`] is
/// written.
#[must_use]
pub(crate) fn set_mode(request_id: &str, mode: Mode) -> String {
    serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": SET_MODE, "mode": mode.as_str() },
    })
    .to_string()
}

/// The permission mode a success's own `response` names.
pub(crate) fn mode_in(response: &Value) -> Option<Mode> {
    response.get("mode").and_then(Value::as_str).and_then(Mode::named)
}

/// A control line already parsed as JSON.
pub(crate) fn from_value(value: &Value, redactor: &Redactor) -> Result<Message, &'static str> {
    match str_at(value, "type") {
        "control_request" => request(value, redactor),
        "control_response" => response(value, redactor),
        "control_cancel_request" => Ok(Message::Cancel { request_id: request_id(value)? }),
        _ => Err("the line is not a control message"),
    }
}

/// A `control_request`.
fn request(value: &Value, redactor: &Redactor) -> Result<Message, &'static str> {
    let request_id = request_id(value)?;
    let request = value.get("request").ok_or("a control_request without a request")?;
    let subtype = request
        .get("subtype")
        .and_then(Value::as_str)
        .ok_or("a control_request without a subtype")?;
    match subtype {
        "interrupt" => Ok(Message::Interrupt { request_id }),
        "can_use_tool" => {
            let tool_name =
                text(request, "tool_name").ok_or("a can_use_tool request without a tool_name")?;
            let input =
                request.get("input").map_or(Value::Null, |input| redacted_input(input, redactor));
            Ok(Message::CanUseTool(Box::new(CanUseTool {
                request_id,
                tool_name,
                tool_use_id: text(request, "tool_use_id"),
                input: Untrusted::new(input),
                reason: text(request, "decision_reason")
                    .map(|reason| Untrusted::new(redact_settled(&reason, redactor))),
            })))
        }
        other => {
            Ok(Message::Request { request_id, subtype: cut(other, MAX_KIND_BYTES).to_owned() })
        }
    }
}

/// A `control_response`: `success` or `error`, with the id of the request it answers.
fn response(value: &Value, redactor: &Redactor) -> Result<Message, &'static str> {
    let response = value.get("response").ok_or("a control_response without a response")?;
    let request_id = request_id(response)?;
    match str_at(response, "subtype") {
        "success" => {
            let mode = response.get("response").and_then(mode_in);
            Ok(Message::Response { request_id, mode, error: None })
        }
        "error" => {
            let error = redact_settled(&text(response, "error").unwrap_or_default(), redactor);
            Ok(Message::Response { request_id, mode: None, error: Some(Untrusted::new(error)) })
        }
        _ => Err("a control_response that is neither success nor error"),
    }
}

/// The `request_id`, which must be a string that is not empty and at most
/// [`MAX_REQUEST_ID_BYTES`].
fn request_id(value: &Value) -> Result<String, &'static str> {
    let id = value
        .get("request_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or("a control message without a request_id")?;
    if id.len() > MAX_REQUEST_ID_BYTES {
        return Err("a request_id longer than MAX_REQUEST_ID_BYTES");
    }
    Ok(id.to_owned())
}

/// Why a request was not written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SendError {
    /// No turn runs, or the CLI has not begun the one it was sent.
    #[error("no turn has begun that an interrupt could end")]
    NotBegun,
    /// The session's `system/init` does not list [`INTERRUPT_CAPABILITY`].
    #[error("the CLI's system/init does not offer {}", INTERRUPT_CAPABILITY)]
    NotOffered,
    /// [`MAX_OPEN_REQUESTS`] requests of its kind are open and unanswered.
    #[error("{} control requests of its kind are open and unanswered", MAX_OPEN_REQUESTS)]
    Full,
}

/// Why a `control_response` settled nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SettleError {
    /// The response names a request that is not open: one Eileen never sent, one already
    /// answered, one the driver abandoned at its deadline, or one for a mode that a later one's
    /// success closed. It is a protocol fault, not an ordinary line.
    #[error("a control_response to a request that is not open")]
    NotOpen,
}

/// What a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// To stop the turn in progress.
    Interrupt,
    /// To put the session in a permission mode.
    Mode {
        /// The mode.
        mode: Mode,
        /// When the CLI has to have answered.
        until: Instant,
    },
}

/// The CLI's answer to a request Eileen sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// The request it answers.
    pub request_id: String,
    /// What that asked for.
    pub ask: Ask,
    /// The permission mode a success names.
    pub mode: Option<Mode>,
    /// The error, when the request failed.
    pub error: Option<Untrusted<String>>,
}

/// The control requests Eileen has written to one session and not yet seen answered. Ids are
/// `eileen_<n>`, numbered from 1 for each session, so no clock or randomness is needed and a
/// replay writes the same lines.
#[derive(Debug, Default)]
pub struct Requests {
    /// The number of the last request written.
    sent: u64,
    /// The ids written and not yet answered or abandoned, oldest first, each with what it asks.
    open: Vec<(String, Ask)>,
}

impl Requests {
    /// The interrupt line to write to the session's stdin, without its line ending, when the
    /// session's `init` offers [`INTERRUPT_CAPABILITY`] and fewer than [`MAX_OPEN_REQUESTS`]
    /// interrupts are open. Its id stays open until [`Self::settle`] or [`Self::abandon`].
    pub fn interrupt(&mut self, init: &Init) -> Result<String, SendError> {
        if !init.offers(INTERRUPT_CAPABILITY) {
            return Err(SendError::NotOffered);
        }
        self.write(Ask::Interrupt, interrupt)
    }

    /// The line that asks for the session to be in `mode`, for which the CLI has until `until`,
    /// when fewer than [`MAX_OPEN_REQUESTS`] of these are open. No `system/init` says whether the
    /// CLI takes one, so its reply has to.
    pub fn set_mode(&mut self, mode: Mode, until: Instant) -> Result<String, SendError> {
        self.write(Ask::Mode { mode, until }, |request_id| set_mode(request_id, mode))
    }

    /// Opens the next request and gives its line.
    fn write(&mut self, ask: Ask, line: impl FnOnce(&str) -> String) -> Result<String, SendError> {
        let its_kind =
            self.open.iter().filter(|(_, open)| discriminant(open) == discriminant(&ask));
        if its_kind.count() >= MAX_OPEN_REQUESTS {
            return Err(SendError::Full);
        }
        self.sent = self.sent.saturating_add(1);
        let request_id = format!("eileen_{}", self.sent);
        let line = line(&request_id);
        self.open.push((request_id, ask));
        Ok(line)
    }

    /// Settles the open request a [`Message::Response`] answers, given that response's fields,
    /// and closes it. A response to a request that is not open matches nothing and leaves every
    /// open request open.
    ///
    /// A success of a request for a mode closes the earlier ones for a mode with it. The CLI takes
    /// them in the order they were written, so an answer to an earlier one that comes after it
    /// says where the session was and not where it is.
    pub fn settle(
        &mut self,
        request_id: &str,
        mode: Option<Mode>,
        error: Option<Untrusted<String>>,
    ) -> Result<Reply, SettleError> {
        let index =
            self.open.iter().position(|(id, _)| id == request_id).ok_or(SettleError::NotOpen)?;
        let (request_id, ask) = self.open.remove(index);
        let for_a_mode = |ask: &Ask| matches!(ask, Ask::Mode { .. });
        if error.is_none() && for_a_mode(&ask) {
            self.open.extract_if(..index, |(_, earlier)| for_a_mode(earlier)).for_each(drop);
        }
        Ok(Reply { request_id, ask, mode, error })
    }

    /// Closes a request the CLI did not answer before the driver's deadline; true when it was
    /// open.
    pub fn abandon(&mut self, request_id: &str) -> bool {
        let before = self.open.len();
        self.open.retain(|(id, _)| id != request_id);
        self.open.len() < before
    }

    /// Closes every open interrupt, when their replies are no longer coming (the next turn has
    /// started), and returns how many there were. Numbering goes on, so a late reply to one of
    /// them settles nothing. A request for a mode is about the session, not a turn, and stays.
    pub fn abandon_interrupts(&mut self) -> usize {
        self.open.extract_if(.., |(_, ask)| *ask == Ask::Interrupt).count()
    }

    /// When the first of the open requests for a mode has to have been answered, `None` while
    /// none is open.
    #[must_use]
    pub fn mode_by(&self) -> Option<Instant> {
        let deadlines = self.open.iter().filter_map(|(_, ask)| match ask {
            Ask::Mode { until, .. } => Some(*until),
            Ask::Interrupt => None,
        });
        deadlines.min()
    }

    /// The number of requests open.
    #[must_use]
    pub const fn open(&self) -> usize {
        self.open.len()
    }
}

#[cfg(test)]
mod tests;
