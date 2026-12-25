//! The samples laid out with the Mac's own text engine and drawn by its renderer.

use eileen_contracts::hud::{Corner, HudIntent, HudState};
use eileen_hud_mac::testing::Painter;

use super::{NOW, access, all_on, crowded, mic_states, state};
use crate::draw::{Item, Rect};
use crate::layout::{Screen, Standing, layout};

/// A `MacBook`'s display with this many pixels for each point.
fn screen(scale: u16) -> Screen {
    let pixels = |points: u16| u32::from(points * scale);
    let work_area = Rect { x: 0, y: i32::from(38 * scale), w: pixels(1512), h: pixels(870) };
    Screen { work_area, dpi_pct: 100 * scale }
}

/// Whatever the strip can click on, each thing the microphone does, every indicator, an outline
/// with its label, and all of it at once in the colours for more contrast.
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
    states
}

/// Every frame can be drawn, but for one with a picture in it, which nothing draws yet.
#[test]
fn every_sample_can_be_drawn() {
    for scale in [1, 2] {
        let painter = Painter::new(f64::from(scale));
        for state in states() {
            let frame = layout(&state, Standing::Latest, &screen(scale), NOW, painter.text());
            for layer in [&frame.overlay, &frame.strip] {
                let later = layer.items.iter().any(|item| matches!(item, Item::Image { .. }));
                let drawn = painter.paint(layer);
                assert_eq!(drawn.is_err(), later, "{:?}: {layer:?}", drawn.err());
                let shows = drawn.is_ok_and(|rows| rows.iter().flatten().any(|pixel| pixel[3] > 0));
                assert_eq!(shows, !later && !layer.items.is_empty(), "{layer:?}");
            }
        }
    }
}
