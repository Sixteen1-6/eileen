//! The intent outline (BUILD.md section 2.6, visible intent): an outline around where the next
//! click or keystroke lands and a label naming it, shown before the action. The outline is two
//! lines side by side, one black and one white, because it lies on another app's window: whatever
//! colour that has, one of the two stands out from it. Both lines and the label are on the
//! overlay, which takes no clicks, so they never block the target; the overlay grows to cover
//! them. Only a target that touches the HUD's work area is outlined, and all of it stays inside
//! that work area, so the overlay never grows past it whatever rectangle the target app reports.
//!
//! The label is the target app's own text, and that app may want it to read like something the HUD
//! says. So it goes through `shown`, it is white on black, which no button of the strip is, and it
//! is never placed over the HUD's own column: there it could stand where a button is, or hide that
//! Eileen is recording.

use eileen_contracts::hud::HudIntent;

use super::{
    Ctx, GAP, INNER, PAD, SMALL, SMALL_LINE, Screen, blank, bottom, offset, right, shown, signed,
    span, text_width, union,
};
use crate::draw::{Align, Item, Rect, Rgba, Text, Weight};

// Sizes in device-independent pixels at 100 percent.
/// The space between the target and its outline.
const OUTLINE_GAP: u32 = 2;
/// The outline's and the label's corner radius.
const OUTLINE_RADIUS: u32 = 4;
/// The space around the label's text.
const LABEL_PAD: u32 = PAD / 2;
/// The label's height: one small line and its padding.
const LABEL: u32 = SMALL_LINE + 2 * LABEL_PAD;
/// The most characters of the label read for the HUD.
const LABEL_CHARS: usize = 200;

/// The outline's outer line and its inner one. Any background is at least 3:1 from one of the
/// two, the contrast WCAG 2.2 asks of a focus indicator (its technique C40), in both themes.
pub(super) const LINES: [Rgba; 2] = [Rgba([0, 0, 0, 255]), Rgba([255, 255, 255, 255])];
/// The least opacity, percent, at which one of [`LINES`] still has that contrast. The overlay is
/// drawn at no less while an outline shows, so a faint `hud.opacity` cannot hide where a click
/// lands.
pub(super) const MIN_OPACITY: u8 = 70;

/// Draws the outline around `intent.rect` and the label beside it, inside the work area, and
/// returns the rectangle that holds both so the overlay can grow to it, or `None` when the target
/// does not touch the work area. `column` is where the HUD's own boxes are, the strip's and the
/// overlay's. A label with nothing to read, or with no place of its own, is left out.
pub(super) fn draw(
    items: &mut Vec<Item>,
    intent: &HudIntent,
    column: &Rect,
    screen: &Screen,
    ctx: Ctx<'_>,
) -> Option<Rect> {
    let area = screen.work_area;
    let target = intent.rect;
    // A caret-sized target still counts on the work area's edge.
    let probe = Rect { w: target.w.max(1), h: target.h.max(1), ..target };
    if !meets(&probe, &area) {
        return None;
    }
    let width = ctx.line_width();
    let grow = ctx.px(OUTLINE_GAP).saturating_add(width.saturating_mul(2));
    let outline = clip(
        Rect {
            x: target.x.saturating_sub(signed(grow)),
            y: target.y.saturating_sub(signed(grow)),
            w: target.w.saturating_add(grow.saturating_mul(2)),
            h: target.h.saturating_add(grow.saturating_mul(2)),
        },
        &area,
    );
    let radius = ctx.px(OUTLINE_RADIUS);
    let [outer, inner] = LINES;
    items.push(Item::Stroke { rect: outline, radius, width, colour: outer });
    let inside = inset(outline, width);
    let bend = radius.saturating_sub(width);
    items.push(Item::Stroke { rect: inside, radius: bend, width, colour: inner });

    let content = shown(&intent.label, LABEL_CHARS);
    if blank(&content) {
        return Some(outline);
    }
    // Bold words can be wider than the estimate, and one em more keeps a short name whole.
    let wide = text_width(&content, SMALL).saturating_add(SMALL + 2 * LABEL_PAD);
    let (w, h) = (ctx.px(wide.min(INNER)).min(area.w), ctx.px(LABEL).min(area.h));
    let Some(label) = label_place(w, h, &outline, column, &area, ctx) else {
        return Some(outline);
    };
    items.push(Item::Fill { rect: label, radius, colour: outer });
    let pad = ctx.px(LABEL_PAD);
    let words =
        Rect { x: offset(label.x, pad), w: label.w.saturating_sub(pad.saturating_mul(2)), ..label };
    items.push(Item::Text(Text {
        rect: words,
        content,
        size: ctx.px(SMALL),
        weight: Weight::Bold,
        colour: inner,
        max_lines: 1,
        align: Align::Start,
    }));
    Some(union(outline, label))
}

/// The first of these places for a label of `w` by `h` that is on the work area and clear of the
/// HUD's `column`: above the outline, or below it, in line with its left edge or else beside the
/// column; then just inside the outline's top edge, over the target's top corner, for a target
/// nearly as tall as the work area. `None` when the column leaves room for none of them.
fn label_place(
    w: u32,
    h: u32,
    outline: &Rect,
    column: &Rect,
    area: &Rect,
    ctx: Ctx<'_>,
) -> Option<Rect> {
    let gap = ctx.px(GAP);
    let last = right(area).saturating_sub(signed(w));
    let in_line = outline.x.clamp(area.x, last.max(area.x));
    let left = column.x.saturating_sub(signed(gap.saturating_add(w)));
    let beside = if left >= area.x { left } else { offset(right(column), gap) };
    let above = outline.y.saturating_sub(signed(gap.saturating_add(h)));
    let below = offset(bottom(outline), gap);
    let inside = offset(outline.y, ctx.line_width().saturating_mul(2))
        .min(bottom(area).saturating_sub(signed(h)));
    let places = [
        (in_line, above),
        (in_line, below),
        (beside, above),
        (beside, below),
        (in_line, inside),
        (beside, inside),
    ];
    let mut places = places.into_iter().map(|(x, y)| Rect { x, y, w, h });
    places.find(|label| clip(*label, area) == *label && !meets(label, column))
}

/// `rect` with `by` taken off every side, or down to nothing when it is not that big.
fn inset(rect: Rect, by: u32) -> Rect {
    let (dx, dy) = (by.min(rect.w / 2), by.min(rect.h / 2));
    Rect { x: offset(rect.x, dx), y: offset(rect.y, dy), w: rect.w - 2 * dx, h: rect.h - 2 * dy }
}

/// Whether two rectangles share any pixel.
fn meets(a: &Rect, b: &Rect) -> bool {
    a.x < right(b) && b.x < right(a) && a.y < bottom(b) && b.y < bottom(a)
}

/// The part of `rect` inside `area`.
fn clip(rect: Rect, area: &Rect) -> Rect {
    let (x, y) = (rect.x.max(area.x), rect.y.max(area.y));
    let (end_x, end_y) = (right(&rect).min(right(area)), bottom(&rect).min(bottom(area)));
    Rect { x, y, w: span(x, end_x), h: span(y, end_y) }
}
