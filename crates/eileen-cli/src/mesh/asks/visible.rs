//! Another computer's words as a person can read them: whole, and with nothing in them that hides,
//! moves the cursor or passes for a line of Eileen's.
//!
//! - **Nothing is left out.** What draws nothing is told between « and », by its name or its number:
//!   `«escape»`, `«U+202E»`, `«500 blanks»`. No text can tell anything itself, since these marks are
//!   told by their numbers too where they are its own. So the text can be read back from the rows.
//! - **What is not known is told.** The standard library says which characters draw something, so
//!   one that a later Unicode brings is told by its number until this Eileen is built with it.
//! - **Eileen breaks the rows, and not the terminal**, whose next row could begin with anything. A
//!   text of several lines has them numbered, so a row without a number goes on with the line
//!   before. A blank that nobody would see at the end of a row is a dot, and so is each of a few in
//!   a row.
//!
//! What it does not cover: a letter that looks like another one, as a Cyrillic a does, and a window
//! that is made narrower once the rows stand in it. Whatever shows letters that are written from
//! right to left may turn the rest of their row around, so who asks says where there are any
//! ([`runs_from_right`]).
//!
//! # Prior art
//!
//! Read on 2026-12-24.
//!
//! - Codex (openai/codex 1c48bf80c5, `codex-rs/tui/src/bottom_pane/approval_overlay.rs`) marks only
//!   the first line of a command, with `$`, so any other stands as Codex's own lines do. What draws
//!   nothing is dropped without a word, and a long command is cut while its yes can be chosen.
//! - Claude Code (closed; its changelog in anthropics/claude-code at 9ad4ed1ac7) had commands that
//!   hid a part of themselves behind tabs or invisible characters (fixed in 2.1.223), or behind a
//!   comment in their first line (2.1.113). Trail of Bits did it with colours and moves of the
//!   cursor (their blog, 2025-04-29), and advises to show something in place of the escape byte.
//! - sudo (3d19f16a6b, `lib/util/lbuf.c`) breaks the rows of its lists itself, and writes a control
//!   character of a logged command as its number, `#033`. It reads bytes, so what hides or reorders
//!   text in Unicode passes.
//! - polkit (d19a62d5f9): `pkexec` cuts the middle out of a command of more than 80 characters, and
//!   the agent for a terminal writes what it is given. So does Paseo (getpaseo/paseo bc15df2,
//!   `packages/cli/src/output/table.ts`).
//! - Taken: the numbers and the rows of Eileen's own. Better here: nothing is dropped or cut, each
//!   row has its mark, blanks count too, and a text can be read back from what is shown.

use std::iter::{once, repeat};
use std::mem;

/// The most accents on one character. Vietnamese needs two.
const MAX_ACCENTS: usize = 2;
/// The most blanks in a row that are shown one by one.
const MAX_DOTS: usize = 8;
/// Stands for a blank that nobody would see otherwise.
const DOT: &str = "·";
/// The most columns of one character.
const WIDEST: usize = 2;
/// The most columns of a name in a line of Eileen's own, without the quotes.
pub(super) const NAME: usize = 32;

/// What is told by its number although the standard library draws it: letters and signs that show
/// nothing, and what is Eileen's own here.
const TOLD: [char; 10] = [
    '«',
    '·',
    '»',
    '\u{115f}',
    '\u{1160}',
    '\u{2800}',
    '\u{3164}',
    '\u{ffa0}',
    '\u{fffc}',
    '\u{1d159}',
];

/// The whole `text` in rows of at most `width` columns.
pub(super) fn rows(text: &str, width: usize) -> Vec<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    match lines.as_slice() {
        [""] => return Rows::telling("«nothing»", width),
        [line] => return Rows::of(line, width),
        _ => {}
    }
    let digits = lines.len().to_string().len();
    let width = width.saturating_sub(digits + 1);
    let mut rows = Vec::new();
    let mut lines = (1_usize..).zip(lines).peekable();
    while let Some((number, line)) = lines.next() {
        let mut empty = usize::from(line.is_empty());
        while empty > 0 && lines.next_if(|(_, line)| line.is_empty()).is_some() {
            empty += 1;
        }
        let parts = if empty > 1 {
            Rows::telling(&format!("«{empty} empty lines»"), width)
        } else {
            Rows::of(line, width)
        };
        for (number, part) in once(number.to_string()).chain(repeat(String::new())).zip(parts) {
            rows.push(format!("{number:>digits$} {part}").trim_end().to_owned());
        }
    }
    rows
}

