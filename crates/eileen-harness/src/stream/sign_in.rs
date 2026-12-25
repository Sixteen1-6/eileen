//! Whether a turn failed for want of a sign-in that works, or because the vendor does not serve
//! the account that the CLI is signed in to (BUILD.md section 3.3.8). They are kept apart because
//! signing in again settles only the first.
//!
//! The words for each change with the CLI's version, so the cause that the CLI marks on its message
//! before the `result` counts first. On the account it decides alone. It does not settle every
//! missing sign-in, as claude-agent-acp found (`result-end.ts`, `message-filters.ts` and
//! `session-failure-extension.ts` at 05afa93d):
//!
//! - A 403 is marked as a missing sign-in too, but a firewall in front of the API or an access rule
//!   gives one as well. A new sign-in helps only when the words name a revoked one, or `/login`.
//! - An expired sign-in can be marked `invalid_request`, with words that say to run `/login`.
//! - The words of a usage limit can name `/login` as well, to change accounts.
//!
//! Only the CLI's own words are judged, never what it quotes: a tool, or a server it could not
//! reach, can speak of a sign-in of its own.

use eileen_contracts::harness::AccountProblem;

use super::{CallFailed, RetryCause, TurnResult};

/// Words of a missing sign-in, as the subscription-harnesses report saw them change by CLI version
/// ("Not logged in" on 2.1.175, "Failed to authenticate" on 2.1.294), with the API's own error
/// type.
const WORDS: [&str; 3] = ["not logged in", "failed to authenticate", "authentication_error"];

/// What the CLI tells the user to do about one in most of its wordings.
const RUN_LOGIN: &str = "run /login";

/// How the CLI's words for a usage limit begin ("You've hit your session limit"), whichever
/// apostrophe they have.
const LIMIT: &str = "ve hit your ";

/// Whether an errored turn failed for want of a sign-in: `cause` is the one marked on the CLI's
/// message before the `result`, `status` the HTTP status of the failed call and `words` the CLI's.
pub(super) fn missing(cause: Option<&RetryCause>, status: Option<u16>, words: &str) -> bool {
    let words = words.to_ascii_lowercase();
    let told = words.contains(RUN_LOGIN);
    let refused = status == Some(403) && !told && !words.contains("revoked");
    match cause {
        Some(RetryCause::AuthenticationFailed) => !refused,
        None | Some(RetryCause::InvalidRequest | RetryCause::Unknown | RetryCause::Other(_)) => {
            let says_so = told || WORDS.iter().any(|known| words.contains(known));
            let limit = status == Some(429) || words.contains(LIMIT);
            status == Some(401) || (says_so && !refused && !limit)
        }
        Some(
            RetryCause::OauthOrgNotAllowed
            | RetryCause::AccountOnHold
            | RetryCause::BillingError
            | RetryCause::VerificationRequired
            | RetryCause::RateLimit
            | RetryCause::Overloaded
            | RetryCause::ModelNotFound
            | RetryCause::ServerError
            | RetryCause::MaxOutputTokens
            | RetryCause::CloudCredentialError,
        ) => false,
    }
}

/// What `cause` says is wrong with the account the CLI is signed in to, if anything.
const fn account(cause: &RetryCause) -> Option<AccountProblem> {
    match cause {
        RetryCause::BillingError => Some(AccountProblem::Unpaid),
        RetryCause::AccountOnHold => Some(AccountProblem::OnHold),
        RetryCause::VerificationRequired => Some(AccountProblem::Unverified),
        RetryCause::OauthOrgNotAllowed => Some(AccountProblem::SubscriptionOff),
        RetryCause::AuthenticationFailed
        | RetryCause::RateLimit
        | RetryCause::Overloaded
        | RetryCause::InvalidRequest
        | RetryCause::ModelNotFound
        | RetryCause::ServerError
        | RetryCause::MaxOutputTokens
        | RetryCause::CloudCredentialError
        | RetryCause::Unknown
        | RetryCause::Other(_) => None,
    }
}

