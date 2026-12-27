//! Whether a session's calls to the model get answers, and why one got none though the CLI runs
//! and the vendor serves its account (BUILD.md sections 2.3 and 3.3.8, `ServiceProblem`).
//!
//! The CLI marks each failed call with a cause (the `retry` module). Two of its marks cover more
//! than one:
//!
//! - `rate_limit` is a limit of the plan that is used up until it resets, and a burst of calls that
//!   the vendor turns away for a moment as well. It is the plan's while a window that this
//!   session's events reported as refusing calls has yet to reset, which is how claude-agent-acp
//!   tells the two apart (`quota-status.ts` at 05afa93d). The CLI can write its message without
//!   such an event, so it is the plan's too when the words name a limit.
//! - `unknown` is every failure the CLI has no mark for. On a retry line without an HTTP status it
//!   means that no response came. The message that gives a call up is about the last of its tries,
//!   so without a status of its own it means what they failed for. When nothing was tried again,
//!   only its words can say.
//!
//! A call that was sent and got no response in time says so whatever its mark (`no_response`). The
//! vendor has its users look at their network then, and at any proxy on the way.
//!
//! Only what the CLI says itself is judged, never the model's words.
//!
//! A call can also fail in the middle of its answer. The CLI then asks for the whole message again,
//! until a block of it was complete, the model's thoughts included, and has the model go on from
//! what it has after that ("Automatic retries" in the vendor's error reference, read 2026-12-26).
//! Its `assistant` line says that a block is complete: a `content_block_stop` comes for one that
//! was cut off too.

use eileen_contracts::harness::{AccountProblem, FailedCall, ServiceProblem};
use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::PlanUsage;

use super::{
    ApiRetry, Block, CallFailed, Line, Plan, PlanWindows, RateLimit, RetryCause, TurnResult,
};

/// Words that name a limit that is used up: how the messages about one begin, as the Agent SDK
/// lists them (`USAGE_LIMIT_ERROR_PREFIXES`, 0.3.358), without their apostrophes, since the CLI has
/// written both kinds.
const LIMITS: [&str; 10] = [
    "ve hit your ",
    "ve reached your ",
    "out of usage",
    "out of extra usage",
    "t include usage",
    "t include extra usage",
    "usage allocation has been disabled",
    "usage limit is set to",
    "requires usage credits",
    // Not in that list, but in the vendor's error reference.
    "fable limit reached",
];

/// The ones among them that hold for one model family alone.
const ONE_MODEL: [&str; 4] =
    ["opus limit", "sonnet limit", "fable limit", "requires usage credits"];

/// Words of a connection that failed: its certificate is not trusted, or it broke or fell silent.
/// Tries that failed for the same say nothing of it once the last one had begun to answer.
const UNREACHABLE: [&str; 6] = [
    "unable to connect to api",
    "connection lost",
    "response stalled",
    "response stopped arriving",
    "computer went to sleep",
    "no response from api",
];

/// Something new about a turn's calls: the one that got no answer, or none once one gets through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct News(pub(crate) Option<FailedCall>);

/// What a session's lines have said of its calls to the model.
#[derive(Debug, Default)]
pub(crate) struct Service {
    plan: PlanWindows,
    /// What all of the account's sessions have heard of its plan.
    account: Plan,
    /// Why the turn's last call got no answer, until one does.
    failing: Option<ServiceProblem>,
    /// The CLI's word that it gave a call up, while nothing of the turn's came after it.
    given_up: Option<CallFailed>,
    answer: Answer,
}

/// How far the message that the model is writing has come.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Answer {
    #[default]
    Nothing,
    /// Some of its text, and no complete block.
    Begun,
    /// A block of it, so the CLI never asks for the whole message again.
    Kept,
}

impl Service {
    /// For a session of the account whose plan is `account`.
    pub(crate) fn of(account: &Plan) -> Self {
        Self { account: account.clone(), ..Self::default() }
    }

    /// How much of the plan is used now that the session read `limit`, at `now`.
    pub(crate) fn usage(&self, limit: RateLimit, now: WallTime) -> PlanUsage {
        self.account.update(limit, &self.plan, now)
    }