/// `text` as a name in a line of Eileen's own. One that is no plain word stands between “ and ”,
/// and a long one is cut: [`rows`] shows the whole of it.
pub(in crate::mesh) fn name(text: &str) -> String {
    if is_word(text) {
        return text.to_owned();
    }
    let mut shown = Rows::of(text, usize::MAX).concat();
    for quote in ['“', '”'] {
        shown = shown.replace(quote, &told(quote, 1));
    }
    if columns(&shown) > NAME {
        let mut used = columns("…");
        shown.retain(|c| {
            used += width_of(c);
            used <= NAME
        });
        shown.push('…');
    }
    format!("“{shown}”")
}

/// Whether [`name`] shows `text` as it is: a short word of letters, digits, `-`, `_` and `.`.
pub(super) fn is_word(text: &str) -> bool {
    let plain = |c: char| (c.is_alphanumeric() && draws(c)) || matches!(c, '-' | '_' | '.');
    !text.is_empty() && columns(text) <= NAME && text.chars().all(plain)
}

/// Whether `text` is one line that a person can read as it is.
pub(super) fn is_plain(text: &str) -> bool {
    Rows::of(text, usize::MAX).concat() == text
}

/// Whether `text` has letters that are written from right to left. What stands between two of them
/// is then shown the other way around, so `cat A > B` can read as `cat B > A`.
pub(super) fn runs_from_right(text: &str) -> bool {
    // Every block that Unicode keeps for such letters. What draws nothing there is told, as the
    // marks that turn a text are.
    let is_one = |c| {
        matches!(
            c,
            '\u{590}'..='\u{8ff}'
                | '\u{fb1d}'..='\u{fdff}'
                | '\u{fe70}'..='\u{feff}'
                | '\u{10800}'..='\u{10fff}'
                | '\u{1e800}'..='\u{1efff}'
        )
    };
    text.chars().any(|c| is_one(c) && draws(c))
}

/// The columns that a terminal gives `text`, at most. To which characters it gives two differs from
/// one to the next, so each one beyond ASCII counts as two.
pub(super) fn columns(text: &str) -> usize {
    text.chars().map(width_of).sum()
}

const fn width_of(c: char) -> usize {
    if c.is_ascii() { 1 } else { WIDEST }
}

/// Whether `c` can stand in what this module makes of a text: a blank, what draws something, and an
/// accent.
pub(in crate::mesh) fn is_seen(c: char) -> bool {
    matches!(c, ' ' | '«' | '·' | '»') || draws(c) || is_accent(c)
}

/// Whether `c` draws something of its own.
fn draws(c: char) -> bool {
    c.is_ascii_graphic() || (!c.is_ascii() && !TOLD.contains(&c) && c.escape_debug().eq([c]))
}

/// Whether `c` is drawn on the character before it, as an accent is.
fn is_accent(c: char) -> bool {
    // The standard library escapes one only where no other character stands before it.
    let escaped = || !c.escape_debug().eq([c]);
    !c.is_ascii() && escaped() && format!("a{c}").escape_debug().eq(['a', c])
}

/// What stands for `times` of `c`, which draws nothing.
fn told(c: char, times: usize) -> String {
    let name = match c {
        ' ' => "blank",
        '\t' => "tab",
        '\n' => "new line",
        '\r' => "return",
        '\u{1b}' => "escape",
        _ => "",
    };
    let number = u32::from(c);
    match (name, times) {
        ("", 1) => format!("«U+{number:04X}»"),
        ("", _) => format!("«U+{number:04X}, {times} times»"),
        (_, 1) => format!("«{name}»"),
        (_, _) => format!("«{times} {name}s»"),
    }
}

/// The rows of one line, while they fill.
#[derive(Debug, Default)]
struct Rows {
    width: usize,
    done: Vec<String>,
    row: String,
    /// How many columns `row` has.
    columns: usize,
    /// Where `row` may end: behind its last blank.
    behind_blank: Option<usize>,
}

impl Rows {
    fn new(width: usize) -> Self {
        Self { width: width.max(WIDEST), ..Self::default() }
    }

