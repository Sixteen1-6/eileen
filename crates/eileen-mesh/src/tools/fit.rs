//! How much of an answer's room a text takes, and texts cut to their room.
//!
//! Room is counted in halves of a token, as [`ResultBudget::count`] counts them: one for an ASCII
//! character of the answer's JSON, two for any other. Halves add up, so an answer whose parts fit
//! together fits its tool's budget, whatever the texts in it hold.
//!
//! [`ResultBudget::count`]: eileen_contracts::tools::ResultBudget::count

use serde::Serialize;

/// The room in a budget of `tokens`.
pub(super) fn halves(tokens: u16) -> usize {
    usize::from(tokens) * 2
}

/// The room a value takes as JSON.
pub(super) fn written(value: &impl Serialize) -> usize {
    // What cannot be written takes none: the answer that holds it cannot be written either.
    let json = serde_json::to_string(value).unwrap_or_default();
    json.chars().map(|letter| if letter.is_ascii() { 1 } else { 2 }).sum()
}

/// The room a text takes between the quotes of a JSON string.
pub(super) fn room(text: &str) -> usize {
    text.chars().map(room_of).sum()
}

const fn room_of(letter: char) -> usize {
    match letter {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' | '\u{80}'.. => 2,
        // Written as `\u001b`.
        '\0'..='\u{1f}' => 6,
        ' '..='\u{7f}' => 1,
    }
}

/// `text` if it takes at most `most`. Otherwise its start and its end, which between them say what
/// a report is about and what it came to, with how much is left out where that was. Where saying
/// that would take more room than it leaves the text, it is cut as a [`name`] is.
pub(super) fn text(text: &str, most: usize) -> String {
    let mark = |left_out| format!(" [... {left_out} characters left out ...] ");
    if room(&mark(text.len())) * 2 > most { name(text, most) } else { cut(text, most, mark) }
}

/// The same for a name, a path or a command, which only show that something is left out.
pub(super) fn name(text: &str, most: usize) -> String {
    cut(text, most, |_| "…".to_owned())
}

fn cut(text: &str, most: usize, mark: impl Fn(usize) -> String) -> String {
    if room(text) <= most {
        return text.to_owned();
    }
    let all = text.chars().count();
    // No mark is longer than the one that says everything is left out.
    let Some(rest) = most.checked_sub(room(&mark(all))) else { return String::new() };
    let start = within(text.chars(), rest.div_ceil(2));
    let end = within(text.chars().rev(), rest.saturating_sub(start.room));
    let head = text.get(..start.bytes).unwrap_or_default();
    let tail = text.get(text.len().saturating_sub(end.bytes)..).unwrap_or_default();
    let left_out = all.saturating_sub(start.letters + end.letters);
    format!("{head}{}{tail}", mark(left_out))
}

/// So much of a text.
#[derive(Default, Clone, Copy)]
struct Part {
    bytes: usize,
    letters: usize,
    room: usize,
}

/// As many of the next `letters` as take at most `most`.
fn within(letters: impl Iterator<Item = char>, most: usize) -> Part {
    let mut part = Part::default();
    for letter in letters {
        let room = part.room + room_of(letter);
        if room > most {
            break;
        }
        part = Part { bytes: part.bytes + letter.len_utf8(), letters: part.letters + 1, room };
    }
    part
}

/// Shares `most` out among those that want `wants`: who wants little gets it all, and the others
/// get the same each.
pub(super) fn shares(wants: &[usize], most: usize) -> Vec<usize> {
    let mut order: Vec<_> = wants.iter().copied().enumerate().collect();
    order.sort_by_key(|(_, want)| *want);
    let (mut left, mut among) = (most, wants.len());
    for (_, want) in &mut order {
        *want = (*want).min(left.checked_div(among).unwrap_or(left));
        left -= *want;
        among -= 1;
    }
    order.sort_by_key(|(at, _)| *at);
    order.into_iter().map(|(_, share)| share).collect()
}

/// `text` in quotes and on one line, with nothing in it that a terminal would act on. One that takes
/// more than `most` is cut as a [`name`] is, and before it is quoted: a cut through what is quoted
/// already can take half of an escape, and leave a quote that ends the words early.
pub(super) fn quoted(text: &str, most: usize) -> String {
    let quote = |text: &str| format!("{text:?}");
    let whole = quote(text);
    if room(&whole) <= most {
        return whole;
    }
    let quotes = room(&quote(""));
    let takes = |letter: char| room(&quote(letter.encode_utf8(&mut [0; 4]))).saturating_sub(quotes);
    let cut = ends(text.chars(), '…', most.saturating_sub(quotes), takes);
    quote(&String::from_iter(cut))
}

/// `names` with commas between them. When they take more than `most`, the first and the last of
/// them, each of them whole.
pub(super) fn several(names: &[String], most: usize) -> String {
    const COMMA: &str = ", ";
    let all = names.join(COMMA);
    if room(&all) <= most {
        return all;
    }
    let takes = |name: &str| room(name) + room(COMMA);
    ends(names.iter().map(String::as_str), "…", most, takes).join(COMMA)
}

/// The first and the last of more `parts` than `most` has room for, with `mark` where the others
/// were. Each `takes` so much.
fn ends<T: Copy>(
    parts: impl DoubleEndedIterator<Item = T> + Clone,
    mark: T,
    most: usize,
    takes: impl Fn(T) -> usize,
) -> Vec<T> {
    let most = most.saturating_sub(takes(mark));
    let start = fitting(parts.clone(), most.div_ceil(2), &takes);
    let took: usize = start.iter().map(|part| takes(*part)).sum();
    let end = fitting(parts.rev(), most.saturating_sub(took), &takes);
    start.into_iter().chain([mark]).chain(end.into_iter().rev()).collect()
}

/// As many of the next `parts` as take at most `most`.
fn fitting<T: Copy>(
    parts: impl Iterator<Item = T>,
    mut most: usize,
    takes: impl Fn(T) -> usize,
) -> Vec<T> {
    let fits = parts.map_while(|part| {
        most = most.checked_sub(takes(part))?;
        Some(part)
    });
    fits.collect()
}
