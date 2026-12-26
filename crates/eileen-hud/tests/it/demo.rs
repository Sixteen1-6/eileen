//! The story of the demo (`examples/demo/`) on any system: the HUD can show each step of it, and no
//! control that shows is dead.

use std::time::Duration;

use eileen_contracts::hud::{Corner, HudInput, HudPanel, HudState, MicState};
use eileen_contracts::ids::{ApprovalId, Personal, WallTime};
use eileen_hud::draw::{Frame, Rect, Weight};
use eileen_hud::layout::{Screen, Standing, layout};
use eileen_hud::pages::Pages;
use eileen_hud::protocol::{decode_state, encode_state};
use eileen_hud::text::{Extent, TextMeasure};
use serde_json::json;

use self::story::{ANYONES, ONCE_MORE, STEPS, Story, WAITS, YOURS};

#[path = "../../examples/demo/story.rs"]
mod story;

const NOW: WallTime = WallTime(0);

/// An engine whose characters are three fifths as wide as they are high.
#[derive(Debug)]
struct Typewriter;

impl TextMeasure for Typewriter {
    fn measure(&self, content: &str, width: u32, size: u32, _: Weight) -> Option<Extent> {
        let fits = usize::try_from(width * 5 / (size * 3)).unwrap().max(1);
        let lines = content.lines().map(|line| line.chars().count().div_ceil(fits).max(1));
        Some(Extent { lines: u32::try_from(lines.sum::<usize>()).unwrap(), width })
    }
}

/// This step on a screen of so many points from top to bottom.
fn shown(story: &Story, high: u32) -> Frame {
    let screen = Screen { work_area: Rect { x: 0, y: 33, w: 1512, h: high }, dpi_pct: 100 };
    layout(&story.state, Standing::Latest, &screen, NOW, &Typewriter, Pages::default())
}

/// What the clicks on the strip ask for at this step.
fn controls(story: &Story) -> Vec<HudInput> {
    shown(story, 880).strip.hits().map(|(_, input)| input.clone()).collect()
}

const fn answer(option: u8) -> HudInput {
    HudInput::Answer { id: ONCE_MORE, option }
}

/// The story once it shows a step with this in it.
fn at(step: impl Fn(&Story) -> bool) -> Story {
    let mut story = Story::new(NOW);
    while !step(&story) {
        assert!(story.goes_on(NOW), "the story has no such step");
    }
    story
}

#[test]
fn the_hud_shows_every_step_and_no_control_is_dead() {
    let mut story = Story::new(NOW);
    let mut steps = vec![controls(&story)];
    loop {
        let (step, offers) = (steps.len(), steps.last().unwrap());
        let line = encode_state(&story.state).unwrap();
        assert_eq!(decode_state(&line).unwrap(), story.state, "step {step}");
        for control in offers {
            let mut then = story.clone();
            let ended = !then.takes(control, false, NOW);
            assert!(ended || then != story, "step {step}: nothing comes of {control:?}");
        }
        if !story.goes_on(NOW) {
            break;
        }
        steps.push(controls(&story));
    }
    assert_eq!(steps.len(), STEPS.len());
    let offers = |step: &fn(&HudInput) -> bool| steps.iter().flatten().any(step);
    let controls: [fn(&HudInput) -> bool; 7] = [
        |click| matches!(click, HudInput::Mute),
        |click| matches!(click, HudInput::StartAnyway(_)),
        |click| matches!(click, HudInput::Approve(_)),
        |click| matches!(click, HudInput::Deny(_)),
        |click| matches!(click, HudInput::SetSetting { .. }),
        |click| matches!(click, HudInput::ShowBypassed),
        |click| matches!(click, HudInput::EndBypass),
    ];
    assert_eq!(controls.map(|control| offers(&control)), [true; 7]);
    let last = steps.last().unwrap();
    assert!(last.contains(&answer(0)) && last.contains(&answer(1)), "{last:?}");
}

#[test]
fn it_starts_again_as_the_user_has_set_it_or_ends() {
    let mut story = Story::new(NOW);
    while story.goes_on(NOW) {}
    let corner = Personal::new(json!("top_left"));
    let corner = HudInput::SetSetting { key: "hud.corner".to_owned(), value: corner };
    assert!(story.takes(&corner, false, NOW) && story.takes(&HudInput::Mute, false, NOW));
    assert!(!story.clone().takes(&answer(1), false, NOW));
    assert!(story.takes(&answer(0), false, NOW));
    let new = Story::new(NOW);
    assert_eq!((&story.state.speaking, story.state.panel), (&new.state.speaking, None));
    assert_eq!((story.state.layout.corner, story.state.mic), (Corner::TopLeft, MicState::Muted));
}

/// Eileen takes some clicks only from the user's own hand.
#[test]
fn it_says_whether_such_a_click_would_do_for_real() {
    let mut story = Story::new(NOW);
    loop {
        for click in controls(&story) {
            let says = |physical| {
                let mut then = story.clone();
                then.takes(&click, physical, NOW);
                let words = then.state.speaking.unwrap_or_default();
                [words == ANYONES, words.ends_with(YOURS)]
            };
            let by_hand = matches!(click, HudInput::Approve(_) | HudInput::StartAnyway(_));
            assert_eq!(
                [says(false), says(true)],
                [[by_hand, false], [false, by_hand]],
                "{click:?}"
            );
        }
        if !story.goes_on(NOW) {
            break;
        }
    }
}

