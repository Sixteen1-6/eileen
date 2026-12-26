//! A failed call to the model, in the CLI's two ways to say so (BUILD.md section 3.3.8, "Claude
//! CLI 2.1.346"):
//!
//! - `system/api_retry`: it tries the call again. The shape is the headless documentation's
//!   ("Handle API retries", read 2026-12-13) until a recorded run confirms it.
//! - An `assistant` message of its own, marked with the cause: it gave up, and the turn's failed
//!   `result` follows. The mark is the vendor's Agent SDK's (`SDKAssistantMessageError`).
//!
//! The `service` module judges both.

use eileen_contracts::ids::Untrusted;
use serde_json::Value;

use super::{Line, MAX_KIND_BYTES, cut, str_at};

/// The `model` of a message that the CLI wrote itself, in place of the model.
const SYNTHETIC: &str = "<synthetic>";

/// One retry the CLI reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiRetry {
    /// This attempt, from 1.
    pub attempt: u32,
    /// The retries the CLI allows for this cause.
    pub max_retries: u32,
    /// How long until the next attempt.
    pub retry_delay_ms: u64,
    /// The failed attempt's HTTP status, if it got a response.
    pub error_status: Option<u16>,
    /// Whether the attempt ended because no response came in time (`no_response`).
    pub no_response: bool,
    /// The documented category.
    pub cause: RetryCause,
}

/// The CLI's own word that a call to the model failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallFailed {
    /// Why, as the CLI marked it.
    pub cause: RetryCause,
    /// What it says about it.
    pub text: Untrusted<String>,
}

/// Why a call to the model failed: the categories the documentation or the Agent SDK's types
/// list, and any other, cut to [`MAX_KIND_BYTES`]. The CLI gives one for each retry, and marks the
/// message it writes when it gives up with one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryCause {
    /// `authentication_failed`.
    AuthenticationFailed,
    /// `oauth_org_not_allowed`.
    OauthOrgNotAllowed,
    /// `account_on_hold`.
    AccountOnHold,
    /// `billing_error`.
    BillingError,
    /// `verification_required`, which only the Agent SDK's types list (0.3.358).
    VerificationRequired,
    /// `rate_limit`.
    RateLimit,
    /// `overloaded`.
    Overloaded,
    /// `invalid_request`.
    InvalidRequest,
    /// `model_not_found`.
    ModelNotFound,
    /// `server_error`.
    ServerError,
    /// `max_output_tokens`.
    MaxOutputTokens,
    /// `cloud_credential_error`.
    CloudCredentialError,
    /// `unknown`, or no category at all.
    Unknown,
    /// A category that neither lists, cut to [`MAX_KIND_BYTES`].
    Other(String),
}

/// The listed categories, by the CLI's names for them.
static NAMED: [(&str, RetryCause); 13] = [
    ("authentication_failed", RetryCause::AuthenticationFailed),
    ("oauth_org_not_allowed", RetryCause::OauthOrgNotAllowed),
    ("account_on_hold", RetryCause::AccountOnHold),
    ("billing_error", RetryCause::BillingError),
    ("verification_required", RetryCause::VerificationRequired),
    ("rate_limit", RetryCause::RateLimit),
    ("overloaded", RetryCause::Overloaded),
    ("invalid_request", RetryCause::InvalidRequest),
    ("model_not_found", RetryCause::ModelNotFound),
    ("server_error", RetryCause::ServerError),
    ("max_output_tokens", RetryCause::MaxOutputTokens),
    ("cloud_credential_error", RetryCause::CloudCredentialError),
    ("unknown", RetryCause::Unknown),
];

impl RetryCause {
    fn from_name(name: &str) -> Self {
        let named = NAMED.iter().find(|(known, _)| *known == name);
        named.map_or_else(
            || Self::Other(cut(name, MAX_KIND_BYTES).to_owned()),
            |(_, cause)| cause.clone(),
        )
    }

    /// Its name for the log. One that is not listed is the CLI's text, which no log takes.
    pub(crate) fn name(&self) -> &'static str {
        NAMED.iter().find(|(_, known)| known == self).map_or("not listed", |(name, _)| *name)
    }
}

/// Whether the CLI wrote an `assistant` line itself: its own name stands in place of a model's.
pub(super) fn written_by_the_cli(line: &Value) -> bool {
    line.pointer("/message/model").and_then(Value::as_str) == Some(SYNTHETIC)
}

