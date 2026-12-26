//! The samples laid out with the Mac's own text engine and drawn by its renderer.

use eileen_contracts::hud::{Corner, HudIntent, HudPanel, HudState};
use eileen_contracts::ids::Untrusted;
use eileen_hud_mac::testing::Painter;

use super::{NOW, access, all_on, approval, crowded, mic_states, state};
use crate::draw::{Frame, Item, Rect};
use crate::layout::{Screen, Standing, layout, while_hidden};
use crate::pages::Pages;

/// A `MacBook`'s display with this many pixels for each point.
fn screen(scale: u16) -> Screen {
    let pixels = |points: u16| u32::from(points * scale);
    let work_area = Rect { x: 0, y: i32::from(38 * scale), w: pixels(1512), h: pixels(870) };
    Screen { work_area, dpi_pct: 100 * scale }
}

/// Whatever the strip can click on, each thing the microphone does, every indicator, an outline
/// with its label, all of it at once in the colours for more contrast, and a question and a reply
/// that both need several pages.
fn states() -> Vec<HudState> {
    let mut states = access::states();
    states.extend(mic_states().map(|mic| HudState { mic, ..state(Corner::TopRight) }));
    states.push(HudState { indicators: all_on(), ..state(Corner::BottomLeft) });
    let mut aimed = crowded(Corner::TopRight);
    let rect = Rect { x: 300, y: 400, w: 120, h: 40 };
    aimed.intent = Some(HudIntent { rect, label: "Save".to_owned() });
    states.push(aimed.clone());
    aimed.layout.high_contrast = true;
    states.push(aimed);
    let mut long = state(Corner::TopRight);
    let words = "One step after another, and the whole of it is there to read. ".repeat(60);
    long.approvals = vec![approval(1, &words)];
    long.panel = Some(HudPanel::Markdown(Untrusted::new(words)));
    states.push(long);
    states
}

/// Draws both layers, but for one with a picture in it, which nothing draws yet.
fn draws(painter: &Painter, frame: &Frame) {
    for layer in [&frame.overlay, &frame.strip] {
        let later = layer.items.iter().any(|item| matches!(item, Item::Image { .. }));
        let drawn = painter.paint(layer);
        assert_eq!(drawn.is_err(), later, "{:?}: {layer:?}", drawn.err());
        let shows = drawn.is_ok_and(|rows| rows.iter().flatten().any(|pixel| pixel[3] > 0));
        assert_eq!(shows, !later && !layer.items.is_empty(), "{layer:?}");
    }
}

/// Every frame, each page of a long text, and what stays while the rest hides.
#[test]
fn every_sample_can_be_drawn() {
    for scale in [1, 2] {
        let (painter, screen) = (Painter::new(f64::from(scale)), screen(scale));
        let mut turned = 0;
        for state in states() {
            let mut pages = Pages::default();
            loop {
                let frame = layout(&state, Standing::Latest, &screen, NOW, painter.text(), pages);
                draws(&painter, &frame);
                let Some((_, next)) = frame.strip.turns().find(|(_, turn)| turn.next) else {
                    break;
                };
                pages.turn(*next);
                turned += 1;
            }
            let alone = while_hidden(&state, Standing::Latest, &screen, NOW, painter.text());
            if let Some(frame) = alone {
                draws(&painter, &frame);
            }
        }
        assert!(turned > 3, "only {turned} pages were turned");
    }
}
