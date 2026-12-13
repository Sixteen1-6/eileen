//! Eileen's tier-0 dictation cleanup (BUILD.md section 2.8), always on and pure: vocabulary
//! replacement, scratch-that, fillers per language, stutters, typed-slot self-corrections ("at
//! 3, no, 4 pm") and spoken punctuation. The core calls it through the `DictationCleaner` port.
//! WP4 builds it in steps: "scratch that" (`scratch`) and the typed-slot self-corrections
//! (`correct`) are real, in that order, and the other steps still leave the text as it was.
//!
//! # Owns
//!
//! - [`Cleaner`], the implementation of `eileen_contracts::ports::DictationCleaner`.
//! - Eileen's own positives and negatives for each step, and later the 79 conformance cases of
//!   `SpeakoFlow` (MIT, attributed), which are not in the repository yet.
//! - The `dictation_cleanup` fuzz target's entry (`fuzz_entry`).
//!
//! # Does not own
//!
//! - Recognition (`eileen-speech`), the dictation key and flow (`eileen-core`), the vocabulary
//!   store (`eileen-learn`), or inserting the text (`eileen-desktop`).
//!
//! # Invariants
//!
//! - Pure: no IO, no clock, no native library (check 24).
//! - Text that is neither a correction nor a "scratch that" is left as it was ("I actually
//!   enjoyed the movie", "Don't scratch that."; WP4 acceptance 8 tests Eileen's negatives).
//! - A correction needs a value, a cue and a second value of the same kind in one sentence; a
//!   "scratch that" must be a sentence of its own and drops only the sentence before it. Both
//!   only delete, apart from a correction raising the letter that now begins a sentence, and
//!   only corrections are counted (`Cleaned::corrections`); code and terminal fields get neither
//!   (`correct::tests`, `scratch::tests`, `tests`).
//!
//! # Boundaries
//!
//! - Called by `eileen-core` through the port, and by `eileen-sim`.
//! - May depend on `eileen-contracts` and `eileen-stdx`.
//! - Must not depend on `eileen-core` (it calls the port), `eileen-speech`, `eileen-trace` (the
//!   crate logs nothing) or rmcp, nor know vendor CLI flags (section 3.1); nor on a native
//!   library or anything that can hang (check 24), or a `-win` or `-linux` crate (check 15).
//! - Wire types: none of its own; `Cleaned` is a contract type.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-dictation`.
//! - Layers: table tests of Eileen's cases, and the `dictation_cleanup` fuzz target with its
//!   seed corpus replayed as a test; the `SpeakoFlow` cases and property tests are still to come.
//! - A bug here starts as a sentence the cleaner changed that the user meant as said.
//!
//! # Traps
//!
//! - The text is the user's words: it stays `Personal` and is never logged as plain text.
//!
//! # Logs and tracing
//!
//! - None: the crate is pure.
//!
//! # Do not change without a decision record
//!
//! - The port's signature (`eileen-contracts::ports`, section 3.3.15).

#![forbid(unsafe_code)]

mod correct;
#[doc(hidden)]
pub mod fuzz_entry;
mod scratch;
mod words;

use eileen_contracts::desktop::FieldCategory;
use eileen_contracts::ids::Personal;
use eileen_contracts::learn::VocabularyEntry;
use eileen_contracts::ports::{Cleaned, DictationCleaner};

/// The tier-0 cleaner.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cleaner;

impl DictationCleaner for Cleaner {
    fn clean(
        &self,
        raw: &str,
        category: FieldCategory,
        _vocabulary: &[VocabularyEntry],
    ) -> Cleaned {
        // Code and terminal fields get literal text (BUILD.md E12, the dictation research's
        // section 6.3).
        if matches!(category, FieldCategory::Code | FieldCategory::Terminal) {
            return Cleaned {
                text: Personal::new(raw.to_owned()),
                fillers_removed: 0,
                corrections: 0,
            };
        }
        // The research's order: "scratch that" before the self-corrections, again until neither
        // changes anything, since a correction can make a "scratch that" clear. Each round that
        // changes the text shortens it, so this ends.
        let mut text = raw.to_owned();
        let mut corrections: u16 = 0;
        loop {
            let (next, applied) = correct::corrections(&scratch::scratches(&text));
            corrections = corrections.saturating_add(applied);
            if next == text {
                break;
            }
            text = next;
        }
        Cleaned { text: Personal::new(text), fillers_removed: 0, corrections }
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::desktop::FieldCategory;
    use eileen_contracts::ports::DictationCleaner;

    use super::Cleaner;

    #[test]
    fn a_self_correction_is_applied_and_counted() {
        let cleaned = Cleaner.clean("send it at 3, no, 4 pm", FieldCategory::Chat, &[]);
        assert_eq!(cleaned.text.get(), "send it at 4 pm");
        assert_eq!((cleaned.fillers_removed, cleaned.corrections), (0, 1));
    }

    #[test]
    fn scratch_that_comes_before_the_self_corrections() {
        let raw = "Add milk at 3, no, 4. Scratch that. Add oat milk at 5, sorry, 6.";
        let cleaned = Cleaner.clean(raw, FieldCategory::Document, &[]);
        assert_eq!(cleaned.text.get(), "Add oat milk at 6.");
        assert_eq!(cleaned.corrections, 1);
    }

    #[test]
    fn the_steps_repeat_until_neither_changes_the_text() {
        // The digit after "milk." hides the sentence start until the correction removes it.
        let cleaned =
            Cleaner.clean("Add milk. 3, no, four. Scratch that.", FieldCategory::Chat, &[]);
        assert_eq!(cleaned.text.get(), "Add milk.");
        assert_eq!(cleaned.corrections, 1);
        let again = Cleaner.clean("Add milk.", FieldCategory::Chat, &[]);
        assert_eq!((again.text.get().as_str(), again.corrections), ("Add milk.", 0));
    }

    #[test]
    fn code_and_terminal_fields_get_the_text_as_said() {
        for category in [FieldCategory::Code, FieldCategory::Terminal] {
            let raw = "rm out. Scratch that. sleep 3, no, 4";
            let cleaned = Cleaner.clean(raw, category, &[]);
            assert_eq!(cleaned.text.get(), raw, "{category:?}");
            assert_eq!(cleaned.corrections, 0);
        }
    }

    #[test]
    fn the_steps_still_to_come_leave_the_text_as_it_was() {
        // Fillers are a later step, so "um" stays and nothing is counted as a filler.
        let cleaned = Cleaner.clean("um, send it", FieldCategory::Chat, &[]);
        assert_eq!(cleaned.text.get(), "um, send it");
        assert_eq!((cleaned.fillers_removed, cleaned.corrections), (0, 0));
    }
}
