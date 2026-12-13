use std::fmt::Write as _;

use eileen_contracts::hud::{Corner, HudInput, HudLayout, HudState, Indicators, MicState};

use super::{OPACITY_RANGE, SCALE_RANGE, Screen, layout};
use crate::draw::snapshot::render;
use crate::draw::{Frame, Item, Rect, Text, Weight};

/// A 1080p monitor at 100 percent with the taskbar at the bottom.
const DESKTOP: Screen = Screen { work_area: Rect { x: 0, y: 0, w: 1920, h: 1040 }, dpi_pct: 100 };

/// A second monitor to the right, at 150 percent.
const LAPTOP: Screen = Screen { work_area: Rect { x: 1920, y: 0, w: 2880, h: 1560 }, dpi_pct: 150 };

fn state(corner: Corner) -> HudState {
    HudState {
        v: 1,
        layout: HudLayout {
            corner,
            scale_pct: 100,
            opacity_pct: 90,
            show_transcript: true,
            high_contrast: false,
        },
        mic: MicState::Listening,
        conversation: None,
        heard: None,
        speaking: None,
        jobs: Vec::new(),
        approvals: Vec::new(),
        intent: None,
        input_lock: None,
        lease: None,
        watch: None,
        panel: None,
        suggestions: Vec::new(),
        first_run: None,
        indicators: Indicators::default(),
    }
}

fn all_on() -> Indicators {
    Indicators {
        learning: true,
        recording: true,
        off_the_record: true,
        plan_usage_pct: Some(95),
        brain_warming: true,
        rendering_voice: true,
        desktop_jobs_paused: true,
        machine: None,
    }
}

const CORNERS: [Corner; 4] =
    [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight];

fn mic_states() -> [MicState; 6] {
    [
        MicState::LoadingSpeech,
        MicState::Listening,
        MicState::Hearing { level_pct: 62 },
        MicState::Muted,
        MicState::Dictating { target: "Notepad".to_owned() },
        MicState::SpeechRestarting,
    ]
}

/// Several frames in one snapshot, each under a heading.
fn frames<'a>(cases: impl IntoIterator<Item = (String, &'a Frame)>) -> String {
    let mut out = String::new();
    for (heading, frame) in cases {
        writeln!(out, "# {heading}\n{}", render(frame)).unwrap();
    }
    out
}

