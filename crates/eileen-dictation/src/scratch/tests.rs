//! The "scratch that" cases. The first is the dictation research's (section 6.1); the rest pin
//! each rule of the module doc.

use super::scratches;

/// Each case's text and what it becomes.
const POSITIVES: &[(&str, &str)] = &[
    ("Add milk to the list. Scratch that. Add oat milk.", "Add oat milk."),
    ("Thanks. See you Monday. Scratch that. See you Tuesday.", "Thanks. See you Tuesday."),
    ("Thanks! See you Monday? Scratch that! See you Tuesday.", "Thanks! See you Tuesday."),
    ("Can you send it Monday? Scratch that. Please send it Friday.", "Please send it Friday."),
    ("Add milk. Scratch that. Then add eggs.", "Then add eggs."),
    ("SCRATCH that one. Add milk. SCRATCH THAT. Add oat milk.", "SCRATCH that one. Add oat milk."),
    ("Add milk. Scratch that... Add oat milk.", "Add oat milk."),
    // A dot that may end a sentence ends one before the phrase.
    ("Meet at 9 a.m. Scratch that. Meet at 10 a.m.", "Meet at 10 a.m."),
    ("Meet at 9 a.m. Scratch that.", ""),
    // A dot or "?" before a small letter ends no sentence.
    ("Let's meet at 10 a.m. on Friday. Scratch that. Let's meet Monday.", "Let's meet Monday."),
    ("I moved to the U.S. last year. Scratch that.", ""),
    ("Bring snacks, drinks, etc. for the party. Scratch that. Bring cake.", "Bring cake."),
    ("Where to? he asked. Scratch that. Fine.", "Fine."),
    (
        "Great news \u{1f389}. Add milk. Scratch that. Add oat milk.",
        "Great news \u{1f389}. Add oat milk.",
    ),
    // Lead-ins may start the phrase's sentence; a lead-in that is a sentence is dropped.
    ("Add milk. Oh, scratch that. Add oat milk.", "Add oat milk."),
    ("Let's meet Monday. No, scratch that. Tuesday works.", "Tuesday works."),
    ("Add milk. Actually, sorry, scratch that. Add oat milk.", "Add oat milk."),
    (
        "Hi Sam,\nThanks for asking. No. Scratch that. I can come.",
        "Hi Sam,\nThanks for asking. I can come.",
    ),
    ("Sounds good. Okay. Scratch that. I can't make it.", "Sounds good. I can't make it."),
    // The gap with more line breaks stays; at the end, only the spaces after the phrase.
    (
        "Hi Sam,\n\nThe report is done. It goes out Monday. Scratch that.\n\nThanks,\nAmy",
        "Hi Sam,\n\nThe report is done.\n\nThanks,\nAmy",
    ),
    ("Bread. Milk. Scratch that.\nEggs.", "Bread.\nEggs."),
    ("Hi Sam,\nAdd milk. Scratch that.\n\nThanks", "Hi Sam,\n\nThanks"),
    ("Hi Sam,\n\nAdd milk. Scratch that.\nThanks", "Hi Sam,\n\nThanks"),
    ("Add milk. Scratch that.\nAdd oat milk.", "Add oat milk."),
    ("Add milk to the list. Scratch that.", ""),
    ("Add milk to the list. Scratch that.\n", ""),
    ("Hi. Add milk. Scratch that.", "Hi."),
    ("Hi. Add milk. Scratch that", "Hi."),
    ("Hi.\nAdd milk. Scratch that.\n", "Hi.\n"),
    ("Hi.\nAdd milk. Scratch that.\n  Indented.", "Hi.\n  Indented."),
    // Said again, it drops the sentence before.
    ("One. Two. Scratch that. Scratch that. Three.", "Three."),
    // A line starts a sentence, and the phrase may start a line.
    ("Hi Sam,\n\nAdd milk. Scratch that. Add oat milk.", "Hi Sam,\n\nAdd oat milk."),
    ("Add milk\nScratch that. Add oat milk.", "Add oat milk."),
    ("Notes:\n- Add milk. Scratch that.\n- Add eggs.", "Notes:\n- Add eggs."),
];

