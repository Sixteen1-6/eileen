//! Core Text: the system's font, a paragraph that its typesetter has shaped, and a line of it.

use std::ops::Range;
use std::ptr;

use super::cf::{Owned, Ref, attributed, dictionary};

/// `CFRange`: a part of a string, in UTF-16 units.
#[repr(C)]
struct CfRange {
    location: isize,
    length: isize,
}

/// `CTParagraphStyleSetting`.
#[repr(C)]
struct Setting {
    specifier: u32,
    size: usize,
    value: *const i8,
}

// CoreText/CTFont.h, CTStringAttributes.h, CTParagraphStyle.h, CTTypesetter.h and CTLine.h.
#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    static kCTFontAttributeName: Ref;
    static kCTForegroundColorFromContextAttributeName: Ref;
    static kCTParagraphStyleAttributeName: Ref;
    fn CTFontCreateUIFontForLanguage(kind: u32, size: f64, language: Ref) -> Ref;
    fn CTFontGetAscent(font: Ref) -> f64;
    fn CTFontGetDescent(font: Ref) -> f64;
    fn CTParagraphStyleCreate(settings: *const Setting, count: usize) -> Ref;
    fn CTTypesetterCreateWithAttributedStringAndOptions(text: Ref, options: Ref) -> Ref;
    fn CTTypesetterSuggestLineBreak(typesetter: Ref, start: isize, width: f64) -> isize;
    fn CTTypesetterSuggestClusterBreak(typesetter: Ref, start: isize, width: f64) -> isize;
    fn CTTypesetterCreateLine(typesetter: Ref, range: CfRange) -> Ref;
    fn CTLineGetTypographicBounds(
        line: Ref,
        ascent: *mut f64,
        descent: *mut f64,
        leading: *mut f64,
    ) -> f64;
    fn CTLineGetTrailingWhitespaceWidth(line: Ref) -> f64;
}

// CoreFoundation/CFNumber.h, linked by `cf`.
unsafe extern "C" {
    static kCFBooleanTrue: Ref;
}

/// The system's font in one size and weight, with the attributes a text in it is laid out with: it
/// reads from left to right whatever script it starts with, and takes its colour when it is drawn.
pub(crate) struct Font {
    font: Owned,
    attributes: Owned,
}

impl Font {
    /// The font that the system's own windows use, at `size` points.
    pub(crate) fn system(size: f64, bold: bool) -> Option<Self> {
        /// `kCTFontUIFontSystem` and `kCTFontUIFontEmphasizedSystem`.
        const KINDS: [u32; 2] = [2, 3];
        let [regular, emphasized] = KINDS;
        let kind = if bold { emphasized } else { regular };
        // SAFETY: a kind of the header's; null is the language the system is in.
        let font = unsafe { CTFontCreateUIFontForLanguage(kind, size, ptr::null()) };
        let font = Owned::new(font)?;
        let direction = left_to_right()?;
        // SAFETY: a constant that the framework sets as it loads, as are the three below.
        let named = unsafe { kCTFontAttributeName };
        // SAFETY: as above.
        let coloured = unsafe { kCTForegroundColorFromContextAttributeName };
        // SAFETY: as above.
        let styled = unsafe { kCTParagraphStyleAttributeName };
        // SAFETY: as above.
        let yes = unsafe { kCFBooleanTrue };
        let entries = [(named, font.as_ptr()), (coloured, yes), (styled, direction.as_ptr())];
        let attributes = dictionary(entries)?;
        Some(Self { font, attributes })
    }

    /// How far the font reaches above its baseline, in points.
    pub(crate) fn ascent(&self) -> f64 {
        // SAFETY: a font.
        unsafe { CTFontGetAscent(self.font.as_ptr()) }
    }

    /// How far it reaches below, in points.
    pub(crate) fn descent(&self) -> f64 {
        // SAFETY: a font.
        unsafe { CTFontGetDescent(self.font.as_ptr()) }
    }
}

/// The style of a paragraph that reads from left to right. The typesetter would take the direction
/// from the first letter that has one, so a name in Hebrew at the start would move the rest of the
/// text to its other side.
fn left_to_right() -> Option<Owned> {
    /// `kCTParagraphStyleSpecifierBaseWritingDirection`.
    const BASE_WRITING_DIRECTION: u32 = 13;
    /// `kCTWritingDirectionLeftToRight`, a `CTWritingDirection`.
    static LEFT_TO_RIGHT: i8 = 0;
    let setting = Setting {
        specifier: BASE_WRITING_DIRECTION,
        size: size_of_val(&LEFT_TO_RIGHT),
        value: &raw const LEFT_TO_RIGHT,
    };
    // SAFETY: one setting with a value of its type and size, which the style copies.
    Owned::new(unsafe { CTParagraphStyleCreate(&raw const setting, 1) })
}

