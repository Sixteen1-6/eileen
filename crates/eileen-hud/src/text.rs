//! Fitting the heard and spoken lines into the HUD.

use std::borrow::Cow;
use std::fmt;

const ELLIPSIS: &str = "…";

/// Measurements from the same font and scale the renderer will draw with.
pub trait TextMeasure {
    /// A failure to shape or measure the line.
    type Error;

    /// Width of the whole line in pixels, rounded up, at the given font size in pixels.
    fn width_px(&self, text: &str, font_px: u16) -> Result<u32, Self::Error>;

    /// UTF-8 byte offsets after each cluster that can be cut safely, in increasing order.
    /// The renderer knows which characters form one unit in the selected font.
    fn cluster_ends(&self, text: &str, font_px: u16) -> Result<Vec<usize>, Self::Error>;

    /// Return true only if adding clusters before the ellipsis can never reduce
    /// the measured width at this size, starting with the ellipsis alone.
    /// Contextual shaping can change earlier glyphs as the prefix grows.
    fn ellipsized_widths_are_monotonic(&self, _text: &str, _font_px: u16) -> bool {
        false
    }
}

/// A single display line. Keep the original transcript in the HUD state.
#[derive(Clone, PartialEq, Eq)]
pub struct FittedLine<'a> {
    /// What to draw, including any ellipsis.
    pub text: Cow<'a, str>,
    /// Width of the text to draw, in pixels.
    pub width_px: u32,
    /// Whether part of the line had to be omitted.
    pub truncated: bool,
}

// The preview can include speech that was never addressed to Eileen.
impl fmt::Debug for FittedLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FittedLine")
            .field("width_px", &self.width_px)
            .field("truncated", &self.truncated)
            .finish_non_exhaustive()
    }
}

