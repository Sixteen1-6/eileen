//! A panel with no room for all of its blocks shows them in pages.
//!
//! The pages are cut from the top of the panel and always in the same way, so the place where the
//! user reads finds its page again when the strip gets more or less room, and a reply that streams
//! in changes only the page that was the last. A text goes on from page to page, line by line. What
//! is one thing, such as a row of a list with its button or a question with its answers, shows on
//! one page where a page has room for it and else goes on like a text, and a heading stays with what
//! it is about.

use super::super::strip::turns;
use super::super::{SMALL, bottom, centred_line, right, signed, span};
use super::{
    Block, Button, CONTROL, CONTROL_WIDTH, Ctx, GAP, Item, LEAST_IMAGE, Label, Panel, Rect, Tone,
    Words, height_of, pick,
};
use crate::pages::{Line, Place, Turn};

/// The least height of a page's blocks with the gap over them, which has room for the lowest
/// picture, any setting, and the first line of any other block with what stays beside it.
const PAGE: u32 = GAP + LEAST_IMAGE;
/// The row under a page, with the gap over it.
const PAGER: u32 = GAP + CONTROL;
/// The least height of a panel that shows a page: its title, the page and the row under it.
pub(super) const LEAST: u32 = CONTROL + PAGE + PAGER;

/// Which page of a panel shows, and what turns it.
#[derive(Debug, PartialEq)]
pub(super) struct Pager {
    /// Its number, counted from 1.
    number: usize,
    /// How many pages there are.
    count: usize,
    /// The height of the tallest one. Every page gets it, so no button moves when one turns.
    height: u32,
    /// Turns to the page before it.
    back: Option<Turn>,
    /// Turns to the next one.
    next: Option<Turn>,
}

impl Panel {
    /// The panel in `room` device-independent pixels: all of its blocks, or the page of them where
    /// the user reads. Where there is no room for a page it only says so, and may be too high even
    /// then. Where a click agrees to what it says, `answers` is the number of all that the engine
    /// answered about it.
    pub(super) fn fit(mut self, room: u32, answers: Option<u64>, ctx: Ctx<'_>) -> Self {
        self.lower_picture(room);
        if self.height() <= room {
            return self;
        }
        let Some(page) = room.checked_sub(CONTROL + PAGER).filter(|page| *page >= PAGE) else {
            let line = Block::line("There is no room to show this here.", Tone::Warn, ctx);
            return Self::new(self.title, vec![line]);
        };
        let most = page - GAP;
        let blocks: Vec<_> =
            self.blocks.into_iter().flat_map(|block| block.on_a_page(most, ctx)).collect();
        if height(&blocks).saturating_add(CONTROL) <= room {
            return Self::new(self.title, blocks);
        }
        let (mut starts, mut height) = (vec![Line::default()], 0);
        while let Some(start) = starts.last() {
            let end = page_end(&blocks, *start, page);
            height = height.max(end.height);
            let Some(next) = end.next else { break };
            starts.push(next);
        }

        // Where rows come and go at the top, the place of every page but the first is counted from
        // the end. Counted once more, that is the line again.
        let end = self.unlisted.map(|more| more.saturating_add(blocks.len()));
        let counted = |line: Line| match end {
            Some(end) if line != Line::default() => {
                Line { block: end.saturating_sub(line.block), ..line }
            }
            _ => line,
        };
        // Where its lines break elsewhere, nobody knows what the user has seen of them.
        let place = ctx.pages.panel;
        let same = place.answers == answers;
        let read = if same { counted(place.line) } else { Line::default() };
        let shows = starts.iter().rposition(|start| *start <= read).unwrap_or(0);
        let turn = |page: Option<usize>, next| {
            let line = counted(*starts.get(page?)?);
            Some(Turn { to: Place { answers, line }, next, by_hand: next && answers.is_some() })
        };
        let pager = Pager {
            number: shows + 1,
            count: starts.len(),
            height,
            back: turn(shows.checked_sub(1), false),
            next: turn(Some(shows + 1), true),
        };
        let start = starts.get(shows).copied().unwrap_or_default();
        let blocks = between(blocks, start, starts.get(shows + 1).copied());
        Self { blocks, pager: Some(pager), ..self }
    }

