//! The open panel. Every panel has at least one control (Close, which sends `DismissPanel`), so
//! it sits on the strip, after the other controls and before the heard words. A panel is a title
//! row and a list of blocks, read top to bottom in every corner. When the work area is too short
//! for all of them, the blocks that fit are kept and a last line counts the rows left out, so
//! the title and Close show whenever they and that line fit. The text of a block may be
//! personal (an audio endpoint's name), so its `Debug` gives only lengths.
//!
//! Every panel is drawn: the machine panel ([`machine`]), the panels made mostly of text
//! ([`text`]), the panels that ask for a pick or an approval ([`pick`]), the common settings
//! ([`settings`]) and what the bypass mode let through ([`bypassed`]).

mod bypassed;
mod machine;
mod pick;
mod settings;
mod text;

use std::fmt;

use eileen_contracts::hud::{HudInput, HudPanel, HudState};
use eileen_contracts::jobs::Tier;
use eileen_contracts::record::BlobRef;

pub(super) use self::settings::sizes_instead_of;
use super::strip::{CONTROL, CONTROL_WIDTH, button, indent, plate, stripe};
use super::words::{BODY, FINE, Face, READ, START_LINES, Shows, WHOLE_LINES, Words};
use super::{
    Column, Ctx, GAP, INNER, LINE, SMALL, SMALL_LINE, TEXT, bold, bold_centred, offset, right,
    shown, signed, span, text,
};
use crate::draw::{Item, Rect, Rgba};

/// The least height of a panel: its title with Close, and the line that counts the rows that did
/// not fit.
const LEAST: u32 = CONTROL + GAP + SMALL_LINE;
/// The most lines a list row's detail takes.
const DETAIL_LINES: u8 = 4;
/// An image across the panel: 16 by 9 of its width.
const IMAGE: u32 = INNER * 9 / 16;
/// The least height of an image that a question is about.
const LEAST_IMAGE: u32 = 96;
/// Why a panel has no button for what it asks when each of its texts could show whole.
const NO_ROOM: &str = "There is no room for all of it here";
/// The width of the column that holds the number of a draft's line or of a row to pick from.
const NUMBER: u32 = 32;
/// The bar beside words that Eileen quotes.
const BAR: u32 = 3;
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
    /// Body text or small text across the panel.
    Text { words: Words, tone: Tone },
    /// Someone else's text beside Eileen's own label for it. The label has a column of its own,
    /// `column` wide, so no line of the text can pass for a line with another label.
    Field { label: String, column: u32, words: Words, tone: Tone },
    /// Someone else's words, set off by a bar at their left.
    Quote { words: Words, tone: Tone },
    /// A row of a list: a bold head, a detail in small text across the panel below it, and an
    /// optional button under the detail.
    Entry { head: String, detail: Words, tone: Tone, button: Option<Button> },
    /// A call beside the stripe of its tier: what it did, and in small text whose it was and when.
    Call { tier: Tier, said: Words, whose: Words },
    /// An image across the panel, `height` high.
    Image { blob: BlobRef, height: u32 },
    /// A button at the panel's left edge, or across the panel when its width is 0.
    Button(Button),
    /// What a button does and what to say instead, with the button under it, kept or cut together.
    Ask { say: Words, button: Button },
    /// Buttons across the panel, one under another, kept or cut together so a short work area
    /// never shows some of a question's answers without the rest.
    Choices(Vec<Button>),
    /// A contact sheet's images in rows of three, each with its label and the input a click on
    /// it sends, kept or cut together like [`Block::Choices`].
    Cells(Vec<Cell>),
    /// A setting's caption, then its choices, `columns` to a row, all kept or cut together.
    Setting { caption: String, choices: Vec<Choice>, columns: u32 },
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