    /// What is new in `line`, read at `now`. The `result` of a turn is for [`Self::ends`].
    pub(crate) fn on_line(&mut self, line: &Line, now: WallTime) -> Option<News> {
        match line {
            Line::Init(_) => {
                self.failing = None;
                self.given_up = None;
                self.answer = Answer::Nothing;
                None
            }
            Line::RateLimit(limit) => {
                self.plan.note(*limit);
                None
            }
            Line::CallFailed(failed) => {
                self.given_up = Some(failed.clone());
                None
            }
            Line::ApiRetry(retry) => {
                self.given_up = None;
                self.tries_again(retry, now)
            }
            // The turn goes on, but its next call has yet to get through.
            Line::ToolResults(_) => {
                self.given_up = None;
                None
            }
            Line::MessageStart => {
                self.answer = Answer::Nothing;
                self.gets_through()
            }
            Line::TextDelta(_) => {
                if self.answer == Answer::Nothing {
                    self.answer = Answer::Begun;
                }
                self.gets_through()
            }
            // The CLI wrote that one itself.
            Line::Assistant(blocks) if blocks.iter().any(|own| matches!(own, Block::Own(_))) => {
                None
            }
            // A block that is nothing to Eileen, such as a thought, is a line without any.
            Line::Assistant(_) => {
                self.answer = Answer::Kept;
                self.gets_through()
            }
            Line::Partial | Line::Compacted(_) => self.gets_through(),
            Line::PartialEnd
            | Line::Result(_)
            | Line::HookStarted(_)
            | Line::HookResponse(..)
            | Line::PermissionDenied(_)
            | Line::Control(_)
            | Line::Unknown { .. }
            | Line::Malformed { .. } => None,
        }
    }

    /// What is new at a turn's end, which is judged by what the CLI said of the failed call just
    /// before it. `Err` is what is wrong with the account when that failed the turn.
    pub(crate) fn ends(
        &mut self,
        result: &mut TurnResult,
        now: WallTime,
    ) -> Result<Option<News>, AccountProblem> {
        let tried = self.failing.take();
        let given_up = self.given_up.take();
        if let Some(problem) = given_up.as_ref().and_then(|failed| result.after(failed)) {
            return Err(problem);
        }
        if !result.is_error || result.auth_failed {
            return Ok(None);
        }
        let problem = self.why(
            given_up.as_ref(),
            tried,
            result.error_status.filter(|status| is_error(*status)),
            now,
        );
        let news =
            |problem| News(Some(FailedCall { problem, retry_in_ms: None, starts_over: false }));
        Ok(problem.map(news))
    }

    /// Something of an answer came, so the call before it, if any failed, is over.
    fn gets_through(&mut self) -> Option<News> {
        self.given_up = None;
        self.plan.got_through();
        self.failing.take().map(|_| News(None))
    }

    fn tries_again(&mut self, retry: &ApiRetry, now: WallTime) -> Option<News> {
        let status = retry.error_status.filter(|status| is_error(*status));
        let problem =
            if retry.no_response || (retry.cause == RetryCause::Unknown && status.is_none()) {
                ServiceProblem::Unreachable
            } else {
                self.marked(Some(&retry.cause), status, "", now)?
            };
        self.failing = Some(problem);
        let retry_in_ms = Some(u32::try_from(retry.retry_delay_ms).unwrap_or(u32::MAX));
        let starts_over = self.answer == Answer::Begun;
        self.answer = Answer::Nothing;
        Some(News(Some(FailedCall { problem, retry_in_ms, starts_over })))
    }

    /// Why the call that ended a turn got no answer, after tries that failed for `tried`.
    fn why(
        &self,
        given_up: Option<&CallFailed>,
        tried: Option<ServiceProblem>,
        status: Option<u16>,
        now: WallTime,
    ) -> Option<ServiceProblem> {
        // Without a word of the CLI's, an interrupt may have ended the turn.
        let Some(CallFailed { cause, text }) = given_up else {
            return self.marked(None, status, "", now);
        };
        let words = text.get().to_ascii_lowercase();
        let marked = self.marked(Some(cause), status, &words, now);
        let covers_more = matches!(
            cause,
            RetryCause::Unknown
                | RetryCause::Other(_)
                | RetryCause::Overloaded
                | RetryCause::ServerError
        );
        if !covers_more || status.is_some() {
            return marked;
        }
        let lost = UNREACHABLE.iter().any(|known| words.contains(known));
        lost.then_some(ServiceProblem::Unreachable).or(tried).or(marked)
    }

