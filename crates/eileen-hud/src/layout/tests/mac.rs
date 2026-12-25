//! The samples laid out with the Mac's own text engine and drawn by its renderer.

use eileen_contracts::ids::WallTime;
use eileen_hud_mac::testing::Painter;

use super::access::states;
use crate::draw::{Item, Rect};
use crate::layout::{Screen, Standing, layout};

/// A `MacBook`'s display with this many pixels for each point.
fn screen(scale: u16) -> Screen {
    let pixels = |points: u16| u32::from(points * scale);
    let work_area = Rect { x: 0, y: i32::from(38 * scale), w: pixels(1512), h: pixels(870) };
    Screen { work_area, dpi_pct: 100 * scale }
}

/// Every frame can be drawn, but for one with a picture or a live thumbnail in it, which nothing
/// draws yet.
#[test]
fn every_sample_can_be_drawn() {
    for scale in [1, 2] {
        let painter = Painter::new(f64::from(scale));
        for state in states() {
            let now = WallTime(1_765_000_000_000_000);
            let frame = layout(&state, Standing::Latest, &screen(scale), now, painter.text());
            for layer in [&frame.overlay, &frame.strip] {
                let later =
                    |item: &Item| matches!(item, Item::Image { .. } | Item::Thumbnail { .. });
                let expected = !layer.items.is_empty() && !layer.items.iter().any(later);
                let drawn = painter.paint(layer);
                assert_eq!(drawn.is_ok(), expected, "{:?}: {layer:?}", drawn.err());
            }
        }
    }
}
