//! "Scratch that" (BUILD.md section 2.8 and E12; the dictation research, section 6.1 step 2):
//! said as a sentence of its own, the phrase drops the sentence before it. "Add milk to the
//! list. Scratch that. Add oat milk." becomes "Add oat milk.". Text the user meant to keep costs
//! more than a phrase left in, which takes one edit, so the phrase counts only when:
//!
//! - Its two words stand bare on one line and make a sentence of their own: a sentence end, an
//!   unclear dot (below) or a line break before them, or only lead-ins such as "oh", "no" or
//!   "actually" (each with at most a comma) after one, and after them a "." or "!" that ends the
//!   sentence, or the end of the text. "Don't scratch that.", "Scratch that itch.", "Scratch
//!   that? Really?" and "Scratch that! she yelled." stay, and so does the form inside a sentence
//!   ("We need eggs, flour, scratch that, sugar."), which might mean the sentence or only its
//!   last words.
//! - The sentence before it has a clear start: the way back crosses no dot that may or may not
//!   end a sentence, which is one after an abbreviation such as "Dr.", "St." or "Blvd."
//!   (`ABBREVIATIONS`), after a single letter ("John F. Kennedy", a list's "b."), after a bare
//!   number (a list's "2."), after a dotted short form such as "U.S." or "a.m.", or before a
//!   digit. It holds no quote or bracket and none opened before it is still open (reported
//!   speech), it does not open with a greeting ("Hi Sam, I'll send it Monday."), and it is not
//!   itself a bare "scratch that".
//!
//! It removes the sentence before the phrase through the phrase. A sentence starts at a line
//! break or after a sentence end: "?", "!" or a clear dot before anything but a small letter;
//! "etc. for" and "Where to? he asked" end none. Between what stays before and after, the gap
//! after the phrase is kept unless the one before has more line breaks; at the end of the text
//! only the spaces after the phrase stay, and with nothing left before, no gap. Said again, the
//! phrase drops the sentence before that one. Each phrase splits the text into words again, so
//! the cost grows with the text's length times the number of phrases (about 0.3 s for a crafted
//! 4 KiB text in a debug build).
//!
//! "Delete that" and "strike that" are not phrases here, though the research lists them: people
//! dictate both as instructions to someone else ("See the old file? Delete that.", "The second
//! bullet is wrong. Strike that."). A phrase with no sentence before it in the text means an
//! earlier insertion, which only the core can take back (the escape grammar of section 2.8), so
//! it stays as said.

use crate::words::{Word, words};

/// Words that may lead into the phrase within its sentence.
const LEAD_INS: [&str; 11] =
    ["oh", "no", "wait", "sorry", "actually", "okay", "ok", "well", "um", "uh", "hmm"];

/// Abbreviations whose dot may or may not end a sentence.
const ABBREVIATIONS: [&str; 32] = [
    "e.g.", "i.e.", "mr.", "mrs.", "ms.", "dr.", "prof.", "st.", "vs.", "cf.", "jr.", "sr.", "lt.",
    "mt.", "gen.", "col.", "capt.", "sgt.", "rev.", "inc.", "co.", "ltd.", "ave.", "fig.", "vol.",
    "sen.", "rep.", "gov.", "rd.", "blvd.", "ste.", "corp.",
];

/// Greetings that open a letter's first sentence, which the phrase must not take with it.
const GREETINGS: [&str; 4] = ["hi", "hello", "hey", "dear"];

/// Quotes and brackets, which mark reported speech or an aside.
const QUOTES: [char; 14] = [
    '"', '\'', '\u{201c}', '\u{201d}', '\u{2018}', '\u{2019}', '(', ')', '[', ']', '{', '}',
    '\u{ab}', '\u{bb}',
];

/// Whether a word ends a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Yes,
    No,
    /// A dot that may or may not end one.
    Unclear,
}

/// Applies every "scratch that" in `text`, first to last.
pub(crate) fn scratches(text: &str) -> String {
    let mut text = text.to_owned();
    // Each one removes at least its own phrase, so this ends.
    while let Some(next) = first_scratch(&text) {
        text = next;
    }
    text
}

