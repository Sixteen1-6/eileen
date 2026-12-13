//! The open panel. Every panel has at least one control (Close, which sends `DismissPanel`), so
//! it sits on the strip, after the other controls and before the heard words. A panel is a title
//! row and a list of blocks, read top to bottom in every corner. When the work area is too short
//! for all of them, the blocks that fit are kept and a last line counts the rows left out, so
//! the title and Close show whenever they and that line fit. The text of a block may be
//! personal (an audio endpoint's name), so its `Debug` gives only lengths.
//!
//! Drawn so far: the machine panel ([`machine`]) and the panels made of text alone ([`text`]).
//! The confirm panel, the contact sheet, draft review, route proposals and the voice picker
//! follow in later pull requests and are not drawn until then.

mod machine;
mod text;

use std::fmt;

use eileen_contracts::hud::{HudInput, HudJob, HudPanel};

use super::strip::{CONTROL, CONTROL_WIDTH, button};
use super::{
    Ctx, GAP, INNER, LINE, SMALL, SMALL_LINE, TEXT, bold, lines_for, offset, right, signed, span,
    text,
};
use crate::draw::{Item, Rect, Rgba};

/// The most lines a list row's detail takes.
const DETAIL_LINES: u8 = 4;

/// A panel ready to draw. Its title can hold personal text (a repository's name), so its
/// `Debug`, like a block's, gives only lengths.
#[derive(PartialEq)]
pub(super) struct Panel {
    /// The title.
    title: String,
    /// The blocks below the title, top to bottom.
    blocks: Vec<Block>,
}

/// One block of a panel.
#[derive(PartialEq)]
pub(super) enum Block {
    /// A section heading.
    Heading(String),
    /// Body text in up to `lines` lines.
    Body { content: String, lines: u8 },
    /// Small text in up to `lines` lines.
    Line { content: String, tone: Tone, lines: u8 },
    /// A row of a list: a bold head, a detail of up to `detail_lines` small lines across the
    /// panel below it, and an optional button under the detail.
    Entry { head: String, detail: String, detail_lines: u8, tone: Tone, button: Option<Button> },
}

impl fmt::Debug for Panel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let title = self.title.chars().count();
        write!(f, "Panel(title chars: {title}, {:?})", self.blocks)
    }
}

impl fmt::Debug for Block {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let chars = |text: &str| text.chars().count();
        match self {
            Self::Heading(content) => write!(f, "Heading(chars: {})", chars(content)),
            Self::Body { content, lines } => {
                write!(f, "Body(chars: {}, lines: {lines})", chars(content))
            }
            Self::Line { content, tone, lines } => {
                write!(f, "Line(chars: {}, {tone:?}, lines: {lines})", chars(content))
            }
            Self::Entry { head, detail, detail_lines, tone, button } => write!(
                f,
                "Entry(chars: {} + {}, {tone:?}, lines: {detail_lines}, {button:?})",
                chars(head),
                chars(detail)
            ),
        }
    }
}

/// A button on a panel row.
#[derive(Debug, PartialEq)]
pub(super) struct Button {
    /// What it says.
    label: &'static str,
    /// What a click sends.
    input: HudInput,
    /// Its width in device-independent pixels.
    width: u32,
}

/// A text's colour, by what it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    /// Plain text.
    Plain,
    /// Secondary text.
    Dim,
    /// Something the user should notice: an override over the budget, a paused item.
    Warn,
}

impl Block {
    /// A body text, its lines estimated, at most `max`.
    fn body(content: String, max: u8) -> Self {
        let lines = lines_for(&content, INNER, TEXT, max);
        Self::Body { content, lines }
    }

    /// A small text, its lines estimated, at most `max`.
    fn line(content: String, tone: Tone, max: u8) -> Self {
        let lines = lines_for(&content, INNER, SMALL, max);
        Self::Line { content, tone, lines }
    }

