//! How much room a text takes, asked of the engine that draws it.
//!
//! The layout has no fonts. It asks [`TextMeasure`] how many lines each text that may wrap needs,
//! at the width, size and weight it is then drawn with. So a box is as high as its text in every
//! font, language and scale, and the layout knows of a text that does not fit before anyone can
//! click on it. Whatever draws the [`crate::draw`] list answers, because only that engine knows
//! where it ends a line: an estimate from the length of a text is wrong for some font or script.
//!
//! The HUD process implements the trait beside its renderer. It is a trait of its own only until
//! an amendment gives `eileen_platform::HudSurface` this crate's draw list; the surface that takes
//! the list then answers for its texts too.

use std::cell::Cell;
use std::fmt;

use crate::draw::Weight;

/// The engine that draws the HUD's texts, as the layout asks it.
pub trait TextMeasure: fmt::Debug {
    /// The room `content` takes in a font of `size` pixels when it wraps at `width` pixels, laid
    /// out as [`crate::draw::Text`] says, or `None` when the engine cannot lay it out. A `width`
    /// of `u32::MAX` asks for a text that wraps only at its own line breaks.
    ///
    /// The layout asks for every text again with each frame, up to ten times a second, so an
    /// engine does well to keep what it laid out until the text changes.
    fn measure(&self, content: &str, width: u32, size: u32, weight: Weight) -> Option<Extent>;
}

/// The room a text takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extent {
    /// Its lines, at least one.
    pub lines: u32,
    /// The width of its widest line in pixels, rounded up so that the same text on that width
    /// takes no more lines.
    pub width: u32,
}

/// An engine that adds up what it is asked and what it answers. Texts that have the same number when
/// they are laid out again have the same lines. With another one, some of them may break elsewhere.
#[derive(Debug)]
pub(crate) struct Answers<'a> {
    engine: &'a dyn TextMeasure,
    number: Cell<u64>,
}

impl<'a> Answers<'a> {
    /// `engine`, with no answer yet.
    pub(crate) const fn of(engine: &'a dyn TextMeasure) -> Self {
        Self { engine, number: Cell::new(0xcbf2_9ce4_8422_2325) }
    }

    /// The number of all its answers so far: the FNV-1a hash of what was asked and answered, word
    /// by word.
    pub(crate) const fn number(&self) -> u64 {
        self.number.get()
    }
}

impl TextMeasure for Answers<'_> {
    fn measure(&self, content: &str, width: u32, size: u32, weight: Weight) -> Option<Extent> {
        let extent = self.engine.measure(content, width, size, weight);
        let [lines, widest] = extent.map_or([0; 2], |extent| [extent.lines, extent.width]);
        let add = |number: u64, word| (number ^ u64::from(word)).wrapping_mul(0x0100_0000_01b3);
        self.number.set([width, size, lines, widest].into_iter().fold(self.number.get(), add));
        extent
    }
}

/// An engine without a font for the tests and the fuzz target: each character takes three fifths
/// of the font size, a line ends at a space, or inside a word that is wider than a line, and the
/// spaces at a line's end hang past it. Nothing that draws may use it, so it stays in this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FixedWidth;

impl TextMeasure for FixedWidth {
    fn measure(&self, content: &str, width: u32, size: u32, _: Weight) -> Option<Extent> {
        // In fifths of a pixel, so nothing is rounded before the end.
        let character = u64::from(size).saturating_mul(3).max(1);
        let fits = usize::try_from(u64::from(width).saturating_mul(5) / character);
        let fits = fits.unwrap_or(usize::MAX).max(1);
        let (mut lines, mut widest) = (0_usize, 0_usize);
        for line in content.split('\n') {
            let mut used = 0;
            lines += 1;
            for word in line.split_inclusive(' ') {
                let letters = word.trim_end_matches(' ').chars().count();
                let full = letters.saturating_sub(1) / fits;
                if letters > 0 {
                    if used > 0 && used + letters > fits {
                        (lines, used) = (lines + 1, 0);
                    }
                    lines += full;
                    widest = widest.max(if full > 0 { fits } else { used + letters });
                }
                used = used + word.chars().count() - full * fits;
            }
        }
        let width = u64::try_from(widest).unwrap_or(u64::MAX).saturating_mul(character);
        Some(Extent {
            lines: u32::try_from(lines).unwrap_or(u32::MAX),
            width: u32::try_from(width.div_ceil(5)).unwrap_or(u32::MAX),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Answers, Extent, FixedWidth, TextMeasure};
    use crate::draw::Weight;

    /// Gives the first text this answer at any size, and every other text always the same one.
    #[derive(Debug)]
    struct First(Option<Extent>);

    impl TextMeasure for First {
        fn measure(&self, content: &str, _: u32, _: u32, _: Weight) -> Option<Extent> {
            if content == "first" { self.0 } else { Some(Extent { lines: 1, width: 1 }) }
        }
    }

    #[test]
    fn only_the_same_answers_to_the_same_questions_add_up_to_the_same_number() {
        let number = |first: Option<Extent>, width: u32, size: u32| {
            let engine = First(first);
            let answers = Answers::of(&engine);
            for text in ["first", "second"] {
                let extent = answers.measure(text, width, size, Weight::Regular);
                assert_eq!(extent, engine.measure(text, width, size, Weight::Regular));
            }
            answers.number()
        };
        let extent = |lines, width| Some(Extent { lines, width });
        let same = number(extent(1, 30), 60, 10);
        assert_eq!(number(extent(1, 30), 60, 10), same);
        for other in [None, extent(2, 30), extent(1, 31)] {
            assert_ne!(number(other, 60, 10), same, "{other:?}");
        }
        for (width, size) in [(61, 10), (60, 11)] {
            assert_ne!(number(extent(1, 30), width, size), same, "{size} pixels on {width}");
        }
    }

    #[test]
    fn the_stand_in_wraps_at_spaces_and_inside_long_words() {
        // At a size of 10 a character takes 6 pixels, so ten of them take 60.
        let cases = [
            ("", 1, 0),
            ("a", 1, 6),
            ("aaaaaaaaaa", 1, 60),
            ("aaaaaaaaaab", 2, 60),
            ("aaaa bbbbb", 1, 60),
            ("aaaa bbbbbb", 2, 36),
            ("a bbbbbbbbbbbb", 3, 60),
            ("aaaaaaaaaaaaaaa bbbb", 2, 60),
            ("aaaaaaaaaaaaaaa bbbbb", 3, 60),
            ("a                    ", 1, 6),
            ("a                    b", 2, 6),
            ("a\n\nbb", 3, 12),
            ("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}", 1, 60),
        ];
        for (content, lines, width) in cases {
            let extent = FixedWidth.measure(content, 60, 10, Weight::Regular);
            assert_eq!(extent, Some(Extent { lines, width }), "{content:?}");
        }
        let one = |width| FixedWidth.measure("aaa bb", width, 10, Weight::Bold).unwrap();
        assert_eq!(one(u32::MAX), Extent { lines: 1, width: 36 }, "no limit");
        assert_eq!(one(36), Extent { lines: 1, width: 36 }, "its own width is enough");
        assert_eq!(one(35).lines, 2);
        assert_eq!(one(0), Extent { lines: 5, width: 6 }, "a character a line at the least");
        assert_eq!(FixedWidth.measure("a", 0, 0, Weight::Bold).map(|a| a.lines), Some(1));
    }
}