#[test]
fn the_strip_sits_in_each_corner_and_scales_with_dpi() {
    let mut cases = Vec::new();
    for corner in CORNERS {
        cases.push((format!("{corner:?} on the desktop"), layout(&state(corner), &DESKTOP)));
    }
    let mut big = state(Corner::BottomRight);
    big.layout.scale_pct = 150;
    cases.push(("BottomRight at 150% on the laptop at 150% DPI".to_owned(), layout(&big, &LAPTOP)));
    big.layout.corner = Corner::TopLeft;
    big.layout.scale_pct = 75;
    cases.push(("TopLeft at 75% on the laptop".to_owned(), layout(&big, &LAPTOP)));
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

#[test]
fn every_mic_state_has_its_icon_label_and_colour() {
    let cases: Vec<_> = mic_states()
        .into_iter()
        .map(|mic| {
            let mut state = state(Corner::BottomRight);
            state.mic = mic.clone();
            (format!("{mic:?}"), layout(&state, &DESKTOP))
        })
        .collect();
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

#[test]
fn indicators_stack_away_from_the_strip() {
    let mut cases = Vec::new();
    for corner in [Corner::TopLeft, Corner::BottomRight] {
        let mut state = state(corner);
        state.indicators = all_on();
        cases.push((format!("{corner:?} with every indicator"), layout(&state, &DESKTOP)));
        state.indicators = Indicators { plan_usage_pct: Some(31), ..Indicators::default() };
        cases.push((format!("{corner:?} with plan usage only"), layout(&state, &DESKTOP)));
    }
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

#[test]
fn high_contrast_draws_borders_and_pure_colours() {
    let mut state = state(Corner::BottomLeft);
    state.layout.high_contrast = true;
    state.mic = MicState::Hearing { level_pct: 100 };
    state.indicators = all_on();
    insta::assert_snapshot!(render(&layout(&state, &DESKTOP)));
}

#[test]
fn everything_stays_on_its_window_and_the_screen() {
    let screens = [
        DESKTOP,
        LAPTOP,
        Screen { work_area: Rect { x: -3840, y: -200, w: 3840, h: 2100 }, dpi_pct: 250 },
        Screen { work_area: Rect { x: 0, y: 0, w: 1366, h: 728 }, dpi_pct: 100 },
        Screen { work_area: Rect { x: 0, y: 0, w: 200, h: 600 }, dpi_pct: 100 },
        Screen { work_area: Rect { x: 0, y: 0, w: 640, h: 90 }, dpi_pct: 200 },
    ];
    for screen in screens {
        for (corner, high_contrast) in CORNERS.into_iter().flat_map(|c| [(c, false), (c, true)]) {
            for scale_pct in [SCALE_RANGE.0, 100, 175, SCALE_RANGE.1] {
                for mic in mic_states() {
                    let mut state = state(corner);
                    state.layout.scale_pct = scale_pct;
                    state.layout.high_contrast = high_contrast;
                    state.mic = mic;
                    state.indicators = all_on();
                    let frame = layout(&state, &screen);
                    let case = format!("{corner:?} {scale_pct}% {high_contrast} on {screen:?}");
                    for layer in [&frame.overlay, &frame.strip] {
                        assert!(within(&layer.bounds, &screen.work_area), "{case}: {layer:?}");
                        for item in &layer.items {
                            assert!(within(item.rect(), &layer.bounds), "{case}: {item:?}");
                        }
                    }
                    assert!(!overlaps(&frame.overlay.bounds, &frame.strip.bounds), "{case}");
                }
            }
        }
    }
}

#[test]
fn only_the_mic_button_takes_a_click_and_only_on_the_strip() {
    for mic in mic_states() {
        let mut state = state(Corner::TopRight);
        state.mic = mic;
        state.indicators = all_on();
        let frame = layout(&state, &DESKTOP);
        assert_eq!(frame.overlay.hits().count(), 0, "the overlay is click-through");
        let hits: Vec<_> = frame.strip.hits().collect();
        assert_eq!(hits.len(), 1);
        let (rect, input) = hits[0];
        assert_eq!(input, &HudInput::ToggleMute);
        let button = frame.strip.items.iter().find_map(|item| match item {
            Item::Fill { rect, radius, .. } if *radius == rect.w / 2 => Some(*rect),
            Item::Fill { .. }
            | Item::Stroke { .. }
            | Item::Text(_)
            | Item::Icon { .. }
            | Item::Hit { .. } => None,
        });
        assert_eq!(Some(*rect), button, "the hit covers the round button");
    }
}

#[test]
fn scale_and_opacity_outside_their_ranges_are_held_to_them() {
    let mut low = state(Corner::BottomRight);
    low.layout.scale_pct = 0;
    low.layout.opacity_pct = 0;
    let mut floor = low.clone();
    floor.layout.scale_pct = SCALE_RANGE.0;
    floor.layout.opacity_pct = OPACITY_RANGE.0;
    assert_eq!(layout(&low, &DESKTOP), layout(&floor, &DESKTOP));
    assert_eq!(layout(&low, &DESKTOP).strip.opacity_pct, OPACITY_RANGE.0);

    let mut high = state(Corner::BottomRight);
    high.layout.scale_pct = u16::MAX;
    high.layout.opacity_pct = u8::MAX;
    let mut ceiling = high.clone();
    ceiling.layout.scale_pct = SCALE_RANGE.1;
    ceiling.layout.opacity_pct = OPACITY_RANGE.1;
    assert_eq!(layout(&high, &DESKTOP), layout(&ceiling, &DESKTOP));
}

#[test]
fn nothing_stacks_when_no_indicator_is_on() {
    let frame = layout(&state(Corner::BottomRight), &DESKTOP);
    assert_eq!(frame.overlay.items, []);
    assert_eq!(frame.overlay.bounds.h, 0);
}

#[test]
fn text_debug_leaves_the_text_out() {
    let text = Text {
        rect: Rect::default(),
        content: "call my sister".to_owned(),
        size: 14,
        weight: Weight::Regular,
        colour: crate::draw::Rgba([0, 0, 0, 255]),
        max_lines: 1,
        align: crate::draw::Align::Start,
    };
    let debug = format!("{text:?}");
    assert!(!debug.contains("sister"), "{debug}");
    assert!(debug.contains("chars: 14"), "{debug}");
}

fn within(inner: &Rect, outer: &Rect) -> bool {
    let (ix, iy, ox, oy) =
        (i64::from(inner.x), i64::from(inner.y), i64::from(outer.x), i64::from(outer.y));
    ix >= ox
        && iy >= oy
        && ix + i64::from(inner.w) <= ox + i64::from(outer.w)
        && iy + i64::from(inner.h) <= oy + i64::from(outer.h)
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    let (ax, ay, bx, by) = (i64::from(a.x), i64::from(a.y), i64::from(b.x), i64::from(b.y));
    ax < bx + i64::from(b.w)
        && bx < ax + i64::from(a.w)
        && ay < by + i64::from(b.h)
        && by < ay + i64::from(a.h)
}

#[test]
fn a_narrow_work_area_gets_a_smaller_hud_with_everything_on_it() {
    let narrow = Screen { work_area: Rect { x: 0, y: 0, w: 200, h: 600 }, dpi_pct: 100 };
    let mut state = state(Corner::TopRight);
    state.indicators = all_on();
    let frame = layout(&state, &narrow);
    let strip = frame.strip.bounds;
    assert!(strip.w < 320, "scaled down: {strip:?}");
    assert_eq!(strip.x, 200 - i32::try_from(strip.w).unwrap() - strip.y, "equal margins");
    let icons = frame.overlay.items.iter().filter(|item| matches!(item, Item::Icon { .. })).count();
    assert_eq!(icons, 7, "every indicator still fits");
    assert!(frame.overlay.items.iter().any(|item| matches!(item, Item::Text(_))), "plan usage");
}
