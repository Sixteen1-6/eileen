//! "Scratch that" (BUILD.md section 2.8 and E12; the dictation research, section 6.1 step 2):
//! said as a clause of its own, the phrase drops the sentence before it. "Add milk to the list.
//! Scratch that. Add oat milk." becomes "Add oat milk.", and so does "Add milk, scratch that, add
//! oat milk.". Text the user meant to keep costs more than a phrase left in, so the phrase counts
//! only when:
//!
//! - Its two words stand bare on one line, with a sentence end, a comma, a semicolon, a colon or
//!   a line break before them, and a sentence end other than "?", a comma, a semicolon, a colon
//!   or the end of the text after them ("Don't scratch that.", "Scratch that itch.", "Scratch
//!   that? Really?" stay).
//! - After a comma, semicolon or colon, the next word does not carry the sentence on ("and",
//!   "then", "please", "too" and the like in `GOES_ON`).
//! - The sentence it drops does not start with "if", "when" or another word of `CONDITIONS`
//!   ("If the date is wrong, scratch that." is an instruction), holds no opening quote or bracket
//!   (reported speech), and its start is clear: walking back crosses no dot after an
//!   abbreviation ("St.", `words::ABBREVIATIONS`) or a dotted short form ("U.S.", "a.m.") before
//!   a capital, which may or may not end a sentence.
//!
//! It removes the sentence of the word just before it, from that sentence's start through the
//! phrase. When only lead-ins such as "oh", "no", "actually" or "sorry" with at most a comma
//! after them stand between the sentence start and the phrase, the sentence before them goes too
//! ("Let's meet Monday. No, scratch that, Tuesday." becomes "Tuesday."). A sentence starts at a
//! line break, or after "?", "!" or a dot before a capital; a dot before a small letter ("etc.
//! for") ends none. Between what stays before and after, the gap with more line breaks is kept;
//! at the end of the text only the spaces after the phrase stay, and with nothing left before, no
//! gap. In the comma, semicolon and colon forms, when the dropped sentence began with a capital,
//! the next word's first letter is raised if it is a small ASCII letter and the word has no
//! capital of its own ("iPhone" stays). Said again, the phrase drops the sentence before that
//! one.
//!
//! "Delete that" and "strike that" are not phrases here, though the research lists them: people
//! dictate both as instructions to someone else ("See the old file? Delete that.", "The second
//! bullet is wrong. Strike that."). A phrase with nothing but lead-ins before it in the text
//! means an earlier insertion, which only the core can take back (the escape grammar of section
//! 2.8), so it stays as said.

use crate::words::{ABBREVIATIONS, Word, words};

/// What may come right after the phrase. Not "?": a recognizer writes the command as a
/// statement, so "Scratch that?" is a question.
const AFTER: [char; 5] = ['.', '!', ',', ';', ':'];

/// What may end the word before the phrase, besides the end of a sentence.
const PAUSES: [char; 3] = [',', ';', ':'];

/// Words after "scratch that," that carry the sentence on.
const GOES_ON: [&str; 10] =
    ["and", "then", "so", "but", "or", "please", "too", "if", "though", "because"];

/// First words of a sentence that make the phrase part of an instruction.
const CONDITIONS: [&str; 7] = ["if", "when", "whenever", "once", "unless", "after", "before"];

/// Words that may lead into the phrase without being what it drops.
const LEAD_INS: [&str; 12] =
    ["oh", "no", "wait", "sorry", "actually", "okay", "ok", "well", "um", "uh", "hmm", "so"];

/// Opening quotes and brackets, which mark reported speech or an aside.
const OPENERS: [char; 6] = ['"', '\u{201c}', '\u{2018}', '(', '[', '{'];