/// A text without a line break, shaped once, that lines are taken from. Its places are in UTF-16
/// units, as Core Text counts.
pub(crate) struct Paragraph {
    text: Vec<u16>,
    /// `None` for a text with nothing in it.
    typesetter: Option<Owned>,
}

impl Paragraph {
    /// `None` when Core Text says that it would take unreasonable effort to lay the text out.
    pub(crate) fn new(text: &str, font: &Font) -> Option<Self> {
        let text: Vec<u16> = text.encode_utf16().collect();
        if text.is_empty() {
            return Some(Self { text, typesetter: None });
        }
        let string = attributed(&text, &font.attributes)?;
        // SAFETY: a text with attributes; null is no options.
        let typesetter = unsafe {
            CTTypesetterCreateWithAttributedStringAndOptions(string.as_ptr(), ptr::null())
        };
        Some(Self { text, typesetter: Some(Owned::new(typesetter)?) })
    }

    /// The lines it takes at `width` points, one after the other. There is at least one, and each
    /// but the only one of a text with nothing in it has something in it.
    pub(crate) fn lines(&self, width: f64) -> Vec<Range<usize>> {
        let mut lines = Vec::new();
        let mut start = 0;
        while let Some(typesetter) = &self.typesetter
            && start < self.text.len()
        {
            // SAFETY: a typesetter, and a place in its text.
            let count =
                |start| unsafe { CTTypesetterSuggestLineBreak(typesetter.as_ptr(), start, width) };
            let end = start + self.taken(start, count);
            lines.push(start..end);
            start = end;
        }
        if lines.is_empty() {
            lines.push(0..0);
        }
        lines
    }

    /// The part of `line` that `width` points have room for, cut between two letters.
    pub(crate) fn cut(&self, line: &Range<usize>, width: f64) -> Range<usize> {
        let Some(typesetter) = self.typesetter.as_ref().filter(|_| line.start < self.text.len())
        else {
            return line.start..line.start;
        };
        // SAFETY: a typesetter, and a place in its text.
        let count =
            |start| unsafe { CTTypesetterSuggestClusterBreak(typesetter.as_ptr(), start, width) };
        line.start..line.end.min(line.start + self.taken(line.start, count))
    }

    /// How many units a break after `start` takes, by what the typesetter counts: at least one
    /// character, so that whoever asks for the next line gets on, and no more than there are.
    fn taken(&self, start: usize, count: impl FnOnce(isize) -> isize) -> usize {
        let left = self.text.get(start..).unwrap_or_default();
        let counted = isize::try_from(start).map_or(0, count);
        let character = match left {
            [0xd800..=0xdbff, 0xdc00..=0xdfff, ..] => 2,
            _ => 1,
        };
        usize::try_from(counted).unwrap_or(0).max(character).min(left.len())
    }

    /// The line of this part of the text, or `None` when Core Text cannot make it.
    pub(crate) fn line(&self, part: &Range<usize>) -> Option<Line> {
        let (Some(typesetter), false) = (&self.typesetter, self.text.get(part.clone())?.is_empty())
        else {
            return Some(Line(None));
        };
        let location = isize::try_from(part.start).ok()?;
        let length = isize::try_from(part.len()).ok()?;
        // SAFETY: a typesetter, and a part of its text that has something in it: for a length of 0
        // it would take all the rest.
        let line =
            unsafe { CTTypesetterCreateLine(typesetter.as_ptr(), CfRange { location, length }) };
        Owned::new(line).map(|line| Line(Some(line)))
    }
}

/// A line of text, its letters in the order they are read, or `None` for one with nothing in it.
pub(crate) struct Line(Option<Owned>);

impl Line {
    /// How wide it is in points, without the white space at its end.
    pub(crate) fn width(&self) -> f64 {
        let Some(line) = self.as_ptr() else { return 0.0 };
        // SAFETY: a line; a null pointer asks for nothing.
        let all = unsafe {
            CTLineGetTypographicBounds(line, ptr::null_mut(), ptr::null_mut(), ptr::null_mut())
        };
        // SAFETY: a line.
        all - unsafe { CTLineGetTrailingWhitespaceWidth(line) }
    }

    pub(super) fn as_ptr(&self) -> Option<Ref> {
        self.0.as_ref().map(Owned::as_ptr)
    }
}
