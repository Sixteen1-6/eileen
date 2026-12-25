//! The intent outline: where the next click or keystroke lands, outlined and labelled on the
//! overlay before the action.

use eileen_contracts::hud::{Corner, HudIntent};

use super::{
    CORNERS, DESKTOP, LAPTOP, SCALE_RANGE, Screen, approval, frames, lay, overlaps, state, within,
};
use crate::draw::{Frame, Item, Rect, Rgba};
use crate::layout::intent::{LINES, MIN_OPACITY};
use crate::layout::{HIGH_CONTRAST, NORMAL, bottom, right, union};

fn aim(rect: Rect, label: &str) -> HudIntent {
    HudIntent { rect, label: label.to_owned() }
}

fn with(intent: HudIntent, corner: Corner) -> Frame {
    let mut state = super::crowded(corner);
    state.intent = Some(intent);
    lay(&state, &DESKTOP)
}

/// The outline and the label's box: the overlay's last four items are the outline's two lines,
/// the inner one just inside the outer, the label's fill and its text.
fn drawn(frame: &Frame) -> (Rect, Rect) {
    match &frame.overlay.items[frame.overlay.items.len() - 4..] {
        [
            Item::Stroke { rect: outline, width: outer, colour: dark, .. },
            Item::Stroke { rect: inside, width: inner, colour: light, .. },
            Item::Fill { rect: label, colour: under, .. },
            Item::Text(words),
        ] => {
            assert_eq!([*dark, *light], LINES);
            assert_eq!([*under, words.colour], LINES, "the label wears the outline's colours");
            assert!(within(&words.rect, label), "{words:?} in {label:?}");
            assert_eq!(outer, inner, "two lines of one width");
            let side = |edge: i32, by: u32| edge + i32::try_from(by).unwrap();
            assert_eq!(inside.x, side(outline.x, (*outer).min(outline.w / 2)), "side by side");
            assert_eq!(inside.y, side(outline.y, (*outer).min(outline.h / 2)), "side by side");
            assert!(within(inside, outline), "{inside:?} in {outline:?}");
            (*outline, *label)
        }
        other => panic!("no intent outline at the end: {other:?}"),
    }
}

