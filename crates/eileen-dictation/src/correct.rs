//! Typed-slot self-corrections (BUILD.md section 2.8, cleanup tier 0; the dictation research,
//! section 6.1 step 5): "at 3, no, 4 pm" becomes "at 4 pm".
//!
//! A correction is a value, a cue and a second value of the same kind, inside one sentence:
//! numbers and times (digits with an optional currency sign, number words, "noon" and
//! "midnight", with "am", "pm" or "o'clock" after them), weekdays, or months. The cues are "no",
//! "no wait", "wait", "sorry", "actually", "I mean", "or rather", "make that" and "correction".
//! Each rule below keeps an ordinary sentence as said, since a missed correction costs the user
//! one edit and a wrong one changes what they meant:
//!
//! - The first value ends with a comma, and a cue of one word has a comma after it too ("2 no, 3
//!   yes", "Out of 30, no one." stay).
//! - The second value ends its clause: punctuation or the end of the text follows it ("Can't
//!   make Friday, sorry, Saturday works." stays), and not "no." or "yes." ("Monday, no, Tuesday,
//!   no.").
//! - The two values differ ("When I say 10, I mean 10." stays), and the first has no more words
//!   than the second, so "My number is 555 1234, no, 1235." and "at 3 pm, no, 4." stay.
//! - No "yes" anywhere in the sentence ("1, yes, 2, no, 3."), no "not", "never" or "n't" before
//!   the first value in its clause, where the "no" agrees ("It's not 3, no, 4."), and no "a" or
//!   "an" just before it, which might not fit the second ("an 8, no, 9").
//! - A number run never goes on past "am", "pm" or "o'clock" ("at 9 a.m. Two, no, three." keeps
//!   the time) nor across a line break.
//!
//! The second value wins as said: the first value with its leading punctuation, and the cue, are
//! dropped, except an opening bracket or quote. When the dropped value began a sentence, a line
//! or a quote, and not with a small letter, the second value's first letter is raised ("3, no,
//! four." becomes "Four."); a dot after a common abbreviation ("e.g.", "Mr.") does not end a
//! sentence. Anything else is left as it was, a noun phrase above all ("the red room, no, the
//! blue room"), which only the scribe may judge. Corrections apply until none is left, so "3, no,
//! 4, no, 5." becomes "5."

/// What a word can be inside a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Piece {
    /// Digits or a number word, which can start a number or a time.
    Number,
    /// "am", "pm" or "o'clock", which only follows a number.
    Suffix,
    Weekday,
    Month,
}

/// The kind both values of a correction share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Number,
    Weekday,
    Month,
}

/// One word of the text: the byte it starts at, whether a line break comes before it, its
/// punctuation before, its core, and its punctuation after.
#[derive(Debug, Clone, Copy)]
struct Word<'a> {
    start: usize,
    after_break: bool,
    lead: &'a str,
    core: &'a str,
    trail: &'a str,
}

/// The cues, by their lower-case words; the longer ones first, so "no wait" is taken whole.
const CUES: [&[&str]; 9] = [
    &["no", "wait"],
    &["i", "mean"],
    &["or", "rather"],
    &["make", "that"],
    &["no"],
    &["wait"],
    &["sorry"],
    &["actually"],
    &["correction"],
];

/// What may follow a second value: the punctuation that ends a clause or closes an aside.
const CLAUSE_END: [char; 10] = ['.', ',', ';', ':', '?', '!', ')', ']', '"', '\u{201d}'];

/// Opening brackets and quotes, kept when the value after them is dropped.
const OPENERS: [char; 7] = ['(', '[', '{', '"', '\u{201c}', '\u{2018}', '\u{ab}'];

/// Quotes that open a sentence of their own.
const QUOTES: [char; 3] = ['"', '\u{201c}', '\u{2018}'];

/// Closing quotes and brackets, which may follow the punctuation that ends a sentence.
const CLOSERS: [char; 5] = ['"', '\u{201d}', '\u{2019}', ')', ']'];

/// Abbreviations whose dot does not end a sentence.
const ABBREVIATIONS: [&str; 10] =
    ["e.g.", "i.e.", "mr.", "mrs.", "ms.", "dr.", "prof.", "st.", "vs.", "cf."];