/// Whether a word ends a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Yes,
    No,
    /// A dot after an abbreviation or a dotted short form, before a capital.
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
        let paused = that.trail.starts_with(PAUSES);
        let alone = scratch.core.eq_ignore_ascii_case("scratch")
            && that.core.eq_ignore_ascii_case("that")
            && scratch.lead.is_empty()
            && scratch.trail.is_empty()
            && that.lead.is_empty()
            && !that.after_break
            && (scratch.after_break
                || words.get(i - 1)?.trail.ends_with(PAUSES)
                || ends_sentence(&words, i - 1) != End::No)
            && (that.trail.starts_with(AFTER) || (that.trail.is_empty() && next.is_none()))
            && !(paused && next.is_some_and(|word| is_one_of(word, &GOES_ON)));
        if !alone {
            return None;
        }
        let mut start = sentence_start(&words, i - 1)?;
        if words
            .get(start..i)?
            .iter()
            .all(|word| is_one_of(word, &LEAD_INS) && matches!(word.trail, "" | ","))
        {
            start = sentence_start(&words, start.checked_sub(1)?)?;
        }
        let dropped = words.get(start..i)?;
        let first = dropped.first()?;
        if is_one_of(first, &CONDITIONS) || dropped.iter().any(|word| word.lead.contains(OPENERS)) {
            return None;
        }
        let before = text.get(..first.start)?;
        let kept_before = before.trim_end();
        let gap_before = before.get(kept_before.len()..)?;
        let mut out = String::with_capacity(text.len());
        let Some(next) = next else {
            if !kept_before.is_empty() {
                out.push_str(kept_before);
                out.push_str(text.get(that.end()..)?);
            }
            return Some(out);
        };
        let gap_after = text.get(that.end()..next.start)?;
        if !kept_before.is_empty() {
            out.push_str(kept_before);
            let breaks = |gap: &str| gap.matches('\n').count();
            out.push_str(if breaks(gap_after) > breaks(gap_before) {
                gap_after
            } else {
                gap_before
            });
        }
        let kept = text.get(next.start..)?;
        let mut chars = kept.chars();
        let own_capital = next.core.chars().skip(1).any(char::is_uppercase);
        match chars.next() {
            Some(c)
                if paused
                    && first.core.starts_with(char::is_uppercase)
                    && c.is_ascii_lowercase()
                    && !own_capital =>
            {
                out.push(c.to_ascii_uppercase());
                out.push_str(chars.as_str());
            }
            _ => out.push_str(kept),
        }
        Some(out)
    })
}

/// Whether `word` is one of `list`, in any ASCII case.
fn is_one_of(word: &Word<'_>, list: &[&str]) -> bool {
    list.iter().any(|item| word.core.eq_ignore_ascii_case(item))
}

/// Whether word `k` ends a sentence: "?" or "!" after it does; a dot after it (or the one "a.m."
/// keeps) does before a capital, unless it is an abbreviation's or a dotted short form's, which
/// is unclear; a dot before a small letter does not.
fn ends_sentence(words: &[Word<'_>], k: usize) -> End {
    let Some(word) = words.get(k) else { return End::No };
    // A word with no letters or digits keeps all its punctuation before its empty core.
    let tail = if word.core.is_empty() { word.lead } else { word.trail };
    if tail.contains(['?', '!']) {
        return End::Yes;
    }
    let capital_next =
        words.get(k + 1).is_none_or(|next| !next.core.starts_with(char::is_lowercase));
    if !(tail.contains('.') || word.core.ends_with('.')) || !capital_next {
        return End::No;
    }
    let short = word.core.trim_end_matches('.').to_lowercase();
    if word.core.contains('.') || ABBREVIATIONS.contains(&format!("{short}.").as_str()) {
        End::Unclear
    } else {
        End::Yes
    }
}

/// The first word of the sentence that holds word `i`: the word after the last one before it
/// that ends a sentence, or the last word at or before it that starts a line. `None` when the
/// way back crosses an unclear end.
fn sentence_start(words: &[Word<'_>], i: usize) -> Option<usize> {
    let mut k = i;
    while k > 0 {
        if words.get(k).is_some_and(|word| word.after_break) {
            break;
        }
        match ends_sentence(words, k - 1) {
            End::Yes => break,
            End::Unclear => return None,
            End::No => k -= 1,
        }
    }
    Some(k)
}

#[cfg(test)]
mod tests;
