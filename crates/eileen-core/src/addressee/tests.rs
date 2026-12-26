use eileen_contracts::ids::MonoTime;

use super::{
    Called, Decision, Facts, GoesOn, Window, content_words, decide, is_backchannel, is_echo,
    levenshtein, soundex, sounds_like, strip_name, words,
};

fn names() -> Vec<String> {
    vec!["Eileen".to_owned()]
}

const fn s(n: u64) -> MonoTime {
    MonoTime(n * 1_000_000_000)
}

#[test]
fn words_are_lower_case_without_edge_punctuation() {
    assert_eq!(
        words("Eileen, what's the TIME? mm-hm..."),
        ["eileen", "what's", "the", "time", "mm-hm"],
        "inner apostrophes and hyphens stay"
    );
}

#[test]
fn soundex_codes_follow_the_classic_rules() {
    assert_eq!(soundex("Robert"), Some(('r', [1, 6, 3])), "Robert is R163");
    assert_eq!(soundex("Rupert"), Some(('r', [1, 6, 3])), "Rupert sounds the same");
    assert_eq!(soundex("Ashcraft"), Some(('a', [2, 6, 1])), "h does not separate equal codes");
    assert_eq!(soundex("Eileen"), soundex("Aileen"), "leading vowels count as one letter");
    assert_eq!(soundex("1234"), None, "no letters");
}

#[test]
fn levenshtein_counts_edits() {
    assert_eq!(levenshtein("kitten", "sitting"), 3, "the classic pair");
    assert_eq!(levenshtein("", "abc"), 3, "insertions");
    assert_eq!(levenshtein("same", "same"), 0, "equal");
}

#[test]
fn the_name_matches_close_spellings_and_not_other_names() {
    for heard in ["eileen", "aileen", "eilean"] {
        assert!(sounds_like(heard, "eileen"), "{heard} is the name");
    }
    for other in ["ellen", "irene", "alien", "elena"] {
        assert!(!sounds_like(other, "eileen"), "{other} is not");
    }
}

#[test]
fn the_name_is_known_however_the_recognizer_spells_its_sounds() {
    // What the recognizer wrote for "Eileen" in fourteen voices, and the name's own spellings.
    for heard in ["iolen", "iolene", "ialen", "ilene", "eilene", "ileen", "ayleen", "eyeleen"] {
        assert!(sounds_like(heard, "eileen"), "{heard} is the name");
    }
    // What it wrote for other names, and words with the same consonants.
    for other in [
        "ellen", "alan", "allen", "elaine", "elena", "alien", "alone", "aline", "olin", "lean",
        "eyeline", "iline", "eyelid", "island", "irene", "mean", "learn", "eileens",
    ] {
        assert!(!sounds_like(other, "eileen"), "{other} is not");
    }
    assert!(sounds_like("jarviss", "jarvis"), "another name, one letter off as before");
    assert!(!sounds_like("an", "ann"), "a short name takes no other spelling: most are words");
}

#[test]
fn a_name_written_as_two_words_is_a_near_miss_and_not_the_name() {
    for (said, rest) in [
        ("I lean, what's the capital of France?", "what's the capital of france"),
        ("Ai Lean, how are you?", "how are you"),
        ("Hey, I lean how far away is the moon", "how far away is the moon"),
    ] {
        let near = strip_name(said, &names(), false);
        assert_eq!((near.called, near.rest.as_str()), (Called::Near, rest), "{said}");
        let call = strip_name(said, &names(), true);
        assert_eq!(call.called, Called::No, "a call needs the name itself: {said}");
    }
    for said in [
        "I lean",
        "I mean, what's the capital of France?",
        "I learn a lot from it",
        "I line up at eight",
        "I'll lean on Dave for that",
        "I'll line it up",
        "Lean back",
        "what I lean toward",
        "a lien on the house",
    ] {
        let other = strip_name(said, &names(), false);
        assert_eq!(other.called, Called::No, "{said}");
    }
    let nova = strip_name("no va what time is it", &["Nova".to_owned()], false);
    assert_eq!(nova.called, Called::No, "a short name takes no near miss");
}

#[test]
fn the_name_is_taken_off_the_start_or_the_end() {
    let led = strip_name("Eileen, what time is it?", &names(), false);
    assert!(led.named(), "name first");
    assert_eq!(led.rest, "what time is it", "the rest");
    let trailed = strip_name("What time is it, Aileen?", &names(), false);
    assert!(trailed.named(), "name last, misheard");
    assert_eq!(trailed.rest, "what time is it", "the rest");
    let unnamed = strip_name("I told Eileen about it", &names(), false);
    assert!(!unnamed.named(), "a mention in the middle does not address her");
    let aliases = vec!["Eileen".to_owned(), "Ay Lean".to_owned()];
    let alias = strip_name("ay lean stop", &aliases, true);
    assert!(alias.named(), "a two-word calibration alias");
    assert_eq!(alias.rest, "stop", "the rest");
    assert!(!strip_name("stop, Ay Lean", &aliases, true).named(), "a call needs the name first");
}