    /// A list row whose detail takes up to [`DETAIL_LINES`] estimated lines across the panel.
    fn entry(head: String, detail: String, tone: Tone, button: Option<Button>) -> Self {
        let detail_lines = lines_for(&detail, INNER, SMALL, DETAIL_LINES);
        Self::Entry { head, detail, detail_lines, tone, button }
    }

    /// The block's height in device-independent pixels.
    fn height(&self) -> u32 {
        match self {
            Self::Heading(_) => SMALL_LINE,
            Self::Body { lines, .. } => LINE * u32::from(*lines),
            Self::Line { lines, .. } => SMALL_LINE * u32::from(*lines),
            Self::Entry { detail_lines, button, .. } => {
                let control = if button.is_some() { GAP + CONTROL } else { 0 };
                LINE + SMALL_LINE * u32::from(*detail_lines) + control
            }
        }
    }
}

impl Panel {
    /// The panel in at most `room` device-independent pixels: every block that fits, then a line
    /// counting the rows left out (headings are not rows, and a heading is never left last).
    /// `None` when not even the title and that line fit.
    fn fit(mut self, room: u32) -> Option<Self> {
        if self.height() <= room {
            return Some(self);
        }
        let count_line = GAP + SMALL_LINE;
        if CONTROL.saturating_add(count_line) > room {
            return None;
        }
        let mut used = CONTROL;
        let mut kept = 0;
        for block in &self.blocks {
            let next = used.saturating_add(GAP).saturating_add(block.height());
            if next.saturating_add(count_line) > room {
                break;
            }
            used = next;
            kept += 1;
        }
        while kept > 0 && matches!(self.blocks.get(kept - 1), Some(Block::Heading(_))) {
            kept -= 1;
        }
        let rows = |blocks: &[Block]| {
            blocks.iter().filter(|block| !matches!(block, Block::Heading(_))).count()
        };
        let hidden = rows(self.blocks.get(kept..).unwrap_or_default());
        self.blocks.truncate(kept);
        let noun = if hidden == 1 { "row" } else { "rows" };
        self.blocks.push(Block::line(format!("{hidden} more {noun} did not fit"), Tone::Dim, 1));
        Some(self)
    }

    /// The panel's height in device-independent pixels.
    pub(super) fn height(&self) -> u32 {
        self.blocks
            .iter()
            .fold(CONTROL, |sum, block| sum.saturating_add(GAP).saturating_add(block.height()))
    }
}

/// The panel to draw for `panel` in at most `room` device-independent pixels, or `None` when
/// it is not drawn yet or does not fit. `jobs` names the job a diff belongs to.
pub(super) fn build(panel: &HudPanel, jobs: &[HudJob], room: u32, ctx: Ctx<'_>) -> Option<Panel> {
    let panel = match panel {
        HudPanel::Machine(view) => machine::panel(view, ctx.now),
        HudPanel::Markdown(source) => text::markdown(source.get()),
        HudPanel::Learned { lines } => text::learned(lines),
        HudPanel::Facts { lines } => text::facts(lines),
        HudPanel::ScenarioPreview { files, redactions } => {
            text::scenario_preview(files, *redactions)
        }
        HudPanel::Diff { job, stat, tests } => text::diff(job, stat, tests, jobs),
        HudPanel::Settings(settings) => text::settings(settings),
        HudPanel::Error { sentence, fix_label } => text::error(sentence, fix_label.as_deref()),
        HudPanel::About { version, channel, credits } => text::about(version, channel, credits),
        HudPanel::SessionQuestion { repo, question, .. } => {
            text::session_question(repo.as_ref(), question.get())
        }
        HudPanel::Confirm { .. }
        | HudPanel::ContactSheet { .. }
        | HudPanel::DraftReview { .. }
        | HudPanel::RouteProposal { .. }
        | HudPanel::VoicePicker { .. } => return None,
    };
    panel.fit(room)
}

