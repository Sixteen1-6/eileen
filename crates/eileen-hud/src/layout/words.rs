//! The texts that may wrap, each with the lines that the engine counts for it, and how much of it
//! the user sees, which a click that agrees to someone's words waits for.

use std::fmt;

use eileen_contracts::desktop::sanitize;

use super::unseen::{blank, hides};
use super::{Ctx, LINE, SMALL, SMALL_LINE, TEXT};
use crate::draw::{Align, Item, Keep, Rect, Rgba, Text, Weight};

/// The most characters of a text that are read. A state line can carry one of 64 KiB, and the
/// engine lays every text out again with each frame; no box here has room for so many.
pub(super) const READ: usize = 2_000;
/// How many characters more leave the start of live words at a time once they pass [`READ`], so
/// that between two cuts their lines stay as they are.
const CUT: usize = 500;
/// The most lines of a text that a click agrees to. A longer one does not show whole.
pub(super) const WHOLE_LINES: u8 = 24;
/// The lines that show of such a text when not all of it does.
pub(super) const START_LINES: u8 = 4;

/// A size of text: its font and the height of a line, in device-independent pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Face {
    size: u32,
    line: u32,
    weight: Weight,
}

/// Body text.
pub(super) const BODY: Face = Face { size: TEXT, line: LINE, weight: Weight::Regular };
/// Small text.
pub(super) const FINE: Face = Face { size: SMALL, line: SMALL_LINE, weight: Weight::Regular };

impl Face {
    /// The same size in bold.
    pub(super) const fn bold(self) -> Self {
        Self { weight: Weight::Bold, ..self }
    }
}

/// How much of a text the user sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shows {
    /// All of it.
    Whole,
    /// Not its end: there is no room for that, it was not read so far, or the engine could not
    /// lay the text out.
    Cut,
    /// Not the characters in it that draw nothing.
    Hidden,
    /// Nothing, because there is nothing in it to read.
    Blank,
}

impl Shows {
    /// Why no click agrees to `part`, a text that shows like this, or `None` when one can.
    pub(super) fn why_not(self, part: &str) -> Option<String> {
        match self {
            Self::Whole => None,
            Self::Cut => Some(format!("{part} is too long to show whole")),
            Self::Hidden => Some(format!("{part} has hidden characters")),
            Self::Blank => Some(format!("{part} says nothing")),
        }
    }
}

/// A text on the lines it needs. It is drawn with the width, size and weight it was measured with,
/// so the lines that show are the lines that were counted. It can be personal, so its `Debug`
/// gives only lengths.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Words {
    content: String,
    /// In pixels, as the engine was asked.
    width: u32,
    /// The font size in pixels.
    size: u32,
    face: Face,
    /// The lines it has room for.
    lines: u8,
    keep: Keep,
    shows: Shows,
}

impl Words {
    /// `content` on at most `most` lines of `width` pixels; the last of them ends in an ellipsis
    /// when it needs more.
    pub(super) fn new(content: &str, width: u32, face: Face, most: u8, ctx: Ctx<'_>) -> Self {
        let end = content.char_indices().nth(READ).and_then(|(end, _)| content.get(..end));
        let read = end.map_or_else(|| content.to_owned(), |start| format!("{start}\u{2026}"));
        let words = Self::laid_out(read, width, face, most, ctx);
        Self { shows: if end.is_none() { words.shows } else { Shows::Cut }, ..words }
    }

    /// Someone else's words that a click agrees to, on at most `most` lines of `width` pixels,
    /// without the characters that `sanitize` takes out and the plain spaces and line breaks at
    /// their end.
    pub(super) fn agreed(content: &str, width: u32, face: Face, most: u8, ctx: Ctx<'_>) -> Self {
        let said = content.trim_end_matches(|c: char| c.is_ascii_whitespace());
        // One character more than a text may have, so a longer one still counts as cut.
        let read = sanitize(said, READ + 1).into_inner();
        let words = Self::new(&read, width, face, most, ctx);
        let shows = if hides(content) {
            Shows::Hidden
        } else if words.shows == Shows::Whole && blank(&read) {
            Shows::Blank
        } else {
            words.shows
        };
        Self { shows, ..words }
    }

    /// The newest part of words that stream in, on at most `most` lines of `width` pixels.
    pub(super) fn newest(content: &str, width: u32, face: Face, most: u8, ctx: Ctx<'_>) -> Self {
        let over = content.chars().count().saturating_sub(READ).next_multiple_of(CUT);
        let read = content.chars().skip(over).collect();
        let words = Self::laid_out(read, width, face, most, ctx);
        let shows = if over == 0 { words.shows } else { Shows::Cut };
        Self { keep: Keep::Last, shows, ..words }
    }

    /// `content` as the engine lays it out. One that it cannot lay out gets the most lines.
    fn laid_out(content: String, width: u32, face: Face, most: u8, ctx: Ctx<'_>) -> Self {
        let size = ctx.px(face.size);
        let extent = ctx.text.measure(&content, width, size, face.weight);
        let needed = extent.map(|extent| u8::try_from(extent.lines).unwrap_or(u8::MAX).max(1));
        let lines = needed.map_or(most, |needed| needed.min(most));
        let fits = needed.is_some_and(|needed| needed <= most);
        let shows = if fits { Shows::Whole } else { Shows::Cut };
        Self { content, width, size, face, lines, keep: Keep::First, shows }
    }

    /// Its start on at most `most` lines, for a place that cannot show all of it.
    pub(super) fn start(self, most: u8) -> Self {
        let cut = self.lines > most && self.shows == Shows::Whole;
        let shows = if cut { Shows::Cut } else { self.shows };
        Self { lines: self.lines.min(most), shows, ..self }
    }

    /// The same words with room for at least as many lines as `other` has, for a part that says
    /// one or the other and stays as high.
    pub(super) fn with_room_for(self, other: &Self) -> Self {
        Self { lines: self.lines.max(other.lines), ..self }
    }

    /// How much of it the user sees.
    pub(super) const fn shows(&self) -> Shows {
        self.shows
    }

    /// Its height in device-independent pixels.
    pub(super) fn height(&self) -> u32 {
        self.face.line * u32::from(self.lines)
    }

    /// The text from the left edge of `at` and as high as that, on the width it was measured with.
    pub(super) fn draw(&self, at: Rect, colour: Rgba) -> Item {
        Item::Text(Text {
            rect: Rect { w: self.width, ..at },
            content: self.content.clone(),
            size: self.size,
            weight: self.face.weight,
            colour,
            max_lines: self.lines,
            keep: self.keep,
            align: Align::Start,
        })
    }
}

impl fmt::Debug for Words {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { content, width, size, face: _, lines, keep, shows } = self;
        let chars = content.chars().count();
        write!(f, "Words(chars: {chars}, {width}x{lines} at {size}px, {keep:?}, {shows:?})")
    }
}
