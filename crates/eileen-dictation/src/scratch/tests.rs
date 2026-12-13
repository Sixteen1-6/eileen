//! The "scratch that" cases. The first is the dictation research's (section 6.1); the rest pin
//! each rule of the module doc.

use super::scratches;

/// Each case's text and what it becomes.
const POSITIVES: &[(&str, &str)] = &[
    ("Add milk to the list. Scratch that. Add oat milk.", "Add oat milk."),
    ("Add milk, scratch that, add oat milk.", "Add oat milk."),
    ("add milk, scratch that, add oat milk", "add oat milk"),
    ("Thanks. See you Monday. Scratch that. See you Tuesday.", "Thanks. See you Tuesday."),
    ("Thanks! See you Monday? Scratch that! See you Tuesday.", "Thanks! See you Tuesday."),
    ("Add milk. Scratch that. Then add eggs.", "Then add eggs."),
    ("Add milk; scratch that: add oat milk.", "Add oat milk."),
    ("Shopping: scratch that; add oat milk.", "Add oat milk."),
    ("Meet at 9 a.m. Scratch that. Meet at 10 a.m.", "Meet at 10 a.m."),
    ("Meet at 9 a.m. Scratch that.", ""),
    ("SCRATCH that one. Add milk. SCRATCH THAT. Add oat milk.", "SCRATCH that one. Add oat milk."),
    // A dot after an abbreviation, or after a short form before a small letter, ends no sentence.
    ("Let's meet at 10 a.m. on Friday. Scratch that. Let's meet Monday.", "Let's meet Monday."),
    ("I moved to the U.S. last year. Scratch that.", ""),
    ("Bring snacks, drinks, etc. for the party. Scratch that. Bring cake.", "Bring cake."),
    (
        "Great news \u{1f389}. Add milk. Scratch that. Add oat milk.",
        "Great news \u{1f389}. Add oat milk.",
    ),
    // Lead-ins before the phrase take the sentence before them with it.
    ("Add milk. Oh, scratch that. Add oat milk.", "Add oat milk."),
    ("Let's meet Monday. No, scratch that, Tuesday.", "Tuesday."),
    ("Add milk. Actually, sorry, scratch that. Add oat milk.", "Add oat milk."),
    // A lead-in that is a sentence of its own is what the phrase drops.
    (
        "Hi Sam,\nThanks for asking. No. Scratch that. I can come.",
        "Hi Sam,\nThanks for asking. I can come.",
    ),
    ("Sounds good. Okay. Scratch that. I can't make it.", "Sounds good. I can't make it."),
    // Only the pause forms raise a letter, only a small ASCII one, and not in a word with a
    // capital of its own.
    ("Order the Pixel, scratch that, iPhone 16.", "iPhone 16."),
    ("Use yarn. Scratch that. npm works.", "npm works."),
    ("Add milk, scratch that, \u{e9}lan vital.", "\u{e9}lan vital."),
    // The gap with more line breaks stays.
    (
        "Hi Sam,\n\nThe report is done. It goes out Monday. Scratch that.\n\nThanks,\nAmy",
        "Hi Sam,\n\nThe report is done.\n\nThanks,\nAmy",
    ),
    ("Bread. Milk. Scratch that.\nEggs.", "Bread.\nEggs."),
    ("Hi Sam,\nAdd milk. Scratch that.\n\nThanks", "Hi Sam,\n\nThanks"),
    ("Add milk. Scratch that.\nAdd oat milk.", "Add oat milk."),
    ("Hi Sam,\n\nAdd milk. Scratch that.\nThanks", "Hi Sam,\n\nThanks"),
    ("Hi.\nAdd milk. Scratch that.\n", "Hi.\n"),
    // At the end, the spaces before the dropped sentence go too.
    ("Add milk to the list. Scratch that.", ""),
    ("Add milk to the list. Scratch that.\n", ""),
    ("Hi. Add milk. Scratch that.", "Hi."),
    ("Hi. Add milk, scratch that", "Hi."),
    // Said again, it drops the sentence before.
    ("One. Two. Scratch that. Scratch that. Three.", "Three."),
    // A line starts a sentence, and a phrase may start a line.
    ("Hi Sam,\n\nAdd milk. Scratch that. Add oat milk.", "Hi Sam,\n\nAdd oat milk."),
    ("Hi Sam,\nScratch that. Hello Sam,", "Hello Sam,"),
    ("Dear Sam\nScratch that. Hello Sam,", "Hello Sam,"),
    ("Dear team,\nAdd milk,\nscratch that, add oat milk.", "Dear team,\nAdd oat milk."),
];

/// Text the step must leave as it was.
const NEGATIVES: &[&str] = &[
    "Don't scratch that.",
    "Scratch that itch.",
    "My back itches. Scratch that itch, please.",
    "I'd strike that from the record.",
    "The cat wanted me to scratch that, so I did.",
    "Can you scratch that?",
    "Strike that pose.",
    "You want me to cancel the trip. Scratch that? Really?",
    // The sentence goes on after the phrase.
    "I bought you a scratch card. Scratch that, and tell me what you win!",
    "The third item is a duplicate. Scratch that, too.",
    // An instruction, reported speech, or a sentence start that is not clear.
    "If the date on slide three is wrong, scratch that.",
    "He yelled, \"Hey, scratch that!\"",
    "Mom texted me \"Buy milk, scratch that, buy oat milk.\"",
    "Lunch is at 1 p.m. Bring cake. Scratch that. Bring pie.",
    "Please call Dr. Smith about the results. Scratch that. Email her instead.",
    "Our office is at 12 Baker St. The parking is in the back. Scratch that.",
    "My cousin joined the U.S. Army last year. Scratch that.",
    // "Strike that" and "delete that" are instructions people dictate.
    "The second bullet is wrong. Strike that.",
    "When you see a wrong total, strike that, and write the new one beside it.",
    "scratch-that",
    "See the old file? Delete that.",
    // Nothing before it to drop: it means an earlier insertion.
    "Scratch that. Add oat milk.",
    "Scratch that",
    "Oh, scratch that. Add oat milk.",
    // The phrase must be two words of its own.
    "Add milk. \"Scratch that.\" Add oat milk.",
    "Add milk. Scratch (that). Add oat milk.",
    "Add milk. Scratch (that. Add oat milk.",
    "Add milk. Scratch, that. Add oat milk.",
    "Add milk. Scratch\nthat. Add oat milk.",
    "",
    "  ",
];

#[test]
fn the_phrase_drops_the_sentence_before_it() {
    for &(text, wanted) in POSITIVES {
        assert_eq!(scratches(text), wanted, "{text:?}");
    }
}

#[test]
fn everything_else_is_left_as_it_was() {
    for &text in NEGATIVES {
        assert_eq!(scratches(text), text, "{text:?}");
    }
}

#[test]
fn a_word_that_carries_the_sentence_on_keeps_the_phrase() {
    for word in super::GOES_ON {
        let text = format!("Add milk, scratch that, {word} add eggs.");
        assert_eq!(scratches(&text), text);
    }
}

#[test]
fn a_scratched_text_has_nothing_left_to_scratch() {
    for &(_, wanted) in POSITIVES {
        assert_eq!(scratches(wanted), wanted, "{wanted:?}");
    }
}
