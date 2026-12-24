//! Whether a turn failed because nobody is signed in to the CLI, or the sign-in it has does not
//! work, so that only signing in again helps (BUILD.md section 3.3.8).
//!
//! The words of a failed `result` change with the CLI's version, so the cause that the CLI marks on
//! its message before it counts first (`error` on the line, `AssistantMessageError` in the vendor's
//! Agent SDK). The mark does not settle every case, as claude-agent-acp found
//! (`result-end.ts`, `message-filters.ts` and `session-failure-extension.ts` at 05afa93d):
//!
//! - A 403 is marked as a missing sign-in too, but a firewall in front of the API or an access rule
//!   gives one as well. A new sign-in helps only when the words name a revoked one, or `/login`.
//! - An expired sign-in can be marked `invalid_request`, with words that say to run `/login`.
//! - The words of a usage limit can name `/login` as well, to change accounts.

use super::{RetryCause, TurnResult};

/// Words of a missing sign-in, as the subscription-harnesses report saw them change by CLI version
/// ("Not logged in" on 2.1.175, "Failed to authenticate" on 2.1.294), with the API's own error
/// type.
const WORDS: [&str; 3] = ["not logged in", "failed to authenticate", "authentication_error"];

/// What the CLI tells the user to do about one, in every wording known.
const RUN_LOGIN: &str = "run /login";

/// Whether an errored turn failed for want of a sign-in: `cause` is the one marked on the CLI's
/// message before the `result`, `status` the HTTP status of the failed call and `text` the
/// `result`'s.
pub(super) fn missing(cause: Option<&RetryCause>, status: Option<u16>, text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let told = text.contains(RUN_LOGIN);
    let refused = status == Some(403) && !told && !text.contains("revoked");
    match cause {
        Some(RetryCause::OauthOrgNotAllowed) => true,
        Some(RetryCause::AuthenticationFailed) => !refused,
        None | Some(RetryCause::InvalidRequest | RetryCause::Unknown | RetryCause::Other(_)) => {
            let says_so = told || WORDS.iter().any(|words| text.contains(words));
            status == Some(401) || (says_so && !refused && status != Some(429))
        }
        Some(
            RetryCause::AccountOnHold
            | RetryCause::BillingError
            | RetryCause::RateLimit
            | RetryCause::Overloaded
            | RetryCause::ModelNotFound
            | RetryCause::ServerError
            | RetryCause::MaxOutputTokens
            | RetryCause::CloudCredentialError,
        ) => false,
    }
}

impl TurnResult {
    /// Judges the turn's end again, by the cause marked on the message before it.
    pub(crate) fn caused_by(&mut self, cause: &RetryCause) {
        self.auth_failed =
            self.is_error && missing(Some(cause), self.error_status, self.text.get());
    }
}

#[cfg(test)]
mod tests {
    use super::{RetryCause, missing};

    #[test]
    fn only_a_missing_sign_in_is_one() {
        let never = "Not logged in \u{b7} Please run /login";
        let expired = "Login expired \u{b7} Run /login to sign in again";
        let blocked = "Failed to authenticate. API Error: 403 Attention Required!";
        let limit = "You've hit your limit \u{b7} run /login to switch accounts";
        let new = "words nobody has seen";
        let failed = || Some(RetryCause::AuthenticationFailed);
        for (cause, status, text, signed_out) in [
            (failed(), None, new, true),
            (failed(), Some(401), new, true),
            (failed(), Some(403), "OAuth token revoked. Please log in again.", true),
            (failed(), Some(403), never, true),
            (failed(), Some(403), blocked, false),
            (Some(RetryCause::OauthOrgNotAllowed), Some(403), new, true),
            (Some(RetryCause::InvalidRequest), None, expired, true),
            (Some(RetryCause::InvalidRequest), None, "The prompt is too long", false),
            (Some(RetryCause::Other("new".to_owned())), None, never, true),
            (Some(RetryCause::RateLimit), None, limit, false),
            (Some(RetryCause::BillingError), None, never, false),
            (Some(RetryCause::AccountOnHold), Some(401), never, false),
            (None, None, never, true),
            (None, None, "Failed to authenticate: OAuth session expired", true),
            (None, Some(401), new, true),
            (None, Some(403), blocked, false),
            (None, Some(429), limit, false),
            (None, None, new, false),
        ] {
            let found = missing(cause.as_ref(), status, text);
            assert_eq!(found, signed_out, "{cause:?}, {status:?}: {text}");
        }
    }
}
