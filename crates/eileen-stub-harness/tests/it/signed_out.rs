//! A turn whose call to the model failed, as the stub plays it for the worker and the brain driver:
//! the claude CLI answers with its own words in place of the model's. When nobody is signed in, or
//! the vendor does not serve the account, a job says so. The brain's own tests stand in `brain`.

use std::fs;

use eileen_contracts::harness::{AccountProblem, WorkerEvent, WorkerRefusal};
use eileen_harness::DriverError;
use serde_json::{Value, json};

use super::worker::{
    Scratch, cancel, events_until, faults, refusals, rest, script, started, with_logs,
};

/// What the CLI marks a message with that it wrote because its sign-in is missing.
pub(super) const SIGN_IN: &str = "authentication_failed";

/// A failure that is not the account's: its mark, and what the CLI says about it.
pub(super) const BUSY: (&str, &str) = ("server_error", "API Error: Repeated 529 Overloaded errors");

/// The failures that are the account's, each with its mark and what the CLI says about it, as the
/// vendor's error reference has it. For an account to verify it has nothing, so those words are
/// made up.
pub(super) const ACCOUNTS: [(AccountProblem, &str, &str); 4] = [
    (AccountProblem::Unpaid, "billing_error", "Credit balance is too low"),
    (
        AccountProblem::OnHold,
        "account_on_hold",
        "Your account is on hold and can't use Claude Code. View details or appeal: \
         https://claude.ai/restricted",
    ),
    (AccountProblem::Unverified, "verification_required", "Please run /login once verified."),
    (
        AccountProblem::SubscriptionOff,
        "oauth_org_not_allowed",
        "Your organization has disabled Claude subscription access for Claude Code \u{b7} Use an \
         Anthropic API key instead, or ask your admin to enable access",
    ),
];

/// The end of a turn whose call to the model failed: `text` in a failed `result`, as recorded for a
/// CLI that is signed out (`docs/research/2026-10-subscription-harnesses.md`, lesson 2), after a
/// message of the CLI's own that it marks with `cause`, as projects that drive the CLI read it
/// (`docs/wp/WP3-harness.md`, `wp3/worker-signed-out`).
pub(super) fn given_up(cause: &str, text: &str) -> [Value; 2] {
    let message = json!({
        "type": "assistant", "error": cause,
        "message": { "role": "assistant", "model": "<synthetic>",
                     "content": [{ "type": "text", "text": text }] },
    });
    let result = json!({
        "type": "result", "subtype": "success", "is_error": true, "num_turns": 1,
        "duration_ms": 120, "duration_api_ms": 0, "api_error_status": null, "result": text,
    });
    [message, result]
}

/// A turn that ends as [`given_up`] has it, after which the process stays up. Without `init_first`
/// it writes no init for that turn. `turns` is a recorded script, for its first user line and init.
pub(super) fn failed_turn(turns: &str, init_first: bool, cause: &str, text: &str) -> String {
    let event = |json: Value| json!({ "kind": "event", "json": json }).to_string();
    let [message, result] = given_up(cause, text).map(event);
    let stays_up = json!({ "kind": "delay", "ms": 600_000 }).to_string();
    let mut turns = turns.lines().map(str::to_owned);
    let (question, init) = (turns.next().unwrap(), turns.next().unwrap());
    let script = if init_first {
        vec![question, init, message, result, stays_up]
    } else {
        // Behind the delay the init is never played, but the stub gets ready by its servers.
        vec![question, message, result, stays_up, init]
    };
    script.join("\n")
}

#[tokio::test]
async fn a_signed_out_cli_fails_the_job_with_that_reason() {
    let hold = fs::read_to_string(script("driver-hold.ndjson")).unwrap();
    let never = (SIGN_IN, "Not logged in \u{b7} Please run /login");
    for ((cause, text), signed_out) in [(never, true), (BUSY, false)] {
        for init_first in [true, false] {
            let dir = Scratch::new();
            let path = dir.join("failed-turn.ndjson");
            fs::write(&path, failed_turn(&hold, init_first, cause, text)).unwrap();
            let mut worker = started(&dir, path.to_str().unwrap()).await;
            let ends = |event: &WorkerEvent| matches!(event, WorkerEvent::TurnDone { .. });
            let events = events_until(&mut worker, ends).await;
            let Some(WorkerEvent::TurnDone { is_error: true, summary, .. }) = events.last() else {
                panic!("{cause}, init first {init_first}: {events:?}")
            };
            assert_eq!(summary.get(), text, "in the CLI's words");
            let said = |event| matches!(event, &WorkerEvent::AuthFailed { .. });
            assert_eq!(events.iter().any(said), signed_out, "{cause}: {events:?}");
            cancel(&mut worker).await;
        }
    }
}

/// Its mark alone tells it. The CLI may stay up after such a turn, but no later one can do better.
#[test]
fn an_account_the_vendor_does_not_serve_ends_the_session_with_that_reason() {
    let hold = fs::read_to_string(script("driver-hold.ndjson")).unwrap();
    for (problem, cause, text) in ACCOUNTS {
        for init_first in [true, false] {
            let dir = Scratch::new();
            let path = dir.join("failed-turn.ndjson");
            fs::write(&path, failed_turn(&hold, init_first, cause, text)).unwrap();
            let (events, logs) = with_logs(async {
                let mut worker = started(&dir, path.to_str().unwrap()).await;
                rest(&mut worker).await
            });
            let what = format!("{cause}, init first {init_first}: {events:?}");
            let refused = WorkerEvent::Refused { reason: WorkerRefusal::Account(problem) };
            let (init, end) = events.split_at(usize::from(init_first));
            assert!(init.iter().all(|event| matches!(event, WorkerEvent::Init { .. })), "{what}");
            let [first, WorkerEvent::Exited { .. }] = end else { panic!("{what}") };
            assert_eq!(first, &refused, "in place of the turn's end: {what}");
            assert_eq!(refusals(&logs), [DriverError::Account(problem).to_string()]);
            assert_eq!(faults(&logs), [format!("a call to the model failed: {cause}")]);
            assert!(!format!("{logs:?}").contains(text), "no CLI text in the log");
        }
    }
}
