//! The layout: from a [`HudState`] and the screen to a [`Frame`] (BUILD.md sections 2.9 and
//! 3.3.6). Pure and deterministic, so its insta snapshots pin what the HUD draws on every OS.
//!
//! The HUD is one column in the corner the user chose. The strip, the window that takes clicks,
//! sits against the corner's edge and holds every control and the live thumbnail: the mic row
//! nearest the corner (with a ring while the conversation window is open), the bypass mode's bar
//! while it is on, the first run's row while it shows, the open approvals with Allow and Deny, the
//! foreground lease, a "start it anyway" row per queued job, the open panel, Back and "Save a
//! test", what was heard, then the window a job works in. The rest stacks away from the strip on
//! the overlay, nearest first, until the work area runs out: the indicators and the machine chip,
//! who holds the input lock, Eileen's short note, what she is saying, the jobs, then the
//! suggestions. Sizes are written in device-independent pixels at 100 percent and scaled by the
//! monitor's DPI and the user's `hud.scale` together. While the HUD hides, only the bypass mode's
//! bar stays ([`while_hidden`]).
//!
//! The layout has no fonts, so it asks the engine that draws how many lines each text that may wrap
//! takes ([`crate::text`]), and gives the text that many up to a limit of its own.
//!
//! A click that allows, answers, fixes, approves or runs something shows only when the user sees
//! all that says what it does, or saw it on the pages before ([`crate::pages`]): every text whole,
//! with no hidden characters and not too faint, and the picture that a question asks about. Where
//! it is missing, the strip says why. Three clicks stand beside a text that may be cut: one on a
//! contact sheet's image, which is itself the answer, and "Start anyway" and "Continue", which let
//! a job go on that the user asked for.
//!
//! The open panel sits on the strip too, after the controls, because every panel has one. The
//! intent outline goes on the overlay around a target on the HUD's work area, and the overlay
//! grows to hold it.

mod bypass;
mod first_run;
mod intent;
mod overlay;
mod pager;
mod panel;
mod room;
mod strip;
mod unseen;
mod words;

use std::time::Duration;

use eileen_contracts::desktop::sanitize;
use eileen_contracts::hud::{Corner, HudLayout, HudPanel, HudState, Indicators};
use eileen_contracts::ids::WallTime;
pub use eileen_platform::hud::Screen;

use self::bypass::Bypass;
pub(crate) use self::first_run::CONSENT;
pub(crate) use self::panel::asks;
pub(crate) use self::unseen::blank;
use crate::draw::{Align, Frame, Item, Keep, Layer, Rect, Rgba, Text, Weight};
use crate::pages::Pages;
use crate::text::TextMeasure;

/// The range `hud.scale` is held to, percent, so a typed value can neither shrink the HUD
/// past reading nor grow it past the screen. At the least of it, small text is 9 pixels high on a
/// monitor at 100 percent; at half size it would be 6.
pub const SCALE_RANGE: (u16, u16) = (75, 300);

/// The range `hud.opacity` is held to, percent, so the HUD never turns invisible.
pub const OPACITY_RANGE: (u8, u8) = (20, 100);

/// The least opacity of the strip, percent, while it asks something or everything is allowed, so a
/// faint `hud.opacity` hides neither what a click agrees to nor the bypass mode. At this one every
/// text on it keeps the contrast of 4.5:1 that WCAG 2.2 asks for, whatever is behind the HUD.
const ASKING_OPACITY: u8 = 85;

/// The range of DPI scales the layout accepts, percent.
const DPI_RANGE: (u16, u16) = (100, 500);

// Sizes in device-independent pixels at 100 percent, shared by the parts.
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
/// The mic button, and the height of the mic row.
const BUTTON: u32 = 32;
/// Body text.
const TEXT: u32 = 14;
/// Small text.
const SMALL: u32 = 12;
/// One line of body text.
const LINE: u32 = 18;
/// One line of small text.
const SMALL_LINE: u32 = 16;
/// The width a text box's inner area has, the column less its padding.
const INNER: u32 = WIDTH - 2 * PAD;

/// Whether the state being drawn is the last thing the core said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// It is.
    Latest,
    /// The core has said something since that the HUD could not read. The mic's row then says so
    /// instead of a mic state, because "Muted" may no longer be true.
    OutOfDate,
}

