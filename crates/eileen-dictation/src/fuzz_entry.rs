//! The entry point of the `dictation_cleanup` fuzz target (BUILD.md section 4.7): transcripts
//! into the cleaner. It returns `Err` naming the invariant an input broke, and its seed corpus
//! replays as a test (`tests/it/fuzz_corpus.rs`).

use eileen_contracts::desktop::FieldCategory;
use eileen_contracts::ports::DictationCleaner;

use crate::Cleaner;

/// One raw transcript, read as UTF-8 with invalid bytes replaced. The cleaner only deletes text
/// and raises a letter's case, so its text is the transcript with parts left out, ignoring ASCII
/// case, and a counted correction always removed something; a transcript with no cue word in it
/// comes back as said; cleaning the cleaner's own output changes nothing; and code and terminal
/// fields get no correction and their text as said.
pub fn dictation_cleanup(data: &[u8]) -> Result<(), &'static str> {
    let raw = String::from_utf8_lossy(data);
    let cleaned = Cleaner.clean(&raw, FieldCategory::Plain, &[]);
    let text = cleaned.text.get();
    if !left_out_of(text, &raw) {
        return Err("the cleaned text has something the transcript does not");
    }
    if cleaned.corrections > 0 && text.len() == raw.len() {
        return Err("a correction was counted but nothing was removed");
    }
    if !has_cue_word(&raw) && (text.as_str() != raw || cleaned.corrections != 0) {
        return Err("a transcript with no cue word changed");
    }
    if Cleaner.clean(text, FieldCategory::Plain, &[]).text.get() != text {
        return Err("cleaning the cleaned text changed it");
    }
    for category in [FieldCategory::Code, FieldCategory::Terminal] {
        let literal = Cleaner.clean(&raw, category, &[]);
        if literal.corrections != 0 || literal.text.get().as_str() != raw {
            return Err("a code or terminal field's text changed");
        }
    }
    Ok(())
}

/// Whether `raw` holds, in any ASCII case and even inside another word, a word that every cue
/// of its kind needs ("mean" for "I mean", "that" for "make that" and "scratch that").
fn has_cue_word(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    ["no", "wait", "mean", "rather", "that", "sorry", "actually", "correction"]
        .iter()
        .any(|word| lower.contains(word))
}

/// Whether `text` is `raw` with parts left out, comparing letters without ASCII case.
fn left_out_of(text: &str, raw: &str) -> bool {
    let mut rest = raw.chars();
    text.chars().all(|wanted| rest.any(|c| c.eq_ignore_ascii_case(&wanted)))
}
