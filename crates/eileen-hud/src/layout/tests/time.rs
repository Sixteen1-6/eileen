//! What changes on the HUD by itself, while the core says nothing.

use std::time::Duration;

use eileen_contracts::hud::{Corner, HudPanel, HudState};
use eileen_contracts::ids::WallTime;
use eileen_contracts::machine::{FitPause, PauseCause};

use super::{DESKTOP, NOW, approval, machine, state};
use crate::draw::Frame;
use crate::layout::{Standing, changes_in, layout};
use crate::text::FixedWidth;

/// A state whose question declines `micros` after [`NOW`].
fn declining_in(micros: i64) -> HudState {
    let mut state = state(Corner::TopRight);
    state.approvals = vec![approval(1, "Send the email to Sam")];
    state.approvals[0].deadline = WallTime(NOW.0 + micros);
    state
}

/// A state whose machine panel says what has been paused since `micros` before [`NOW`].
fn paused_since(micros: &[i64]) -> HudState {
    let mut state = state(Corner::TopRight);
    let mut view = machine::owners_shape();
    let pause = |ago: &i64| FitPause {
        key: "routing.hot_spare".to_owned(),
        cause: PauseCause::BatterySaver,
        since: WallTime(NOW.0 - ago),
    };
    view.paused = micros.iter().map(pause).collect();
    state.panel = Some(HudPanel::Machine(view));
    state
}

fn at(state: &HudState, now: WallTime) -> Frame {
    layout(state, Standing::Latest, &DESKTOP, now, &FixedWidth)
}

fn after(now: WallTime, by: Duration) -> WallTime {
    WallTime(now.0 + i64::try_from(by.as_micros()).unwrap())
}

/// How long each frame from [`NOW`] on stays, `most` of them or to the last. Each is the same until
/// the last microsecond, and then there is another.
fn changes(state: &HudState, most: usize) -> Vec<Duration> {
    let mut now = NOW;
    let mut changes = Vec::new();
    while changes.len() < most {
        let frame = at(state, now);
        let Some(stays) = changes_in(state, now) else {
            assert_eq!(at(state, after(now, Duration::from_hours(24))), frame, "the last");
            break;
        };
        let next = after(now, stays);
        assert_eq!(at(state, WallTime(next.0 - 1)), frame, "at {now:?}");
        assert_ne!(at(state, next), frame, "at {now:?}");
        changes.push(stays);
        now = next;
    }
    changes
}

#[test]
fn a_countdown_changes_with_its_minutes_and_then_with_its_seconds() {
    // Two minutes and a half and 0.3 s: "3 min", "2 min" at 120 s, and "99 s" at 99 s.
    let stays = changes(&declining_in(150_300_000), 1_000);
    let expected = [Duration::from_millis(30_300), Duration::from_secs(21)];
    assert_eq!(stays[..2], expected);
    assert_eq!(stays[2..], [Duration::from_secs(1); 99], "to the last second");
}

#[test]
fn nothing_changes_after_the_deadline() {
    for late in [0, -1, -40_000_000] {
        assert_eq!(changes(&declining_in(late), 1).len(), 0, "{late}");
    }
    assert_eq!(changes(&declining_in(1), 5), [Duration::from_micros(1)]);
}

#[test]
fn a_pause_changes_with_its_minutes() {
    let stays = changes(&paused_since(&[61_500_000]), 3);
    let minute = Duration::from_secs(60);
    assert_eq!(stays, [Duration::from_millis(58_500), minute, minute]);
    // The PC's clock was set back since: a pause that is still to come was just now.
    let ahead = paused_since(&[-70_000_000]);
    assert_eq!(changes_in(&ahead, NOW), Some(Duration::from_secs(130)));
}

#[test]
fn the_first_of_several_changes_counts() {
    let mut both = paused_since(&[1_000_000, 50_000_000]);
    assert_eq!(changes(&both, 3), [10, 49, 11].map(Duration::from_secs));
    both.approvals = vec![approval(1, "Send the email to Sam"), approval(2, "Delete it")];
    both.approvals[1].deadline = WallTime(NOW.0 + 700_000);
    assert_eq!(changes_in(&both, NOW), Some(Duration::from_millis(700)));
    assert_eq!(changes_in(&state(Corner::TopRight), NOW), None);
}