/// Lays out one frame. `now` is the HUD's own wall clock, for the countdown to each approval's
/// deadline between the core's updates. `text` is the engine that then draws the frame. `pages`
/// says where the user reads in a text that shows in pages.
#[must_use]
pub fn layout(
    state: &HudState,
    standing: Standing,
    screen: &Screen,
    now: WallTime,
    text: &dyn TextMeasure,
    pages: Pages,
) -> Frame {
    let (theme, opacity_pct) = look(state.layout);
    // While the first run's lines render, the voice indicator would say what "getting ready"
    // prepares, so it stays off (BUILD.md section 2.8: never what is being prepared).
    let getting_ready = state.first_run.as_ref().is_some_and(|view| view.progress_pct.is_some());
    let hidden_voice;
    let indicators = if getting_ready && state.indicators.rendering_voice {
        hidden_voice = Indicators { rendering_voice: false, ..state.indicators.clone() };
        &hidden_voice
    } else {
        &state.indicators
    };
    let at = |scale| {
        let ctx = Ctx { scale, theme, standing, now, text, pages };
        let place = Place::new(state.layout.corner, screen, scale);
        let room = place.room().saturating_sub(overlay::indicators_room(indicators, ctx));
        (ctx, place, strip::rows(state, room, ctx))
    };
    let always = always(indicators);
    let mut fitted = at(Scale::new(state.layout.scale_pct, screen, always));
    if state.panel == Some(HudPanel::CommonSettings) && !strip::offers_sizes(&fitted.2) {
        // Draws it at a smaller size on offer that has room for them, or a click on a size could
        // take away the click that takes it back.
        let mut others = panel::sizes_under(state.layout.scale_pct)
            .map(|pct| at(Scale { fitted: true, ..Scale::new(pct, screen, always) }));
        fitted = others.find(|(.., rows)| strip::offers_sizes(rows)).unwrap_or(fitted);
    }
    let (ctx, place, rows) = fitted;
    let strip = strip_of(&rows, &place, opacity_pct, ctx);
    let strip_rect = strip.bounds;

    let gap = ctx.px(GAP);
    let start = if place.up {
        strip_rect.y.saturating_sub(signed(gap))
    } else {
        offset(strip_rect.y, strip_rect.h + gap)
    };
    let mut stack = Stack::new(strip_rect.x, strip_rect.w, start, place.up, place.far, gap);
    let mut overlay_items = Vec::new();
    overlay::indicators(&mut overlay_items, &mut stack, indicators, ctx);
    if let Some(chip) = &indicators.machine {
        overlay::machine_chip(&mut overlay_items, &mut stack, chip, ctx);
    }
    if let Some(holder) = &state.input_lock {
        overlay::input_lock(&mut overlay_items, &mut stack, holder, ctx);
    }
    if let Some(hint) = &state.hint {
        overlay::hint(&mut overlay_items, &mut stack, hint, ctx);
    }
    if let Some(speaking) = &state.speaking {
        overlay::speaking(&mut overlay_items, &mut stack, speaking, ctx);
    }
    overlay::jobs(&mut overlay_items, &mut stack, &state.jobs, ctx);
    overlay::suggestions(&mut overlay_items, &mut stack, &state.suggestions, ctx);

    let mut overlay = Layer { bounds: stack.bounds(), opacity_pct, items: overlay_items };
    let column = union(strip_rect, overlay.bounds);
    if let Some(target) = &state.intent
        && let Some(drawn) = intent::draw(&mut overlay.items, target, &column, screen, ctx)
    {
        overlay.bounds = union(overlay.bounds, drawn);
        overlay.opacity_pct = opacity_pct.max(intent::MIN_OPACITY);
    }
    Frame { overlay, strip }
}

