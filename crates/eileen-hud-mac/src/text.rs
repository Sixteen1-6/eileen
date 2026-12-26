//! The engine that lays out the HUD's texts, on Core Text: it says how much room a text takes, and
//! then draws it in the very lines it counted.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::mem;
use std::ops::Range;
use std::rc::Rc;

use eileen_platform::hud::{Align, Extent, Keep, Text, TextMeasure, Weight};

use crate::ffi::{Font, Line, Paragraph, Pool};

/// The most texts of one frame that are kept for the next. Most frames have fewer than a hundred,
/// but each line of a draft is a text of its own, and a frame that has more than this lays all of
/// them out again each time.
const KEPT: usize = 4_096;

/// The widest a line may get, in points: Core Text's sums go wrong near the largest numbers.
const NO_LIMIT: f64 = 1e9;

/// What says that there is more of a text than shows.
const ELLIPSIS: &str = "\u{2026}";

/// Core Text with the system's font.
///
/// The layout asks for every text of a frame again up to ten times a second, and nearly always for
/// the same ones. So a text stays laid out for as long as each frame, or the one before it, asked
/// for it.
pub(crate) struct CoreText {
    /// The pixels of the screen for each of its points: 2 on most of Apple's.
    scale: Cell<f64>,
    kept: RefCell<Kept>,
}

/// The texts laid out since the last frame, and for the one before.
#[derive(Default)]
struct Kept {
    now: Vec<(Asked, Rc<LaidOut>)>,
    before: Vec<(Asked, Rc<LaidOut>)>,
}

/// What a text was laid out for. The size and width are in pixels.
#[derive(PartialEq, Eq)]
struct Asked {
    width: u32,
    size: u32,
    weight: Weight,
    content: Box<str>,
}

/// A text in its lines.
struct LaidOut {
    font: Font,
    paragraphs: Vec<Paragraph>,
    rows: Vec<Row>,
    extent: Extent,
}

/// A line of a text.
struct Row {
    /// The paragraph it is in, by its number, and its part of that.
    paragraph: usize,
    part: Range<usize>,
    /// What is measured and then drawn.
    line: Rc<Line>,
}

/// A line of a text, or a part of one, where it goes in the text's box: pixels from its left and
/// from its top edge.
pub(crate) struct Placed {
    pub(crate) line: Rc<Line>,
    /// Where it starts.
    pub(crate) x: f64,
    /// Where its letters stand.
    pub(crate) baseline: f64,
}

impl fmt::Debug for CoreText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoreText").field("scale", &self.scale.get()).finish_non_exhaustive()
    }
}

impl TextMeasure for CoreText {
    fn measure(&self, content: &str, width: u32, size: u32, weight: Weight) -> Option<Extent> {
        // The layout asks between the surface's own entries.
        let _pool = Pool::new();
        self.laid_out(content, width, size, weight).map(|text| text.extent)
    }
}

impl CoreText {
    /// The engine for a screen with this many pixels for each of its points.
    pub(crate) fn new(scale: f64) -> Self {
        Self { scale: Cell::new(scale), kept: RefCell::default() }
    }

    /// The pixels of the screen for each of its points.
    pub(crate) const fn scale(&self) -> f64 {
        self.scale.get()
    }

    /// Lays the texts out for another screen from now on. The system's font has other shapes and
    /// distances at each size in points, so none of those laid out before is right for it.
    pub(crate) fn rescale(&self, scale: f64) {
        self.scale.set(scale);
        self.kept.take();
    }

    /// Lets the texts go that neither the frame just drawn nor the one before asked for.
    pub(crate) fn drawn(&self) {
        let mut kept = self.kept.borrow_mut();
        kept.before = mem::take(&mut kept.now);
    }

    /// The lines of the text that show, and the ellipsis where some do not. A text that Core Text
    /// cannot lay out shows as the ellipsis alone, and `None` says that even this one could not be.
    pub(crate) fn place(&self, text: &Text) -> Option<Vec<Placed>> {
        self.lines_of(&text.content, text.keep, text)
            .or_else(|| self.lines_of(ELLIPSIS, Keep::First, text))
    }