/// One of the values a setting can take, as a button.
#[derive(PartialEq)]
pub(super) struct Choice {
    /// What it says.
    label: String,
    /// What a click on it sends.
    input: HudInput,
    /// Whether the setting has this value now. Such a choice is drawn in the accent colour and
    /// takes no click.
    now: bool,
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
            Self::Text { words, tone } => write!(f, "Text({words:?}, {tone:?})"),
            Self::Field { label, words, tone, .. } => {
                write!(f, "Field({label:?}, {words:?}, {tone:?})")
            }
            Self::Entry { head, detail, tone, button } => {
                write!(f, "Entry(chars: {}, {detail:?}, {tone:?}, {button:?})", chars(head))
            }
            Self::Quote { words, tone } => write!(f, "Quote({words:?}, {tone:?})"),
            Self::Call { tier, said, whose } => write!(f, "Call({tier:?}, {said:?}, {whose:?})"),
            Self::Image { height, .. } => write!(f, "Image(height: {height})"),
            Self::Button(button) => write!(f, "Button({button:?})"),
            Self::Ask { say, button } => write!(f, "Ask({say:?}, {button:?})"),
            Self::Choices(buttons) => write!(f, "Choices({buttons:?})"),
            Self::Cells(cells) => {
                let inputs: Vec<_> = cells.iter().map(|cell| &cell.input).collect();
                write!(f, "Cells({inputs:?})")
            }
            Self::Setting { caption, choices, columns } => {
                let inputs: Vec<_> = choices.iter().map(|choice| &choice.input).collect();
                write!(f, "Setting(chars: {}, {inputs:?}, columns: {columns})", chars(caption))
            }
        }
    }
}

/// A button on a panel row.
#[derive(PartialEq)]
pub(super) struct Button {
    /// What it says.
    label: Label,
    /// What a click sends.
    input: HudInput,
    /// Its width in device-independent pixels, or 0 for a button across the panel; a button in
    /// a list of choices is always across the panel.
    width: u32,
}

/// What a button says.
#[derive(PartialEq)]
enum Label {
    /// Words of Eileen's own, on one line in the middle.
    Own(String),
    /// Someone else's, from the left on the lines they need. In a list to pick from their number
    /// goes before them in a column of its own, so no line of them can pass for another row.
    Theirs { number: Option<u32>, words: Words },
}

impl fmt::Debug for Button {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.label {
            Label::Own(label) => write!(f, "chars: {}, {:?}", label.chars().count(), self.input),
            Label::Theirs { number, words } => {
                write!(f, "{number:?}, {words:?}, {:?}", self.input)
            }
        }
    }
}

impl Button {
    /// A button that says something of Eileen's own.
    fn own(label: impl Into<String>, input: HudInput, width: u32) -> Self {
        Self { label: Label::Own(label.into()), input, width }
    }

    /// Someone else's label for a button across the panel, `before` device-independent pixels from
    /// its left edge: [`GAP`], or [`NUMBER`] in a list to pick from.
    fn label(content: &str, before: u32, ctx: Ctx<'_>) -> Words {
        let width = ctx.inner().saturating_sub(ctx.px(before)).saturating_sub(ctx.px(GAP));
        Words::agreed(content, width, FINE.bold(), WHOLE_LINES, ctx)
    }

    /// The button across the panel with that label, for one that shows whole.
    const fn theirs(number: Option<u32>, words: Words, input: HudInput) -> Self {
        Self { label: Label::Theirs { number, words }, input, width: 0 }
    }