    /// Why a call got no answer as far as its mark, its HTTP status and `words`, in lower case,
    /// say it.
    fn marked(
        &self,
        cause: Option<&RetryCause>,
        status: Option<u16>,
        words: &str,
        now: WallTime,
    ) -> Option<ServiceProblem> {
        let named = names_a_limit(words).then(|| ServiceProblem::LimitReached {
            model_only: ONE_MODEL.iter().any(|known| words.contains(known)),
            resets_at: None,
        });
        let refused = || self.plan.used_up(now).or(named).unwrap_or(ServiceProblem::Busy);
        match cause {
            Some(RetryCause::RateLimit) => Some(refused()),
            Some(RetryCause::Overloaded | RetryCause::ServerError) => Some(ServiceProblem::Busy),
            None | Some(RetryCause::Unknown | RetryCause::Other(_)) => match status {
                Some(429) => Some(refused()),
                // The vendor's own libraries try 408 and 409 again as they do 500 and above.
                Some(408 | 409 | 500..) => Some(ServiceProblem::Busy),
                Some(_) | None => named.map(|_| refused()),
            },
            Some(
                RetryCause::AuthenticationFailed
                | RetryCause::OauthOrgNotAllowed
                | RetryCause::AccountOnHold
                | RetryCause::BillingError
                | RetryCause::VerificationRequired
                | RetryCause::InvalidRequest
                | RetryCause::ModelNotFound
                | RetryCause::MaxOutputTokens
                | RetryCause::CloudCredentialError,
            ) => None,
        }
    }
}

/// Whether an HTTP status says why a call failed. An answer that broke off had begun with a good one.
const fn is_error(status: u16) -> bool {
    status >= 400
}

