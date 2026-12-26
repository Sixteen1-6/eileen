//! What a session tells of its calls to the model while they get no answer, as the stub plays the
//! claude CLI's lines for the brain and the worker driver (BUILD.md sections 2.3 and 3.3.8).

use std::fs;
use std::sync::Arc;

use eileen_contracts::harness::{BrainEvent, FailedCall, ServiceProblem, WorkerEvent};
use eileen_contracts::ids::{TurnId, WallTime};
use eileen_contracts::jobs::{PaidCredits, PlanUsage};
use eileen_harness::{ClaudeWorker, HarnessConfig, stream};
use eileen_trace::Redactor;
use serde_json::{Value, json};

use super::brain::{
    INSTANCE, TURN_ONE, TURN_TWO, TURNS, delta, finish_answer, next, partial, prompt, ready,
    streamed,
};
use super::signed_out::{BUSY, given_up};
use super::worker::{HANG, Scratch, cancel, config, events_until, script, start_and_bind, started};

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

/// In 2100, so a window has yet to reset whenever this runs.
const RESETS_AT: i64 = 4_102_444_800;

/// The CLI's line about the five-hour window, which is used up, and whether credits pay for more.
fn used_up(on_credits: bool) -> Value {
    let overage = if on_credits { "allowed" } else { "rejected" };
    json!({ "type": "rate_limit_event", "rate_limit_info": {
        "status": "rejected", "rateLimitType": "five_hour", "resetsAt": RESETS_AT,
        "overageStatus": overage, "isUsingOverage": on_credits } })
}

/// The plan's usage once [`used_up`] was read.
fn usage(on_credits: bool) -> PlanUsage {
    let resets_at = Some(WallTime(RESETS_AT * 1_000_000));
    let paid = PaidCredits { model_only: false, resets_at };
    let on_credits = on_credits.then_some(paid);
    PlanUsage { five_hour_pct: Some(100), resets_at, on_credits, ..PlanUsage::default() }
}

/// The first answer that credits paid for is the first sign of it, so it comes before the end.
#[tokio::test]
async fn a_brain_tells_of_paid_credits_before_the_end_of_the_answer_they_paid_for() {
    let dir = Scratch::new();
    let mut brain = ready(&dir, &played(TURNS, &[used_up(true)], 2)).await;
    prompt(&mut brain, TURN_ONE, "What time is it?").await;
    assert_eq!(next(&mut brain).await, Some(BrainEvent::RateLimit(usage(true))));
    finish_answer(&mut brain, TURN_ONE, &["It is ", "half past three."]).await;
}

/// Each hears of one window alone, and only when something about it is new.
#[tokio::test]
async fn two_workers_share_what_they_hear_of_the_plan() {
    let hold = fs::read_to_string(script("driver-hold.ndjson")).unwrap();
    let week = json!({ "type": "rate_limit_event", "rate_limit_info": { "status": "allowed",
        "rateLimitType": "seven_day", "utilization": 0.4, "resetsAt": RESETS_AT + 60 } });
    let [message, result] = given_up(BUSY.0, BUSY.1);
    let account = stream::Plan::default();
    for (line, heard) in
        [(used_up(true), usage(true)), (week, PlanUsage { seven_day_pct: Some(40), ..usage(true) })]
    {
        let dir = Scratch::new();
        let path = dir.join("plan.ndjson");
        let lines = [line, message.clone(), result.clone()];
        fs::write(&path, played(&hold, &lines, second_turn(&hold))).unwrap();
        let cfg = config(&dir, path.to_str().unwrap(), HANG);
        let cfg = HarnessConfig { plan: account.clone(), ..cfg };
        let mut worker = ClaudeWorker::new(cfg, Arc::new(Redactor::new()));
        start_and_bind(&mut worker).await;
        let of_the_plan = |event: &WorkerEvent| matches!(event, WorkerEvent::RateLimit(_));
        let events = events_until(&mut worker, of_the_plan).await;
        assert_eq!(events.last(), Some(&WorkerEvent::RateLimit(heard)));
        cancel(&mut worker).await;
    }
}

#[tokio::test]
async fn a_brain_tells_why_a_call_was_given_up_and_answers_the_next_question() {
    let [message, result] =
        given_up("rate_limit", "You've hit your session limit \u{b7} resets 3:45pm");
    let dir = Scratch::new();
    let lines = played(TURNS, &[used_up(false), message, result], second_turn(TURNS));
    let mut brain = ready(&dir, &lines).await;
    prompt(&mut brain, TURN_ONE, "What time is it?").await;
    assert_eq!(next(&mut brain).await, Some(BrainEvent::RateLimit(usage(false))));
    let resets_at = usage(false).resets_at;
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