    /// Its height in device-independent pixels, with half a line above and below its label.
    fn height(&self) -> u32 {
        match &self.label {
            Label::Own(_) => CONTROL,
            Label::Theirs { words, .. } => words.height().saturating_add(SMALL_LINE),
        }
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
    /// A body text on at most `most` lines.
    fn body(content: &str, most: u8, ctx: Ctx<'_>) -> Self {
        let words = Words::new(content, ctx.inner(), BODY, most, ctx);
        Self::Text { words, tone: Tone::Plain }
    }

    /// A small text on at most `most` lines.
    fn line(content: &str, tone: Tone, most: u8, ctx: Ctx<'_>) -> Self {
        Self::Text { words: Words::new(content, ctx.inner(), FINE, most, ctx), tone }
    }

    /// Someone else's text beside the number that names it.
    fn numbered(number: u32, words: Words, tone: Tone) -> Self {
        Self::Field { label: number.to_string(), column: NUMBER, words, tone }
    }

    /// Someone else's words on at most `most` lines, which no click agrees to.
    fn quote(content: &str, face: Face, tone: Tone, most: u8, ctx: Ctx<'_>) -> Self {
        let width = ctx.inner().saturating_sub(beside_bar(ctx));
        Self::Quote { words: Words::new(&shown(content, READ), width, face, most, ctx), tone }
    }

    /// A list row whose detail takes at most [`DETAIL_LINES`] lines.
    fn entry(head: String, detail: &str, tone: Tone, button: Option<Button>, ctx: Ctx<'_>) -> Self {
        let detail = Words::new(detail, ctx.inner(), FINE, DETAIL_LINES, ctx);
        Self::Entry { head, detail, tone, button }
    }

    /// The block's height in device-independent pixels.
    fn height(&self) -> u32 {
        match self {
            Self::Heading(_) => SMALL_LINE,
            Self::Text { words, .. } | Self::Field { words, .. } | Self::Quote { words, .. } => {
                words.height()
            }
            Self::Entry { detail, button, .. } => {
                let control = if button.is_some() { GAP + CONTROL } else { 0 };
                LINE + detail.height() + control
            }
            Self::Call { said, whose, .. } => said.height() + whose.height(),
            Self::Image { height, .. } => *height,
            Self::Button(button) => button.height(),
            Self::Ask { say, button } => say.height() + GAP + button.height(),
            Self::Choices(buttons) => {
                let add = |sum: u32, button: &Button| sum.saturating_add(button.height() + GAP);
                buttons.iter().fold(0, add).saturating_sub(GAP)
            }
            Self::Cells(cells) => {
                let rows = u32::try_from(cells.len().div_ceil(CELLS as usize)).unwrap_or(u32::MAX);
                rows.saturating_mul(CELL_IMAGE + SMALL_LINE + GAP).saturating_sub(GAP)
            }
            Self::Setting { choices, columns, .. } => {
                let rows = choices.chunks(*columns as usize).len();
                setting_height(u32::try_from(rows).unwrap_or(u32::MAX))
            }
        }
    }
}

/// The height of a setting's caption with `rows` rows of choices under it.
const fn setting_height(rows: u32) -> u32 {
    SMALL_LINE.saturating_add(rows.saturating_mul(GAP + CONTROL))
}

/// How far quoted words are from the left edge of their block, which is where their bar is.
fn beside_bar(ctx: Ctx<'_>) -> u32 {
    ctx.px(BAR).saturating_add(ctx.px(GAP))
}

impl Panel {
    /// The panel in at most `room` device-independent pixels: every block that fits, then a line
    /// counting the rows left out (headings are not rows, and a heading is never left last).
    /// `None` when not even the title and that line fit.
    fn fit(mut self, room: u32, ctx: Ctx<'_>) -> Option<Self> {
        if self.height() <= room {
            return Some(self);
        }
        if LEAST > room {
            return None;
        }
        let count_line = LEAST - CONTROL;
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
        let left_out = format!("{hidden} more {noun} did not fit");
        self.blocks.push(Block::line(&left_out, Tone::Dim, 1, ctx));
        Some(self)
    }

    /// Whether it is the settings panel, with room for its first setting, which is the HUD's size.
    pub(super) fn offers_sizes(&self) -> bool {
        self.blocks.iter().any(|block| matches!(block, Block::Setting { .. }))
    }