/// Text the step must leave as it was.
const NEGATIVES: &[&str] = &[
    "Don't scratch that.",
    "Scratch that itch.",
    "My back itches. Scratch that itch, please.",
    "Can you scratch that?",
    "You want me to cancel the trip. Scratch that? Really?",
    "I bought you a scratch card. Scratch that, and tell me what you win!",
    "My arm itches. Scratch that! she yelled.",
    "Add milk. Scratch that. and add eggs.",
    "Add milk at 9 a.m., Scratch that.",
    "scratch-that",
    // Inside a sentence, the phrase might mean the sentence or only its last words.
    "Add milk, scratch that, add oat milk.",
    "We need eggs, flour, scratch that, sugar, and butter.",
    "I'll send it Monday, no, scratch that, Tuesday.",
    "Paragraph two: scratch that. It repeats paragraph one.",
    "If the date on slide three is wrong, scratch that.",
    "Hi. We need eggs, flour, scratch that.",
    "See below. Paragraph two: scratch that.",
    // The way back to the sentence's start crosses a dot that may not end one.
    "Lunch is at 1 p.m. Bring cake. Scratch that. Bring pie.",
    "Please call Dr. Smith about the results. Scratch that. Email her instead.",
    "Our office is at 12 Baker St. The parking is in the back. Scratch that.",
    "My cousin joined the U.S. Army last year. Scratch that.",
    "Martin Luther King Jr. Day is Monday. Scratch that.",
    "Ask for invoice No. 4471. Scratch that.",
    "1. Buy bread.\n2. Buy milk. Scratch that.\n3. Buy eggs.",
    "b. Buy milk. Scratch that.",
    "We visited the John F. Kennedy Center. Scratch that.",
    "I met J. K. Rowling yesterday. Scratch that. I met her last week.",
    "Send it to 500 Harbor Blvd. Suite 200 by Friday. Scratch that.",
    "I spoke with Sen. Warren about it. Scratch that.",
    // Quotes and brackets: reported speech or an aside.
    "He said, \"Go home. Add milk.\" Scratch that.",
    "Mom texted me \"Hi. Buy milk. Scratch that. Buy oat milk.\"",
    "(Call Bob. Add milk.) Scratch that. Add eggs.",
    "He said 'Add milk. Scratch that.'",
    "Add milk (two litres). Scratch that.",
    "\u{201c}Add milk. Scratch that.\u{201d}",
    "Add milk. \"Oh, scratch that.\" Add oat milk.",
    "\u{201c}Hi. Buy milk. Scratch that. Buy oat milk.\u{201d}",
    "(Hi. Buy milk. Scratch that. Buy oat milk.)",
    "[Hi. Buy milk. Scratch that. Buy oat milk.]",
    "Mom texted me 'Hi. Buy milk. Scratch that. Buy oat milk.'",
    "Mom texted me \u{2018}Hi. Buy milk. Scratch that. Buy oat milk.\u{2019}",
    "\u{ab}Hi. Buy milk. Scratch that. Buy oat milk.\u{bb}",
    // A greeting opens the sentence it would drop.
    "Hi Sam, I'll send it Monday. Scratch that. I'll send it Tuesday.",
    // Nothing before it to drop, or only a phrase that had nothing before it.
    "Scratch that. Add oat milk.",
    "Scratch that",
    "Oh, scratch that. Add oat milk.",
    "Scratch that. Scratch that.",
    "Oh, scratch that. Scratch that.",
    // "Strike that" and "delete that" are instructions people dictate.
    "See the old file? Delete that.",
    "The second bullet is wrong. Strike that.",
    // The phrase must be two bare words of its own.
    "Add milk. \"Scratch that.\" Add oat milk.",
    "Add milk. Scratch (that). Add oat milk.",
    "Add milk. Scratch (that. Add oat milk.",
    "Add milk. Scratch, that. Add oat milk.",
    "Add milk. *Scratch that. Add oat milk.",
    "Add milk. Scratch *that. Add oat milk.",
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
fn a_scratched_text_has_nothing_left_to_scratch() {
    for &(_, wanted) in POSITIVES {
        assert_eq!(scratches(wanted), wanted, "{wanted:?}");
    }
}
