//! The open panel. Every panel has at least one control (Close, which sends `DismissPanel`), so
//! it sits on the strip, after the other controls and before the heard words. A panel is a title
//! row and a list of blocks, read top to bottom in every corner. When the work area is too short
//! for all of them, the blocks that fit are kept and a last line counts the rows left out, so
//! the title and Close show whenever they and that line fit. The text of a block may be
//! personal (an audio endpoint's name), so its `Debug` gives only lengths.
//!
//! Every panel is drawn: the machine panel ([`machine`]), the panels made of text alone
//! ([`text`]) and the panels that ask for a pick or an approval ([`pick`]).

mod machine;
mod pick;
mod text;

use std::fmt;

use eileen_contracts::desktop::sanitize;
use eileen_contracts::hud::{HudInput, HudJob, HudPanel};
use eileen_contracts::record::BlobRef;

use super::strip::{CONTROL, CONTROL_WIDTH, button};
use super::{
    Ctx, GAP, INNER, LINE, SMALL, SMALL_LINE, TEXT, bold, lines_for, lines_needed, offset, right,
    signed, span, text,
};
use crate::draw::{Item, Rect, Rgba};

/// The most lines a list row's detail takes.
const DETAIL_LINES: u8 = 4;
/// An image across the panel: 16 by 9 of its width.
const IMAGE: u32 = INNER * 9 / 16;
/// Images in a row of a contact sheet.
const CELLS: u32 = 3;
/// A contact sheet image's width: the panel's width in three, less the gaps between.
const CELL_WIDTH: u32 = (INNER - (CELLS - 1) * GAP) / CELLS;
/// A contact sheet image's height: 4 by 3 of its width.
const CELL_IMAGE: u32 = CELL_WIDTH * 3 / 4;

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
    /// An image across the panel.
    Image(BlobRef),
    /// A button at the panel's left edge, or across the panel when its width is 0.
    Button(Button),
    /// Buttons across the panel, one under another, kept or cut together so a short work area
    /// never shows some of a question's answers without the rest.
    Choices(Vec<Button>),
    /// A contact sheet's images in rows of three, each with its label and the input a click on
    /// it sends, kept or cut together like [`Block::Choices`].
    Cells(Vec<Cell>),
}

/// One image on a contact sheet. Its label can be a file name, so it has no `Debug`; a block's
/// `Debug` shows only its input.
#[derive(PartialEq)]
pub(super) struct Cell {
    /// The image.
    image: BlobRef,
    /// Its label, under it.
    label: String,
    /// What a click on the image or its label sends.
    input: HudInput,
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
            Self::Image(_) => write!(f, "Image"),
            Self::Button(button) => write!(f, "Button({button:?})"),
            Self::Choices(buttons) => write!(f, "Choices({buttons:?})"),
            Self::Cells(cells) => {
                let inputs: Vec<_> = cells.iter().map(|cell| &cell.input).collect();
                write!(f, "Cells({inputs:?})")
            }
        }
    }
}

/// A button on a panel row.
#[derive(PartialEq)]
pub(super) struct Button {
    /// What it says.
    label: String,
    /// What a click sends.
    input: HudInput,
    /// Its width in device-independent pixels, or 0 for a button across the panel; a button in
    /// a list of choices is always across the panel.
    width: u32,
}

impl fmt::Debug for Button {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "chars: {}, {:?}", self.label.chars().count(), self.input)
    }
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
            Self::Image(_) => IMAGE,
            Self::Button(_) => CONTROL,
            Self::Choices(buttons) => {
                let count = u32::try_from(buttons.len()).unwrap_or(u32::MAX);
                count.saturating_mul(CONTROL + GAP).saturating_sub(GAP)
            }
            Self::Cells(cells) => {
                let rows = u32::try_from(cells.len().div_ceil(CELLS as usize)).unwrap_or(u32::MAX);
                rows.saturating_mul(CELL_IMAGE + SMALL_LINE + GAP).saturating_sub(GAP)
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
/// it does not fit. `jobs` names the job a diff belongs to. A confirm question too tall for
/// `room` with its image is drawn without it, so the question and its answers stay.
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
        HudPanel::Confirm { image, question, options, id } => {
            let whole = pick::confirm(image.as_ref(), question, options, *id);
            if image.is_some() && whole.height() > room {
                pick::confirm(None, question, options, *id)
            } else {
                whole
            }
        }
        HudPanel::ContactSheet { items, id } => pick::contact_sheet(items, *id),
        HudPanel::DraftReview { skill, text, held_lines } => {
            pick::draft_review(skill, text.get(), held_lines)
        }
        HudPanel::RouteProposal {
            app,
            server,
            publisher,
            from_app_vendor,
            verified,
            package,
            source_url,
            note,
            ..
        } => pick::route_proposal(&pick::Route {
            app,
            server: server.get(),
            publisher: publisher.as_deref(),
            from_app_vendor: *from_app_vendor,
            verified: *verified,
            package: package.as_ref().map(|package| package.get().as_str()),
            source_url: source_url.get(),
            note: note.get(),
        }),
        HudPanel::VoicePicker { voices, .. } => pick::voice_picker(voices),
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
                button(items, at, &control.label, colours, control.input.clone(), ctx);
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
        Block::Image(blob) => items.push(Item::Image { rect, blob: blob.clone() }),
        Block::Button(control) => {
            let w = if control.width == 0 { rect.w } else { ctx.px(control.width).min(rect.w) };
            let colours = (theme.track, theme.text);
            button(items, Rect { w, ..rect }, &control.label, colours, control.input.clone(), ctx);
        }
        Block::Choices(controls) => {
            let mut column = Column { top: rect.y, dips: 0, ctx };
            for (control, place) in controls.iter().zip(0_u32..) {
                if place > 0 {
                    column.next(GAP);
                }
                let at = Rect { x: rect.x, w: rect.w, ..column.next(CONTROL) };
                let colours = (theme.track, theme.text);
                button(items, at, &control.label, colours, control.input.clone(), ctx);
            }
        }
        Block::Cells(cells) => {
            let mut rows = Column { top: rect.y, dips: 0, ctx };
            for row in cells.chunks(CELLS as usize) {
                if rows.dips > 0 {
                    rows.next(GAP);
                }
                let band = Rect { x: rect.x, w: rect.w, ..rows.next(CELL_IMAGE + SMALL_LINE) };
                let mut across = 0;
                for cell in row {
                    // Each cell's left edge and width come from the running total across the
                    // row, like the blocks down the panel, so rounding never closes the gaps.
                    let x = offset(band.x, ctx.px(across));
                    let w = ctx.px(across + CELL_WIDTH) - ctx.px(across);
                    across += CELL_WIDTH + GAP;
                    let column = Rect { x, w, ..band };
                    let image_h = ctx.px(CELL_IMAGE).min(band.h);
                    items.push(Item::Image {
                        rect: Rect { h: image_h, ..column },
                        blob: cell.image.clone(),
                    });
                    let label_y = offset(band.y, image_h);
                    let label = Rect { y: label_y, h: band.h - image_h, ..column };
                    items.push(text(label, cell.label.clone(), ctx.px(SMALL), theme.text, 1));
                    items.push(Item::Hit { rect: column, input: cell.input.clone() });
                }
            }
        }
    }
}

/// Untrusted text as a panel shows it: through the contracts' `sanitize`, so control,
/// bidirectional and invisible formatting characters cannot change what the user reads, at most
/// `max` characters, and a line break inside it shown as a space so one block stays one row.
fn shown(content: &str, max: usize) -> String {
    sanitize(content, max).into_inner().replace('\n', " ")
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
