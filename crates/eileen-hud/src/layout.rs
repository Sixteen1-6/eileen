//! The layout: from a [`HudState`] and the screen to a [`Frame`] (BUILD.md sections 2.9 and
//! 3.3.6). Pure and deterministic, so its insta snapshots pin what the HUD draws on every OS.
//!
//! The HUD is one column in the corner the user chose. The strip, the window that takes clicks,
//! sits against the corner's edge; everything else stacks away from it on the overlay, nearest
//! first, until the work area runs out. Sizes are written in device-independent pixels at 100
//! percent and scaled by the monitor's DPI and the user's `hud.scale` together.
//!
//! Built so far: the strip with the mic button, its state and level, and the indicators row.
//! The machine chip, heard and spoken lines, jobs, approvals, panels, suggestions and the first
//! run come in later pull requests and are not drawn yet.

use eileen_contracts::hud::{Corner, HudInput, HudState, Indicators, MicState};

use crate::draw::{Align, Frame, Icon, Item, Layer, Rect, Rgba, Text, Weight};

/// The monitor the HUD is drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    /// The monitor's work area (the monitor without the taskbar), physical pixels.
    pub work_area: Rect,
    /// The monitor's DPI scale, percent: 100 at 96 DPI.
    pub dpi_pct: u16,
}

/// The range `hud.scale` is held to, percent, so a typed value can neither shrink the HUD
/// past reading nor grow it past the screen.
pub const SCALE_RANGE: (u16, u16) = (50, 300);

/// The range `hud.opacity` is held to, percent, so the HUD never turns invisible.
pub const OPACITY_RANGE: (u8, u8) = (20, 100);

/// The range of DPI scales the layout accepts, percent.
const DPI_RANGE: (u16, u16) = (100, 500);

// Sizes in device-independent pixels at 100 percent.
/// Distance from the work area's edges.
const MARGIN: u32 = 16;
/// The column's width.
const WIDTH: u32 = 320;
/// Padding inside a box.
const PAD: u32 = 8;
/// Space between boxes and between items in a row.
const GAP: u32 = 6;
/// A box's corner radius.
const RADIUS: u32 = 10;
/// The mic button.
const BUTTON: u32 = 32;
/// An icon inside the mic button.
const ICON: u32 = 20;
/// An indicator icon.
const INDICATOR: u32 = 18;
/// Body text.
const TEXT: u32 = 14;
/// Small text.
const SMALL: u32 = 12;
/// The mic level meter's height.
const METER: u32 = 4;
/// The plan usage figure's width.
const USAGE_WIDTH: u32 = 36;

/// Lays out one frame.
#[must_use]
pub fn layout(state: &HudState, screen: &Screen) -> Frame {
    let scale = Scale::new(state.layout.scale_pct, screen);
    let (theme, opacity_pct) = if state.layout.high_contrast {
        (&HIGH_CONTRAST, OPACITY_RANGE.1)
    } else {
        (&NORMAL, state.layout.opacity_pct.clamp(OPACITY_RANGE.0, OPACITY_RANGE.1))
    };
    let column = Column::new(state.layout.corner, screen, scale);

    let mut strip = Layer { bounds: column.strip, opacity_pct, items: Vec::new() };
    panel(&mut strip.items, column.strip, scale, theme);
    mic(&mut strip.items, &state.mic, column.strip, scale, theme);

    let mut stack = Stack::new(&column, scale);
    let mut overlay_items = Vec::new();
    indicators(&mut overlay_items, &mut stack, &state.indicators, scale, theme);

    let overlay = Layer { bounds: stack.bounds(), opacity_pct, items: overlay_items };
    Frame { overlay, strip }
}

/// The DPI and the user's scale together, as a product of percents.
#[derive(Debug, Clone, Copy)]
struct Scale(u64);