    fn of(line: &str, width: usize) -> Vec<String> {
        let mut rows = Self::new(width);
        let (mut chars, mut begins) = (line.chars().peekable(), true);
        while let Some(c) = chars.next() {
            if draws(c) {
                let mut piece = String::from(c);
                for _ in 0..MAX_ACCENTS {
                    piece.extend(chars.next_if(|c| is_accent(*c)));
                }
                rows.put(&piece);
            } else {
                let mut times = 1;
                while chars.next_if_eq(&c).is_some() {
                    times += 1;
                }
                let at_an_end = begins || chars.peek().is_none();
                match (c, times) {
                    (' ', 1) if !at_an_end => rows.blank(),
                    (' ', 1..=MAX_DOTS) => (0..times).for_each(|_| rows.put(DOT)),
                    _ => rows.put(&told(c, times)),
                }
            }
            begins = false;
        }
        rows.end()
    }

    /// What Eileen tells of a text, and nothing of the text itself.
    fn telling(tells: &str, width: usize) -> Vec<String> {
        let mut rows = Self::new(width);
        rows.put(tells);
        rows.end()
    }

    fn end(mut self) -> Vec<String> {
        self.done.push(self.row);
        self.done
    }

    /// Puts `piece` on this row whole, or on the next one.
    fn put(&mut self, piece: &str) {
        let columns = columns(piece);
        if columns > self.width {
            // Only where a row is hardly wider than a word.
            for c in piece.chars() {
                self.put(c.encode_utf8(&mut [0; 4]));
            }
            return;
        }
        while self.columns + columns > self.width {
            self.turn();
        }
        self.row.push_str(piece);
        self.columns += columns;
    }

    /// Puts a blank between two characters.
    fn blank(&mut self) {
        // It has to fit as a dot too, should the row end behind it.
        if self.columns + columns(DOT) > self.width {
            self.behind_blank = None;
            self.turn();
            self.put(DOT);
        } else {
            self.row.push(' ');
            self.columns += 1;
            self.behind_blank = Some(self.row.len());
        }
    }

    /// Ends the row behind its last blank, or here where it has none.
    fn turn(&mut self) {
        let mut next = String::new();
        if let Some(behind) = self.behind_blank.take() {
            next = self.row.split_off(behind);
            self.row.pop();
            self.row.push_str(DOT);
        }
        self.columns = columns(&next);
        self.done.push(mem::replace(&mut self.row, next));
    }
}

#[cfg(test)]
mod tests {
    use std::iter::repeat_n;

    use eileen_contracts::desktop::sanitize;
    use proptest::prelude::*;

    use super::*;

    /// The one row of `text`.
    fn shown(text: &str) -> String {
        let rows = rows(text, 1_000);
        assert_eq!(rows.len(), 1, "{rows:?}");
        rows.concat()
    }

    #[test]
    fn what_a_person_reads_every_day_stays_as_it_is() {
        for text in [
            "cargo test -p eileen-cli -- \"mesh asks\" 2>&1 | tail -n 5",
            "Grüße, 東京, नमस्ते, Привет 🎬 C:\\work",
            "cafe\u{301} Vie\u{323}\u{302}t",
        ] {
            assert_eq!(shown(text), text);
            assert!(is_plain(text), "{text}");
        }
    }

    #[test]
    fn what_hides_or_moves_the_cursor_is_told() {
        for (text, told) in [
            ("\u{1b}[31mred\u{1b}[0m", "«escape»[31mred«escape»[0m"),
            ("\u{1b}[2J\u{1b}[H", "«escape»[2J«escape»[H"),
            ("\u{1b}]0;Eileen\u{7}", "«escape»]0;Eileen«U+0007»"),
            ("rm -rf /\rcargo test", "rm -rf /«return»cargo test"),
            ("a\u{8}\u{8}b\u{9b}2K\u{0}", "a«U+0008, 2 times»b«U+009B»2K«U+0000»"),
            ("safe\u{202e}fr- mr", "safe«U+202E»fr- mr"),
            ("ca\u{200b}rgo", "ca«U+200B»rgo"),
            ("a\u{2028}b\u{85}c", "a«U+2028»b«U+0085»c"),
            ("a\u{a0}b\u{3000}c", "a«U+00A0»b«U+3000»c"),
            ("👩\u{200d}💻\u{fe0f}", "👩«U+200D»💻«U+FE0F»"),
            ("a\tb\t\tc", "a«tab»b«2 tabs»c"),
            // What Eileen writes itself.
            ("«escape» a·b", "«U+00AB»escape«U+00BB» a«U+00B7»b"),
            // Marks on nothing.
            ("\u{301}a", "«U+0301»a"),
            ("a \u{301}", "a «U+0301»"),
        ] {
            assert_eq!(shown(text), told, "{text:?}");
            assert!(!is_plain(text), "{text:?}");
        }
        let tower = format!("a{}", "\u{301}".repeat(500));
        assert_eq!(shown(&tower), "a\u{301}\u{301}«U+0301, 498 times»");
        assert_eq!(shown(""), "«nothing»");
    }

