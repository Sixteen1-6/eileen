//! The first run's row: its choices with the consent box, "getting ready" and the reveal.

use eileen_contracts::hud::{Corner, FirstRunChoice, FirstRunView, HudInput, HudPanel};
use eileen_contracts::record::BlobRef;

use super::{DESKTOP, frames, lay, state};
use crate::draw::{Frame, Icon, Item, Rect};
use crate::layout::NORMAL;

const ALL: [FirstRunChoice; 3] =
    [FirstRunChoice::Tour, FirstRunChoice::Skip, FirstRunChoice::Surprise];

fn view(choices: &[FirstRunChoice], ticked: bool) -> FirstRunView {
    FirstRunView {
        choices: choices.to_vec(),
        consent_own_voice: ticked,
        progress_pct: None,
        reveal: false,
    }
}

fn ready(pct: u8) -> FirstRunView {
    FirstRunView { progress_pct: Some(pct), ..view(&[], false) }
}

fn reveal() -> FirstRunView {
    FirstRunView { reveal: true, ..view(&[], true) }
}

fn open(view: FirstRunView, corner: Corner) -> Frame {
    let mut state = state(corner);
    state.first_run = Some(view);
    lay(&state, &DESKTOP)
}

fn first_run_inputs(frame: &Frame) -> Vec<HudInput> {
    let inputs = frame.strip.hits().map(|(_, input)| input.clone());
    inputs.filter(|input| matches!(input, HudInput::FirstRun { .. })).collect()
}

fn toggles(frame: &Frame) -> Vec<Rect> {
    let rects = frame.strip.items.iter().filter_map(|item| match item {
        Item::ConsentToggle { rect } => Some(*rect),
        Item::Fill { .. }
        | Item::Stroke { .. }
        | Item::Text(_)
        | Item::Icon { .. }
        | Item::Image { .. }
        | Item::Thumbnail { .. }
        | Item::Hit { .. } => None,
    });
    rects.collect()
}

#[test]
fn every_first_run_view() {
    let voices = HudPanel::VoicePicker {
        voices: vec!["Heart".to_owned(), "Bella".to_owned()],
        samples: vec![BlobRef::from_digest([7; 32]), BlobRef::from_digest([8; 32])],
    };
    let mut picking = state(Corner::TopRight);
    picking.first_run = Some(reveal());
    picking.panel = Some(voices);
    let cases = [
        ("the three choices", open(view(&ALL, false), Corner::TopRight)),
        ("the box ticked by voice", open(view(&ALL, true), Corner::TopRight)),
        ("bottom left", open(view(&ALL, false), Corner::BottomLeft)),
        ("the tour alone", open(view(&[FirstRunChoice::Tour], false), Corner::TopRight)),
        ("getting ready", open(ready(40), Corner::TopRight)),
        ("the reveal", open(reveal(), Corner::TopRight)),
        ("picking another voice", lay(&picking, &DESKTOP)),
    ];
    insta::assert_snapshot!(frames(cases.iter().map(|(name, frame)| ((*name).to_owned(), frame))));
}

#[test]
fn each_choice_sends_itself_with_the_box_s_tick() {
    for ticked in [false, true] {
        let frame = open(view(&ALL, ticked), Corner::TopRight);
        let wanted: Vec<_> = ALL
            .iter()
            .map(|choice| HudInput::FirstRun { choice: *choice, consent_own_voice: ticked })
            .collect();
        assert_eq!(first_run_inputs(&frame), wanted);
    }
}

#[test]
fn the_box_and_its_sentence_toggle_without_sending() {
    let frame = open(view(&ALL, false), Corner::TopRight);
    let [toggle] = toggles(&frame)[..] else { panic!("one consent toggle") };
    let sentence = frame.strip.items.iter().find_map(|item| {
        let Item::Text(text) = item else { return None };
        text.content.starts_with("Let Eileen use my voice").then_some(text.rect)
    });
    assert!(super::within(&sentence.unwrap(), &toggle));
    let boxes: Vec<_> = frame
        .strip
        .items
        .iter()
        .filter_map(|item| {
            let Item::Stroke { rect, colour, .. } = item else { return None };
            (*colour == NORMAL.text).then_some(*rect)
        })
        .collect();
    assert_eq!(boxes.len(), 1, "an empty box");
    assert!(super::within(&boxes[0], &toggle));
    for (hit, _) in frame.strip.hits() {
        assert!(!super::overlaps(hit, &toggle), "no button under the box");
    }
    let ticked = open(view(&ALL, true), Corner::TopRight);
    let ticks = ticked
        .strip
        .items
        .iter()
        .filter(|item| matches!(item, Item::Icon { icon: Icon::Tick, .. }));
    assert_eq!(ticks.count(), 1);

    let no_surprise =
        open(view(&[FirstRunChoice::Tour, FirstRunChoice::Skip], false), Corner::TopRight);
    assert_eq!(toggles(&no_surprise), [], "the box belongs to the surprise path");
}