    /// Makes its picture as low as it must be for the panel to fit in `room`, unless that is too
    /// low to see what it shows.
    fn lower_picture(&mut self, room: u32) {
        let over = self.height().saturating_sub(room);
        for block in &mut self.blocks {
            if let Block::Image { height, .. } = block
                && let low = height.saturating_sub(over)
                && low >= LEAST_IMAGE
            {
                *height = low;
            }
        }
    }
}

impl Pager {
    /// The height of a panel that shows a page, in device-independent pixels.
    pub(super) const fn panel_height(&self) -> u32 {
        self.height.saturating_add(CONTROL + PAGER)
    }

    /// Draws the row under the page, on the bottom edge of the panel in `row`: "Back", the number
    /// of the page, and "Next". The place of the one that is missing on the first or the last page
    /// stays empty.
    pub(super) fn draw(&self, items: &mut Vec<Item>, row: Rect, ctx: Ctx<'_>) {
        let (w, h) = (ctx.px(CONTROL_WIDTH).min(row.w), ctx.px(CONTROL).min(row.h));
        let y = bottom(&row).saturating_sub(signed(h));
        let back = Rect { y, w, h, ..row };
        let next = Rect { x: right(&row).saturating_sub(signed(w)), ..back };
        for (at, label, turn) in [(back, "Back", self.back), (next, "Next", self.next)] {
            if let Some(turn) = turn {
                turns(items, at, label, turn, ctx);
            }
        }
        let between = Rect { x: right(&back), w: span(right(&back), next.x), ..back };
        let number = format!("Page {} of {}", self.number, self.count);
        items.push(centred_line(between, number, ctx.px(SMALL), ctx.theme.dim));
    }
}

/// The height of `blocks` one under another, each with the gap over it.
pub(super) fn height(blocks: &[Block]) -> u32 {
    blocks.iter().map(|block| block.height().saturating_add(GAP)).fold(0, u32::saturating_add)
}

/// How a block is cut: into `count` lines, each `each` high. Every page with one of them has what
/// is `above` them, such as the head of a row, and only the one with the last has what is `below`
/// that, such as its button. A block that is never cut has one line.
pub(super) struct Lines {
    count: u32,
    each: u32,
    above: u32,
    below: u32,
}

impl Lines {
    /// Those of a text.
    pub(super) const fn of(words: &Words, above: u32, below: u32) -> Self {
        Self { count: words.lines(), each: words.line_height(), above, below }
    }

    /// The one of a block that is never cut.
    pub(super) const fn one(height: u32) -> Self {
        Self { count: 1, each: height, above: 0, below: 0 }
    }

    /// The height of the block.
    pub(super) const fn height(&self) -> u32 {
        self.up_to(self.count).saturating_add(self.below)
    }

    /// The height of its first `count` lines.
    const fn up_to(&self, count: u32) -> u32 {
        self.each.saturating_mul(count).saturating_add(self.above)
    }
}

/// A place where a page can end.
struct End {
    cut: Cut,
    /// The height of the page up to it.
    height: u32,
    /// The first line of the next page, or `None` at the end of the panel.
    next: Option<Line>,
}

/// What the end of a page cuts, the least bad first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Cut {
    /// Nothing that belongs together: it is between two blocks, two lines of a text, or two of a
    /// thing that no page has room for.
    Nothing,
    /// One thing in two that has room on a page.
    Thing,
    /// A heading from what it is about, or a button from all of what it answers.
    Label,
}

/// The end of the page of at most `most` that starts at `start`: of the places with the least cut,
/// the last that it reaches.
fn page_end(blocks: &[Block], start: Line, most: u32) -> End {
    let mut best = End { cut: Cut::Label, height: 0, next: Some(start) };
    for end in ends(blocks, start, most) {
        // It has a line at least, or no page would get past one that is too high for it.
        if end.height > most && best.next != Some(start) {
            break;
        }
        if end.cut <= best.cut {
            best = end;
        }
    }
    best
}

