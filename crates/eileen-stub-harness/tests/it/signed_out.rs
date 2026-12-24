//! A signed-out claude CLI, as the stub plays it for the worker and the brain driver: the turn it
//! answers with its own words in place of the model's, and what a job is told of it. The brain's
//! own test stands in `brain`.

use std::fs;

use eileen_contracts::harness::WorkerEvent;
use serde_json::{Value, json};

use super::worker::{Scratch, cancel, events_until, script, started};

/// What the CLI marks a message with that it wrote because its sign-in is missing.
pub(super) const SIGN_IN: &str = "authentication_failed";

/// A turn as a signed-out CLI answers it: `text` in a failed `result`, as recorded
/// (`docs/research/2026-10-subscription-harnesses.md`, lesson 2), after a message of its own that
/// it marks with `cause`, as projects that drive the CLI read it (`docs/wp/WP3-harness.md`,
/// `wp3/worker-signed-out`), and the process stays up. Without `init_first` it writes no init
/// for that turn. `turns` is a recorded script, for its first user line and init.
pub(super) fn signed_out(turns: &str, init_first: bool, cause: &str, text: &str) -> String {
    let event = |json: Value| json!({ "kind": "event", "json": json }).to_string();
    let message = event(json!({
        "type": "assistant", "error": cause,
        "message": { "role": "assistant", "content": [{ "type": "text", "text": text }] },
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
    let text = "Not logged in \u{b7} Please run /login";
    for init_first in [true, false] {
        let dir = Scratch::new();
        let path = dir.join("signed-out.ndjson");
        fs::write(&path, signed_out(&hold, init_first, SIGN_IN, text)).unwrap();
        let mut worker = started(&dir, path.to_str().unwrap()).await;
        let events =
            events_until(&mut worker, |event| matches!(event, WorkerEvent::TurnDone { .. })).await;
        let [.., WorkerEvent::AuthFailed { message }, WorkerEvent::TurnDone { is_error: true, .. }] =
            &events[..]
        else {
            panic!("init first {init_first}: {events:?}")
        };
        assert_eq!(message.get(), text, "in the CLI's words");
        cancel(&mut worker).await;
    }
}