/// Lays out what stays on the screen while the HUD hides, as for a presentation or a film: the bar
/// of the bypass mode, by itself in the strip's corner, or `None` while the mode is off.
#[must_use]
pub fn while_hidden(
    state: &HudState,
    standing: Standing,
    screen: &Screen,
    now: WallTime,
    text: &dyn TextMeasure,
) -> Option<Frame> {
    let mode = state.indicators.bypass.as_ref()?;
    let (theme, opacity_pct) = look(state.layout);
    let scale = Scale::new(state.layout.scale_pct, screen, always(&state.indicators));
    let ctx = Ctx { scale, theme, standing, now, text, pages: Pages::default() };
    let place = Place::new(state.layout.corner, screen, scale);
    let rows = [strip::Row::Bypass(Bypass::new(mode, standing).by_itself())];
    let strip = strip_of(&rows, &place, opacity_pct, ctx);
    let overlay = Layer { bounds: Rect { h: 0, ..strip.bounds }, opacity_pct, items: Vec::new() };
    Some(Frame { overlay, strip })
}

/// The colours, and the opacity in percent that the user set, held to its range.
fn look(layout: HudLayout) -> (&'static Theme, u8) {
    if layout.high_contrast {
        (&HIGH_CONTRAST, OPACITY_RANGE.1)
    } else {
        (&NORMAL, layout.opacity_pct.clamp(OPACITY_RANGE.0, OPACITY_RANGE.1))
    }
}

/// The strip with these rows, against the corner's edge.
fn strip_of(rows: &[strip::Row<'_>], place: &Place, opacity_pct: u8, ctx: Ctx<'_>) -> Layer {
    let bounds = place.strip(strip::height(rows, ctx));
    let least = if rows.iter().any(strip::Row::must_be_read) { ASKING_OPACITY } else { 0 };
    let mut strip = Layer { bounds, opacity_pct: opacity_pct.max(least), items: Vec::new() };
    strip::draw(&mut strip, rows, place.up, ctx);
    strip
}

/// The height in device-independent pixels of what the strip shows on every screen: the mic, and
/// the bypass mode's bar while it is on.
const fn always(indicators: &Indicators) -> u32 {
    if indicators.bypass.is_some() { BUTTON + GAP + bypass::HEIGHT } else { BUTTON }
}

/// How long the frame of `state` stays as it is while the core says nothing: until the next step of
/// an approval's countdown, of how long something has been paused, or of how long ago the bypass
/// mode let a call through. `None` when nothing in it goes on with the time.
#[must_use]
pub fn changes_in(state: &HudState, now: WallTime) -> Option<Duration> {
    let declines =
        state.approvals.iter().filter_map(|open| strip::declines_for(open.deadline, now));
    let panel = match &state.panel {
        Some(HudPanel::Machine(view)) => panel::paused_for(view, now),
        Some(HudPanel::Bypassed { calls, .. }) => panel::let_through_for(calls, now),
        _ => None,
    };
    declines.chain(panel).min()
}

/// What every part needs: the scale, the colours, whether the state still holds, the HUD's clock,
/// the engine that draws the text, and the page of it that shows.
#[derive(Debug, Clone, Copy)]
struct Ctx<'a> {
    scale: Scale,
    theme: &'a Theme,
    standing: Standing,
    now: WallTime,
    text: &'a dyn TextMeasure,
    pages: Pages,
}

impl Ctx<'_> {
    /// Device-independent pixels to physical pixels.
    fn px(self, dips: u32) -> u32 {
        self.scale.px(dips)
    }

    /// Physical pixels to the most device-independent pixels that fit in them.
    fn dips(self, px: u32) -> u32 {
        self.scale.dips(px)
    }

    /// The width inside a box's padding in physical pixels, which every row of the strip has.
    fn inner(self) -> u32 {
        self.px(WIDTH).saturating_sub(self.px(PAD).saturating_mul(2))
    }

    /// A line width of 2 device-independent pixels, never under 1 pixel.
    fn line_width(self) -> u32 {
        self.px(2).max(1)
    }
}

/// The DPI and the user's scale together.
#[derive(Debug, Clone, Copy)]
struct Scale {
    /// As a product of percents.
    product: u64,
    /// Whether it is another than the user set, because there is no room for that one.
    fitted: bool,
}