/// Fits a heard or spoken preview into one row. Line breaks and control characters
/// become spaces. If the full line overflows, keep the longest safe prefix that
/// fits with an ellipsis. Return an empty row of width zero if none fits.
pub fn fit_line<'a, M: TextMeasure + ?Sized>(
    font: &M,
    text: &'a str,
    font_px: u16,
    max_width_px: u32,
) -> Result<FittedLine<'a>, M::Error> {
    let text = single_line(text);
    let empty = FittedLine { text: Cow::Borrowed(""), width_px: 0, truncated: !text.is_empty() };
    if text.is_empty() || max_width_px == 0 || font_px == 0 {
        return Ok(empty);
    }

    let width_px = font.width_px(&text, font_px)?;
    if width_px <= max_width_px {
        return Ok(FittedLine { text, width_px, truncated: false });
    }

    // Only a shorter prefix can take an ellipsis. Skip breaks after whitespace since
    // trimming it later might cut inside a cluster.
    let mut ends = font.cluster_ends(&text, font_px)?;
    ends.retain(|&end| {
        end > 0
            && end < text.len()
            && text.get(..end).is_some_and(|s| !s.ends_with(char::is_whitespace))
    });

    if !font.ellipsized_widths_are_monotonic(&text, font_px) {
        // A shorter candidate can be wider, even the ellipsis alone. Work backwards
        // so the first fit wins and each cut reuses the same buffer.
        let mut candidate = text.into_owned();
        for end in ends.into_iter().rev().chain([0]) {
            candidate.truncate(end);
            candidate.push_str(ELLIPSIS);
            let width_px = font.width_px(&candidate, font_px)?;
            if width_px <= max_width_px {
                return Ok(FittedLine { text: Cow::Owned(candidate), width_px, truncated: true });
            }
        }
        return Ok(empty);
    }

    // A transcript can arrive ten times a second. With nondecreasing widths we can
    // rule out every longer prefix after a miss and use logarithmically many probes.
    let mut width_px = font.width_px(ELLIPSIS, font_px)?;
    if width_px > max_width_px {
        return Ok(empty);
    }
    let mut lo = 0;
    let mut hi = ends.len();
    let mut kept = "";
    let mut candidate = String::new();
    while lo < hi {
        let mid = lo.midpoint(hi);
        let Some(prefix) = ends.get(mid).and_then(|&end| text.get(..end)) else {
            hi = mid;
            continue;
        };
        candidate.clear();
        candidate.push_str(prefix);
        candidate.push_str(ELLIPSIS);
        let measured = font.width_px(&candidate, font_px)?;
        if measured <= max_width_px {
            kept = prefix;
            width_px = measured;
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    Ok(FittedLine { text: Cow::Owned(format!("{kept}{ELLIPSIS}")), width_px, truncated: true })
}

/// A line break or tab in the source cannot move text onto a neighbouring HUD control.
fn single_line(text: &str) -> Cow<'_, str> {
    let separator = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let text = text.trim_matches(|c: char| c.is_whitespace() || separator(c));
    if !text.contains(separator) {
        return Cow::Borrowed(text);
    }

    let mut line = String::with_capacity(text.len());
    for part in text.split(separator).map(str::trim).filter(|s| !s.is_empty()) {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(part);
    }
    Cow::Owned(line)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::convert::Infallible;

    use super::{TextMeasure, fit_line};

    struct Font;

    impl TextMeasure for Font {
        type Error = Infallible;

        fn width_px(&self, text: &str, font_px: u16) -> Result<u32, Self::Error> {
            let mut units: u32 = text
                .chars()
                .map(|c| match c {
                    'W' => 8,
                    'i' | ' ' => 2,
                    '…' => 4,
                    // One pixel of overhang beyond the base letter.
                    '\u{301}' => 1,
                    _ => 6,
                })
                .sum();
            // The last pair has a wider advance when shaped together.
            if text.ends_with("x…") {
                units += 1;
            }
            Ok((units * u32::from(font_px)).div_ceil(10))
        }

        fn cluster_ends(&self, text: &str, _font_px: u16) -> Result<Vec<usize>, Self::Error> {
            // The font keeps a combining accent or a no-break space with the preceding letter.
            Ok(text
                .char_indices()
                .skip(1)
                .filter_map(|(start, c)| (!matches!(c, '\u{301}' | '\u{a0}')).then_some(start))
                .chain([text.len()])
                .collect())
        }
    }

    #[test]
    fn fits_by_measured_width_at_the_draw_size() {
        let exact = fit_line(&Font, "Wiii", 10, 14).unwrap();
        assert_eq!(exact.text, "Wiii", "an exact fit needs no ellipsis");
        assert_eq!(exact.width_px, 14);
        assert!(!exact.truncated, "the full text is visible");

        let narrow = fit_line(&Font, "Wiii", 10, 13).unwrap();
        assert_eq!(narrow.text, "W…", "leave room for the ellipsis");
        assert_eq!(narrow.width_px, 12);
        assert!(narrow.truncated, "there is more to read");

        let scaled = fit_line(&Font, "Wiii", 20, 14).unwrap();
        assert_eq!(scaled.text, "…", "the first glyph alone is wider than the row");
        assert_eq!(scaled.width_px, 8);
    }

    #[test]
    fn measures_the_prefix_and_ellipsis_together() {
        let line = fit_line(&Font, "ixWW", 10, 12).unwrap();
        assert_eq!(line.text, "i…", "ix and the ellipsis fit separately, together they take 13");
        assert_eq!(line.width_px, 6);
    }

    struct ShapedFont {
        ellipsis_px: u32,
    }

    impl TextMeasure for ShapedFont {
        type Error = Infallible;

        fn width_px(&self, text: &str, font_px: u16) -> Result<u32, Self::Error> {
            // Core Text with Al Bayan at 16 px. Joining the third letter saves a pixel.
            assert_eq!(font_px, 16);
            Ok(match text {
                "بياناتك" => 33,
                "بيانات…" => 42,
                "بيانا…" | "بيان…" => 31,
                "بيا…" => 24,
                "بي…" | "ب…" => 25,
                "…" => self.ellipsis_px,
                _ => panic!("unexpected cut at {text:?}"),
            })
        }

        fn cluster_ends(&self, text: &str, font_px: u16) -> Result<Vec<usize>, Self::Error> {
            Font.cluster_ends(text, font_px)
        }
    }

    #[test]
    fn keeps_the_longest_fitting_shaped_prefix() {
        let font = ShapedFont { ellipsis_px: 16 };
        for (limit, expected, width) in
            [(24, "بيا…", 24), (25, "بيا…", 24), (31, "بيانا…", 31), (23, "…", 16)]
        {
            let line = fit_line(&font, "بياناتك", 16, limit).unwrap();
            assert_eq!(line.text, expected, "row width {limit}");
            assert_eq!(line.width_px, width);
            assert!(line.truncated, "the full line needs 33 pixels");
        }
    }

    #[test]
    fn a_shaped_prefix_can_be_narrower_than_the_ellipsis_alone() {
        let font = ShapedFont { ellipsis_px: 26 };
        let line = fit_line(&font, "بياناتك", 16, 24).unwrap();
        assert_eq!(line.text, "بيا…");
        assert_eq!(line.width_px, 24);
    }

    #[test]
    fn keeps_whole_clusters_and_drops_space_before_the_ellipsis() {
        let line = fit_line(&Font, "e\u{301} 中海", 10, 13).unwrap();
        assert_eq!(line.text, "e\u{301}…", "keep the accent with its letter");
        assert_eq!(line.width_px, 11);
        let shorter = fit_line(&Font, "e\u{301} 中海", 10, 10).unwrap();
        assert_eq!(shorter.text, "…", "the letter would fit only without its accent");
        let joined = fit_line(&Font, "a\u{a0}bcd", 10, 10).unwrap();
        assert_eq!(joined.text, "…", "trimming a space cannot introduce a new cut point");
        let line = fit_line(&Font, "中海岸", 10, 10).unwrap();
        assert_eq!(line.text, "中…", "a cut is a UTF-8 boundary");
    }

    #[test]
    fn never_overflows_a_tiny_row() {
        for width in 0..4 {
            let line = fit_line(&Font, "WW", 10, width).unwrap();
            assert!(line.text.is_empty(), "even the ellipsis would overflow {width}px");
            assert_eq!(line.width_px, 0);
            assert!(line.truncated, "there is hidden text");
        }
        let empty = fit_line(&Font, "", 10, 0).unwrap();
        assert!(empty.text.is_empty(), "an empty input stays empty");
        assert!(!empty.truncated, "nothing was hidden");
    }

    #[test]
    fn keeps_the_preview_on_one_line() {
        let source = "  one\r\ntwo\tthree\u{2028}four\u{2029}five\0  ";
        let line = fit_line(&Font, source, 10, 200).unwrap();
        assert_eq!(line.text, "one two three four five", "controls cannot start another row");
        assert!(!line.truncated, "all words fit");
        assert!(!format!("{line:?}").contains("one two"), "debug output hides speech");
    }

    #[derive(Debug, PartialEq, Eq)]
    enum MeasureError {
        OutOfCalls,
    }

    struct LimitedFont(Cell<u8>);

    impl TextMeasure for LimitedFont {
        type Error = MeasureError;

        fn width_px(&self, text: &str, font_px: u16) -> Result<u32, Self::Error> {
            let left = self.0.get().checked_sub(1).ok_or(MeasureError::OutOfCalls)?;
            self.0.set(left);
            Ok(Font.width_px(text, font_px).unwrap())
        }

        fn cluster_ends(&self, text: &str, font_px: u16) -> Result<Vec<usize>, Self::Error> {
            Ok(Font.cluster_ends(text, font_px).unwrap())
        }

        fn ellipsized_widths_are_monotonic(&self, _text: &str, _font_px: u16) -> bool {
            // Even the narrowest cluster covers the one-unit adjustment for `x…`.
            true
        }
    }

    #[test]
    fn bounds_measurements_and_returns_font_errors() {
        // The core can send a 4 KiB line. One full measurement, one for the ellipsis
        // and twelve bisections cover all 4,095 proper non-empty prefixes.
        let source = "i".repeat(4096);
        for count in [1, 2048, 4093] {
            let font: &dyn TextMeasure<Error = MeasureError> = &LimitedFont(Cell::new(14));
            let width = 2 * count + 4;
            let line = fit_line(font, &source, 10, width).unwrap();
            assert_eq!(line.text, format!("{}…", "i".repeat(usize::try_from(count).unwrap())));
            assert_eq!(line.width_px, width);
        }

        let failing = LimitedFont(Cell::new(2));
        let result = fit_line(&failing, "read this back", 10, 24);
        assert_eq!(result, Err(MeasureError::OutOfCalls), "no guessed width on a failed probe");
    }
}