/// Currency signs, kept with the digits they come before ("$5", "€20").
const CURRENCY: [char; 5] = ['$', '\u{20ac}', '\u{a3}', '\u{a5}', '\u{20b9}'];

const NUMBER_WORDS: [&str; 32] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
    "thirty",
    "forty",
    "fifty",
    "sixty",
    "seventy",
    "eighty",
    "ninety",
    "hundred",
    "thousand",
    "million",
    "billion",
];

const TIME_WORDS: [&str; 2] = ["noon", "midnight"];

const SUFFIXES: [&str; 6] = ["am", "pm", "a.m.", "p.m.", "o'clock", "o\u{2019}clock"];

const WEEKDAYS: [&str; 7] =
    ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Months that are ordinary words too, taken as months only when capitalised.
const COMMON_MONTHS: [&str; 2] = ["may", "march"];

/// Applies every correction in `text`, and returns the text and how many it applied. Each
/// correction splits the text into words again, so the cost grows with the text's length times
/// the number of corrections (about 0.15 s for a 4 KiB text of nothing but corrections, in a
/// debug build).
pub(crate) fn corrections(text: &str) -> (String, u16) {
    let mut text = text.to_owned();
    let mut applied: u16 = 0;
    // Each correction removes at least a cue, so this ends.
    while let Some(next) = first_correction(&text) {
        text = next;
        applied = applied.saturating_add(1);
    }
    (text, applied)
}

/// The text with its first correction applied, if it has one.
fn first_correction(text: &str) -> Option<String> {
    let words = words(text);
    (0..words.len()).find_map(|last| {
        // The cue and the second value first: they are cheap to check, and the value before
        // them is a walk back.
        let second = cue_after(&words, last)?;
        let (slot, second_last) = value_at(&words, second)?;
        let first = value_before(&words, last).filter(|&(_, kind)| kind == slot)?.0;
        let (said, meant) = (words.get(first..=last)?, words.get(second..=second_last)?);
        let same = said.len() == meant.len()
            && said.iter().zip(meant).all(|(a, b)| a.core.to_lowercase() == b.core.to_lowercase());
        let before = first.checked_sub(1).and_then(|j| words.get(j));
        if same
            || said.len() > meant.len()
            || before.is_some_and(is_article)
            || negated(&words, first)
            || sentence(&words, first, second_last)
                .iter()
                .any(|w| w.core.eq_ignore_ascii_case("yes"))
        {
            return None;
        }
        let word = words.get(first)?;
        let openers = word.lead.len() - word.lead.trim_start_matches(OPENERS).len();
        let removed_from = word.start + openers;
        let kept_from = words.get(second)?.start;
        let mut out = String::with_capacity(text.len());
        out.push_str(text.get(..removed_from)?);
        let kept = text.get(kept_from..)?;
        let mut chars = kept.chars();
        match chars.next() {
            Some(c) if begins_sentence(text, word) && c.is_ascii_lowercase() => {
                out.push(c.to_ascii_uppercase());
                out.push_str(chars.as_str());
            }
            _ => out.push_str(kept),
        }
        Some(out)
    })
}

/// The words of the sentence that holds words `first` to `last`.
fn sentence<'w, 'a>(words: &'w [Word<'a>], first: usize, last: usize) -> &'w [Word<'a>] {
    let ends = |word: &Word<'_>| word.trail.contains(['.', '?', '!']);
    let start =
        words.get(..first).and_then(|head| head.iter().rposition(ends)).map_or(0, |i| i + 1);
    let end = words
        .get(last..)
        .and_then(|tail| tail.iter().position(ends))
        .map_or(words.len(), |i| last + i + 1);
    words.get(start..end).unwrap_or_default()
}

