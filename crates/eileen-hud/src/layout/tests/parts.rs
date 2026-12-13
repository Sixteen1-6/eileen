//! The strip's approvals and queued jobs, and the overlay's jobs.

use eileen_contracts::hud::{Corner, HudInput, HudJob};
use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::jobs::JobStatus;

use super::super::strip::declines;
use super::{DESKTOP, NOW, approval, click_only, frames, job, lay, state};
use crate::draw::snapshot::render;
use crate::draw::{Item, Rect};
use crate::layout::Screen;

#[test]
fn approvals_and_queued_jobs_sit_on_the_strip() {
    let mut cases = Vec::new();
    for corner in [Corner::BottomRight, Corner::TopLeft] {
        let mut state = state(corner);
        state.approvals = vec![
            approval(1, "Send the email to Sam"),
            click_only(2, "Run the build script in the eileen repository"),
        ];
        state.jobs = vec![
            job(1, "fix the build", JobStatus::Running),
            job(2, "summarise the thread", JobStatus::Queued),
        ];
        cases.push((format!("{corner:?}"), lay(&state, &DESKTOP)));
    }
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

#[test]
fn jobs_show_their_status_progress_and_focus() {
    let line = |text: &str| Some(Untrusted::new(text.to_owned()));
    let mut state = state(Corner::TopRight);
    state.jobs = vec![
        HudJob {
            focus: true,
            pct: Some(40),
            line: line("running the tests"),
            ..job(1, "fix the build", JobStatus::Running)
        },
        job(2, "send the report", JobStatus::AwaitingApproval),
        HudJob { paused: true, ..job(3, "rename the photos", JobStatus::Running) },
        HudJob {
            line: line("the page did not load"),
            ..job(4, "book the table", JobStatus::Failed)
        },
        HudJob { pct: Some(100), ..job(5, "tidy the downloads", JobStatus::Completed) },
        HudJob { ordinal: None, ..job(6, "watch the build", JobStatus::Blocked) },
        job(7, "draft the reply", JobStatus::Cancelled),
        job(8, "resize the window", JobStatus::Interrupted),
    ];
    insta::assert_snapshot!(render(&lay(&state, &DESKTOP)));
}

#[test]
fn every_approval_and_queued_job_has_its_controls_on_the_strip() {
    let mut state = state(Corner::BottomLeft);
    let (first, second) = (approval(1, "Send it"), click_only(2, "Run it"));
    let queued = job(2, "summarise the thread", JobStatus::Queued);
    state.approvals = vec![first.clone(), second.clone()];
    state.jobs = vec![job(1, "fix the build", JobStatus::Running), queued.clone()];
    let frame = lay(&state, &DESKTOP);
    let inputs: Vec<_> = frame.strip.hits().map(|(_, input)| input.clone()).collect();
    assert_eq!(
        inputs,
        [
            HudInput::ToggleMute,
            HudInput::Approve(first.id),
            HudInput::Deny(first.id),
            HudInput::Approve(second.id),
            HudInput::Deny(second.id),
            HudInput::StartAnyway(queued.id),
        ],
    );
    assert_eq!(frame.overlay.hits().count(), 0, "jobs on the overlay take no clicks");
}

#[test]
fn approvals_past_three_wait_behind_a_count() {
    let mut state = state(Corner::BottomRight);
    state.approvals = (1..=5).map(|n| approval(n, "Send it")).collect();
    let frame = lay(&state, &DESKTOP);
    let approves = frame.strip.hits().filter(|(_, i)| matches!(i, HudInput::Approve(_))).count();
    assert_eq!(approves, 3);
    assert!(texts(&frame.strip.items).contains(&"2 more approvals waiting"));
}

#[test]
fn an_approval_that_does_not_fit_is_counted() {
    let short = Screen { work_area: Rect { x: 0, y: 0, w: 1366, h: 200 }, dpi_pct: 100 };
    let mut state = state(Corner::BottomRight);
    state.approvals = vec![approval(1, "Send it"), approval(2, "Send that too")];
    let frame = lay(&state, &short);
    let approves = frame.strip.hits().filter(|(_, i)| matches!(i, HudInput::Approve(_))).count();
    assert_eq!(approves, 1);
    assert!(texts(&frame.strip.items).contains(&"1 more approval waiting"));
}

#[test]
fn the_decline_countdown_rounds_up() {
    let at = |micros: i64| declines(WallTime(NOW.0 + micros), NOW);
    assert_eq!(at(40_000_000), "Declines in 40 s");
    assert_eq!(at(500_000), "Declines in 1 s");
    assert_eq!(at(99_000_000), "Declines in 99 s");
    assert_eq!(at(100_000_000), "Declines in 2 min");
    assert_eq!(at(300_000_000), "Declines in 5 min");
    assert_eq!(at(0), "Declining now");
    assert_eq!(at(-5_000_000), "Declining now");
    assert_eq!(declines(WallTime(i64::MAX), WallTime(i64::MIN)), "Declines in 153722867281 min");
}

pub(super) fn texts(items: &[Item]) -> Vec<&str> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Text(text) => Some(text.content.as_str()),
            Item::Fill { .. }
            | Item::Stroke { .. }
            | Item::Icon { .. }
            | Item::Thumbnail { .. }
            | Item::Image { .. }
            | Item::Hit { .. }
            | Item::ConsentToggle { .. } => None,
        })
        .collect()
}

#[test]
fn a_crowded_strip_leaves_room_for_the_indicators() {
    let small = Screen { work_area: Rect { x: 0, y: 0, w: 1366, h: 728 }, dpi_pct: 125 };
    for corner in [Corner::BottomRight, Corner::TopLeft] {
        let mut state = super::crowded(corner);
        state.jobs.iter_mut().for_each(|job| job.status = JobStatus::Queued);
        state.layout.scale_pct = 175;
        state.indicators.recording = true;
        let frame = lay(&state, &small);
        let recording = frame
            .overlay
            .items
            .iter()
            .any(|item| matches!(item, Item::Icon { icon: crate::draw::Icon::Recording, .. }));
        assert!(recording, "{corner:?}: the recording indicator is drawn");
    }
}
