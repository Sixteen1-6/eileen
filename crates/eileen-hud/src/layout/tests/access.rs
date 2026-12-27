//! The accessibility test's half on the drawn strip (BUILD.md section 2.9): every input a click
//! sends, in a crowded HUD in each corner, a muted mic, every panel, a greyed heard line, the
//! first run's choices, Back and "Save a test", and the bypass mode's bar, is one the table in
//! `access` answers for.

use std::collections::BTreeSet;

use eileen_contracts::hud::{Corner, HudInput, HudPanel, HudState, MicState};
use eileen_contracts::ids::{CallId, SkillId, TurnId, Untrusted};

use super::{CORNERS, DESKTOP, crowded, lay, machine, state};
use crate::access::{Reach, reach, turn};
use crate::protocol::samples::kind;

/// Every state whose strip has something to click: a crowded HUD in each corner, a muted mic,
/// every panel, drafts held both ways, the machine panel, the settings panel twice so that every
/// choice is one to click, a greyed heard line, the first run with the consent box empty and
/// ticked, Back with "Save a test", and the bypass mode.
pub(super) fn states() -> Vec<HudState> {
    let mut states: Vec<_> = CORNERS.into_iter().map(crowded).collect();
    states.push(HudState { mic: MicState::Muted, ..state(Corner::TopRight) });
    let mut panels: Vec<HudPanel> = super::panels::all().into_iter().map(|(_, p)| p).collect();
    panels.extend(super::picks::all().into_iter().map(|(_, panel)| panel));
    panels.push(HudPanel::Machine(machine::owners_shape()));
    panels.push(HudPanel::CommonSettings);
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
    let mut settings = state(Corner::BottomLeft);
    settings.panel = Some(HudPanel::CommonSettings);
    settings.layout.scale_pct = 75;
    settings.layout.opacity_pct = 100;
    settings.layout.show_transcript = false;
    states.push(settings);
    let mut heard = state(Corner::TopRight);
    heard.heard = Some(super::greyed("want coffee before the meeting"));
    states.push(heard);
    for ticked in [false, true] {
        let mut first_run = state(Corner::TopRight);
        first_run.first_run = Some(super::first_run::view(&super::first_run::ALL, ticked));
        states.push(first_run);
    }
    let mut offered = state(Corner::TopRight);
    offered.indicators.go_back = Some(CallId::from_parts(8, 5));
    offered.indicators.save_test = Some(TurnId::from_parts(9, 4));
    states.push(offered);
    let mut allowed = state(Corner::TopRight);
    allowed.indicators.bypass = Some(super::bypass::for_a_task());
    states.push(allowed);
    states
}

/// Everything the strip draws in [`states`] is an input a click may send, each value of a setting
/// included, and has a phrase or a hotkey but for the four gaps that `access` names.
#[test]
fn every_click_the_hud_draws_is_in_the_accessibility_table() {
    let mut drawn = BTreeSet::new();
    let mut gaps = BTreeSet::new();
    let mut settings = BTreeSet::new();
    for state in states() {
        let frame = lay(&state, &DESKTOP);
        for (_, input) in frame.strip.hits() {
            let way = reach(input);
            assert!(way.is_some(), "the table says no click sends {input:?}");
            if way == Some(Reach::Gap) {
                gaps.insert(kind(input));
            }
            drawn.insert(kind(input));
            if let HudInput::SetSetting { key, value } = input {
                settings.insert(format!("{key} {}", value.get()));
            }
        }
    }
    let of = |key: &str| settings.iter().filter(|setting| setting.starts_with(key)).count();
    let keys = ["hud.scale_pct ", "hud.opacity_pct ", "hud.corner ", "hud.show_transcript "];
    assert_eq!(keys.map(of), [5, 5, 4, 2], "every choice of the settings panel is clicked on");
    let known = ["approve_draft", "approve_skill_line", "consent_own_voice", "dismiss_panel"];
    assert_eq!(gaps, known.map(str::to_owned).into());
    assert_eq!(
        drawn,
        [
            "accept_route",
            "answer",
            "approve",
            "approve_draft",
            "approve_skill_line",
            "back",
            "consent_own_voice",
            "continue_desktop_jobs",
            "deny",
            "dismiss_panel",
            "end_bypass",
            "first_run",
            "fix",
            "mute",
            "run_heard_line",
            "save_scenario",
            "set_setting",
            "show_bypassed",
            "start_anyway",
            "unmute",
        ]
        .map(str::to_owned)
        .into(),
        "every input the strip draws today"
    );
}

#[test]
fn every_page_turns_by_voice_with_words_that_nothing_else_has() {
    let ways = [false, true].map(turn);
    assert_eq!(ways, [Reach::Say("previous page"), Reach::Say("next page")]);
    for state in states() {
        for (_, input) in lay(&state, &DESKTOP).strip.hits() {
            assert!(!ways.contains(&reach(input).unwrap()), "{input:?}");
        }
    }
}