impl Scale {
    /// The user's scale times the monitor's, each held to its range, and lowered further when
    /// the strip and its margins would not fit the work area, so a small screen gets a smaller
    /// HUD rather than one that runs off it.
    fn new(scale_pct: u16, screen: &Screen) -> Self {
        let scale = u64::from(scale_pct.clamp(SCALE_RANGE.0, SCALE_RANGE.1));
        let dpi = u64::from(screen.dpi_pct.clamp(DPI_RANGE.0, DPI_RANGE.1));
        let area = screen.work_area;
        let wide = u64::from(area.w) * 10_000 / u64::from(WIDTH + 2 * MARGIN);
        let tall = u64::from(area.h) * 10_000 / u64::from(BUTTON + 2 * PAD + 2 * MARGIN);
        Self((scale * dpi).min(wide).min(tall))
    }

    /// Device-independent pixels at 100 percent to physical pixels, rounded to nearest.
    fn px(self, dips: u32) -> u32 {
        let px = (u64::from(dips) * self.0 + 5_000) / 10_000;
        u32::try_from(px).unwrap_or(u32::MAX)
    }
}

/// The column's place on the screen.
#[derive(Debug, Clone, Copy)]
struct Column {
    /// The strip, against the corner's edge.
    strip: Rect,
    /// Whether the column grows upward from the strip (a bottom corner).
    up: bool,
    /// How far the overlay may reach: the work area's top or bottom edge, inside the margin.
    limit: i32,
}

impl Column {
    fn new(corner: Corner, screen: &Screen, scale: Scale) -> Self {
        let area = screen.work_area;
        let margin = scale.px(MARGIN);
        let width = scale.px(WIDTH);
        let height = scale.px(BUTTON + 2 * PAD);
        let left = matches!(corner, Corner::TopLeft | Corner::BottomLeft);
        let up = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
        let x = if left {
            offset(area.x, margin)
        } else {
            right(&area).saturating_sub(signed(margin + width))
        };
        let top = offset(area.y, 0);
        let bottom = offset(top, area.h);
        let y =
            if up { bottom.saturating_sub(signed(margin + height)) } else { offset(top, margin) };
        let limit = if up { offset(top, margin) } else { bottom.saturating_sub(signed(margin)) };
        Self { strip: Rect { x, y, w: width, h: height }, up, limit }
    }
}

/// Boxes stacked on the overlay away from the strip, nearest first.
#[derive(Debug)]
struct Stack {
    x: i32,
    w: u32,
    up: bool,
    gap: u32,
    /// The edge the next box starts from.
    edge: i32,
    limit: i32,
    /// The far edge of the last box placed, or `None` before any.
    reached: Option<i32>,
    start: i32,
}

impl Stack {
    fn new(column: &Column, scale: Scale) -> Self {
        let gap = scale.px(GAP);
        let strip = column.strip;
        let edge = if column.up {
            strip.y.saturating_sub(signed(gap))
        } else {
            offset(strip.y, strip.h + gap)
        };
        Self {
            x: strip.x,
            w: strip.w,
            up: column.up,
            gap,
            edge,
            limit: column.limit,
            reached: None,
            start: edge,
        }
    }

    /// The next box of `h` pixels, or `None` when it would cross the work area's margin.
    fn take(&mut self, h: u32) -> Option<Rect> {
        let (y, far) = if self.up {
            let y = self.edge.saturating_sub(signed(h));
            (y, y)
        } else {
            (self.edge, offset(self.edge, h))
        };
        let fits = if self.up { y >= self.limit } else { far <= self.limit };
        if !fits {
            return None;
        }
        self.edge =
            if self.up { y.saturating_sub(signed(self.gap)) } else { offset(far, self.gap) };
        self.reached = Some(far);
        Some(Rect { x: self.x, y, w: self.w, h })
    }

    /// Everything placed so far, or an empty rectangle at the strip when nothing was.
    fn bounds(&self) -> Rect {
        let Some(far) = self.reached else {
            return Rect { x: self.x, y: self.start, w: self.w, h: 0 };
        };
        let (top, bottom) = if self.up { (far, self.start) } else { (self.start, far) };
        Rect { x: self.x, y: top, w: self.w, h: u32::try_from(bottom - top).unwrap_or(0) }
    }
}