impl TurnResult {
    /// Judges the turn's end again, by what the CLI said of the failed call just before it. Gives
    /// what is wrong with the account when that failed the turn.
    pub(crate) fn after(&mut self, failed: &CallFailed) -> Option<AccountProblem> {
        let CallFailed { cause, text } = failed;
        self.auth_failed = self.is_error && missing(Some(cause), self.error_status, text.get());
        account(cause).filter(|_| self.is_error)
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::harness::AccountProblem;

    use super::{RetryCause, account, missing};

    #[test]
    fn only_a_missing_sign_in_is_one() {
        let never = "Not logged in \u{b7} Please run /login";
        let expired = "Login expired \u{b7} Run /login to sign in again";
        let blocked = "Failed to authenticate. API Error: 403 Attention Required!";
        let limit = "You've hit your limit \u{b7} run /login to switch accounts";
        let new = "words nobody has seen";
        let failed = || Some(RetryCause::AuthenticationFailed);
        let other = || Some(RetryCause::Other("new".to_owned()));
        for (cause, status, text, signed_out) in [
            (failed(), None, new, true),
            (failed(), Some(401), new, true),
            (failed(), Some(403), "OAuth token revoked. Please log in again.", true),
            (failed(), Some(403), never, true),
            (failed(), Some(403), blocked, false),
            (Some(RetryCause::InvalidRequest), None, expired, true),
            (Some(RetryCause::InvalidRequest), None, "The prompt is too long", false),
            (Some(RetryCause::Unknown), None, never, true),
            (other(), None, never, true),
            (other(), None, limit, false),
            (None, None, "Not logged in", true),
            (None, None, never, true),
            (None, None, "Failed to authenticate: OAuth session expired", true),
            (None, None, "authentication_error: a type of the API's", true),
            (None, Some(401), new, true),
            (None, Some(403), blocked, false),
            (None, Some(429), expired, false),
            (None, None, limit, false),
            (None, None, new, false),
        ] {
            let found = missing(cause.as_ref(), status, text);
            assert_eq!(found, signed_out, "{cause:?}, {status:?}: {text}");
        }
        // Causes that a new sign-in does not change, whatever the words and the status say.
        for cause in [
            RetryCause::OauthOrgNotAllowed,
            RetryCause::AccountOnHold,
            RetryCause::BillingError,
            RetryCause::VerificationRequired,
            RetryCause::RateLimit,
            RetryCause::Overloaded,
            RetryCause::ModelNotFound,
            RetryCause::ServerError,
            RetryCause::MaxOutputTokens,
            RetryCause::CloudCredentialError,
        ] {
            assert!(!missing(Some(&cause), Some(401), never), "{cause:?}");
        }
    }

    #[test]
    fn four_causes_are_a_problem_of_the_account() {
        let other = |name: &str| RetryCause::Other(name.to_owned());
        for (cause, problem) in [
            (RetryCause::BillingError, Some(AccountProblem::Unpaid)),
            (RetryCause::AccountOnHold, Some(AccountProblem::OnHold)),
            (RetryCause::VerificationRequired, Some(AccountProblem::Unverified)),
            (RetryCause::OauthOrgNotAllowed, Some(AccountProblem::SubscriptionOff)),
            // The first of these is a missing sign-in, and the rest say nothing of the account.
            (RetryCause::AuthenticationFailed, None),
            (RetryCause::RateLimit, None),
            (RetryCause::Overloaded, None),
            (RetryCause::InvalidRequest, None),
            (RetryCause::ModelNotFound, None),
            (RetryCause::ServerError, None),
            (RetryCause::MaxOutputTokens, None),
            (RetryCause::CloudCredentialError, None),
            (RetryCause::Unknown, None),
            // One the CLI may add later is not guessed at from its name.
            (other("account_suspended"), None),
        ] {
            assert_eq!(account(&cause), problem, "{cause:?}");
        }
    }
}