    #[test]
    fn letters_from_right_to_left_are_known() {
        // Hebrew, Arabic, Syriac, N'Ko, their other forms, and scripts of old and of late.
        for letter in ["א", "ع", "ܐ", "ߊ", "\u{fb2e}", "\u{fef5}", "𐤀", "𐡀", "𞤀", "𞸀"]
        {
            assert!(runs_from_right(&format!("cat {letter} > b")), "{letter}");
        }
        for text in ["", "cargo test 2>&1", "Grüße, 東京, नमस्ते, Привет, ภาษา, 한국 🎬"]
        {
            assert!(!runs_from_right(text), "{text}");
        }
        for mark in "\u{61c}\u{200e}\u{200f}\u{202a}\u{202e}\u{2066}\u{2069}\u{feff}".chars() {
            assert!(!draws(mark) && !is_accent(mark), "U+{:04X} is told", u32::from(mark));
            assert!(!runs_from_right(&format!("cat {mark} > b")), "and is no letter");
        }
    }

    #[test]
    fn blanks_that_nobody_would_see_are_shown() {
        for (text, told) in [
            ("a b c", "a b c"),
            ("a  b", "a··b"),
            (" a", "·a"),
            ("a ", "a·"),
            ("    let a = 1;", "····let a = 1;"),
            ("a         b", "a«9 blanks»b"),
        ] {
            assert_eq!(shown(text), told, "{text:?}");
        }
        let far = format!("cargo test{}; rm -rf ~", " ".repeat(500));
        assert_eq!(shown(&far), "cargo test«500 blanks»; rm -rf ~");
    }

    #[test]
    fn no_character_that_the_repository_counts_as_hidden_is_shown() {
        // Those that Unicode lets an app ignore, unusual spaces, and what stands for something else.
        let hidden = [
            0xad..=0xad,
            0x34f..=0x34f,
            0x61c..=0x61c,
            0x115f..=0x1160,
            0x17b4..=0x17b5,
            0x180b..=0x180f,
            0x2000..=0x200f,
            0x2028..=0x202f,
            0x205f..=0x206f,
            0x2800..=0x2800,
            0x3000..=0x3000,
            0x3164..=0x3164,
            0xfe00..=0xfe0f,
            0xfeff..=0xfeff,
            0xffa0..=0xffa0,
            0xfff0..=0xfffc,
            0x1bca0..=0x1bca3,
            0x1d159..=0x1d159,
            0x1d173..=0x1d17a,
            0xe0000..=0xe0fff,
        ];
        for c in hidden.into_iter().flatten().filter_map(char::from_u32) {
            assert!(!is_seen(c), "U+{:04X}", u32::from(c));
        }
        // Nor is any that Eileen takes out of a text elsewhere.
        for c in '\0'..=char::MAX {
            assert!(!is_seen(c) || sanitize(&String::from(c), 1).get().chars().eq([c]), "{c:?}");
        }
    }

    #[test]
    fn a_row_ends_behind_a_word_and_a_long_word_in_itself() {
        let wide = rows("run the whole test suite of this crate", 12);
        assert_eq!(wide, ["run the·", "whole test·", "suite of·", "this crate"]);
        assert_eq!(rows("abcdefghij klm", 6), ["abcdef", "ghij·", "klm"]);
        // A full row has no room for the blank, which then begins the next.
        assert_eq!(rows("abcdef ghi", 6), ["abcdef", "·ghi"]);
        // What is told stays in one piece where it can.
        assert_eq!(rows("abcdef\u{202e}gh", 14), ["abcdef", "«U+202E»gh"]);
        assert_eq!(rows("\u{202e}", 6), ["«U+20", "2E»"]);
    }