/// How bright `colour` is, from 0 to 1 (WCAG 2.2, relative luminance).
fn luminance([red, green, blue]: [f64; 3]) -> f64 {
    let linear = |channel: f64| {
        let channel = channel / 255.0;
        if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
}

/// The contrast between two colours, from 1 to 21 (WCAG 2.2, contrast ratio).
pub(super) fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The least contrast that the better of `lines` has against any background, when the window
/// they are on is drawn at `opacity` percent. The backgrounds are every mix of 18 levels a
/// channel.
fn least_contrast(lines: &[Rgba], opacity: u8) -> f64 {
    let alpha = f64::from(opacity) / 100.0;
    let levels = || (0..=255_u8).step_by(15).map(f64::from);
    let mut least = f64::INFINITY;
    for red in levels() {
        for (green, blue) in levels().flat_map(|green| levels().map(move |blue| (green, blue))) {
            let under = [red, green, blue];
            let best = lines.iter().map(|Rgba([r, g, b, _])| {
                let over = [r, g, b].map(|&channel| f64::from(channel));
                let mixed = [0, 1, 2].map(|i| alpha * over[i] + (1.0 - alpha) * under[i]);
                contrast(mixed, under)
            });
            least = least.min(best.fold(0.0, f64::max));
        }
    }
    least
}

const SAVE: Rect = Rect { x: 900, y: 500, w: 80, h: 28 };

#[test]
fn every_intent_outline() {
    let cases = [
        ("a button mid-screen", with(aim(SAVE, "Save"), Corner::BottomRight)),
        (
            "at the top edge, the label below",
            with(aim(Rect { x: 0, y: 0, w: 46, h: 30 }, "File"), Corner::BottomRight),
        ),
        (
            "at the right edge, the label kept on screen",
            with(aim(Rect { x: 1880, y: 400, w: 40, h: 24 }, "Close tab"), Corner::BottomLeft),
        ),
        (
            "a long label, capped",
            with(aim(SAVE, &"Render queue item ".repeat(10)), Corner::TopLeft),
        ),
    ];
    insta::assert_snapshot!(frames(cases.iter().map(|(name, frame)| ((*name).to_owned(), frame))));
}

#[test]
fn the_outline_surrounds_the_target_and_the_label_leaves_it_clear() {
    let frame = with(aim(SAVE, "Save"), Corner::BottomRight);
    let (outline, label) = drawn(&frame);
    assert!(within(&SAVE, &outline) && SAVE != outline);
    assert!(!overlaps(&label, &SAVE), "the label leaves the target clear when it has room");
    assert!(label.y < outline.y, "above, when there is room");
    let top = with(aim(Rect { x: 0, y: 0, w: 46, h: 30 }, "File"), Corner::BottomRight);
    let (outline, label) = drawn(&top);
    assert_eq!((outline.x, outline.y), (0, 0), "cut to the work area");
    assert!(label.y > outline.y, "below, with no room above");
    let canvas = Rect { x: 0, y: 0, w: 1920, h: 1040 };
    let (outline, label) = drawn(&with(aim(canvas, "Canvas"), Corner::BottomRight));
    assert_eq!(outline, canvas, "cut to the work area");
    assert!(within(&label, &canvas) && label.y > outline.y, "inside the outline's top edge");
    assert_eq!(label.x, outline.x, "at its left end");
    let column = Rect { x: 1600, y: 0, w: 320, h: 1040 };
    let frame = with(aim(column, "Timeline"), Corner::TopRight);
    let (outline, label) = drawn(&frame);
    assert!(label.y > outline.y && right(&label) < frame.strip.bounds.x, "beside the strip");
}

#[test]
fn one_line_of_the_outline_stands_out_from_any_background() {
    for opacity in [MIN_OPACITY, 90, 100] {
        let least = least_contrast(&LINES, opacity);
        assert!(least >= 3.0, "{least:.2}:1 at {opacity} percent");
    }
    // Why there are two: one line, whatever its colour, is lost on some background.
    for line in [LINES[0], LINES[1], NORMAL.accent, HIGH_CONTRAST.accent] {
        let least = least_contrast(&[line], 100);
        assert!(least < 1.1, "{line:?} alone has {least:.2}:1");
    }
}

#[test]
fn a_faint_hud_shows_the_outline_at_an_opacity_it_can_be_seen_at() {
    let layers = |opacity_pct: u8, target: Option<Rect>| {
        let mut state = state(Corner::BottomRight);
        state.layout.opacity_pct = opacity_pct;
        state.intent = target.map(|rect| aim(rect, "Save"));
        let frame = lay(&state, &DESKTOP);
        (frame.overlay.opacity_pct, frame.strip.opacity_pct)
    };
    assert_eq!(layers(20, None), (20, 20));
    assert_eq!(layers(20, Some(SAVE)), (MIN_OPACITY, 20), "the strip stays as the user set it");
    assert_eq!(layers(90, Some(SAVE)), (90, 90), "an opacity that is enough does not change");
    let elsewhere = Rect { x: LAPTOP.work_area.x + 300, ..SAVE };
    assert_eq!(layers(20, Some(elsewhere)), (20, 20), "no outline, no change");
}

#[test]
fn the_overlay_grows_to_hold_the_outline_and_still_takes_no_clicks() {
    for corner in CORNERS {
        let mut state = super::crowded(corner);
        let plain = lay(&state, &DESKTOP);
        state.intent = Some(aim(SAVE, "Save"));
        let frame = lay(&state, &DESKTOP);
        assert_eq!(frame.strip, plain.strip, "the strip does not move");
        assert_eq!(frame.overlay.items[..plain.overlay.items.len()], plain.overlay.items[..]);
        assert!(within(&plain.overlay.bounds, &frame.overlay.bounds));
        for item in &frame.overlay.items {
            assert!(within(item.rect(), &frame.overlay.bounds), "{corner:?}: {item:?}");
        }
        assert!(within(&frame.overlay.bounds, &DESKTOP.work_area));
        assert_eq!(frame.overlay.hits().count(), 0, "click-through");
    }
    let mut empty = state(Corner::TopRight);
    empty.intent = Some(aim(SAVE, "Save"));
    let frame = lay(&empty, &DESKTOP);
    let (outline, label) = drawn(&frame);
    let left = label.x.min(outline.x);
    assert_eq!(frame.overlay.bounds.x, left, "only the outline and label when nothing else shows");
}

#[test]
fn the_label_never_lies_over_the_hud_s_own_boxes() {
    // What a hostile app could call its button, and an honest one with a long name.
    let names = [
        "  Deny     Allow  ",
        "Eileen is not recording",
        "Schedule this message for tomorrow morning",
    ];
    let mut met_the_hud = 0;
    for (corner, screen) in CORNERS.into_iter().flat_map(|c| [(c, DESKTOP), (c, LAPTOP)]) {
        let mut state = state(corner);
        state.approvals = vec![approval(1, "Send the email to Sam")];
        state.indicators.recording = true;
        state.input_lock = Some("Claude".to_owned());
        let plain = lay(&state, &screen);
        let column = union(plain.strip.bounds, plain.overlay.bounds);
        let area = screen.work_area;
        let rows = (area.y..bottom(&area) - 24).step_by(29).filter(|y| {
            let near = column.y - 60..bottom(&column) + 60;
            near.contains(y)
        });
        for y in rows {
            for x in (area.x..right(&area) - 120).step_by(37) {
                let target = Rect { x, y, w: 120, h: 24 };
                for name in names {
                    state.intent = Some(aim(target, name));
                    let frame = lay(&state, &screen);
                    let (outline, label) = drawn(&frame);
                    assert!(!overlaps(&label, &column), "{corner:?} {target:?} {label:?}");
                    assert!(!overlaps(&label, &target), "{corner:?} {target:?} {label:?}");
                    met_the_hud += u32::from(overlaps(&outline, &column));
                }
            }
        }
    }
    assert!(met_the_hud > 100, "the targets come up to the HUD and lie under it");
}

#[test]
fn no_button_on_the_strip_looks_like_the_label() {
    for high_contrast in [false, true] {
        let mut state = super::crowded(Corner::BottomRight);
        state.layout.high_contrast = high_contrast;
        let frame = lay(&state, &DESKTOP);
        let mut buttons = 0;
        for (rect, input) in frame.strip.hits() {
            let mut faces = frame.strip.items.iter().filter_map(|item| {
                let Item::Fill { rect: face, colour, .. } = item else { return None };
                (face == rect).then_some(*colour)
            });
            let Some(colour) = faces.next() else { continue };
            assert_ne!(colour, LINES[0], "{input:?}");
            buttons += 1;
        }
        assert!(buttons > 5, "{buttons} buttons");
    }
}

#[test]
fn a_target_without_a_name_gets_the_outline_alone() {
    let named = with(aim(SAVE, "Save"), Corner::BottomRight).overlay.items.len();
    for name in ["", "  ", "\u{200b}", "\u{3164}\u{202e}", "\n\t"] {
        let items = with(aim(SAVE, name), Corner::BottomRight).overlay.items;
        assert_eq!(items.len(), named - 2, "{name:?} shows no empty box");
        assert!(matches!(items.last(), Some(Item::Stroke { .. })), "{name:?} keeps the outline");
    }
}

#[test]
fn only_a_target_on_the_hud_s_work_area_is_outlined() {
    let outlined = |target: Rect| {
        let mut state = state(Corner::BottomRight);
        let plain = lay(&state, &DESKTOP);
        state.intent = Some(aim(target, "Export"));
        lay(&state, &DESKTOP) != plain
    };
    assert!(!outlined(Rect { x: LAPTOP.work_area.x + 300, y: 200, w: 120, h: 40 }), "elsewhere");
    assert!(!outlined(Rect { x: i32::MIN, y: i32::MIN, w: 10, h: 10 }));
    assert!(!outlined(Rect { x: 0, y: 1040, w: 200, h: 40 }), "the taskbar, below the work area");
    assert!(outlined(Rect { x: 0, y: 0, w: 0, h: 0 }), "a caret on the work area's corner");
    assert!(outlined(Rect { x: -500, y: -500, w: u32::MAX, h: u32::MAX }), "a huge target");
}

#[test]
fn every_outline_stays_on_the_work_area() {
    let screens = [
        DESKTOP,
        LAPTOP,
        Screen { work_area: Rect { x: -3840, y: -200, w: 3840, h: 2100 }, dpi_pct: 250 },
        Screen { work_area: Rect { x: 0, y: 0, w: 640, h: 90 }, dpi_pct: 200 },
    ];
    for screen in screens {
        let area = screen.work_area;
        let (x, y) = (area.x, area.y);
        let targets = [
            Rect { x: x + 400, y: y + 60, w: 80, h: 24 },
            Rect { x, y, w: 30, h: 20 },
            Rect { x: right(&area) - 10, y: bottom(&area) - 10, w: 40, h: 40 },
            Rect { x: x - 100, y: y - 100, w: area.w + 200, h: area.h + 200 },
            Rect { x: i32::MAX - 5, y: i32::MAX - 5, w: u32::MAX, h: u32::MAX },
        ];
        for target in targets {
            for corner in CORNERS {
                for (scale_pct, high_contrast) in [(SCALE_RANGE.0, false), (175, true)] {
                    let mut state = super::crowded(corner);
                    state.layout.scale_pct = scale_pct;
                    state.layout.high_contrast = high_contrast;
                    state.intent = Some(aim(target, &"Label ".repeat(60)));
                    let frame = lay(&state, &screen);
                    let case = format!("{target:?} {corner:?} {scale_pct}% on {screen:?}");
                    assert!(within(&frame.overlay.bounds, &area), "{case}");
                    for item in &frame.overlay.items {
                        assert!(within(item.rect(), &frame.overlay.bounds), "{case}: {item:?}");
                    }
                    assert_eq!(frame.overlay.hits().count(), 0, "{case}: click-through");
                }
            }
        }
    }
}

#[test]
fn the_label_is_shown_without_hidden_characters_and_at_most_200_of_them() {
    let frame = with(aim(SAVE, "Sa\u{202E}ve\u{200F}\nnow"), Corner::BottomRight);
    let texts = super::parts::texts(&frame.overlay.items);
    assert_eq!(texts.last(), Some(&"Save now"));
    let frame = with(aim(SAVE, &"x".repeat(5_000)), Corner::BottomRight);
    let last = super::parts::texts(&frame.overlay.items).last().map(|text| text.chars().count());
    assert_eq!(last, Some(200));
}