/// A box's background, with a border in high contrast.
fn panel(items: &mut Vec<Item>, rect: Rect, scale: Scale, theme: &Theme) {
    let radius = scale.px(RADIUS);
    items.push(Item::Fill { rect, radius, colour: theme.panel });
    if let Some(colour) = theme.border {
        items.push(Item::Stroke { rect, radius, width: scale.px(2).max(1), colour });
    }
}

/// The mic button, which toggles mute, and the mic's state beside it.
fn mic(items: &mut Vec<Item>, mic: &MicState, strip: Rect, scale: Scale, theme: &Theme) {
    let pad = scale.px(PAD);
    let size = scale.px(BUTTON);
    let button = Rect { x: offset(strip.x, pad), y: offset(strip.y, pad), w: size, h: size };
    let (icon, colour, label) = match mic {
        MicState::LoadingSpeech => (Icon::Hourglass, theme.dim, "Loading speech".to_owned()),
        MicState::Listening => (Icon::Mic, theme.text, "Listening".to_owned()),
        MicState::Hearing { .. } => (Icon::Mic, theme.live, "Hearing".to_owned()),
        MicState::Muted => (Icon::MicOff, theme.alert, "Muted".to_owned()),
        MicState::Dictating { target } => {
            (Icon::Keyboard, theme.accent, format!("Dictating into {target}"))
        }
        MicState::SpeechRestarting => (Icon::Hourglass, theme.dim, "Speech restarting".to_owned()),
    };
    items.push(Item::Fill { rect: button, radius: size / 2, colour: theme.track });
    if let Some(border) = theme.border {
        let width = scale.px(2).max(1);
        items.push(Item::Stroke { rect: button, radius: size / 2, width, colour: border });
    }
    items.push(Item::Icon { rect: centred(button, scale.px(ICON).min(size)), icon, colour });
    items.push(Item::Hit { rect: button, input: HudInput::ToggleMute });

    let x = offset(button.x, size + scale.px(GAP));
    let w = u32::try_from(right(&strip).saturating_sub(signed(pad)).saturating_sub(x)).unwrap_or(0);
    let mut label_box = Rect { x, y: button.y, w, h: size };
    if let MicState::Hearing { level_pct } = mic {
        let meter = scale.px(METER).max(1);
        label_box.h = size.saturating_sub(meter + scale.px(GAP));
        let track = Rect { x, y: offset(button.y, size.saturating_sub(meter)), w, h: meter };
        let level = u64::from((*level_pct).min(100));
        let filled = Rect { w: u32::try_from(u64::from(w) * level / 100).unwrap_or(w), ..track };
        items.push(Item::Fill { rect: track, radius: meter / 2, colour: theme.track });
        items.push(Item::Fill { rect: filled, radius: meter / 2, colour: theme.live });
    }
    items.push(Item::Text(Text {
        rect: label_box,
        content: label,
        size: scale.px(TEXT),
        weight: Weight::Bold,
        colour: theme.text,
        max_lines: 1,
        align: Align::Start,
    }));
}