impl Scale {
    /// The user's scale times the monitor's, each held to its range, and lowered further when what
    /// the strip [`always`] shows and its margins would not fit the work area, so a small screen
    /// gets a smaller HUD rather than one that runs off it.
    fn new(scale_pct: u16, screen: &Screen, always: u32) -> Self {
        let scale = u64::from(scale_pct.clamp(SCALE_RANGE.0, SCALE_RANGE.1));
        let dpi = u64::from(screen.dpi_pct.clamp(DPI_RANGE.0, DPI_RANGE.1));
        let area = screen.work_area;
        let wide = u64::from(area.w) * 10_000 / u64::from(WIDTH + 2 * MARGIN);
        let tall = u64::from(area.h) * 10_000 / u64::from(always + 2 * PAD + 2 * MARGIN);
        let product = (scale * dpi).min(wide).min(tall);
        Self { product, fitted: product < scale * dpi }
    }

    /// Device-independent pixels at 100 percent to physical pixels, rounded to nearest.
    fn px(self, dips: u32) -> u32 {
        let px = (u64::from(dips) * self.product + 5_000) / 10_000;
        u32::try_from(px).unwrap_or(u32::MAX)
    }

    /// The most device-independent pixels whose [`Scale::px`] stays within `px`.
    fn dips(self, px: u32) -> u32 {
        let dips = (u64::from(px) * 10_000 + 4_999) / self.product.max(1);
        u32::try_from(dips).unwrap_or(u32::MAX)
    }
}

/// The column's place on the screen.
#[derive(Debug, Clone, Copy)]
struct Place {
    /// The column's left edge.
    x: i32,
    /// The column's width.
    w: u32,
    /// Whether the column grows upward from the corner (a bottom corner).
    up: bool,
    /// The corner's edge, inside the margin: where the strip starts.
    near: i32,
    /// The opposite edge, inside the margin: how far the column may reach.
    far: i32,
}

impl Place {
    fn new(corner: Corner, screen: &Screen, scale: Scale) -> Self {
        let area = screen.work_area;
        let margin = scale.px(MARGIN);
        let w = scale.px(WIDTH);
        let left = matches!(corner, Corner::TopLeft | Corner::BottomLeft);
        let up = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
        let x = if left {
            offset(area.x, margin)
        } else {
            right(&area).saturating_sub(signed(margin + w))
        };
        let top = offset(area.y, margin);
        let bottom = offset(area.y, area.h).saturating_sub(signed(margin));
        let (near, far) = if up { (bottom, top) } else { (top, bottom) };
        Self { x, w, up, near, far }
    }

    /// The height between the corner's edge and the opposite one.
    const fn room(&self) -> u32 {
        self.near.abs_diff(self.far)
    }

    /// The strip of height `h`, against the corner's edge.
    fn strip(&self, h: u32) -> Rect {
        let y = if self.up { self.near.saturating_sub(signed(h)) } else { self.near };
        Rect { x: self.x, y, w: self.w, h }
    }
}

/// Boxes stacked away from a starting edge, nearest first, up to a limit.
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
    const fn new(x: i32, w: u32, start: i32, up: bool, limit: i32, gap: u32) -> Self {
        Self { x, w, up, gap, edge: start, limit, reached: None, start }
    }

    /// The next box of `h` pixels, or `None` when it would cross the limit.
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

    /// Everything placed so far, or an empty rectangle at the start when nothing was.
    fn bounds(&self) -> Rect {
        let Some(far) = self.reached else {
            return Rect { x: self.x, y: self.start, w: self.w, h: 0 };
        };
        let (top, bottom) = if self.up { (far, self.start) } else { (self.start, far) };
        Rect { x: self.x, y: top, w: self.w, h: span(top, bottom) }
    }
}

/// A box's background, with a border in high contrast.
fn panel(items: &mut Vec<Item>, rect: Rect, ctx: Ctx<'_>) {
    let radius = ctx.px(RADIUS);
    items.push(Item::Fill { rect, radius, colour: ctx.theme.panel });
    if let Some(colour) = ctx.theme.border {
        items.push(Item::Stroke { rect, radius, width: ctx.line_width(), colour });
    }
}

/// Text on one line from the box's left edge. Text that may wrap is a [`words::Words`].
const fn text(rect: Rect, content: String, size: u32, colour: Rgba) -> Item {
    one_line(rect, content, size, Weight::Regular, colour, Align::Start)
}

