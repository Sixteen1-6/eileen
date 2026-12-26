//! The row under a page of a text that has no room to show whole: "Back", "Page 2 of 5" and "Next".

use super::strip::{CONTROL, CONTROL_WIDTH, turns};
use super::{Ctx, GAP, Item, Rect, SMALL, bottom, centred_line, right, signed, span};
use crate::pages::{Line, Paged, Place, Turn};

/// The height of the row under a page, with the gap over it, in device-independent pixels.
pub(super) const PAGER: u32 = GAP + CONTROL;

/// Which page of a text shows, and what turns it.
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

impl Pager {
    /// The page of `text` that is the one at `shows` of those that begin at `starts`, the tallest
    /// `height` high. Where a click agrees to what the text says, `answers` is the number of all
    /// that the engine answered about it.
    pub(super) fn new(
        text: Paged,
        starts: &[Line],
        shows: usize,
        height: u32,
        answers: Option<u64>,
    ) -> Self {
        let turn = |page: Option<usize>, next| {
            let to = Place { answers, line: *starts.get(page?)? };
            Some(Turn { text, to, next, by_hand: next && answers.is_some() })
        };
        Self {
            number: shows + 1,
            count: starts.len(),
            height,
            back: turn(shows.checked_sub(1), false),
            next: turn(Some(shows + 1), true),
        }
    }

    /// The height of a page with the row under it, in device-independent pixels.
    pub(super) const fn height(&self) -> u32 {
        self.height.saturating_add(PAGER)
    }

    /// Whether it is the last page, so that whoever got there has turned every one before it.
    pub(super) const fn is_last(&self) -> bool {
        self.next.is_none()
    }

    /// Draws the row on the bottom edge of `area`, and answers what is left of that over it. The
    /// place of the button that is missing on the first or the last page stays empty.
    pub(super) fn draw(&self, items: &mut Vec<Item>, area: Rect, ctx: Ctx<'_>) -> Rect {
        let (w, h) = (ctx.px(CONTROL_WIDTH).min(area.w), ctx.px(CONTROL).min(area.h));
        let y = bottom(&area).saturating_sub(signed(h));
        let back = Rect { y, w, h, ..area };
        let next = Rect { x: right(&area).saturating_sub(signed(w)), ..back };
        for (at, label, turn) in [(back, "Back", self.back), (next, "Next", self.next)] {
            if let Some(turn) = turn {
                turns(items, at, label, turn, ctx);
            }
        }
        let between = Rect { x: right(&back), w: span(right(&back), next.x), ..back };
        let number = format!("Page {} of {}", self.number, self.count);
        items.push(centred_line(between, number, ctx.px(SMALL), ctx.theme.dim));
        Rect { h: span(area.y, y.saturating_sub(signed(ctx.px(GAP)))), ..area }
    }
}