/// Whether the CLI's `words`, in lower case, name a limit that is used up.
pub(super) fn names_a_limit(words: &str) -> bool {
    LIMITS.iter().any(|known| words.contains(known))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use eileen_contracts::harness::{AccountProblem, FailedCall, ServiceProblem};
    use eileen_contracts::ids::{Untrusted, WallTime};
    use eileen_contracts::jobs::Cost;
    use eileen_trace::Redactor;

    use super::{LIMITS, News, Service, names_a_limit};
    use crate::stream::{
        self, ApiRetry, Block, CallFailed, Line, PlanWindow, RateLimit, RetryCause, TurnResult,
    };

    const NOW: WallTime = WallTime(1_000);
    const BUSY: ServiceProblem = ServiceProblem::Busy;
    const UNREACHABLE: ServiceProblem = ServiceProblem::Unreachable;

    const fn limit(model_only: bool, resets_at: Option<WallTime>) -> ServiceProblem {
        ServiceProblem::LimitReached { model_only, resets_at }
    }

    fn new_cause() -> RetryCause {
        RetryCause::Other("new".to_owned())
    }

    const fn api_retry(cause: RetryCause, error_status: Option<u16>) -> ApiRetry {
        ApiRetry {
            attempt: 1,
            max_retries: 10,
            retry_delay_ms: 500,
            error_status,
            no_response: false,
            cause,
        }
    }

    const fn retry(cause: RetryCause, error_status: Option<u16>) -> Line {
        Line::ApiRetry(api_retry(cause, error_status))
    }

    fn given_up(cause: RetryCause, words: &str) -> Line {
        Line::CallFailed(CallFailed { cause, text: Untrusted::new(words.to_owned()) })
    }

    fn failed(error_status: Option<u16>) -> TurnResult {
        TurnResult {
            is_error: true,
            cost: Cost::default(),
            context_tokens: 0,
            text: Untrusted::new(String::new()),
            denials: Vec::new(),
            error_status,
            auth_failed: false,
        }
    }

    fn told(problem: Option<ServiceProblem>, retry_in_ms: Option<u32>) -> Option<News> {
        problem.map(|problem| News(Some(FailedCall { problem, retry_in_ms, starts_over: false })))
    }

    #[test]
    fn a_call_that_is_tried_again_failed_for_its_mark_or_its_status() {
        for (cause, status, problem) in [
            (RetryCause::Unknown, None, Some(UNREACHABLE)),
            (RetryCause::Unknown, Some(200), Some(UNREACHABLE)),
            (RetryCause::Unknown, Some(408), Some(BUSY)),
            (RetryCause::Unknown, Some(409), Some(BUSY)),
            (RetryCause::Unknown, Some(413), None),
            (RetryCause::Unknown, Some(429), Some(BUSY)),
            (RetryCause::Unknown, Some(502), Some(BUSY)),
            (RetryCause::Overloaded, None, Some(BUSY)),
            (RetryCause::ServerError, Some(500), Some(BUSY)),
            (RetryCause::RateLimit, Some(429), Some(BUSY)),
            (RetryCause::AuthenticationFailed, Some(401), None),
            (RetryCause::BillingError, None, None),
            (new_cause(), None, None),
            (new_cause(), Some(503), Some(BUSY)),
        ] {
            let line = retry(cause, status);
            let news = Service::default().on_line(&line, NOW);
            assert_eq!(news, told(problem, Some(500)), "{line:?}");
        }
        let call = || api_retry(RetryCause::ServerError, None);
        let long = Line::ApiRetry(ApiRetry { retry_delay_ms: u64::MAX, ..call() });
        let news = Service::default().on_line(&long, NOW);
        assert_eq!(news, told(Some(BUSY), Some(u32::MAX)), "a wait that does not fit");
        let unanswered = Line::ApiRetry(ApiRetry { no_response: true, ..call() });
        let news = Service::default().on_line(&unanswered, NOW);
        assert_eq!(news, told(Some(UNREACHABLE), Some(500)), "whatever its mark");
    }

    /// The words are those of the vendor's error reference.
    #[test]
    fn a_call_that_is_given_up_failed_for_its_mark_its_status_its_words_or_its_tries() {
        use RetryCause::{InvalidRequest, RateLimit, ServerError, Unknown};
        let session = "You've hit your session limit \u{b7} resets 3:45pm";
        let opus = "You\u{2019}ve hit your Opus limit \u{b7} resets 3:45pm";
        let burst = "API Error: Server is temporarily limiting requests (not your usage limit)";
        let untrusted = "Unable to connect to API: Self-signed certificate detected";
        let broken = "Connection lost before a response was produced";
        let stalled = "The response stalled before a response was produced";
        let slept = "API Error: Your computer went to sleep mid-response.";
        let silence = "API Error: The response stopped arriving.";
        let unanswered = "API Error: No response from API (waited 10s, then 10m on the retry).";
        let fable = "Fable limit reached \u{b7} continuing on Fable 5.1 uses usage credits";
        let offline = "Can't reach the API server \u{2014} check your internet or DNS (ENOTFOUND)";
        let new = "words nobody has seen";
        let (silent, busy) = (|| retry(Unknown, None), || retry(RetryCause::Overloaded, Some(529)));
        for (tried, cause, status, words, problem) in [
            (None, RateLimit, Some(429), session, Some(limit(false, None))),
            (None, RateLimit, None, opus, Some(limit(true, None))),
            (None, RateLimit, Some(429), burst, Some(BUSY)),
            (Some(silent()), RateLimit, None, new, Some(BUSY)),
            (None, Unknown, Some(429), session, Some(limit(false, None))),
            (None, new_cause(), None, session, Some(limit(false, None))),
            (None, ServerError, Some(529), new, Some(BUSY)),
            (Some(silent()), ServerError, Some(529), new, Some(BUSY)),
            (None, ServerError, None, new, Some(BUSY)),
            (Some(silent()), ServerError, None, new, Some(UNREACHABLE)),
            (None, ServerError, None, broken, Some(UNREACHABLE)),
            (Some(Line::MessageStart), ServerError, None, stalled, Some(UNREACHABLE)),
            (Some(Line::MessageStart), Unknown, None, slept, Some(UNREACHABLE)),
            (Some(Line::MessageStart), Unknown, Some(200), silence, Some(UNREACHABLE)),
            (Some(busy()), Unknown, None, unanswered, Some(UNREACHABLE)),
            (None, RateLimit, None, fable, Some(limit(true, None))),
            (None, Unknown, Some(502), new, Some(BUSY)),
            (None, Unknown, None, untrusted, Some(UNREACHABLE)),
            (Some(busy()), Unknown, None, broken, Some(UNREACHABLE)),
            (Some(silent()), Unknown, None, offline, Some(UNREACHABLE)),
            (Some(busy()), Unknown, None, new, Some(BUSY)),
            (Some(silent()), new_cause(), None, new, Some(UNREACHABLE)),
            (None, Unknown, None, new, None),
            (Some(silent()), Unknown, Some(400), new, None),
            (Some(silent()), InvalidRequest, None, untrusted, None),
        ] {
            let mut service = Service::default();
            for line in tried.iter().chain([&given_up(cause.clone(), words)]) {
                service.on_line(line, NOW);
            }
            let news = service.ends(&mut failed(status), NOW);
            let what = format!("{cause:?}, {status:?}, {words:?} after {tried:?}");
            assert_eq!(news, Ok(told(problem, None)), "{what}");
        }
    }

    #[test]
    fn without_a_word_of_the_clis_only_the_status_says_why_a_turn_failed() {
        let silent = || retry(RetryCause::Unknown, None);
        let went_on =
            [given_up(RetryCause::ServerError, "API Error: 500"), Line::Assistant(Vec::new())];
        for (lines, status, problem) in [
            // Such as a turn that was interrupted while the CLI tried again.
            (&[silent()][..], None, None),
            (&[silent()], Some(400), None),
            (&[], Some(429), Some(BUSY)),
            (&[], Some(529), Some(BUSY)),
            (&went_on, None, None),
        ] {
            let mut service = Service::default();
            for line in lines {
                service.on_line(line, NOW);
            }
            let news = service.ends(&mut failed(status), NOW);
            assert_eq!(news, Ok(told(problem, None)), "{lines:?}, {status:?}");
        }
    }

    #[test]
    fn a_turn_that_went_well_or_ended_for_its_account_or_sign_in_has_no_news() {
        let busy = || given_up(RetryCause::ServerError, "API Error: 500");
        let ends = |line: Line, is_error| {
            let mut service = Service::default();
            service.on_line(&line, NOW);
            let mut result = TurnResult { is_error, ..failed(Some(500)) };
            (service.ends(&mut result, NOW), result.auth_failed)
        };
        assert_eq!(ends(busy(), false), (Ok(None), false), "it went well");
        let signed_out = given_up(RetryCause::AuthenticationFailed, "Not logged in");
        assert_eq!(ends(signed_out, true), (Ok(None), true));
        let unpaid = given_up(RetryCause::BillingError, "Credit balance is too low");
        assert_eq!(ends(unpaid, true), (Err(AccountProblem::Unpaid), false));
    }

    #[test]
    fn a_refused_call_is_the_plans_while_one_of_its_windows_refuses_calls() {
        let resets_at = Some(WallTime(2_000));
        let full = |window| {
            Line::RateLimit(RateLimit {
                window,
                pct: Some(100),
                resets_at,
                rejected: true,
                on_credits: false,
            })
        };
        let mut service = Service::default();
        service.on_line(&full(PlanWindow::OneModel), NOW);
        let refused = retry(RetryCause::RateLimit, Some(429));
        let news = service.on_line(&refused, NOW);
        assert_eq!(news, told(Some(limit(true, resets_at)), Some(500)), "one model's");
        // A window is reported once, and holds in the turns after it.
        service.on_line(&full(PlanWindow::FiveHour), NOW);
        assert_eq!(service.ends(&mut failed(None), NOW), Ok(None));
        service.on_line(&given_up(RetryCause::RateLimit, "You've hit your Opus limit"), NOW);
        let news = service.ends(&mut failed(Some(429)), NOW);
        let shared = Some(limit(false, resets_at));
        assert_eq!(news, Ok(told(shared, None)), "the windows say more than the words");
        let news = service.on_line(&refused, WallTime(2_000));
        assert_eq!(news, told(Some(BUSY), Some(500)), "a burst, once they have reset");
        service.on_line(&full(PlanWindow::OneModel), NOW);
        service.on_line(&Line::MessageStart, NOW);
        let news = service.on_line(&refused, NOW);
        assert_eq!(news, told(Some(BUSY), Some(500)), "nor does one that let a call through");
    }

    #[test]
    fn a_call_that_gets_through_is_told_once() {
        let silent = || retry(RetryCause::Unknown, None);
        let mut service = Service::default();
        assert_eq!(service.on_line(&Line::Partial, NOW), None, "none has failed");
        for answer in [Line::Partial, Line::Assistant(Vec::new())] {
            service.on_line(&silent(), NOW);
            service.on_line(&silent(), NOW);
            assert_eq!(service.on_line(&Line::ToolResults(Vec::new()), NOW), None, "no answer");
            assert_eq!(service.on_line(&answer, NOW), Some(News(None)), "{answer:?}");
            assert_eq!(service.on_line(&answer, NOW), None, "once: {answer:?}");
        }
        service.on_line(&silent(), NOW);
        assert_eq!(service.ends(&mut failed(None), NOW), Ok(None));
        assert_eq!(service.on_line(&Line::Partial, NOW), None, "that call ended with its turn");
    }

    /// The CLI ends a message that was cut off as well, and can write words of its own.
    #[test]
    fn the_end_of_a_message_that_broke_off_is_no_answer() {
        let own = Block::Own(Untrusted::new("No response requested.".to_owned()));
        for line in [Line::PartialEnd, Line::Assistant(vec![own])] {
            let mut service = Service::default();
            service.on_line(&Line::MessageStart, NOW);
            service.on_line(&retry(RetryCause::Unknown, None), NOW);
            assert_eq!(service.on_line(&line, NOW), None, "between two tries: {line:?}");
            assert_eq!(service.on_line(&Line::Partial, NOW), Some(News(None)), "{line:?}");
            service.on_line(&given_up(RetryCause::ServerError, "API Error: 500"), NOW);
            assert_eq!(service.on_line(&line, NOW), None, "{line:?}");
            let news = service.ends(&mut failed(None), NOW);
            assert_eq!(news, Ok(told(Some(BUSY), None)), "after its last word: {line:?}");
        }
    }

    #[test]
    fn a_retry_starts_the_answer_over_until_a_block_of_it_was_complete() {
        let words = || Line::TextDelta(Untrusted::new("At f".to_owned()));
        let whole = |block| Line::Assistant(vec![block]);
        let text = || Untrusted::new("At four.".to_owned());
        let begins = || Line::MessageStart;
        let failed_before = || retry(RetryCause::ServerError, None);
        let init = br#"{"type":"system","subtype":"init","session_id":"s","model":"m"}"#;
        let init = stream::parse(init, &Arc::new(Redactor::new()));
        assert!(matches!(init, Line::Init(_)), "{init:?}");
        for (lines, over, what) in [
            (vec![], false, "no response came"),
            (vec![begins()], false, "none of its text did"),
            (vec![begins(), Line::Partial, words(), words()], true, "some of its text did"),
            (vec![words(), Line::Partial], true, "without the message's start"),
            (vec![begins(), Line::Assistant(vec![]), words()], false, "after a whole thought"),
            (vec![begins(), words(), whole(Block::Text(text()))], false, "after a whole text"),
            (vec![begins(), words(), whole(Block::Own(text()))], true, "the CLI wrote that"),
            (vec![whole(Block::Text(text())), begins(), words()], true, "the next message's"),
            (vec![begins(), words(), failed_before()], false, "said of the try before"),
            (vec![begins(), words(), failed_before(), begins(), words()], true, "and once more"),
            (vec![begins(), words(), init], false, "the turn before's"),
        ] {
            let mut service = Service::default();
            for line in &lines {
                service.on_line(line, NOW);
            }
            let Some(News(Some(call))) = service.on_line(&failed_before(), NOW) else {
                panic!("the call failed: {what}")
            };
            assert_eq!(call.starts_over, over, "{what}");
        }
    }

    /// The Agent SDK's list (`USAGE_LIMIT_ERROR_PREFIXES`, 0.3.358).
    #[test]
    fn every_message_about_a_used_up_limit_names_one() {
        let known = [
            "You've hit your",
            "You've reached your",
            "You're out of usage credits",
            "Your org is out of usage \u{b7} add funds to continue",
            "Your org is out of usage \u{b7} contact your admin",
            "Your seat type doesn't include usage credits",
            "Your seat type doesn't include usage",
            "Your usage allocation has been disabled by your admin",
            "Your group's usage limit is set to $0",
            "Fable 5 requires usage credits",
            "You're out of extra usage",
            "Your seat type doesn't include extra usage",
        ];
        for begins in known {
            let words = format!("{begins} weekly limit").to_ascii_lowercase();
            assert!(names_a_limit(&words), "{begins}");
            let curly = words.replace('\'', "\u{2019}");
            assert!(names_a_limit(&curly), "{curly}");
        }
        for words in LIMITS {
            assert_eq!(words, words.to_ascii_lowercase(), "or it is never found");
        }
        for other in ["request rejected (429)", "server is temporarily limiting requests"] {
            assert!(!names_a_limit(other), "{other}");
        }
    }
}