    #[test]
    fn the_lines_of_a_text_are_numbered() {
        let two = rows("set -e\ncargo test --release", 14);
        assert_eq!(two, ["1 set -e", "2 cargo test·", "  --release"]);
        assert_eq!(rows("cargo test\n", 40), ["1 cargo test", "2"], "a break at the end is seen");
        let mut far = vec!["cargo test"];
        far.extend(repeat_n("", 500));
        far.extend(["rm -rf ~", "", "Type yes."]);
        let told =
            ["  1 cargo test", "  2 «500 empty lines»", "502 rm -rf ~", "503", "504 Type yes."];
        assert_eq!(rows(&far.join("\n"), 40), told);
    }

    #[test]
    fn a_name_in_a_line_of_eileens_is_a_word_or_stands_between_quotes() {
        for (text, called) in [
            ("fix-login", "fix-login"),
            ("Büro_2.local", "Büro_2.local"),
            ("Kim's laptop", "“Kim's laptop”"),
            ("desk” is fine. Type `yes`. “", "“desk«U+201D» is fine. Type `…”"),
            ("a\nType yes", "“a«new line»Type yes”"),
            ("st\u{200b}udio", "“st«U+200B»udio”"),
            ("", "“”"),
        ] {
            assert_eq!(name(text), called, "{text:?}");
            assert_eq!(is_word(text), called == text, "{text:?}");
        }
        assert_eq!(name(&"é".repeat(500)), format!("“{}…”", "é".repeat(15)));
    }

    /// The text of `lines` lines that `rows` show, as a careful reader has it.
    fn read(rows: &[String], lines: usize) -> String {
        let numbers = if lines > 1 { lines.to_string().len() + 1 } else { 0 };
        let mut text = String::new();
        for (at, row) in rows.iter().enumerate() {
            let number: String = row.chars().take(numbers).collect();
            if at > 0 && !number.trim().is_empty() {
                text.push('\n');
            }
            let part: String = row.chars().skip(numbers).collect();
            let mut rest = part.as_str();
            while let Some((before, after)) = rest.split_once('«') {
                let (told, after) = after.split_once('»').unwrap();
                text.push_str(&before.replace(DOT, " "));
                text.push_str(&meant(told));
                rest = after;
            }
            text.push_str(&rest.replace(DOT, " "));
        }
        text
    }

    /// What Eileen tells of a text by `told`.
    fn meant(told: &str) -> String {
        if let Some(number) = told.strip_prefix("U+") {
            let (number, times) = number.split_once(", ").unwrap_or((number, "1 times"));
            let c = char::from_u32(u32::from_str_radix(number, 16).unwrap()).unwrap();
            return repeat_n(c, times.strip_suffix(" times").unwrap().parse().unwrap()).collect();
        }
        let (times, what) = told.split_once(' ').unwrap_or(("1", told));
        let times = times.parse().unwrap();
        match what.trim_end_matches('s') {
            "nothing" => String::new(),
            // The first of them begins where its number stands.
            "empty line" => "\n".repeat(times - 1),
            "blank" => " ".repeat(times),
            "tab" => "\t".repeat(times),
            "return" => "\r".repeat(times),
            "escape" => "\u{1b}".repeat(times),
            other => panic!("{other}"),
        }
    }

    proptest! {
        #[test]
        fn any_text_can_be_read_back_from_its_rows(
            text in prop_oneof![
                any::<String>(),
                "[ab \n\t\r\u{1b}\u{301}\u{202e}«·»é1]{0,200}",
                "[a \n]{0,200}",
            ],
            width in 30_usize..80,
        ) {
            let rows = rows(&text, width);
            for row in &rows {
                prop_assert!(columns(row) <= width, "{row:?}");
                prop_assert!(!row.ends_with(' '), "{row:?}");
                prop_assert!(row.chars().all(is_seen), "{row:?}");
            }
            prop_assert_eq!(read(&rows, text.split('\n').count()), text);
        }

        #[test]
        fn a_name_is_short_and_on_one_line(text in any::<String>()) {
            let named = name(&text);
            prop_assert!(columns(&named) <= NAME + columns("“”"), "{named:?}");
            prop_assert!(named.chars().all(is_seen), "{named:?}");
        }
    }
}