    /// The panel's height in device-independent pixels.
    pub(super) fn height(&self) -> u32 {
        self.blocks
            .iter()
            .fold(CONTROL, |sum, block| sum.saturating_add(GAP).saturating_add(block.height()))
    }
}

/// The least height that the strip keeps for `panel` while it is open, in device-independent
/// pixels.
pub(super) fn least(panel: &HudPanel) -> u32 {
    if *panel == HudPanel::CommonSettings { settings::LEAST } else { LEAST }
}

/// The panel to draw for `panel` in at most `room` device-independent pixels, or `None` when
/// it does not fit. The `state` names the job a diff belongs to, and has the settings' values and
/// what the bypass mode is on for.
pub(super) fn build(panel: &HudPanel, state: &HudState, room: u32, ctx: Ctx<'_>) -> Option<Panel> {
    let panel = match panel {
        HudPanel::Machine(view) => machine::panel(view, ctx),
        HudPanel::Markdown(source) => text::markdown(source.get(), ctx),
        HudPanel::Learned { lines } => text::learned(lines, ctx),
        HudPanel::Facts { lines } => text::facts(lines, ctx),
        HudPanel::ScenarioPreview { files, redactions } => {
            text::scenario_preview(files, *redactions, ctx)
        }
        HudPanel::Diff { job, stat, tests } => text::diff(job, stat, tests, &state.jobs, ctx),
        HudPanel::Settings(settings) => text::settings(settings, ctx),
        HudPanel::CommonSettings => settings::panel(state.layout, ctx),
        HudPanel::Error { id, sentence, fix_label } => {
            text::error(*id, sentence, fix_label.as_deref(), room, ctx)
        }
        HudPanel::About { version, channel, credits } => {
            text::about(version, channel, credits, ctx)
        }
        HudPanel::SessionQuestion { repo, question, .. } => {
            text::session_question(repo.as_ref(), question.get(), ctx)
        }
        HudPanel::Confirm { image, question, options, id } => {
            pick::confirm(image.as_ref(), question, options, *id, room, ctx)
        }
        HudPanel::ContactSheet { items, id } => pick::contact_sheet(items, *id, ctx),
        HudPanel::DraftReview { skill, text, held_lines } => {
            pick::draft_review(skill, text.get(), held_lines, ctx)
        }
        HudPanel::RouteProposal(route) => pick::route_proposal(route, ctx),
        HudPanel::VoicePicker { id, voices, .. } => pick::voice_picker(voices, *id, ctx),
        HudPanel::Bypassed { calls, older } => {
            bypassed::panel(calls, *older, state.indicators.bypass.as_ref(), ctx)
        }
    };
    panel.fit(room, ctx)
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
        Block::Text { words, tone } => items.push(words.draw(rect, colour(*tone, ctx))),
        Block::Field { label, column, words, tone } => {
            let wide = ctx.px(*column);
            let gap = ctx.px(GAP);
            let line = ctx.px(SMALL_LINE).min(rect.h);
            let label_box = Rect { w: wide.saturating_sub(gap), h: line, ..rect };
            items.push(text(label_box, label.clone(), ctx.px(SMALL), theme.dim));
            let beside = Rect { x: offset(rect.x, wide), ..rect };
            items.push(words.draw(beside, colour(*tone, ctx)));
        }
        Block::Quote { words, tone } => {
            let edge = Rect { w: ctx.px(BAR), ..rect };
            items.push(Item::Fill { rect: edge, radius: edge.w / 2, colour: theme.track });
            let beside = Rect { x: offset(rect.x, beside_bar(ctx)), ..rect };
            items.push(words.draw(beside, colour(*tone, ctx)));
        }
        Block::Entry { head, detail, tone, button: control } => {
            let bottom = offset(rect.y, rect.h);
            // The control sits on the row's bottom edge, so separately rounded parts never pass
            // the row, and the head and detail take what is left above it.
            let control_h = control.as_ref().map_or(0, |_| ctx.px(CONTROL).min(rect.h));
            let control_y = bottom.saturating_sub(signed(control_h));
            if let Some(control) = control {
                self::control(items, control, Rect { y: control_y, h: control_h, ..rect }, ctx);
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
            items.push(detail.draw(detail_box, theme.dim));
        }
        Block::Call { tier, said, whose } => {
            stripe(items, *tier, rect, ctx);
            let beside = Rect { x: offset(rect.x, indent(ctx)), ..rect };
            let mut column = Column { top: rect.y, dips: 0, ctx };
            let mut line = |words: &Words, ink| {
                items.push(words.draw(Rect { x: beside.x, ..column.next(words.height()) }, ink));
            };
            line(said, theme.text);
            line(whose, theme.dim);
        }
        Block::Image { blob, .. } => items.push(Item::Image { rect, blob: blob.clone() }),
        Block::Button(control) => self::control(items, control, rect, ctx),
        Block::Ask { say, button: control } => {
            let mut column = Column { top: rect.y, dips: 0, ctx };
            let words = Rect { x: rect.x, w: rect.w, ..column.next(say.height()) };
            items.push(say.draw(words, theme.text));
            column.next(GAP);
            let at = Rect { x: rect.x, w: rect.w, ..column.next(control.height()) };
            self::control(items, control, at, ctx);
        }
        Block::Choices(controls) => {
            let mut column = Column { top: rect.y, dips: 0, ctx };
            for (control, place) in controls.iter().zip(0_u32..) {
                if place > 0 {
                    column.next(GAP);
                }
                let at = Rect { x: rect.x, w: rect.w, ..column.next(control.height()) };
                self::control(items, control, at, ctx);
            }
        }
        Block::Cells(cells) => self::cells(items, cells, rect, ctx),
        Block::Setting { caption, choices, columns } => {
            setting(items, caption, choices, *columns, rect, ctx);
        }
    }
}

/// A contact sheet's images in rows of three.
fn cells(items: &mut Vec<Item>, cells: &[Cell], rect: Rect, ctx: Ctx<'_>) {
    let mut rows = Column { top: rect.y, dips: 0, ctx };
    for row in cells.chunks(CELLS as usize) {
        if rows.dips > 0 {
            rows.next(GAP);
        }
        let band = Rect { x: rect.x, w: rect.w, ..rows.next(CELL_IMAGE + SMALL_LINE) };
        for (cell, column) in row.iter().zip(along(band, CELL_WIDTH, ctx)) {
            let image_h = ctx.px(CELL_IMAGE).min(band.h);
            items.push(Item::Image {
                rect: Rect { h: image_h, ..column },
                blob: cell.image.clone(),
            });
            let label_y = offset(band.y, image_h);
            let label = Rect { y: label_y, h: band.h - image_h, ..column };
            items.push(text(label, cell.label.clone(), ctx.px(SMALL), ctx.theme.text));
            items.push(Item::Hit { rect: column, input: cell.input.clone() });
        }
    }
}

/// A setting's caption and its choices, `columns` to a row.
fn setting(
    items: &mut Vec<Item>,
    caption: &str,
    choices: &[Choice],
    columns: u32,
    rect: Rect,
    ctx: Ctx<'_>,
) {
    let theme = ctx.theme;
    let mut rows = Column { top: rect.y, dips: 0, ctx };
    let line = Rect { x: rect.x, w: rect.w, ..rows.next(SMALL_LINE) };
    items.push(text(line, caption.to_owned(), ctx.px(SMALL), theme.text));
    let width = (INNER + GAP) / columns - GAP;
    for row in choices.chunks(columns as usize) {
        rows.next(GAP);
        let band = Rect { x: rect.x, w: rect.w, ..rows.next(CONTROL) };
        for (choice, at) in row.iter().zip(along(band, width, ctx)) {
            if choice.now {
                plate(items, at, theme.accent, ctx);
                let label = choice.label.clone();
                items.push(bold_centred(at, label, ctx.px(SMALL), theme.on_accent));
            } else {
                let colours = (theme.track, theme.text);
                button(items, at, &choice.label, colours, choice.input.clone(), ctx);
            }
        }
    }
}

/// Places `width` device-independent pixels wide along a band, a gap between each two. Their
/// edges come from the running total across the band, like the blocks down the panel, so
/// rounding neither closes a gap nor puts the last place past the band's end.
fn along(band: Rect, width: u32, ctx: Ctx<'_>) -> impl Iterator<Item = Rect> {
    let edge = move |dips: u32| offset(band.x, ctx.px(dips).min(band.w));
    let starts = (0_u32..).step_by((width + GAP) as usize);
    starts.map(move |start| {
        let x = edge(start);
        Rect { x, w: span(x, edge(start + width)), ..band }
    })
}

/// A panel's button at the left of `row` and as high as that.
fn control(items: &mut Vec<Item>, control: &Button, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let w = if control.width == 0 { row.w } else { ctx.px(control.width).min(row.w) };
    let rect = Rect { w, ..row };
    plate(items, rect, theme.track, ctx);
    let small = ctx.px(SMALL);
    match &control.label {
        Label::Own(label) => items.push(bold_centred(rect, label.clone(), small, theme.text)),
        Label::Theirs { number, words } => {
            let (gap, wide) = (ctx.px(GAP), ctx.px(NUMBER));
            let before = if let Some(number) = number {
                let at = Rect { x: offset(rect.x, gap), w: wide.saturating_sub(gap), ..rect };
                items.push(bold(at, number.to_string(), small, theme.text));
                wide
            } else {
                gap
            };
            items.push(words.draw(Rect { x: offset(rect.x, before), ..rect }, theme.text));
        }
    }
    items.push(Item::Hit { rect, input: control.input.clone() });
}

/// The colour of a tone in the current theme.
const fn colour(tone: Tone, ctx: Ctx<'_>) -> Rgba {
    match tone {
        Tone::Plain => ctx.theme.text,
        Tone::Dim => ctx.theme.dim,
        Tone::Warn => ctx.theme.warn,
    }
}