/// Every place where a page of at most `most` that starts at `start` can end, in order.
fn ends(blocks: &[Block], start: Line, most: u32) -> impl Iterator<Item = End> {
    let mut top = 0_u32;
    blocks.iter().enumerate().skip(start.block).flat_map(move |(at, block)| {
        let first = if at == start.block { start.line } else { 0 };
        let (lines, over) = (block.lines(), top.saturating_add(GAP));
        let up_to = move |line: u32, lines: &Lines| over.saturating_add(lines.up_to(line - first));
        let after = blocks.get(at + 1);
        let answered = after.is_some_and(Block::answers);
        let heads = matches!(block, Block::Heading(_)) && after.is_some();
        let thing = blocks.get(at..=at + usize::from(answered)).map_or(0, height);
        top = up_to(lines.count, &lines).saturating_add(lines.below);
        let last = End {
            cut: if answered || heads { Cut::Label } else { Cut::Nothing },
            height: top,
            next: after.map(|_| Line { block: at + 1, line: 0 }),
        };
        let flows = thing > most || (block.reads_on() && !answered);
        let cut = if flows { Cut::Nothing } else { Cut::Thing };
        let inside = (first + 1..lines.count).map(move |line| End {
            cut,
            height: up_to(line, &lines),
            next: Some(Line { block: at, line }),
        });
        inside.chain([last])
    })
}

/// The blocks of the page from `start` up to `end`, or to the end of the panel.
fn between(blocks: Vec<Block>, start: Line, end: Option<Line>) -> Vec<Block> {
    let on_it = |at: usize| end.is_none_or(|end| Line { block: at, line: 0 } < end);
    let part = |(at, block): (usize, Block)| {
        let from = if at == start.block { start.line } else { 0 };
        block.part(from, end.filter(|end| end.block == at).map(|end| end.line))
    };
    blocks
        .into_iter()
        .enumerate()
        .skip(start.block)
        .take_while(|(at, _)| on_it(*at))
        .map(part)
        .collect()
}

impl Block {
    /// What shows of it on pages with room for a block of at most `most`: a lower picture, and
    /// where no page has room for all of a question's answers, a list of them without buttons.
    fn on_a_page(mut self, most: u32, ctx: Ctx<'_>) -> Vec<Self> {
        if let Self::Image { height, .. } = &mut self {
            *height = most.min(*height);
        }
        if let Self::Choices(answers) = &self
            && height_of(answers) > most
        {
            return pick::without_room(answers, ctx);
        }
        vec![self]
    }

    /// Whether it is a text that reads on from line to line, so a page can end after any of them.
    const fn reads_on(&self) -> bool {
        matches!(self, Self::Text { .. } | Self::Quote { .. })
    }

    /// Whether it is what answers the block before it: a button of its own, and not a row of a
    /// list, or all of a question's answers.
    const fn answers(&self) -> bool {
        matches!(
            self,
            Self::Choices(_)
                | Self::Button(Button {
                    label: Label::Own(_) | Label::Theirs { number: None, .. },
                    ..
                })
        )
    }

    /// The part of it on a page that has its lines from `from` up to `to`, or to its end.
    fn part(mut self, from: u32, to: Option<u32>) -> Self {
        if from == 0 && to.is_none() {
            return self;
        }
        match &mut self {
            Self::Text { words, .. } | Self::Field { words, .. } | Self::Quote { words, .. } => {
                words.cut(from, to);
            }
            Self::Entry { detail, button, .. } => {
                detail.cut(from, to);
                button.take_if(|_| to.is_some());
            }
            Self::Call { said, whose, .. } => {
                said.cut(from, to);
                whose.take_if(|_| to.is_some());
            }
            Self::Heading(_)
            | Self::Image { .. }
            | Self::Button(_)
            | Self::Choices(_)
            | Self::Cells(_)
            | Self::Setting { .. } => {}
        }
        self
    }
}