#[test]
fn a_greeting_or_a_filler_may_come_before_the_name() {
    for (said, rest) in [
        ("Hey Eileen, what time is it?", "what time is it"),
        ("Okay, Aileen, open Resolve.", "open resolve"),
        ("Um, no, Eileen, stop!", "stop"),
        ("Hi Eileen", "hi"),
        ("Okay, Eileen.", "okay"),
        ("Yes, Eileen.", "yes"),
    ] {
        let led = strip_name(said, &names(), false);
        assert_eq!((led.named(), led.rest.as_str()), (true, rest), "{said}");
        assert!(!strip_name(said, &names(), true).named(), "a call needs the name first: {said}");
    }
    for said in [
        "hey, I told Eileen about it",
        "the Eileen I know said so",
        "hey there",
        "okay",
        "so Eileen said it would rain",
        "yeah Eileen did that",
        "oh Eileen was great",
        "well Eileen can't hear us",
    ] {
        assert!(!strip_name(said, &names(), false).named(), "{said}");
    }
    let aliases = vec!["Eileen".to_owned(), "Hi Lean".to_owned()];
    let alias = strip_name("hi lean what time is it", &aliases, false);
    assert_eq!((alias.named(), alias.rest.as_str()), (true, "what time is it"), "an alias like hi");
}

#[test]
fn backchannels_are_short_and_from_the_list() {
    for said in ["mm-hm", "Yeah.", "right", "yeah yeah"] {
        assert!(is_backchannel(said), "{said}");
    }
    for said in ["stop", "yeah but wait", "", "right now please"] {
        assert!(!is_backchannel(said), "{said:?}");
    }
}

#[test]
fn content_words_drop_short_and_stop_words() {
    assert_eq!(
        content_words("I started the render, and the render is at ten percent."),
        ["started", "render", "ten", "percent"],
        "each once"
    );
}

#[test]
fn the_gate_applies_rules_one_three_and_four_in_order() {
    let facts = |named, in_window, command| {
        let called = if named { Called::ByName } else { Called::No };
        Facts { called, in_window, command, after: None }
    };
    assert_eq!(decide(facts(true, false, false), || false), Decision::Named, "rule 1");
    assert_eq!(decide(facts(false, true, true), || false), Decision::Window, "rule 3, command");
    assert_eq!(decide(facts(false, true, false), || true), Decision::Unsure, "rule 3, follow-up");
    assert_eq!(decide(facts(false, true, false), || false), Decision::Greyed, "room talk");
    assert_eq!(decide(facts(false, false, true), || false), Decision::Command, "rule 4");
    assert_eq!(
        decide(facts(false, false, false), || panic!("asked outside the window")),
        Decision::Greyed,
        "the follow-up is asked only inside the window"
    );
    let after = |after, in_window, command| Facts {
        called: Called::No,
        in_window,
        command,
        after: Some(after),
    };
    assert_eq!(decide(after(GoesOn::Call, false, true), || false), Decision::Called, "called");
    let more = GoesOn::Request;
    assert_eq!(decide(after(more, false, false), || false), Decision::GoesOn, "more");
    assert_eq!(decide(after(more, false, true), || false), Decision::Command, "rule 4");
    assert!(!Decision::Called.unsure(), "she was called for it");
    assert!(Decision::GoesOn.unsure(), "talk in the room can come right after a request");
    let near = |in_window, command| Facts { called: Called::Near, in_window, command, after: None };
    assert_eq!(decide(near(false, false), || false), Decision::Near, "rule 1, almost");
    assert_eq!(decide(near(true, false), || false), Decision::Near, "inside the window too");
    assert_eq!(decide(near(false, true), || false), Decision::Command, "rule 4 needs no name");
    assert!(Decision::Near.unsure() && Decision::Unsure.unsure(), "the brain decides");
    assert!(!Decision::Named.unsure(), "the name leaves nothing to decide");
    assert!(!Decision::Greyed.addressed(), "greyed is not addressed");
    assert!(Decision::Typed.addressed(), "typing is addressed");
}

#[test]
fn her_own_words_are_told_from_what_the_user_says_over_them() {
    let hers = "I can tell you the time, the weather or what is next. Which one?";
    for echo in [
        "I can tell you the time",
        "the weather or what is next which one",
        "I can",
        "I",
        // As a recognizer writes a quiet copy of her.
        "I can tell you the dime the whether or what is next",
    ] {
        assert!(is_echo(echo, hers), "{echo}");
    }
    for more in [
        "what the weather is like tomorrow",
        "which one is next to the station",
        "in Tokyo",
        "tomorrow",
        "",
    ] {
        assert!(!is_echo(more, hers), "{more}");
    }
    assert!(!is_echo("tell you the time", ""), "she said nothing yet");
}

#[test]
fn the_window_is_eight_seconds_or_the_full_window_while_engaged() {
    let mut window = Window::default();
    assert!(!window.is_open(s(0)), "closed at first");
    assert_eq!(window.spoke(s(10), 8, 45), s(18), "eight seconds after Eileen spoke");
    assert!(window.is_open(s(17)), "open");
    assert!(!window.expire(s(17)), "not yet run out");
    assert!(window.expire(s(18)), "run out");
    assert!(!window.is_open(s(18)), "closed");
    window.addressed(s(100));
    assert_eq!(window.spoke(s(110), 8, 45), s(155), "engaged: the full window");
    assert_eq!(window.closes_at(), Some(s(155)), "closes at");
    assert_eq!(window.spoke(s(200), 8, 45), s(208), "no longer engaged");
}