#[test]
fn a_long_reply_has_pages_on_any_screen_and_stays_while_somebody_reads_on() {
    let mut story = at(|story| story.state.panel.is_some());
    for high in [600, 880, 2_160] {
        assert_eq!(shown(&story, high).strip.turns().count(), 1, "{high}: the first has only Next");
    }
    let turns = |back| HudInput::Pages { back, next: true };
    let before = story.lasts(NOW);
    assert!(story.takes(&turns(false), false, NOW) && story.lasts(NOW) == before);
    assert!(story.takes(&turns(true), false, NOW) && story.lasts(NOW) > before);
}

#[test]
fn the_bar_ends_the_mode_and_opens_the_list_of_what_it_let_through() {
    let allowed = at(|story| story.state.indicators.bypass.is_some());
    let mut story = allowed.clone();
    assert!(story.takes(&HudInput::ShowBypassed, false, NOW));
    let Some(HudPanel::Bypassed { calls, older: 0 }) = &story.state.panel else {
        panic!("no list")
    };
    let count = story.state.indicators.bypass.as_ref().unwrap().let_through;
    assert_eq!(calls.len(), usize::try_from(count).unwrap());
    assert!(story.lasts(NOW) > allowed.lasts(NOW));
    // They stay where they are in time, none before the mode began.
    assert!(calls.iter().all(|call| call.at == NOW));
    let mut later = allowed.clone();
    assert!(later.takes(&HudInput::ShowBypassed, false, WallTime(100_000_000)));
    assert_eq!(later.state.panel, story.state.panel);
    assert!(story.takes(&HudInput::DismissPanel, false, NOW), "only the list closes");
    assert!(story.state.panel.is_none() && story.state.indicators.bypass.is_some());
    assert!(story.takes(&HudInput::EndBypass, false, NOW));
    assert_eq!(story.state.indicators.bypass, None);
    let ended = story.clone();
    assert!(story.takes(&HudInput::EndBypass, false, NOW) && story == ended, "once");
    let mut unseen = allowed;
    assert!(unseen.goes_on(NOW) && unseen.state.indicators.bypass.is_none(), "it ends by itself");
}

#[test]
fn an_answer_counts_for_the_approval_that_is_open() {
    let asks = at(|story| !story.state.approvals.is_empty());
    let id = asks.state.approvals[0].id;
    let other = ApprovalId::from_parts(0, 2);
    let mut story = asks.clone();
    for click in [HudInput::Approve(other), HudInput::Deny(other)] {
        assert!(story.takes(&click, false, NOW) && story == asks, "{click:?}");
    }
    for (first, second) in
        [(HudInput::Approve(id), HudInput::Deny(id)), (HudInput::Deny(id), HudInput::Approve(id))]
    {
        let mut story = asks.clone();
        assert!(story.takes(&first, false, NOW) && story.state.approvals.is_empty());
        let answered = story.clone();
        assert!(story.takes(&second, false, NOW) && story == answered, "{second:?}");
        assert!(story.lasts(NOW) < asks.lasts(NOW), "the deadline went with the approval");
        let next = |story: &Story| story.state.indicators.bypass.is_some();
        assert!(story.goes_on(NOW) && next(&story), "nobody failed to answer");
    }
}

#[test]
fn it_waits_while_the_microphone_is_off() {
    let mut story = Story::new(NOW);
    let first = story.lasts(NOW);
    assert!(first > Duration::ZERO);
    assert!(story.takes(&HudInput::Mute, false, NOW));
    assert_eq!((story.lasts(NOW), story.state.speaking.as_deref()), (Duration::MAX, Some(WAITS)));
    let epoch = story.state.mute.epoch;
    let muted = story.clone();
    for nothing in [HudInput::Mute, HudInput::Unmute { epoch: epoch + 1 }] {
        assert!(story.takes(&nothing, false, NOW) && story == muted, "{nothing:?}");
    }
    assert!(story.takes(&HudInput::Unmute { epoch }, true, NOW));
    assert_eq!((story.lasts(NOW), story.state.mic), (first, MicState::Listening));
    assert!(story.state.speaking.is_some_and(|words| words.ends_with(YOURS)));
    let mut by_a_program = muted;
    assert!(by_a_program.takes(&HudInput::Unmute { epoch }, false, NOW));
    assert_eq!(by_a_program.state.speaking.as_deref(), Some(ANYONES));

    // Close then takes the panel away and leaves the story where it is.
    let mut story = at(|story| story.state.panel.is_some());
    assert!(story.takes(&HudInput::Mute, false, NOW));
    let closed = HudState { panel: None, ..story.state.clone() };
    assert!(story.takes(&HudInput::DismissPanel, false, NOW));
    assert_eq!((story.lasts(NOW), story.state), (Duration::MAX, closed));

    // At the last question there is nothing to wait for, so it ends the story as ever.
    let mut story = Story::new(NOW);
    while story.goes_on(NOW) {}
    assert!(story.takes(&HudInput::Mute, false, NOW));
    assert!(!story.takes(&HudInput::DismissPanel, false, NOW));

    // An approval shows how long it is open, and is over by then.
    let mut story = at(|story| !story.state.approvals.is_empty());
    let deadline = story.lasts(NOW);
    assert!(story.takes(&HudInput::Mute, false, NOW));
    assert_eq!(story.lasts(NOW), deadline);
}
