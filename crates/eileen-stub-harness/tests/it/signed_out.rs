//! A turn whose call to the model failed, as the stub plays it for the worker and the brain driver:
//! the claude CLI answers with its own words in place of the model's. One that says that nobody is
//! signed in tells a job so. The brain's own tests stand in `brain`.

use std::fs;

use eileen_contracts::harness::WorkerEvent;
use serde_json::{Value, json};

use super::worker::{Scratch, cancel, events_until, script, started};

/// What the CLI marks a message with that it wrote because its sign-in is missing.
pub(super) const SIGN_IN: &str = "authentication_failed";

/// Another failure: its mark, and what the CLI says about it.
pub(super) const NO_CREDIT: (&str, &str) = ("billing_error", "Credit balance is too low");

/// A turn whose call to the model failed: `text` in a failed `result`, as recorded for a CLI that
/// is signed out (`docs/research/2026-10-subscription-harnesses.md`, lesson 2), after a message of
/// the CLI's own that it marks with `cause`, as projects that drive the CLI read it
/// (`docs/wp/WP3-harness.md`, `wp3/worker-signed-out`), and the process stays up. Without
/// `init_first` it writes no init for that turn. `turns` is a recorded script, for its first user
/// line and init.
pub(super) fn failed_turn(turns: &str, init_first: bool, cause: &str, text: &str) -> String {
    let event = |json: Value| json!({ "kind": "event", "json": json }).to_string();
    let message = event(json!({
        "type": "assistant", "error": cause,
        "message": { "role": "assistant", "model": "<synthetic>",
                     "content": [{ "type": "text", "text": text }] },
    }));
    let result = event(json!({
        "type": "result", "subtype": "success", "is_error": true, "num_turns": 1,
        "duration_ms": 120, "duration_api_ms": 0, "api_error_status": null, "result": text,
    }));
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
    for ((cause, text), signed_out) in [(never, true), (NO_CREDIT, false)] {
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
