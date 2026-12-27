//! Who a cancel is recorded as (BUILD.md section 3.3.4): a cancel asked for in a turn, on the
//! fast path or through `jobs_control`, and the cancel that ends a rerouted job, take the
//! variant of the turn's `TurnSource` with the same name, with a scenario's turn and the first
//! run's as `Voice`. A turn from a source that is not the user cannot cancel or reroute, and a
//! turn merged from two parts cancels only if both parts could.

use eileen_contracts::bus::{BusEvent, CancelSource};
use eileen_contracts::connectors::{AppEvent, ConnectorEvent, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{Effect, Input};
use eileen_contracts::ids::{ConnectorId, JobId, TurnId};
use eileen_contracts::jobs::{JobStatus, TurnSource};
use serde_json::json;

use super::jobs::tool_reply;
use super::steering::{accepted_all, control, row, start};
use super::{Harness, brain_turn, cli, done, events, typed};
use crate::control::cancel_by;

/// Why a cancel or reroute from a turn the user did not make is refused.
const NOT_ASKED: &str = "Only something the user asked can cancel or move a job.";

/// A `jobs_control` cancel of the job named `name`, for `turn`.
fn cancel(turn: TurnId, name: &str) -> Input {
    control(turn, json!({ "job": { "name": name }, "action": "cancel" }))
}

/// Who each job a step cancelled was cancelled by.
fn cancelled(effects: &[Effect]) -> Vec<(JobId, CancelSource)> {
    events(effects)
        .into_iter()
        .filter_map(|e| {
            if let BusEvent::JobCancelled { job, by } = e { Some((*job, *by)) } else { None }
        })
        .collect()
}

/// A `jobs_control` reroute of the job named `name` to deep depth, for `turn`.
fn reroute(turn: TurnId, name: &str) -> Input {
    control(turn, json!({ "job": { "name": name }, "action": { "reroute": { "depth": "deep" } } }))
}

/// Resolve's render `r1`, opened as an app task.
fn render(h: &mut Harness) -> JobId {
    let event = AppEvent::RenderStarted { render_job: "r1".to_owned() };
    let app = ConnectorEvent::App { app: "resolve".to_owned(), event };
    let effects = h.step(Input::Sidecar(SidecarId::Apps, SidecarEvent::Event(app)));
    accepted_all(&effects).first().map(|(job, _, _)| *job).expect("an app task")
}

#[test]
fn each_turn_source_records_its_cancel_by_name_or_refuses_it() {
    let connector = TurnSource::Connector(ConnectorId::new("phone.main").unwrap());
    let cases = [
        (TurnSource::Voice, Some(CancelSource::Voice)),
        (TurnSource::Typed, Some(CancelSource::Typed)),
        (TurnSource::Hud, Some(CancelSource::Hud)),
        (TurnSource::Hotkey, Some(CancelSource::Hotkey)),
        (TurnSource::Tray, Some(CancelSource::Tray)),
        (TurnSource::Cli, Some(CancelSource::Cli)),
        (TurnSource::Scenario, Some(CancelSource::Voice)),
        (TurnSource::FirstRun, Some(CancelSource::Voice)),
        (TurnSource::ClaudeSession, None),
        (TurnSource::JobEvent, None),
        (connector, None),
    ];
    for (source, by) in cases {
        assert_eq!(cancel_by(&source), by, "{source:?}");
    }
}

#[test]
fn a_cancel_on_the_fast_path_is_recorded_by_the_turn_s_source() {
    let mut h = Harness::new();
    let job = render(&mut h);
    let effects = h.step(cli("cancel the render"));
    assert_eq!(cancelled(&effects), [(job, CancelSource::Cli)], "eileen say: {effects:?}");
    assert_eq!(row(&h, job).status, JobStatus::Cancelled, "ended");

    let (job, _) = start(&mut h, "general", "the hello file");
    let effects = h.step(typed("cancel the hello file"));
    assert_eq!(cancelled(&effects), [(job, CancelSource::Typed)], "typed: {effects:?}");

    let (job, _) = start(&mut h, "general", "the hello file");
    let effects = h.say("cancel the hello file");
    assert_eq!(cancelled(&effects), [(job, CancelSource::Voice)], "spoken: {effects:?}");
}

#[test]
fn a_jobs_control_cancel_or_reroute_from_a_typed_turn_is_recorded_as_typed() {
    let mut h = Harness::new();
    let (report, _) = start(&mut h, "general", "the report");
    let (turn, _) = brain_turn(&h.step(typed("drop the report job"))).expect("a brain turn");
    let effects =
        h.step(control(turn, json!({ "job": { "name": "the report" }, "action": "cancel" })));
    assert_eq!(cancelled(&effects), [(report, CancelSource::Typed)], "cancel: {effects:?}");
    h.step(done(turn));

    let (search, _) = start(&mut h, "research", "the hotel search");
    let (turn, _) = brain_turn(&h.step(typed("send the search deeper"))).expect("a brain turn");
    let effects = h.step(reroute(turn, "the hotel search"));
    assert_eq!(accepted_all(&effects).len(), 1, "a new job: {effects:?}");
    assert_eq!(cancelled(&effects), [(search, CancelSource::Typed)], "reroute: {effects:?}");
}

#[test]
fn a_merged_turn_s_cancel_is_recorded_by_its_newer_part() {
    let mut h = Harness::new();
    let (report, _) = start(&mut h, "general", "the report");
    let (first, _) = brain_turn(&h.say("Eileen, drop the")).expect("a brain turn");
    let (turn, message) = brain_turn(&h.step(typed("report job"))).expect("the merged turn");
    assert!(turn != first && message.contains("drop the report job"), "merged: {message}");
    let effects =
        h.step(control(turn, json!({ "job": { "name": "the report" }, "action": "cancel" })));
    assert_eq!(cancelled(&effects), [(report, CancelSource::Typed)], "{effects:?}");
}

#[test]
fn a_scenario_s_cancel_is_recorded_as_voice() {
    let mut h = Harness::new();
    let (job, _) = start(&mut h, "general", "the hello file");
    let effects = h.turn_from(&TurnSource::Scenario, "cancel the hello file");
    assert_eq!(cancelled(&effects), [(job, CancelSource::Voice)], "{effects:?}");
}

#[test]
fn a_turn_whose_source_is_not_the_user_cannot_cancel_or_reroute() {
    let mut h = Harness::new();
    let (job, session) = start(&mut h, "general", "the hello file");
    let effects = h.turn_from(&TurnSource::JobEvent, "cancel the hello file");
    assert!(cancelled(&effects).is_empty(), "nothing cancelled: {effects:?}");
    assert!(
        events(&effects).iter().any(
            |e| matches!(e, BusEvent::TurnRouted { reason, .. } if reason == "cancel_by_user_only")
        ),
        "routed as refused: {effects:?}"
    );
    assert!(
        effects.iter().all(|e| matches!(e, Effect::Emit(_))),
        "nothing said, stopped or sent to the worker {session:?}: {effects:?}"
    );

    let (turn, _) =
        brain_turn(&h.turn_from(&TurnSource::ClaudeSession, "drop it")).expect("a brain turn");
    for (input, case) in [
        (cancel(turn, "the hello file"), "cancel"),
        (reroute(turn, "the hello file"), "reroute"),
        (cancel(turn, "the parser fix"), "a job that does not exist"),
    ] {
        let effects = h.step(input);
        assert_eq!(tool_reply(&effects), Some((true, NOT_ASKED.to_owned())), "{case}");
        assert!(cancelled(&effects).is_empty() && accepted_all(&effects).is_empty(), "{case}");
    }
    assert!(!row(&h, job).status.is_terminal(), "not ended");
}

#[test]
fn a_part_whose_source_cannot_cancel_keeps_a_merged_turn_from_cancelling() {
    let mut h = Harness::new();
    let (report, _) = start(&mut h, "general", "the report");
    let first = h.turn_from(&TurnSource::ClaudeSession, "drop the");
    let (first, _) = brain_turn(&first).expect("a brain turn");
    let (turn, message) = brain_turn(&h.step(typed("report job"))).expect("the merged turn");
    assert!(turn != first && message.contains("drop the report job"), "merged: {message}");
    let effects = h.step(cancel(turn, "the report"));
    assert_eq!(tool_reply(&effects), Some((true, NOT_ASKED.to_owned())), "{effects:?}");
    assert!(!row(&h, report).status.is_terminal(), "not ended");
}
