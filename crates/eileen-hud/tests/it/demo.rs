//! The story of the demo (`examples/demo/`) on any system: the HUD can show each step of it, and no
//! control that shows is dead.

use std::time::Duration;

use eileen_contracts::hud::{Corner, HudInput};
use eileen_contracts::ids::{Personal, WallTime};
use eileen_hud::draw::{Rect, Weight};
use eileen_hud::layout::{Screen, Standing, layout};
use eileen_hud::protocol::{decode_state, encode_state};
use eileen_hud::text::{Extent, TextMeasure};
use serde_json::{Value, json};

use self::story::{ONCE_MORE, STEPS, Story};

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

/// What the clicks on the strip ask for at this step.
fn controls(story: &Story) -> Vec<HudInput> {
    let work_area = Rect { x: 0, y: 33, w: 1512, h: 880 };
    let screen = Screen { work_area, dpi_pct: 100 };
    let frame = layout(&story.state, Standing::Latest, &screen, NOW, &Typewriter);
    frame.strip.hits().map(|(_, input)| input.clone()).collect()
}

fn setting(key: &str, value: Value) -> HudInput {
    HudInput::SetSetting { key: key.to_owned(), value: Personal::new(value) }
}

#[test]
fn the_hud_shows_every_step_and_no_control_is_dead() {
    let mut story = Story::new(NOW);
    let mut steps = 1;
    loop {
        let line = encode_state(&story.state).unwrap();
        assert_eq!(decode_state(&line).unwrap(), story.state, "step {steps}");
        for control in controls(&story) {
            let mut then = story.clone();
            let ended = !then.takes(&control, false, NOW);
            assert!(ended || then != story, "step {steps}: nothing comes of {control:?}");
        }
        if !story.goes_on(NOW) {
            break;
        }
        steps += 1;
    }
    assert_eq!(steps, STEPS.len());
}

#[test]
fn it_starts_again_as_the_user_has_set_it_or_ends() {
    let mut story = Story::new(NOW);
    while story.goes_on(NOW) {}
    assert!(story.takes(&setting("hud.corner", json!("top_left")), false, NOW));
    let mut ended = story.clone();
    assert!(!ended.takes(&HudInput::Answer { id: ONCE_MORE, option: 1 }, false, NOW));
    assert!(story.takes(&HudInput::Answer { id: ONCE_MORE, option: 0 }, false, NOW));
    assert_eq!(story.state.speaking, Story::new(NOW).state.speaking);
    assert_eq!(story.state.layout.corner, Corner::TopLeft);
}

#[test]
fn it_waits_while_the_microphone_is_off() {
    let mut story = Story::new(NOW);
    let first = story.lasts(NOW);
    assert!(first > Duration::ZERO);
    assert!(story.takes(&HudInput::Mute, false, NOW));
    assert_eq!(story.lasts(NOW), Duration::MAX);
    let epoch = story.state.mute.epoch;
    assert!(story.takes(&HudInput::Unmute { epoch: epoch + 1 }, false, NOW));
    assert_eq!(story.lasts(NOW), Duration::MAX, "that names another mute");
    assert!(story.takes(&HudInput::Unmute { epoch }, false, NOW));
    assert_eq!(story.lasts(NOW), first);
}
