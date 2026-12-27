//! The bar of the bypass mode, while everything is allowed (BUILD.md section 2.20): how long that
//! lasts yet, for what, how many calls it let through, which a click lists, and the button that
//! ends it. It comes right after the mic on the strip and keeps its room on every screen. While the
//! rest of the HUD is hidden, for a presentation or a film, it stays in the strip's corner by
//! itself. What the mode is on for is then left out, because the name of a task is not for an
//! audience, and so is the click that lists the calls.
//!
//! The bar never says less than may be true. The time is rounded up, and it is that of whatever
//! lasts longest, so nobody takes the mode for over while something is still allowed. When the core
//! has said something that the HUD could not read, the bar stays with its button, and says that
//! everything may be allowed.

use std::cmp::Reverse;

use eileen_contracts::hud::{HudBypass, HudBypassCover, HudInput};

use super::strip::{CONTROL, START_WIDTH, button, plate};
use super::{
    Column, Ctx, GAP, LINE, SMALL, SMALL_LINE, Standing, TEXT, bold, offset, right, shown, signed,
    span, text,
};
use crate::draw::{Item, Rect};

/// The space above the bar's words, between them and its button, and below that, in
/// device-independent pixels.
const EDGE: u32 = 4;
/// The height of a bar that says what the mode is on for.
pub(super) const HEIGHT: u32 = 3 * EDGE + LINE + SMALL_LINE + CONTROL;
/// The most characters of the names of what the mode is on for, more than fit on their line.
const MAX_NAMES: usize = 200;

/// The bar, ready to draw.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Bypass {
    /// That everything is allowed, and for how long yet.
    title: String,
    /// For what, unless the bar is by itself.
    covers: Option<String>,
    /// How many calls the mode let through.
    count: String,
    /// Whether a click on that opens their list.
    lists: bool,
}

impl Bypass {
    pub(super) fn new(mode: &HudBypass, standing: Standing) -> Self {
        let covers = covers(&mode.covers);
        match standing {
            Standing::Latest => Self {
                title: title(&mode.covers),
                covers,
                count: count(mode.let_through),
                lists: true,
            },
            Standing::OutOfDate => Self {
                title: "Everything may be allowed".to_owned(),
                covers,
                count: "Display out of date".to_owned(),
                lists: false,
            },
        }
    }

    /// The bar as it stays while the rest of the HUD is hidden.
    pub(super) fn by_itself(self) -> Self {
        Self { covers: None, lists: false, ..self }
    }

    /// The bar's height in device-independent pixels.
    pub(super) const fn height(&self) -> u32 {
        if self.covers.is_some() { HEIGHT } else { HEIGHT - SMALL_LINE }
    }
}

/// How long the mode is on for this, to compare: one without an end lasts longest.
const fn lasts(cover: &HudBypassCover) -> (bool, Option<u32>) {
    (cover.seconds_left.is_none(), cover.seconds_left)
}

/// That everything is allowed, and the longest time that is left.
fn title(covers: &[HudBypassCover]) -> String {
    match covers.iter().map(lasts).max() {
        Some((_, Some(seconds))) => format!("Everything allowed: {} left", time(seconds)),
        Some((_, None)) => "Everything allowed: no time limit".to_owned(),
        None => "Everything allowed".to_owned(),
    }
}

/// A time rounded up to whole seconds, minutes, hours or days, whichever is the first that has two
/// digits or fewer.
pub(super) fn time(seconds: u32) -> String {
    let (minutes, hours) = (seconds.div_ceil(60), seconds.div_ceil(3_600));
    if seconds < 100 {
        format!("{seconds} s")
    } else if minutes < 100 {
        format!("{minutes} min")
    } else if hours < 100 {
        format!("{hours} h")
    } else {
        format!("{} d", seconds.div_ceil(86_400))
    }
}

/// What the mode is on for, whatever lasts longest first.
pub(super) fn longest_first(covers: &[HudBypassCover]) -> Vec<&HudBypassCover> {
    let mut covers: Vec<_> = covers.iter().collect();
    covers.sort_by_key(|cover| Reverse(lasts(cover)));
    covers
}

/// The names of what the mode is on for. The number of several comes before them, so it shows also
/// when they do not all fit.
fn covers(covers: &[HudBypassCover]) -> Option<String> {
    let names: Vec<_> = longest_first(covers).iter().map(|cover| cover.what.as_str()).collect();
    let names = shown(&names.join(", "), MAX_NAMES);
    match covers.len() {
        0 => None,
        1 => Some(format!("For {names}")),
        several => Some(format!("For {several}: {names}")),
    }
}

/// How many calls the mode let through, in words.
fn count(let_through: u32) -> String {
    match let_through {
        0 => "Nothing let through yet".to_owned(),
        1 => "1 call let through".to_owned(),
        calls => format!("{calls} calls let through"),
    }
}

/// Draws the bar in `row`, on a band of the warning colour that nothing else on the strip has.
pub(super) fn draw(items: &mut Vec<Item>, bypass: &Bypass, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let ink = theme.on_accent;
    plate(items, row, theme.warn, ctx);
    let gap = ctx.px(GAP);
    let (x, w) = (offset(row.x, gap), row.w.saturating_sub(gap.saturating_mul(2)));
    let mut column = Column { top: row.y, dips: 0, ctx };
    column.next(EDGE);
    let title = Rect { x, w, ..column.next(LINE) };
    items.push(bold(title, bypass.title.clone(), ctx.px(TEXT), ink));
    if let Some(covers) = &bypass.covers {
        let line = Rect { x, w, ..column.next(SMALL_LINE) };
        items.push(text(line, covers.clone(), ctx.px(SMALL), ink));
    }
    column.next(EDGE);
    let last = Rect { x, w, ..column.next(CONTROL) };
    let end_w = ctx.px(START_WIDTH).min(w);
    let end = Rect { x: right(&last).saturating_sub(signed(end_w)), w: end_w, ..last };
    let count = Rect { w: span(x, end.x.saturating_sub(signed(gap))), ..last };
    let colours = (theme.track, theme.text);
    if bypass.lists {
        button(items, count, &bypass.count, colours, HudInput::ShowBypassed, ctx);
    } else {
        items.push(text(count, bypass.count.clone(), ctx.px(SMALL), ink));
    }
    button(items, end, "Ask me again", colours, HudInput::EndBypass, ctx);
}
