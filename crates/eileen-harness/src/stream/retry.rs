//! `system/api_retry`: the CLI is retrying a failed model call (BUILD.md section 3.3.8, "Claude
//! CLI 2.1.346"). The shape is the headless documentation's ("Handle API retries", read
//! 2026-12-13) until a recorded run confirms it. The line gives no contract event yet: the HUD
//! line and the job's end on the last attempt wait for the event WP3 proposes with a recorded
//! line, and until then the brain counts it as the CLI being at work.

use serde_json::Value;

use super::{Line, MAX_KIND_BYTES, cut};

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
    /// The documented category.
    pub cause: RetryCause,
}

/// Why a call to the model failed: the categories the documentation lists, and any other, cut to
/// [`MAX_KIND_BYTES`]. The CLI gives one for each retry, and marks the message it writes when it
/// gives up with one.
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
    /// A category the documentation does not list, cut to [`MAX_KIND_BYTES`].
    Other(String),
}

impl RetryCause {
    pub(super) fn from_name(name: &str) -> Self {
        match name {
            "authentication_failed" => Self::AuthenticationFailed,
            "oauth_org_not_allowed" => Self::OauthOrgNotAllowed,
            "account_on_hold" => Self::AccountOnHold,
            "billing_error" => Self::BillingError,
            "rate_limit" => Self::RateLimit,
            "overloaded" => Self::Overloaded,
            "invalid_request" => Self::InvalidRequest,
            "model_not_found" => Self::ModelNotFound,
            "server_error" => Self::ServerError,
            "max_output_tokens" => Self::MaxOutputTokens,
            "cloud_credential_error" => Self::CloudCredentialError,
            "unknown" => Self::Unknown,
            other => Self::Other(cut(other, MAX_KIND_BYTES).to_owned()),
        }
    }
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
        cause: RetryCause::from_name(
            value.get("error").and_then(Value::as_str).unwrap_or("unknown"),
        ),
    }))
}