    /// The lines that `content` shows in the place of a text, which are these of its own.
    fn lines_of(&self, content: &str, keep: Keep, text: &Text) -> Option<Vec<Placed>> {
        let laid = self.laid_out(content, text.rect.w, text.size, text.weight)?;
        let scale = self.scale();
        let max_lines = text.max_lines.max(1);
        let room = usize::try_from(max_lines).ok()?;
        let hidden = laid.rows.len().saturating_sub(room);
        let first = match keep {
            Keep::First => 0,
            Keep::Last => hidden,
            Keep::From(line) => usize::try_from(line).ok()?,
        };
        let shown = laid.rows.iter().skip(first).take(room);
        let rows = shown.len();
        let height = f64::from(text.rect.h) / f64::from(max_lines);
        let letters = (laid.font.ascent() + laid.font.descent()) * scale;
        // The first line's letters stand in the middle of its part of the box, and all the lines
        // together in the middle of the box.
        let above = f64::from(text.rect.h) - height * f64::from(u32::try_from(rows).ok()?);
        let mut baseline = above / 2.0 + (height - letters) / 2.0 + laid.font.ascent() * scale;
        let mut placed = Vec::with_capacity(rows + 1);
        for (row, Row { paragraph, part, line }) in shown.enumerate() {
            let ends_early = keep == Keep::First && hidden > 0 && row + 1 == rows;
            let lines = if ends_early {
                let dots = Paragraph::new(ELLIPSIS, &laid.font)?.line(&(0..1))?;
                let left = f64::from(text.rect.w) / scale - dots.width();
                let paragraph = laid.paragraphs.get(*paragraph)?;
                vec![Rc::new(paragraph.line(&paragraph.cut(part, left))?), Rc::new(dots)]
            } else {
                vec![Rc::clone(line)]
            };
            let width = lines.iter().map(|line| line.width() * scale).sum::<f64>();
            let mut x = match text.align {
                Align::Start => 0.0,
                Align::Centre => ((f64::from(text.rect.w) - width) / 2.0).max(0.0),
            };
            for line in lines {
                let next = line.width().mul_add(scale, x);
                placed.push(Placed { line, x, baseline: baseline.round() });
                x = next;
            }
            baseline += height;
        }
        Some(placed)
    }

    fn laid_out(
        &self,
        content: &str,
        width: u32,
        size: u32,
        weight: Weight,
    ) -> Option<Rc<LaidOut>> {
        let asked = |kept: &Asked| {
            (kept.width, kept.size, kept.weight) == (width, size, weight)
                && *kept.content == *content
        };
        let mut kept = self.kept.borrow_mut();
        if let Some((_, text)) = kept.now.iter().find(|(kept, _)| asked(kept)) {
            return Some(Rc::clone(text));
        }
        let entry = if let Some(at) = kept.before.iter().position(|(kept, _)| asked(kept)) {
            kept.before.swap_remove(at)
        } else {
            let text = LaidOut::new(content, width, size, weight, self.scale())?;
            (Asked { width, size, weight, content: content.into() }, Rc::new(text))
        };
        if kept.now.len() == KEPT {
            kept.before = mem::take(&mut kept.now);
        }
        let text = Rc::clone(&entry.1);
        kept.now.push(entry);
        Some(text)
    }
}

impl LaidOut {
    fn new(content: &str, width: u32, size: u32, weight: Weight, scale: f64) -> Option<Self> {
        // Core Text takes a size of 0 for its own choice.
        let font = Font::system(f64::from(size.max(1)) / scale, weight == Weight::Bold)?;
        let paragraphs = content.split('\n').map(|text| Paragraph::new(text, &font));
        let paragraphs = paragraphs.collect::<Option<Vec<_>>>()?;
        let row = |(paragraph, part): (usize, Range<usize>)| {
            let line = Rc::new(paragraphs.get(paragraph)?.line(&part)?);
            Some(Row { paragraph, part, line })
        };
        let rows = wrapped(&paragraphs, f64::from(width) / scale).into_iter().map(row);
        let rows = rows.collect::<Option<Vec<_>>>()?;
        let widest = rows.iter().fold(0.0_f64, |widest, row| widest.max(row.line.width()));
        let count = rows.len();
        let mut extent =
            Extent { lines: u32::try_from(count).ok()?, width: pixels(widest * scale) };
        // The space between two letters depends on both of them, so a line can take a little more
        // room before it is cut off from the next than it does after.
        for _ in 0..size {
            if extent.width >= width
                || wrapped(&paragraphs, f64::from(extent.width) / scale).len() <= count
            {
                break;
            }
            extent.width += 1;
        }
        Some(Self { font, paragraphs, rows, extent })
    }
}

/// The lines of these paragraphs at `width` points, each with its paragraph and its part of it.
fn wrapped(paragraphs: &[Paragraph], width: f64) -> Vec<(usize, Range<usize>)> {
    let lines = paragraphs.iter().enumerate();
    let lines = lines.flat_map(|(at, paragraph)| {
        paragraph.lines(width.min(NO_LIMIT)).into_iter().map(move |part| (at, part))
    });
    lines.collect()
}

/// The number of whole pixels that hold this many.
const fn pixels(count: f64) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cast ends at the ends of the type"
    )]
    let pixels = count.ceil() as u32;
    pixels
}

#[cfg(test)]
mod tests;