/// The indicators row: one icon per indicator that is on, and plan usage with its figure.
fn indicators(
    items: &mut Vec<Item>,
    stack: &mut Stack,
    indicators: &Indicators,
    scale: Scale,
    theme: &Theme,
) {
    let flags = [
        (indicators.recording, Icon::Recording, theme.alert),
        (indicators.off_the_record, Icon::OffTheRecord, theme.warn),
        (indicators.learning, Icon::Learning, theme.text),
        (indicators.brain_warming, Icon::Warming, theme.dim),
        (indicators.rendering_voice, Icon::Voice, theme.dim),
        (indicators.desktop_jobs_paused, Icon::Paused, theme.warn),
    ];
    let on: Vec<_> = flags.iter().filter(|(on, ..)| *on).collect();
    if on.is_empty() && indicators.plan_usage_pct.is_none() {
        return;
    }
    let pad = scale.px(PAD / 2);
    let icon = scale.px(INDICATOR);
    let Some(row) = stack.take(icon + 2 * pad) else { return };
    panel(items, row, scale, theme);
    let gap = scale.px(GAP);
    let mut x = offset(row.x, scale.px(PAD));
    let y = offset(row.y, pad);
    // On a work area too narrow for the column, the row keeps the icons that fit.
    let end = right(&row).saturating_sub(signed(scale.px(PAD)));
    let fits = |x: i32, w: u32| offset(x, w) <= end;
    for (_, kind, colour) in on {
        if !fits(x, icon) {
            return;
        }
        items.push(Item::Icon {
            rect: Rect { x, y, w: icon, h: icon },
            icon: *kind,
            colour: *colour,
        });
        x = offset(x, icon + gap);
    }
    let usage_width = scale.px(USAGE_WIDTH);
    if let Some(pct) = indicators.plan_usage_pct
        && fits(x, icon + gap / 2 + usage_width)
    {
        let colour = if pct >= 90 { theme.warn } else { theme.dim };
        items.push(Item::Icon { rect: Rect { x, y, w: icon, h: icon }, icon: Icon::Gauge, colour });
        items.push(Item::Text(Text {
            rect: Rect { x: offset(x, icon + gap / 2), y, w: usage_width, h: icon },
            content: format!("{pct}%"),
            size: scale.px(SMALL),
            weight: Weight::Regular,
            colour: theme.text,
            max_lines: 1,
            align: Align::Start,
        }));
    }
}

/// The colours of one theme.
#[derive(Debug)]
struct Theme {
    /// A box's background.
    panel: Rgba,
    /// A box's border, in high contrast only.
    border: Option<Rgba>,
    /// Text and icons at rest.
    text: Rgba,
    /// Secondary text and waiting states.
    dim: Rgba,
    /// Dictation and links.
    accent: Rgba,
    /// Speech being heard.
    live: Rgba,
    /// Muted, recording.
    alert: Rgba,
    /// Off the record, paused, a plan nearly used.
    warn: Rgba,
    /// The mic button and the meter's track.
    track: Rgba,
}

/// The default theme: light text on a dark, slightly translucent panel.
const NORMAL: Theme = Theme {
    panel: Rgba([24, 24, 28, 230]),
    border: None,
    text: Rgba([242, 242, 242, 255]),
    dim: Rgba([160, 160, 168, 255]),
    accent: Rgba([78, 161, 255, 255]),
    live: Rgba([61, 220, 132, 255]),
    alert: Rgba([255, 92, 92, 255]),
    warn: Rgba([255, 176, 32, 255]),
    track: Rgba([58, 58, 68, 255]),
};

/// High contrast: black panels with white borders, drawn fully opaque whatever `hud.opacity`
/// says, and pure colours for states.
const HIGH_CONTRAST: Theme = Theme {
    panel: Rgba([0, 0, 0, 255]),
    border: Some(Rgba([255, 255, 255, 255])),
    text: Rgba([255, 255, 255, 255]),
    dim: Rgba([255, 255, 255, 255]),
    accent: Rgba([0, 255, 255, 255]),
    live: Rgba([0, 255, 0, 255]),
    alert: Rgba([255, 64, 64, 255]),
    warn: Rgba([255, 255, 0, 255]),
    track: Rgba([96, 96, 96, 255]),
};

/// `start + by`, saturating.
fn offset(start: i32, by: u32) -> i32 {
    start.saturating_add(signed(by))
}

/// A length as a signed offset, saturating.
fn signed(length: u32) -> i32 {
    i32::try_from(length).unwrap_or(i32::MAX)
}

/// A rectangle's right edge, saturating.
fn right(rect: &Rect) -> i32 {
    offset(rect.x, rect.w)
}

/// A square of side `size` centred in `outer`, its odd pixel to the bottom right.
fn centred(outer: Rect, size: u32) -> Rect {
    Rect {
        x: offset(outer.x, outer.w.saturating_sub(size) / 2),
        y: offset(outer.y, outer.h.saturating_sub(size) / 2),
        w: size,
        h: size,
    }
}

#[cfg(test)]
mod tests;