/// Whether "not", "never" or a word ending in "n't" comes before word `first` in its clause.
fn negated(words: &[Word<'_>], first: usize) -> bool {
    let head = words.get(..first).unwrap_or_default();
    let clause = head.iter().rposition(|word| word.trail.contains(CLAUSE_END)).map_or(0, |i| i + 1);
    head.get(clause..).unwrap_or_default().iter().any(|word| {
        let lower = word.core.to_lowercase();
        lower == "not"
            || lower == "never"
            || lower.ends_with("n't")
            || lower.ends_with("n\u{2019}t")
    })
}

/// Whether `word` is "a" or "an" with nothing after it.
fn is_article(word: &Word<'_>) -> bool {
    word.trail.is_empty() && ["a", "an"].iter().any(|a| word.core.eq_ignore_ascii_case(a))
}

/// Whether `word`, the first value, begins a sentence, a line or a quote, and not with a small
/// letter.
fn begins_sentence(text: &str, word: &Word<'_>) -> bool {
    let before = text.get(..word.start).unwrap_or_default();
    let said = before.trim_end();
    let gap = before.get(said.len()..).unwrap_or_default();
    let last_word = said.rsplit(char::is_whitespace).next().unwrap_or_default().to_lowercase();
    let ended = said.trim_end_matches(CLOSERS).ends_with(['.', '?', '!'])
        && !ABBREVIATIONS.contains(&last_word.as_str());
    let starts = said.is_empty() || ended || gap.contains('\n') || word.lead.contains(QUOTES);
    starts && !word.core.starts_with(char::is_lowercase)
}

/// The words of `text`, split at whitespace.
fn words(text: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut offset = 0;
    while let Some(skip) = rest.find(|c: char| !c.is_whitespace()) {
        let after = rest.get(skip..).unwrap_or_default();
        let len = after.find(char::is_whitespace).unwrap_or(after.len());
        let token = after.get(..len).unwrap_or_default();
        let after_break = rest.get(..skip).is_some_and(|gap| gap.contains('\n'));
        out.push(split(offset + skip, after_break, token));
        offset += skip + len;
        rest = after.get(len..).unwrap_or_default();
    }
    out
}

/// A token's punctuation before, core and punctuation after. The core runs from the first to
/// the last letter, digit, currency sign or `%`, and keeps the closing dot of "a.m." and "p.m.".
fn split(start: usize, after_break: bool, token: &str) -> Word<'_> {
    let inner = |c: char| c.is_alphanumeric() || CURRENCY.contains(&c) || c == '%';
    let core_from = token.find(inner).unwrap_or(token.len());
    let core_to = token.rfind(inner).map_or(core_from, |i| {
        i + token.get(i..).and_then(|s| s.chars().next()).map_or(0, char::len_utf8)
    });
    let mut core_to = core_to.max(core_from);
    let core = token.get(core_from..core_to).unwrap_or_default();
    if ["a.m", "p.m"].iter().any(|abbr| core.eq_ignore_ascii_case(abbr))
        && token.get(core_to..).is_some_and(|rest| rest.starts_with('.'))
    {
        core_to += 1;
    }
    Word {
        start,
        after_break,
        lead: token.get(..core_from).unwrap_or_default(),
        core: token.get(core_from..core_to).unwrap_or_default(),
        trail: token.get(core_to..).unwrap_or_default(),
    }
}

/// What `core` can be inside a value.
fn piece(core: &str) -> Option<Piece> {
    let lower = core.to_lowercase();
    if is_digits(core) || is_number_words(&lower) || TIME_WORDS.contains(&lower.as_str()) {
        Some(Piece::Number)
    } else if SUFFIXES.contains(&lower.as_str()) {
        Some(Piece::Suffix)
    } else if WEEKDAYS.contains(&lower.as_str()) {
        Some(Piece::Weekday)
    } else if MONTHS.contains(&lower.as_str())
        && (!COMMON_MONTHS.contains(&lower.as_str()) || core.starts_with(char::is_uppercase))
    {
        Some(Piece::Month)
    } else {
        None
    }
}

/// Digits as dictation writes them: "3", "3:30", "4.5", "1,000", "$5", "5%", "12th", "4pm".
fn is_digits(core: &str) -> bool {
    let unsigned = core.strip_prefix(CURRENCY).unwrap_or(core);
    let body = unsigned.strip_suffix('%').unwrap_or(unsigned);
    let letters = body.chars().rev().take_while(char::is_ascii_alphabetic).count();
    let number = body.get(..body.len().saturating_sub(letters)).unwrap_or_default();
    letters <= 2
        && number.starts_with(|c: char| c.is_ascii_digit())
        && number.ends_with(|c: char| c.is_ascii_digit())
        && number.chars().all(|c| c.is_ascii_digit() || ".,:/".contains(c))
}