/// The text with its first "scratch that" applied, if it has one.
fn first_scratch(text: &str) -> Option<String> {
    let words = words(text);
    (1..words.len()).find_map(|i| {
        let (scratch, that) = (words.get(i)?, words.get(i + 1)?);
        let next = words.get(i + 2);
        let bare = scratch.core.eq_ignore_ascii_case("scratch")
            && that.core.eq_ignore_ascii_case("that")
            && scratch.lead.is_empty()
            && scratch.trail.is_empty()
            && that.lead.is_empty()
            && !that.after_break
            && (that.trail.starts_with(['.', '!']) || (that.trail.is_empty() && next.is_none()))
            && (next.is_none() || ends_sentence(&words, i + 1) != End::No);
        if !bare {
            return None;
        }
        // The phrase's own sentence: lead-ins at most before it. A dot that may end a sentence
        // ends one here, since the phrase starts the next.
        let own = sentence_start(&words, i, true)?;
        let lead_ins = words.get(own..i)?;
        if !lead_ins.iter().all(|word| is_lead_in(word)) {
            return None;
        }
        let start = sentence_start(&words, own.checked_sub(1)?, false)?;
        let dropped = words.get(start..own)?;
        let first = dropped.first()?;
        let quoted = |word: &Word<'_>| word.lead.contains(QUOTES) || word.trail.contains(QUOTES);
        let before = text.get(..first.start)?;
        if dropped.iter().all(|word| is_lead_in(word) || is_phrase_word(word))
            || dropped.iter().chain(lead_ins).chain([scratch, that]).any(quoted)
            || open_quote(words.get(..start)?)
            || GREETINGS.iter().any(|g| first.core.eq_ignore_ascii_case(g))
        {
            return None;
        }
        let kept_before = before.trim_end();
        let gap_before = before.get(kept_before.len()..)?;
        let mut out = String::with_capacity(text.len());
        match next {
            None if !kept_before.is_empty() => {
                out.push_str(kept_before);
                out.push_str(text.get(that.end()..)?);
            }
            None => {}
            Some(next) => {
                if !kept_before.is_empty() {
                    let gap_after = text.get(that.end()..next.start)?;
                    let breaks = |gap: &str| gap.matches('\n').count();
                    out.push_str(kept_before);
                    out.push_str(if breaks(gap_after) >= breaks(gap_before) {
                        gap_after
                    } else {
                        gap_before
                    });
                }
                out.push_str(text.get(next.start..)?);
            }
        }
        Some(out)
    })
}

/// Whether `word` is a lead-in with at most a comma after it.
fn is_lead_in(word: &Word<'_>) -> bool {
    matches!(word.trail, "" | ",") && LEAD_INS.iter().any(|l| word.core.eq_ignore_ascii_case(l))
}

/// Whether `word` is "scratch" or "that".
const fn is_phrase_word(word: &Word<'_>) -> bool {
    word.core.eq_ignore_ascii_case("scratch") || word.core.eq_ignore_ascii_case("that")
}

/// Whether a quote or bracket opened before is still open: more opened at the start of a word
/// than closed at the end of one.
fn open_quote(before: &[Word<'_>]) -> bool {
    let opened: usize = before.iter().map(|word| word.lead.matches(QUOTES).count()).sum();
    let closed: usize = before.iter().map(|word| word.trail.matches(QUOTES).count()).sum();
    opened > closed
}

/// Whether word `k` ends a sentence.
fn ends_sentence(words: &[Word<'_>], k: usize) -> End {
    let Some(word) = words.get(k) else { return End::No };
    // A word with no letters or digits keeps all its punctuation before its empty core.
    let tail = if word.core.is_empty() { word.lead } else { word.trail };
    let next = words.get(k + 1);
    let small_next = next.is_some_and(|next| next.core.starts_with(char::is_lowercase));
    if tail.contains(['?', '!']) {
        return if small_next { End::No } else { End::Yes };
    }
    if !(tail.contains('.') || (word.trail.is_empty() && word.core.ends_with('.'))) || small_next {
        return End::No;
    }
    let short = word.core.trim_end_matches('.').to_lowercase();
    let digit_next = next.is_some_and(|next| next.core.starts_with(|c: char| c.is_ascii_digit()));
    let number = !word.core.is_empty() && word.core.chars().all(|c| c.is_ascii_digit());
    let initial = word.core.chars().count() == 1 && word.core.starts_with(char::is_alphabetic);
    if word.core.contains('.')
        || number
        || initial
        || digit_next
        || ABBREVIATIONS.contains(&format!("{short}.").as_str())
    {
        End::Unclear
    } else {
        End::Yes
    }
}

/// The first word of the sentence that holds word `i`: the word after the last one before it
/// that ends a sentence, or the last word at or before it that starts a line. An unclear end
/// counts as one when `unclear_ends`, and otherwise makes the start unknown (`None`).
fn sentence_start(words: &[Word<'_>], i: usize, unclear_ends: bool) -> Option<usize> {
    let mut k = i;
    while k > 0 {
        if words.get(k).is_some_and(|word| word.after_break) {
            break;
        }
        match ends_sentence(words, k - 1) {
            End::Yes => break,
            End::Unclear if unclear_ends => break,
            End::Unclear => return None,
            End::No => k -= 1,
        }
    }
    Some(k)
}

#[cfg(test)]
mod tests;