#[test]
fn the_row_says_how_to_choose_by_voice() {
    let say = |view| {
        let frame = open(view, Corner::TopRight);
        let texts = super::parts::texts(&frame.strip.items);
        texts.into_iter().find(|text| text.starts_with("Or say")).map(str::to_owned)
    };
    assert_eq!(
        say(view(&ALL, false)).as_deref(),
        Some(
            "Or say \"take the tour\", \"skip\" or \"show me something cool\". Say \"yes, use my \
             voice\" to tick the box."
        )
    );
    assert_eq!(
        say(view(&ALL, true)).as_deref(),
        Some("Or say \"take the tour\", \"skip\" or \"show me something cool\".")
    );
    assert_eq!(
        say(view(&[FirstRunChoice::Tour], false)).as_deref(),
        Some("Or say \"take the tour\".")
    );
    assert_eq!(say(ready(10)), None);
}

#[test]
fn getting_ready_never_says_what_is_being_prepared() {
    let frame = open(ready(40), Corner::TopRight);
    assert_eq!(super::parts::texts(&frame.strip.items), ["Listening", "Getting ready"]);
    let fills: Vec<_> = frame
        .strip
        .items
        .iter()
        .filter_map(|item| {
            let Item::Fill { rect, colour, .. } = item else { return None };
            (*colour == NORMAL.accent).then_some(*rect)
        })
        .collect();
    let [bar] = fills[..] else { panic!("one filled bar") };
    assert_eq!(bar.w, 304 * 40 / 100);
    assert_eq!(first_run_inputs(&frame), []);
    let full = open(ready(250), Corner::TopRight);
    assert_eq!(full, open(ready(100), Corner::TopRight), "held to 100 percent");
}

#[test]
fn getting_ready_hides_the_voice_indicator() {
    let voice = |first_run: FirstRunView| {
        let mut state = state(Corner::TopRight);
        state.indicators.rendering_voice = true;
        state.first_run = Some(first_run);
        let frame = lay(&state, &DESKTOP);
        frame.overlay.items.iter().any(|item| matches!(item, Item::Icon { icon: Icon::Voice, .. }))
    };
    assert!(!voice(ready(40)), "it would say what is being prepared");
    assert!(voice(view(&ALL, false)), "shown again once the lines are ready");
}

#[test]
fn the_box_stays_under_its_choice_in_any_order() {
    let frame =
        open(view(&[FirstRunChoice::Surprise, FirstRunChoice::Tour], false), Corner::TopRight);
    let [toggle] = toggles(&frame)[..] else { panic!("one consent toggle") };
    let choice_y = |wanted: FirstRunChoice| {
        let picked = |input: &HudInput| {
            let HudInput::FirstRun { choice, .. } = input else { return false };
            *choice == wanted
        };
        frame.strip.hits().find(|(_, input)| picked(input)).map(|(rect, _)| rect.y)
    };
    let (surprise, tour) = (choice_y(FirstRunChoice::Surprise), choice_y(FirstRunChoice::Tour));
    assert!(surprise < Some(toggle.y) && Some(toggle.y) < tour, "{surprise:?} {toggle:?} {tour:?}");
}

#[test]
fn nothing_shows_while_the_demo_runs() {
    let running = open(view(&[], true), Corner::TopRight);
    assert_eq!(running, lay(&state(Corner::TopRight), &DESKTOP));
}

#[test]
fn the_first_run_comes_before_approvals_and_stays_on_the_strip() {
    let mut state = super::crowded(Corner::TopRight);
    state.first_run = Some(view(&ALL, false));
    let frame = lay(&state, &DESKTOP);
    let ys: Vec<i32> = frame.strip.hits().map(|(rect, _)| rect.y).collect();
    let inputs: Vec<_> = frame.strip.hits().map(|(_, input)| input.clone()).collect();
    let first = inputs.iter().position(|input| matches!(input, HudInput::FirstRun { .. }));
    let approve = inputs.iter().position(|input| matches!(input, HudInput::Approve(_)));
    assert_eq!(first, Some(1), "right after the mic");
    assert!(approve.is_none_or(|at| ys[at] > ys[1]));
    let surprise_first = view(&[FirstRunChoice::Surprise, FirstRunChoice::Tour], false);
    for first_run in [view(&ALL, false), view(&ALL, true), surprise_first, ready(70), reveal()] {
        super::panels::stays_on_the_strip(|state| state.first_run = Some(first_run.clone()));
    }
}
