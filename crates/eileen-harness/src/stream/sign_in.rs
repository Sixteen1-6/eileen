//! Whether a turn failed because nobody is signed in to the CLI, or the sign-in it has does not
//! work, so that only signing in again helps (BUILD.md section 3.3.8).
//!
//! The words change with the CLI's version, and a retry's cause is marked the same way, so the
//! mark the CLI puts on the message before the `result` counts first (`AssistantMessageError` in
//! the vendor's Agent SDK). It does not settle every case, as claude-agent-acp found
//! (`session-failure-extension.ts` and `message-filters.ts` at 05afa93d):
//!
//! - A 403 is marked as a missing sign-in too, and most come from what a new sign-in does not
//!   change, such as a firewall before the API. The words name the one of a revoked sign-in.
//! - An expired sign-in can be marked `invalid_request`, with words that say to run `/login`.
//! - The words of a usage limit can name `/login` too, to change accounts.

use super::{RetryCause, TurnResult};

/// Words of a missing sign-in, as the subscription-harnesses report saw them change by CLI version
/// ("Not logged in" on 2.1.175, "Failed to authenticate" on 2.1.294), with the API's own error
/// type.
const WORDS: [&str; 3] = ["not logged in", "failed to authenticate", "authentication_error"];

/// What the CLI tells the user to do about one, in every wording known.
const RUN_LOGIN: &str = "run /login";

/// Whether an errored turn failed for want of a sign-in: `cause` is the mark on the CLI's message
/// before the `result`, `status` the HTTP status of the failed call and `text` the `result`'s.
pub(super) fn missing(cause: Option<&RetryCause>, status: Option<u16>, text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let refused = status == Some(403) && !text.contains("revoked");
    match cause {
        Some(RetryCause::OauthOrgNotAllowed) => true,
        Some(RetryCause::AuthenticationFailed) => !refused,
        None | Some(RetryCause::InvalidRequest | RetryCause::Unknown | RetryCause::Other(_)) => {
            let says_so = || text.contains(RUN_LOGIN) || WORDS.iter().any(|w| text.contains(w));
            status == Some(401) || (!refused && status != Some(429) && says_so())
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
    /// Judges the turn's end again by the cause of the CLI's own message before it.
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
        let unmarked = "Login expired \u{b7} Run /login to sign in again";
        let revoked = "OAuth token revoked. Please log in again.";
        let blocked = "Failed to authenticate. API Error: 403 Attention Required!";
        let limit = "You've hit your limit \u{b7} run /login to switch accounts";
        let failed = Some(&RetryCause::AuthenticationFailed);
        for (cause, status, text) in [
            (failed, None, "words nobody has seen"),
            (failed, Some(401), "words nobody has seen"),
            (failed, Some(403), revoked),
            (Some(&RetryCause::OauthOrgNotAllowed), Some(403), "not allowed here"),
            (Some(&RetryCause::InvalidRequest), None, unmarked),
            (Some(&RetryCause::Other("new".to_owned())), None, never),
            (None, None, never),
            (None, None, "Failed to authenticate: OAuth session expired"),
            (None, Some(401), "API Error: something went wrong"),
        ] {
            assert!(missing(cause, status, text), "{cause:?} {status:?} {text}");
        }
        for (cause, status, text) in [
            (failed, Some(403), blocked),
            (None, Some(403), blocked),
            (Some(&RetryCause::RateLimit), None, limit),
            (None, Some(429), limit),
            (Some(&RetryCause::BillingError), None, never),
            (Some(&RetryCause::CloudCredentialError), Some(401), "check the credentials"),
            (Some(&RetryCause::InvalidRequest), None, "the prompt is too long"),
            (None, None, "API Error: something went wrong"),
        ] {
            assert!(!missing(cause, status, text), "{cause:?} {status:?} {text}");
        }
    }
}