/// One number word, or two joined by a hyphen ("twenty-five").
fn is_number_words(lower: &str) -> bool {
    let mut parts = lower.split('-');
    let first = parts.next().is_some_and(|part| NUMBER_WORDS.contains(&part));
    let rest: Vec<&str> = parts.collect();
    first && rest.len() <= 1 && rest.iter().all(|part| NUMBER_WORDS.contains(part))
}

/// The value that ends at word `last`, as its first word and its kind. Its last word may have a
/// comma after it and nothing else; its other words have nothing after them.
fn value_before(words: &[Word<'_>], last: usize) -> Option<(usize, Slot)> {
    let end = words.get(last)?;
    if !matches!(end.trail, "" | ",") {
        return None;
    }
    match piece(end.core)? {
        Piece::Weekday => Some((last, Slot::Weekday)),
        Piece::Month => Some((last, Slot::Month)),
        Piece::Number | Piece::Suffix => {
            let mut first = last;
            while end_of_run(words, first) {
                first -= 1;
            }
            // A run starts with a number, never with "am" or "pm".
            (first..=last)
                .find(|&i| words.get(i).and_then(|word| piece(word.core)) == Some(Piece::Number))
                .map(|first| (first, Slot::Number))
        }
    }
}

/// Whether word `i` goes on the number run of the word before it: nothing but spaces between
/// them, no line break, and a number then a number or a suffix, or a suffix then a suffix. A
/// number never follows a suffix, so "9 a.m. Two" is two values.
fn end_of_run(words: &[Word<'_>], i: usize) -> bool {
    let Some(before) = i.checked_sub(1).and_then(|j| words.get(j)) else { return false };
    let Some(word) = words.get(i) else { return false };
    !word.after_break
        && word.lead.is_empty()
        && before.trail.is_empty()
        && matches!(
            (piece(before.core), piece(word.core)),
            (Some(Piece::Number), Some(Piece::Number | Piece::Suffix))
                | (Some(Piece::Suffix), Some(Piece::Suffix))
        )
}

/// The word after a cue that follows word `last`. Word `last` ends with a comma; each word of
/// the cue has nothing before it and at most a comma after it, and a cue of one word ends with
/// one.
fn cue_after(words: &[Word<'_>], last: usize) -> Option<usize> {
    if words.get(last)?.trail != "," {
        return None;
    }
    let from = last + 1;
    CUES.iter().find_map(|cue| {
        let matched = cue.iter().enumerate().all(|(k, expected)| {
            words.get(from + k).is_some_and(|word| {
                word.lead.is_empty()
                    && matches!(word.trail, "" | ",")
                    && word.core.eq_ignore_ascii_case(expected)
            })
        });
        let end = from + cue.len();
        let comma =
            end.checked_sub(1).and_then(|i| words.get(i)).is_some_and(|word| word.trail == ",");
        (matched && (comma || cue.len() > 1)).then_some(end)
    })
}

/// The kind and the last word of the value that starts at word `i`, with nothing before it, if
/// it ends its clause: the text ends after it, or punctuation does, and then no "no" or "yes"
/// that ends a sentence of its own.
fn value_at(words: &[Word<'_>], i: usize) -> Option<(Slot, usize)> {
    let word = words.get(i).filter(|word| word.lead.is_empty())?;
    let slot = match piece(word.core)? {
        Piece::Number => Slot::Number,
        Piece::Weekday => Slot::Weekday,
        Piece::Month => Slot::Month,
        Piece::Suffix => return None,
    };
    let mut last = i;
    while end_of_run(words, last + 1) {
        last += 1;
    }
    let end = words.get(last)?;
    let ends = if end.trail.is_empty() {
        last + 1 == words.len()
    } else {
        end.trail.starts_with(CLAUSE_END)
    };
    let answer = words.get(last + 1).is_some_and(|next| {
        ["no", "yes"].iter().any(|a| next.core.eq_ignore_ascii_case(a))
            && next.trail.contains(['.', '?', '!'])
    });
    (ends && !answer).then_some((slot, last))
}

#[cfg(test)]
mod tests;
