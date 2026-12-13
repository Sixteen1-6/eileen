//! Eileen's typed-slot cases, positives and negatives. The first three positives and the first
//! five negatives are the dictation research's (section 6.1); the rest pin each rule of the
//! module doc.

use super::corrections;

/// Each case's text, what it becomes, and how many corrections that takes.
const POSITIVES: &[(&str, &str, u16)] = &[
    ("Let's meet at 3, no, 4 pm.", "Let's meet at 4 pm.", 1),
    ("three hundred, no, three fifty", "three fifty", 1),
    ("gate 12, sorry, 14", "gate 14", 1),
    ("See you Monday, no, Tuesday.", "See you Tuesday.", 1),
    ("It's due in May, sorry, June.", "It's due in June.", 1),
    ("at 3 pm, no wait, 4 pm", "at 4 pm", 1),
    ("at 3 pm, no wait 4 pm", "at 4 pm", 1),
    ("at 3 pm, no, wait, 4 pm", "at 4 pm", 1),
    ("Call me at 5, I mean 6.", "Call me at 6.", 1),
    ("page 12, or rather, 14", "page 14", 1),
    ("make it 3, make that 4", "make it 4", 1),
    ("at 3:30, actually, 4:15", "at 4:15", 1),
    ("the 3rd, correction, 4th", "the 4th", 1),
    ("$20, no, $25", "$25", 1),
    ("at 10 a.m., no, 11 a.m.", "at 11 a.m.", 1),
    ("twenty-five, wait, thirty", "thirty", 1),
    ("at noon, no, 1 pm", "at 1 pm", 1),
    ("3, no, 4, no, 5.", "5.", 2),
    ("1, 2, 3, no, 4", "1, 2, 4", 1),
    ("(3, no, 4)", "(4)", 1),
    ("NO 3, NO, 4", "NO 4", 1),
    ("at 4 o'clock, no, 5 o'clock", "at 5 o'clock", 1),
    ("at 4, sorry, 5 o\u{2019}clock", "at 5 o\u{2019}clock", 1),
    ("at midnight, no, 1 a.m.", "at 1 a.m.", 1),
    ("In March, sorry, April", "In April", 1),
    ("at 9, wait, 10", "at 10", 1),
    ("\u{20ac}20, no, \u{20ac}25", "\u{20ac}25", 1),
    ("Two, no, one.", "One.", 1),
    ("5, sorry, one", "One", 1),
    ("at 3, no, one pm", "at one pm", 1),
    ("Monday, no, Tuesday, at noon", "Tuesday, at noon", 1),
    ("4 7 1 9, no, 4 7 1 8", "4 7 1 8", 1),
    // Nothing of the first value stays, its leading sign included.
    ("$5, no, 6", "6", 1),
    ("The low is -3, no, 4.", "The low is 4.", 1),
    // A run of numbers ends at "a.m." and at a line break, so what comes before stays.
    ("It opens at 9 a.m. Two, no, three.", "It opens at 9 a.m. Three.", 1),
    ("Total: 5\n3, no, 4.", "Total: 5\n4.", 1),
    // A dropped value that began a sentence, a line or a quote passes its capital on, unless it
    // was written small.
    ("3, no, four.", "Four.", 1),
    ("Done. 3, no, four.", "Done. Four.", 1),
    ("Hi Sam,\n\nThree, no, four.", "Hi Sam,\n\nFour.", 1),
    ("He said \"Three, no, four.\"", "He said \"Four.\"", 1),
    ("He said \"Hi.\" 3, no, four.", "He said \"Hi.\" Four.", 1),
    ("Use e.g. 3, no, four.", "Use e.g. four.", 1),
    ("three, no, four", "four", 1),
    ("AT THREE, NO, four", "AT four", 1),
];

/// Text the cleaner must leave as it was.
const NEGATIVES: &[&str] = &[
    "I actually enjoyed the movie.",
    "No, I don't think so.",
    "There is no 3 pm slot on Friday.",
    "Room 4, no smoking.",
    "Is it 3 or 4 people?",
    // A noun phrase is the scribe's to judge.
    "the red room, no, the blue room",
    "I have 2 kids, actually 3",
    // A sentence ends between the values.
    "Let's meet at 3. No, 4.",
    // The values differ in kind.
    "Monday, no, 3",
    "at 3, no, Tuesday",
    // "may" and "march" are months only capitalised.
    "you may, no, June",
    "march, no, april",
    "Give me 5, I mean it",
    "B2B, no, B2C",
    "version 2 sorry",
    "at 3, (no) 4",
    "Is it 3, no? 4 then.",
    // No comma before the cue, or none after a cue of one word.
    "Call me at 5 I mean 6",
    "at 3 no wait 4",
    "Answers: 1 yes, 2 no, 3 yes",
    "In 2020, no one travelled.",
    "We invited 30, no one came.",
    "You're the one, no one else.",
    "Out of 30, no one.",
    "In 2020, no two days were the same.",
    "Of the 10, no 2 are alike.",
    "I'm 25, actually one of the youngest here.",
    "I can't do Monday, actually Tuesday works better.",
    "I'm free Monday, actually Tuesday too.",
    "Dial 9, wait 2 seconds, then dial the number.",
    // The second value does not end its clause.
    "Can't make Friday, sorry, Saturday works.",
    "Back in 2015, actually, three of us went to Spain.",
    "It costs a hundred, no, two hundred dollars.",
    "The train leaves at 9 a.m. Two, no, three of us are going.",
    "We land at 6 p.m. 3, sorry, 4 bags arrived.",
    "Can you make it? Monday, no, Tuesday, no.",
    // The same value twice, or a first value of more words than the second.
    "When I say 10, I mean 10.",
    "When I say Monday, I mean Monday.",
    "I owe you 20, sorry, 20!",
    "The code is 4 7 1 9, no, 8.",
    "The code is four seven one nine, no, eight.",
    "My number is 555 1234, no, 1235.",
    "On May 5 2024, no, 2025.",
    "at 3 pm, no, 4.",
    // "yes" in the sentence, a negation before the first value, or an article just before it.
    "For the quiz: 1, yes, 2, no, 3, yes.",
    "Quiz: 1, yes, 2, no, 3.",
    "Quiz: 2, no, 3, yes.",
    "Quiz: 1, no, 2, no, 3, yes.",
    "Monday, no, Tuesday, no, Wednesday, yes.",
    "It's not 3, no, 4.",
    "Not Monday, no, Tuesday.",
    "I never said 3, no, 4.",
    "I didn\u{2019}t say 3, no, 4.",
    "I got an 8, no, 9.",
    "",
    "   ",
];

#[test]
fn a_second_value_of_the_same_kind_replaces_the_first_and_its_cue() {
    for &(text, wanted, count) in POSITIVES {
        assert_eq!(corrections(text), (wanted.to_owned(), count), "{text:?}");
    }
}

#[test]
fn everything_else_is_left_as_it_was() {
    for &text in NEGATIVES {
        assert_eq!(corrections(text), (text.to_owned(), 0), "{text:?}");
    }
}

#[test]
fn a_cleaned_text_has_nothing_left_to_correct() {
    for &(_, wanted, _) in POSITIVES {
        assert_eq!(corrections(wanted), (wanted.to_owned(), 0), "{wanted:?}");
    }
}

#[test]
fn spacing_and_other_scripts_around_a_correction_are_kept() {
    assert_eq!(corrections("café  à 3,  no,   4.").0, "café  à 4.");
    assert_eq!(corrections("\tat 3, no, 4.\npm").0, "\tat 4.\npm");
}