/// Draws the panel in `row`. Each block's top and height come from the running total in
/// device-independent pixels, so separately rounded blocks never pass the row.
pub(super) fn draw(items: &mut Vec<Item>, panel: &Panel, row: Rect, ctx: Ctx<'_>) {
    let mut column = Column { top: row.y, dips: 0, ctx };
    let title = column.next(CONTROL);
    let close_w = ctx.px(CONTROL_WIDTH).min(row.w);
    let close = Rect { x: right(&row).saturating_sub(signed(close_w)), w: close_w, ..title };
    let title_w = span(row.x, close.x.saturating_sub(signed(ctx.px(GAP))));
    let title_box = Rect { x: row.x, w: title_w, ..title };
    items.push(bold(title_box, panel.title.clone(), ctx.px(TEXT), ctx.theme.text));
    let colours = (ctx.theme.track, ctx.theme.text);
    button(items, close, "Close", colours, HudInput::DismissPanel, ctx);
    for block in &panel.blocks {
        column.next(GAP);
        let rect = Rect { x: row.x, w: row.w, ..column.next(block.height()) };
        self::block(items, block, rect, ctx);
    }
}

/// One block in its rectangle.
fn block(items: &mut Vec<Item>, block: &Block, rect: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    match block {
        Block::Heading(content) => {
            items.push(bold(rect, content.clone(), ctx.px(SMALL), theme.dim));
        }
        Block::Body { content, lines } => {
            items.push(text(rect, content.clone(), ctx.px(TEXT), theme.text, *lines));
        }
        Block::Line { content, tone, lines } => {
            let colour = colour(*tone, ctx);
            items.push(text(rect, content.clone(), ctx.px(SMALL), colour, *lines));
        }
        Block::Entry { head, detail, detail_lines, tone, button: control } => {
            let bottom = offset(rect.y, rect.h);
            // The control sits on the row's bottom edge, so separately rounded parts never pass
            // the row, and the head and detail take what is left above it.
            let control_h = control.as_ref().map_or(0, |_| ctx.px(CONTROL).min(rect.h));
            let control_y = bottom.saturating_sub(signed(control_h));
            if let Some(control) = control {
                let w = ctx.px(control.width).min(rect.w);
                let at = Rect { x: rect.x, y: control_y, w, h: control_h };
                let colours = (theme.track, theme.text);
                button(items, at, control.label, colours, control.input.clone(), ctx);
            }
            let words_end = if control.is_some() {
                control_y.saturating_sub(signed(ctx.px(GAP)))
            } else {
                bottom
            };
            let head_h = ctx.px(LINE).min(span(rect.y, words_end));
            let head_box = Rect { h: head_h, ..rect };
            items.push(bold(head_box, head.clone(), ctx.px(TEXT), colour(*tone, ctx)));
            let detail_y = offset(rect.y, head_h);
            let detail_box = Rect { y: detail_y, h: span(detail_y, words_end), ..rect };
            items.push(text(detail_box, detail.clone(), ctx.px(SMALL), theme.dim, *detail_lines));
        }
    }
}

/// The colour of a tone in the current theme.
const fn colour(tone: Tone, ctx: Ctx<'_>) -> Rgba {
    match tone {
        Tone::Plain => ctx.theme.text,
        Tone::Dim => ctx.theme.dim,
        Tone::Warn => ctx.theme.warn,
    }
}

/// Rectangles stacked down a panel, placed from a running total in device-independent pixels.
struct Column<'a> {
    top: i32,
    dips: u32,
    ctx: Ctx<'a>,
}

impl Column<'_> {
    /// The next `h` device-independent pixels down the panel; the caller sets `x` and `w`.
    fn next(&mut self, h: u32) -> Rect {
        let start = self.ctx.px(self.dips);
        self.dips = self.dips.saturating_add(h);
        let end = self.ctx.px(self.dips);
        Rect { x: 0, y: offset(self.top, start), w: 0, h: end - start }
    }
}
