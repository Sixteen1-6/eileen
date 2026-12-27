//! Text from outside made safe to print, on one line that is cut or on rows that are wrapped. The
//! rules and their reasons are in the parent module's doc.

/// The most columns a line takes, escapes counted as they are shown and every character
/// outside ASCII as two, as many as a wide one takes; the rest is cut and marked `...`, or goes on
/// in the next row.
pub const MAX_COLUMNS: usize = 80;

/// The most rows one wrapped text takes: more than the HUD's 4 KiB line fills, but a panel of
/// many short lines can need more. The rest is cut and marked `...`.
pub const MAX_ROWS: usize = 500;

/// The columns of the label a line starts with, and of [`GUTTER`].
const LABEL: usize = 7;

/// What a wrapped text's later rows start with in the label's place. The view alone writes it, so
/// text can fill a row but never start one as a line of the view does.
const GUTTER: &str = "     | ";

/// The columns a row leaves for text.
const ROOM: usize = MAX_COLUMNS - LABEL;

/// What marks cut text.
const CUT: &str = "...";

/// `text` made safe to print on one line: control characters and the characters that reorder
/// or break a line as escapes. It stops once it is wider than a line, which [`fit`] then cuts.
pub(super) fn plain(text: &str) -> String {
    escaped(text, MAX_COLUMNS)
}

/// [`plain`], stopping once it is wider than `limit` columns.
fn escaped(text: &str, limit: usize) -> String {
    let mut out = String::with_capacity(text.len().min(limit));
    let mut shown = 0_usize;
    for c in text.chars() {
        if shown > limit {
            break;
        }
        let start = out.len();
        let width = if c.is_control() {
            out.extend(c.escape_default());
            out.len() - start
        } else if reorders(c) {
            out.extend(c.escape_unicode());
            out.len() - start
        } else {
            out.push(c);
            columns(c)
        };
        // An escape is ASCII, so the bytes it added are the columns it takes.
        shown = shown.saturating_add(width);
    }
    out
}

/// `text`, already safe, after `label`: one line, cut to [`MAX_COLUMNS`] columns and marked when it
/// was cut.
pub(super) fn fit(label: &str, text: &str) -> String {
    let line = format!("{label:<LABEL$}{text}");
    if width(&line) <= MAX_COLUMNS {
        return line;
    }
    let room = MAX_COLUMNS.saturating_sub(CUT.len());
    let mut out = String::with_capacity(line.len().min(MAX_COLUMNS));
    let mut used = 0_usize;
    for c in line.chars() {
        used = used.saturating_add(columns(c));
        if used > room {
            break;
        }
        out.push(c);
    }
    out.push_str(CUT);
    out
}

/// `text` whole, after `label`, on as many rows as it needs: broken at its own line ends and at
/// spaces, or inside a word wider than a row, with everything else escaped as [`plain`] does.
/// Empty rows are left out. Every row but the first starts with [`GUTTER`].
pub(super) fn wrap(label: &str, text: &str) -> Vec<String> {
    let mut rows = Vec::new();
    for line in text.lines() {
        if rows.len() > MAX_ROWS {
            break;
        }
        wrap_line(&escaped(line, MAX_ROWS.saturating_mul(ROOM)), &mut rows);
    }
    if rows.len() > MAX_ROWS {
        rows.truncate(MAX_ROWS.saturating_sub(1));
        rows.push(CUT.to_owned());
    }
    let labels = std::iter::once(label).chain(std::iter::repeat(GUTTER));
    labels.zip(rows).map(|(label, row)| format!("{label:<LABEL$}{row}")).collect()
}

/// The rows of one safe line, at most [`ROOM`] columns each.
fn wrap_line(line: &str, rows: &mut Vec<String>) {
    let mut row = String::new();
    let mut used = 0_usize;
    let mut end = |row: &mut String| {
        let done = std::mem::take(row);
        if !done.trim().is_empty() {
            rows.push(done.trim_end().to_owned());
        }
    };
    for word in line.split_inclusive(' ') {
        if used > 0 && used.saturating_add(width(word.trim_end())) > ROOM {
            end(&mut row);
            used = 0;
        }
        for c in word.chars() {
            if used.saturating_add(columns(c)) > ROOM {
                end(&mut row);
                used = 0;
                if c == ' ' {
                    continue;
                }
            }
            row.push(c);
            used = used.saturating_add(columns(c));
        }
    }
    end(&mut row);
}

fn width(text: &str) -> usize {
    text.chars().map(columns).sum()
}

/// The columns `c` is counted as: one for ASCII, and for any other character two, as many as a
/// wide one takes, so a line never takes more columns than it is counted as.
const fn columns(c: char) -> usize {
    if c.is_ascii() { 1 } else { 2 }
}

/// Whether `c` is no control character and still changes where text lands: the bidirectional
/// marks, embeddings, overrides and isolates and the deprecated shaping controls, which can
/// show a line in another order than it was written, and the line and paragraph separators.
pub(super) const fn reorders(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{206F}'
    )
}
