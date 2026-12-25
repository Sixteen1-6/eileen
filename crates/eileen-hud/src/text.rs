//! How much room a text takes, asked of the engine that draws it
//! ([`eileen_platform::hud::TextMeasure`]), and the engine without a font that stands in for one in
//! the tests and the fuzz target.

pub use eileen_platform::hud::{Extent, TextMeasure};

use crate::draw::Weight;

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
    use super::{Extent, FixedWidth, TextMeasure};
    use crate::draw::Weight;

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
