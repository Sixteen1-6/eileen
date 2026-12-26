//! What a session tells of its calls to the model while they get no answer, as the stub plays the
//! claude CLI's lines for the brain and the worker driver (BUILD.md sections 2.3 and 3.3.8).

use std::fs;

use eileen_contracts::harness::{BrainEvent, FailedCall, ServiceProblem, WorkerEvent};
use eileen_contracts::ids::{TurnId, WallTime};
use serde_json::{Value, json};

use super::brain::{
    INSTANCE, TURN_ONE, TURN_TWO, TURNS, delta, finish_answer, next, partial, prompt, ready,
    streamed,
};
use super::signed_out::{BUSY, given_up};
use super::worker::{Scratch, cancel, events_until, script, started};

/// The CLI's line that a call got no answer and is tried again.
fn retry(cause: &str, error_status: Option<u16>, retry_delay_ms: u32) -> Value {
    json!({ "type": "system", "subtype": "api_retry", "attempt": 1, "max_retries": 10,
            "retry_delay_ms": retry_delay_ms, "error_status": error_status, "error": cause })
}

/// The start of the recorded script `turns`, its first user line and init, then `lines`, then the
/// rest of it from its line `from` on.
fn played(turns: &str, lines: &[Value], from: usize) -> String {
    let event = |json: &Value| json!({ "kind": "event", "json": json }).to_string();
    let start = turns.lines().take(2).map(str::to_owned);
    let rest = turns.lines().skip(from).map(str::to_owned);
    start.chain(lines.iter().map(event)).chain(rest).collect::<Vec<_>>().join("\n")
}

/// The line on which the second turn of `turns` begins.
fn second_turn(turns: &str) -> usize {
    turns.lines().skip(1).position(|line| line.contains("await_user")).unwrap() + 1
}

const fn failed(problem: ServiceProblem, retry_in_ms: Option<u32>) -> FailedCall {
    FailedCall { problem, retry_in_ms, starts_over: false }
}

const fn told(turn: TurnId, failed: Option<FailedCall>) -> BrainEvent {
    BrainEvent::Service { instance: INSTANCE, turn, failed }
}

#[tokio::test]
async fn a_brain_tells_of_each_call_that_failed_and_once_when_one_gets_through() {
    let dir = Scratch::new();
    let tries = [retry("unknown", None, 512), retry("overloaded", Some(529), 1_024)];
    let mut brain = ready(&dir, &played(TURNS, &tries, 2)).await;
    prompt(&mut brain, TURN_ONE, "What time is it?").await;
    for call in [
        Some(failed(ServiceProblem::Unreachable, Some(512))),
        Some(failed(ServiceProblem::Busy, Some(1_024))),
        None,
    ] {
        assert_eq!(next(&mut brain).await, Some(told(TURN_ONE, call)));
    }
    finish_answer(&mut brain, TURN_ONE, &["It is ", "half past three."]).await;
    prompt(&mut brain, TURN_TWO, "What's next?").await;
    finish_answer(&mut brain, TURN_TWO, &["You have ", "one meeting ", "at four."]).await;
}

/// The connection dropped after the first words, so the CLI asks for the whole answer again.
#[tokio::test]
async fn a_brain_tells_that_its_answer_starts_over() {
    let dir = Scratch::new();
    let begun = [partial("message_start"), streamed("It is ten "), retry("unknown", None, 512)];
    let mut brain = ready(&dir, &played(TURNS, &begun, 2)).await;
    prompt(&mut brain, TURN_ONE, "What time is it?").await;
    delta(&mut brain, TURN_ONE, "It is ten ").await;
    let call = failed(ServiceProblem::Unreachable, Some(512));
    let call = FailedCall { starts_over: true, ..call };
    assert_eq!(next(&mut brain).await, Some(told(TURN_ONE, Some(call))));
    assert_eq!(next(&mut brain).await, Some(told(TURN_ONE, None)));
    // What came before counts for nothing, so no end is put after it.
    finish_answer(&mut brain, TURN_ONE, &["It is ", "half past three."]).await;
}

#[tokio::test]
async fn a_brain_tells_why_a_call_was_given_up_and_answers_the_next_question() {
    // In 2100, so the window has yet to reset whenever this runs.
    let resets_at = 4_102_444_800;
    let refused = json!({ "type": "rate_limit_event", "rate_limit_info": {
        "status": "rejected", "rateLimitType": "five_hour", "resetsAt": resets_at,
        "overageStatus": "rejected", "isUsingOverage": false } });
    let [message, result] =
        given_up("rate_limit", "You've hit your session limit \u{b7} resets 3:45pm");
    let dir = Scratch::new();
    let lines = played(TURNS, &[refused, message, result], second_turn(TURNS));
    let mut brain = ready(&dir, &lines).await;
    prompt(&mut brain, TURN_ONE, "What time is it?").await;
    let resets_at = Some(WallTime(resets_at * 1_000_000));
    let limit = ServiceProblem::LimitReached { model_only: false, resets_at };
    assert_eq!(next(&mut brain).await, Some(told(TURN_ONE, Some(failed(limit, None)))));
    let end = next(&mut brain).await;
    assert!(matches!(end, Some(BrainEvent::TurnDone { is_error: true, .. })), "{end:?}");
    prompt(&mut brain, TURN_TWO, "What's next?").await;
    finish_answer(&mut brain, TURN_TWO, &["You have ", "one meeting ", "at four."]).await;
}

#[tokio::test]
async fn a_worker_tells_the_same_of_its_calls() {
    let hold = fs::read_to_string(script("driver-hold.ndjson")).unwrap();
    let answer = json!({ "type": "assistant", "message": { "role": "assistant",
        "model": "claude-haiku-5-5", "content": [{ "type": "text", "text": "Building." }] } });
    let (cause, text) = BUSY;
    let [message, result] = given_up(cause, text);
    let tried = retry("unknown", None, 512);
    let dir = Scratch::new();
    let path = dir.join("no-answer.ndjson");
    let lines = [tried.clone(), answer, tried, message, result];
    fs::write(&path, played(&hold, &lines, second_turn(&hold))).unwrap();
    let mut worker = started(&dir, path.to_str().unwrap()).await;
    let ends = |event: &WorkerEvent| matches!(event, WorkerEvent::TurnDone { .. });
    let events = events_until(&mut worker, ends).await;
    let [
        WorkerEvent::Init { .. },
        WorkerEvent::Service { failed: first },
        WorkerEvent::Service { failed: None },
        WorkerEvent::Text { .. },
        WorkerEvent::Service { failed: second },
        WorkerEvent::Service { failed: last },
        WorkerEvent::TurnDone { is_error: true, .. },
    ] = &events[..]
    else {
        panic!("{events:?}")
    };
    let silent = Some(failed(ServiceProblem::Unreachable, Some(512)));
    assert_eq!((*first, *second), (silent, silent));
    // The CLI marks an outage as the vendor's own trouble, but the tries before it got no response.
    assert_eq!(*last, Some(failed(ServiceProblem::Unreachable, None)));
    cancel(&mut worker).await;
}
