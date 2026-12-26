//! The pages of a text that has no room to show whole.
//!
//! The layout cuts the text into pages from its top, and draws the one that [`Pages`] names with
//! "Back" and "Next" under it, each an [`crate::draw::Item::Turn`]. Which page shows is the only
//! thing on the screen that the core does not know: it cannot tell where a page ends, because only
//! the engine that draws the text knows where a line does. So [`crate::session`] keeps the page,
//! and turning it sends nothing.
//!
//! **What comes before the page that shows has been on the screen.** A page is left for the next
//! one only after it has shown for as long as a control has to settle, and where a click agrees to
//! what the pages say, only at a click that a device made or when the user says "next page". So a
//! button on a later page can agree to what the earlier ones said. Such a text starts over when any
//! of its lines breaks elsewhere: at another size, in another font, or when the engine could not
//! lay it out for a moment.

use eileen_contracts::ids::ApprovalId;

/// A text that can show in pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Paged {
    /// The open panel.
    Panel,
    /// What this open approval would do.
    Question(ApprovalId),
}

/// The place that the user turned each text to. A text without one shows its first page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pages {
    /// The place in the open panel.
    panel: Place,
    /// The approval whose pages were turned last, and the place in what it would do. No more than
    /// one of them shows in pages at a time.
    question: Option<(ApprovalId, Place)>,
}

impl Pages {
    /// The first line of the page of `text` that the user turned to, or of all of it where the
    /// `answers` of the engine about it are not those that it was read with: its lines break
    /// elsewhere now, and nobody knows what the user has seen of them.
    pub(crate) fn line(&self, text: Paged, answers: Option<u64>) -> Line {
        let place = match text {
            Paged::Panel => self.panel,
            Paged::Question(id) => match self.question {
                Some((open, place)) if open == id => place,
                _ => Place::default(),
            },
        };
        if place.answers == answers { place.line } else { Line::default() }
    }

    /// Goes where a click on "Back" or "Next" turns to.
    pub(crate) const fn turn(&mut self, turn: Turn) {
        match turn.text {
            Paged::Panel => self.panel = turn.to,
            Paged::Question(id) => self.question = Some((id, turn.to)),
        }
    }

    /// Starts each text over but those that `holds` picks, whose words are still what was read.
    pub(crate) fn keep(&mut self, holds: impl Fn(Paged) -> bool) {
        if !holds(Paged::Panel) {
            self.panel = Place::default();
        }
        self.question = self.question.filter(|(id, _)| holds(Paged::Question(*id)));
    }
}

/// Where the user reads: the first line of the page that they turned to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Place {
    /// Where a click agrees to what the text says, all that the engine was asked and had answered
    /// about it, as one number ([`crate::text::Answers`]).
    pub(crate) answers: Option<u64>,
    /// That line. Where rows come and go at the top of a panel, its block is counted from the end
    /// instead, from 1 on, so that it stays the same row.
    pub(crate) line: Line,
}

/// A line of one of the text's blocks, in the order that they are read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Line {
    /// The block, counted from 0.
    pub(crate) block: usize,
    /// The line of it, counted from 0.
    pub(crate) line: u32,
}

/// What a click on "Back" or "Next" under a page does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    /// The text whose page it turns.
    pub(crate) text: Paged,
    /// The place that it turns to.
    pub(crate) to: Place,
    /// Whether that is the next page, and not the one before.
    pub(crate) next: bool,
    /// Whether a click agrees to what the pages say, so that nobody but the user may turn to the
    /// next one.
    pub(crate) by_hand: bool,
}