/// An `assistant` line with `content` as the CLI's own word that a call to the model failed, if it
/// is one: marked with a cause, written by the CLI, and nothing but text. Anything else is not,
/// whatever the mark says.
pub(super) fn call_failed(value: &Value, content: &[Value]) -> Option<CallFailed> {
    let cause = value.get("error").and_then(Value::as_str)?;
    let own = written_by_the_cli(value);
    let words = content
        .iter()
        .map(|block| (str_at(block, "type") == "text").then(|| str_at(block, "text")))
        .collect::<Option<Vec<_>>>()
        .filter(|words| own && !words.is_empty())?;
    let text = Untrusted::new(words.join("\n"));
    Some(CallFailed { cause: RetryCause::from_name(cause), text })
}

/// A `system/api_retry` line. The counts are required; a missing or unknown category is
/// [`RetryCause::Unknown`] or [`RetryCause::Other`], and a missing or out-of-range status is
/// none.
pub(super) fn api_retry(value: &Value) -> Result<Line, &'static str> {
    let number = |key: &str| value.get(key).and_then(Value::as_u64);
    let attempt = number("attempt").ok_or("an api_retry without its attempt")?;
    let max_retries = number("max_retries").ok_or("an api_retry without max_retries")?;
    let retry_delay_ms = number("retry_delay_ms").ok_or("an api_retry without its delay")?;
    Ok(Line::ApiRetry(ApiRetry {
        attempt: u32::try_from(attempt).unwrap_or(u32::MAX),
        max_retries: u32::try_from(max_retries).unwrap_or(u32::MAX),
        retry_delay_ms,
        error_status: number("error_status").and_then(|status| u16::try_from(status).ok()),
        no_response: value.get("no_response").is_some_and(Value::is_object),
        cause: RetryCause::from_name(
            value.get("error").and_then(Value::as_str).unwrap_or("unknown"),
        ),
    }))
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::Untrusted;
    use eileen_trace::Redactor;
    use serde_json::{Value, json};

    use super::{CallFailed, MAX_KIND_BYTES, RetryCause};
    use crate::stream::{Block, Line, parse, worker_events};

    fn read(line: &Value) -> Line {
        parse(line.to_string().as_bytes(), &Redactor::new())
    }

    #[test]
    fn a_message_marked_with_a_failed_call_is_the_clis_own() {
        let line = |error: Value, model: &str, content: &Value| {
            let message = json!({ "role": "assistant", "model": model, "content": content });
            read(&json!({ "type": "assistant", "error": error, "parent_tool_use_id": null,
                          "message": message }))
        };
        let (own, billing) = ("<synthetic>", || json!("billing_error"));
        let words = json!({ "type": "text", "text": "> API Error" });
        let failed = |cause: RetryCause, text: &str| {
            Line::CallFailed(CallFailed { cause, text: Untrusted::new(text.to_owned()) })
        };
        let both = line(billing(), own, &json!([words, words]));
        assert_eq!(both, failed(RetryCause::BillingError, "> API Error\n> API Error"));
        assert_eq!(worker_events(both), [], "no word of the worker's, and no narration");
        let long = line(json!("x".repeat(MAX_KIND_BYTES * 2)), own, &json!([words]));
        let cut = RetryCause::Other("x".repeat(MAX_KIND_BYTES));
        assert_eq!(long, failed(cut, "> API Error"), "a new cause, cut");
        let call = json!({ "type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {} });
        let skill = json!({ "type": "tool_use", "id": "toolu_2", "name": "Skill",
                            "input": { "skill": "s" } });
        let server = json!({ "type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search" });
        let models = [
            (json!([]), "nothing"),
            (
                json!([{ "type": "thinking", "thinking": "Let me see." }]),
                "thoughts, which are dropped",
            ),
            (json!([words, { "type": "redacted_thinking", "data": "x" }]), "hidden thoughts"),
            (json!([server]), "a call to a tool of the vendor's"),
            (json!([call]), "a call"),
            (json!([words, skill]), "a skill's call after words"),
        ]
        .map(|(content, what)| (line(billing(), own, &content), what));
        for (model, what) in models {
            assert!(matches!(model, Line::Assistant(_)), "{what}: {model:?}");
        }
        let said = || Untrusted::new("> API Error".to_owned());
        for (message, block, what) in [
            (line(billing(), "a-model", &json!([words])), Block::Text(said()), "a model's words"),
            (line(Value::Null, own, &json!([words])), Block::Own(said()), "words without a mark"),
        ] {
            assert_eq!(message, Line::Assistant(vec![block]), "{what}");
        }
    }
}
