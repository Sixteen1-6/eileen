//! A turn that failed, by its `result` and by the CLI's message before it.

use std::sync::Arc;

use eileen_contracts::harness::{FailedCall, ServiceProblem, WorkerEvent};
use eileen_contracts::ids::Untrusted;
use eileen_trace::Redactor;
use serde_json::{Value, json};

use super::{init, quiet_process, runtime, session_of, worker_with};
use crate::WorkerDriver as _;
use crate::stream::service::News;
use crate::stream::{Line, parse};
use crate::worker::claude::Output;

/// Words of the CLI's that say nothing about the cause.
pub(super) const NAMELESS: &str = "Something failed.";

/// The CLI's own message that a call to the model failed, marked with `error`.
pub(super) fn call_failed(error: &str, text: &str) -> Line {
    let message = json!({ "role": "assistant", "model": "<synthetic>",
                          "content": [{ "type": "text", "text": text }] });
    let line = json!({ "type": "assistant", "error": error, "message": message });
    parse(line.to_string().as_bytes(), &Redactor::new())
}

/// A failed `result` with [`NAMELESS`] words, but for what `other` says.
pub(super) fn failed_result(other: &Value) -> Line {
    let mut line = json!({ "type": "result", "subtype": "success", "is_error": true,
                           "num_turns": 1, "duration_ms": 1, "duration_api_ms": 0,
                           "result": NAMELESS });
    line.as_object_mut().unwrap().extend(other.as_object().unwrap().clone());
    parse(line.to_string().as_bytes(), &Redactor::new())
}

#[test]
fn a_failed_turn_is_judged_by_the_cause_of_the_message_before_its_result() {
    let missing = || call_failed("authentication_failed", NAMELESS);
    let on_hold = || call_failed("account_on_hold", NAMELESS);
    let expired =
        || call_failed("invalid_request", "Login expired \u{b7} Run /login to sign in again");
    let limited = || call_failed("rate_limit", NAMELESS);
    let same = || failed_result(&json!({}));
    let went_well = || failed_result(&json!({ "is_error": false }));
    let unnamed = call_failed("invalid_request", NAMELESS);
    let system = |line: &Value| parse(line.to_string().as_bytes(), &Redactor::new());
    let retry = system(&json!({ "type": "system", "subtype": "api_retry", "attempt": 1,
                                "max_retries": 10, "retry_delay_ms": 2000, "error_status": 529,
                                "error": "overloaded" }));
    let compacted = system(&json!({ "type": "system", "subtype": "compact_boundary",
                                    "compact_metadata": { "trigger": "auto" } }));
    let refused = json!({ "api_error_status": 403 });
    let quoted = json!({ "result": null, "errors": ["gh: You are not logged in."] });
    runtime().block_on(async {
        let mut worker = worker_with(session_of(quiet_process(), Vec::new()), Arc::default());
        for (lines, result, signed_out, what) in [
            (vec![missing()], same(), true, "the cause alone"),
            (Vec::new(), same(), false, "no cause, for that one had its result"),
            (vec![limited(), missing()], same(), true, "the last cause"),
            (vec![missing(), limited()], same(), false, "not an earlier one"),
            (vec![expired()], failed_result(&json!({ "result": "" })), true, "its own words"),
            (vec![missing()], failed_result(&refused), false, "a refused call"),
            (vec![missing()], went_well(), false, "a turn that went well"),
            (vec![on_hold()], went_well(), false, "one that went well, whatever the cause"),
            (vec![unnamed], failed_result(&quoted), false, "another program's"),
            // The model went on, or a new turn began: that cause is not this result's.
            (vec![missing(), Line::Assistant(Vec::new())], same(), false, "a message after it"),
            (vec![on_hold(), Line::Assistant(Vec::new())], same(), false, "whatever it was"),
            (vec![missing(), Line::MessageStart], same(), false, "a message that begins after it"),
            (vec![missing(), Line::Partial], same(), false, "part of a message after it"),
            (vec![missing(), Line::PartialEnd], same(), true, "the end of the one that broke off"),
            (
                vec![missing(), Line::TextDelta(Untrusted::new("Hello".to_owned()))],
                same(),
                false,
                "words after it",
            ),
            (vec![missing(), Line::ToolResults(Vec::new())], same(), false, "a tool's result"),
            (vec![on_hold(), retry], same(), false, "another call that failed after it"),
            (vec![on_hold(), compacted], same(), false, "a shorter conversation to go on with"),
            (
                vec![missing(), Line::Init(Box::new(init("connected", None)))],
                same(),
                false,
                "a new turn",
            ),
        ] {
            for line in lines {
                let given = worker.cli.on_line(line.clone()).await;
                let own = matches!(line, Line::CallFailed(_));
                assert_eq!(given.is_none(), own, "the driver's own: {line:?}");
            }
            // What failed is told first, when it is neither the sign-in nor the account.
            let line = match worker.cli.on_line(result).await {
                Some(Output::Service(_)) => worker.cli.held.take(),
                Some(Output::Line(line)) => Some(line),
                Some(
                    Output::Plan(_)
                    | Output::Bypass(_)
                    | Output::Refused(_)
                    | Output::Exited { .. },
                )
                | None => None,
            };
            let Some(Line::Result(result)) = line else { panic!("{what}: a result") };
            assert_eq!(result.auth_failed, signed_out, "{what}");
        }
        worker.cli.kill().await;
    });
}

#[test]
fn why_a_call_failed_comes_just_before_the_line_that_says_it() {
    runtime().block_on(async {
        for killed in [false, true] {
            let mut worker = worker_with(session_of(quiet_process(), Vec::new()), Arc::default());
            let overloaded = failed_result(&json!({ "api_error_status": 529 }));
            let news = worker.cli.on_line(overloaded).await;
            let busy =
                FailedCall { problem: ServiceProblem::Busy, retry_in_ms: None, starts_over: false };
            assert!(matches!(news, Some(Output::Service(News(Some(call)))) if call == busy));
            if killed {
                worker.cli.kill().await;
            }
            let next = worker.next_event().await;
            assert_eq!(
                matches!(next, Some(WorkerEvent::TurnDone { is_error: true, .. })),
                !killed,
                "{next:?}"
            );
            assert_eq!(matches!(next, Some(WorkerEvent::Exited { .. })), killed, "{next:?}");
            worker.cli.kill().await;
        }
    });
}
