//! The accessibility test's half on the drawn strip (BUILD.md section 2.9): every input a click
//! sends, in a crowded HUD in each corner, a muted mic, every panel, a greyed heard line and the
//! first run's choices, is one the table in `access` answers for.

use std::collections::BTreeSet;

use eileen_contracts::hud::{Corner, HudPanel, HudState, MicState};
use eileen_contracts::ids::{SkillId, Untrusted};

use super::{CORNERS, DESKTOP, crowded, lay, machine, state};
use crate::access::reach;
use crate::protocol::samples::kind;

/// Every state whose strip has something to click: a crowded HUD in each corner, a muted mic,
/// every panel, drafts held both ways, the machine panel, a greyed heard line, and the first run
/// with the consent box empty and ticked.
pub(super) fn states() -> Vec<HudState> {
    let mut states: Vec<_> = CORNERS.into_iter().map(crowded).collect();
    states.push(HudState { mic: MicState::Muted, ..state(Corner::TopRight) });
    let mut panels: Vec<HudPanel> = super::panels::all().into_iter().map(|(_, p)| p).collect();
    panels.extend(super::picks::all().into_iter().map(|(_, panel)| panel));
    panels.push(HudPanel::Machine(machine::owners_shape()));
    panels.push(HudPanel::DraftReview {
        skill: SkillId::new("resolve-goto-15").unwrap(),
        text: Untrusted::new("---\nname: resolve-goto-15\n---\nOpen the Edit page.".to_owned()),
        held_lines: vec![4],
    });
    for panel in panels {
        let mut with_panel = state(Corner::TopRight);
        with_panel.panel = Some(panel);
        states.push(with_panel);
    }
    let mut heard = state(Corner::TopRight);
    heard.heard = Some(super::greyed("want coffee before the meeting"));
    states.push(heard);
    for ticked in [false, true] {
        let mut first_run = state(Corner::TopRight);
        first_run.first_run = Some(super::first_run::view(&super::first_run::ALL, ticked));
        states.push(first_run);
    }
    states
}

/// Everything the strip draws in [`states`] is an input a click may send. `access` checks that
/// each of those is reached by a phrase or a hotkey, whether or not a state here draws it.
#[test]
fn every_click_the_hud_draws_is_in_the_accessibility_table() {
    let mut drawn = BTreeSet::new();
    for state in states() {
        let frame = lay(&state, &DESKTOP);
        for (_, input) in frame.strip.hits() {
            assert!(reach(input).is_some(), "the table says no click sends {input:?}");
            drawn.insert(kind(input));
        }
    }
    assert_eq!(
        drawn,
        [
            "accept_route",
            "answer",
            "approve",
            "approve_draft",
            "approve_skill_line",
            "consent_own_voice",
            "continue_desktop_jobs",
            "deny",
            "dismiss_panel",
            "first_run",
            "fix",
            "mute",
            "run_heard_line",
            "set_setting",
            "start_anyway",
            "unmute",
        ]
        .map(str::to_owned)
        .into(),
        "every input the strip draws today"
    );
}