/// Bold text on one line from the box's left edge.
const fn bold(rect: Rect, content: String, size: u32, colour: Rgba) -> Item {
    one_line(rect, content, size, Weight::Bold, colour, Align::Start)
}

/// Text on one line in the middle of the box.
const fn centred_line(rect: Rect, content: String, size: u32, colour: Rgba) -> Item {
    one_line(rect, content, size, Weight::Regular, colour, Align::Centre)
}

/// Bold text on one line in the middle of the box, as on a button.
const fn bold_centred(rect: Rect, content: String, size: u32, colour: Rgba) -> Item {
    one_line(rect, content, size, Weight::Bold, colour, Align::Centre)
}

/// Text on one line, which ends in an ellipsis when the box is too narrow for it, so nobody has to
/// ask how much room it takes.
const fn one_line(
    rect: Rect,
    content: String,
    size: u32,
    weight: Weight,
    colour: Rgba,
    align: Align,
) -> Item {
    let keep = Keep::First;
    Item::Text(Text { rect, content, size, weight, colour, max_lines: 1, keep, align })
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
    /// Dictation, the job in focus, and the Allow button.
    accent: Rgba,
    /// Text on an accent fill.
    on_accent: Rgba,
    /// Speech being heard.
    live: Rgba,
    /// Muted, recording, a failed job.
    alert: Rgba,
    /// Off the record, paused, a plan nearly used, a consequential approval.
    warn: Rgba,
    /// Buttons at rest and the tracks of meters and progress bars.
    track: Rgba,
}

/// The default theme: light text on dark boxes. They are opaque, so that `hud.opacity_pct` alone
/// says how much of what is behind them shows through.
const NORMAL: Theme = Theme {
    panel: Rgba([24, 24, 28, 255]),
    border: None,
    text: Rgba([242, 242, 242, 255]),
    dim: Rgba([180, 180, 188, 255]),
    accent: Rgba([78, 161, 255, 255]),
    on_accent: Rgba([16, 16, 20, 255]),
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
    on_accent: Rgba([0, 0, 0, 255]),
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

/// Rectangles stacked down a row, placed from a running total in device-independent pixels, so
/// separately rounded parts never pass the row or close the gaps between them.
struct Column<'a> {
    top: i32,
    dips: u32,
    ctx: Ctx<'a>,
}

impl Column<'_> {
    /// The next `h` device-independent pixels down the row; the caller sets `x` and `w`.
    fn next(&mut self, h: u32) -> Rect {
        let start = self.ctx.px(self.dips);
        self.dips = self.dips.saturating_add(h);
        let end = self.ctx.px(self.dips);
        Rect { x: 0, y: offset(self.top, start), w: 0, h: end - start }
    }
}

/// Untrusted text as the HUD shows it: through the contracts' `sanitize`, so control,
/// bidirectional and invisible formatting characters cannot change what the user reads, at most
/// `max` characters, and a line break inside it shown as a space so one box stays one row.
fn shown(content: &str, max: usize) -> String {
    sanitize(content, max).into_inner().replace('\n', " ")
}

/// The smallest rectangle holding both, where a rectangle with no width or height counts as
/// nothing.
fn union(a: Rect, b: Rect) -> Rect {
    let empty = |rect: &Rect| rect.w == 0 || rect.h == 0;
    match (empty(&a), empty(&b)) {
        (_, true) => a,
        (true, false) => b,
        (false, false) => {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            let (end_x, end_y) = (right(&a).max(right(&b)), bottom(&a).max(bottom(&b)));
            Rect { x, y, w: span(x, end_x), h: span(y, end_y) }
        }
    }
}

/// A rectangle's bottom edge, saturating.
fn bottom(rect: &Rect) -> i32 {
    offset(rect.y, rect.h)
}

/// The width from `x` to `end`, or zero when `end` is not past `x`.
fn span(x: i32, end: i32) -> u32 {
    u32::try_from(end.saturating_sub(x)).unwrap_or(0)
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

/// The part of `whole` that is `pct` percent of it, at most all of it.
fn portion(whole: u32, pct: u8) -> u32 {
    u32::try_from(u64::from(whole) * u64::from(pct.min(100)) / 100).unwrap_or(whole)
}

#[cfg(test)]
mod tests;
