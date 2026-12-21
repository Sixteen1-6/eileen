//! The front end as a whole, on an excerpt of `CMUdict`.

use super::*;

const DICTIONARY: &str = include_str!("../../tests/fixtures/cmudict-excerpt.dict");

fn front() -> FrontEnd {
    FrontEnd::new(DICTIONARY).unwrap()
}

/// Every clause and what it gives, with all wrong rows shown at once.
fn check(rows: &[(&str, &str)]) {
    let front = front();
    let wrong: Vec<String> = rows
        .iter()
        .map(|(clause, expected)| (clause, front.phonemes(clause), expected))
        .filter(|(_, said, expected)| said != *expected)
        .map(|(clause, said, expected)| format!("{clause}\n  gave {said}\n  want {expected}"))
        .collect();
    assert!(wrong.is_empty(), "{} rows are wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// misaki's own examples of its notation (`EN_PHONES.md`, fba12365), which Kokoro was trained on.
/// "butter" is left out: Kokoro v1.0 writes its tap as `T`.
#[test]
fn it_agrees_with_the_published_examples() {
    let examples = [
        ("yes", "jˈɛs"),
        ("sung", "sˈʌŋ"),
        ("red", "ɹˈɛd"),
        ("shin", "ʃˈɪn"),
        ("Asia", "ˈAʒə"),
        ("thin", "θˈɪn"),
        ("jump", "ʤˈʌmp"),
        ("lunge", "lˈʌnʤ"),
        ("chump", "ʧˈʌmp"),
        ("lunch", "lˈʌnʧ"),
        ("easy", "ˈizi"),
        ("flu", "flˈu"),
        ("spa", "spˈɑ"),
        ("all", "ˈɔl"),
        ("hair", "hˈɛɹ"),
        ("bed", "bˈɛd"),
        ("brick", "bɹˈɪk"),
        ("wood", "wˈʊd"),
        ("sun", "sˈʌn"),
        ("hey", "hˈA"),
        ("high", "hˈI"),
        ("how", "hˌW"),
        ("soy", "sˈY"),
        ("pixel", "pˈɪksᵊl"),
        ("ash", "ˈæʃ"),
        ("boxes", "bˈɑksᵻz"),
        ("get her or than you", "ɡɛt hɜɹ ɔɹ ðən ju"),
    ];
    check(&examples);
}

#[test]
fn clauses_an_assistant_says() {
    check(&[
        ("The \"apple\"", "ði \u{201c}ˈæpᵊl\u{201d}"),
        ("Hello, world.", "həlˈO, wˈɜɹld."),
        (
            "Your build is done: 3 tests failed in main.rs.",
            "jʊɹ bˈɪld ɪz dˈʌn: θɹˈi tˈɛsts fˈAld ɪn mˈAn dˈɑt ˌɑɹˈɛs.",
        ),
        (
            "The API is at version 1.2, and it costs $5.99.",
            "ði ˌApˌiˈI ɪz æt vˈɜɹʒən wˈʌn pYnt tˈu, ænd ɪt kˈɔsts fˈIv dˈɑləɹz ænd nˈInti nˈIn sˈɛnts.",
        ),
        (
            "Tell me about JSON, YAML, and VS Code.",
            "tˈɛl mˌi əbˈWt ʤˈAsᵊn, jˈæmᵊl, ænd vˌiˈɛs kˈOd.",
        ),
        ("\u{201c}Wait,\u{201d} she said (twice).", "\u{201c}wˈAt,\u{201d} ʃi sˈɛd (twˈIs)."),
        ("An SQL query and a URL.", "ɐn ˌɛskjˌuˈɛl kwˈɪɹi ænd ɐ jˌuˌɑɹˈɛl."),
        ("The APIs and the MP3s.", "ði ˌApˌiˈIz ænd ði ˌɛmpˈi θɹˈiz."),
        ("GitHub's webhooks refactored", "ɡˈɪthˌʌbz wˈɛbhˌʊks ɹifˈæktəɹd"),
        ("three point five", "θɹˈi pYnt fˈIv"),
        (
            "A well-known, read-only, state-of-the-art wi-fi app.",
            "ɐ wˌɛlnˈOn, ɹˌidˈOnli, stˈAtʌvðiˈɑɹt wˈIfˌI ˈæp.",
        ),
    ]);
}

#[test]
fn small_words_change_with_their_place() {
    check(&[
        ("The apple and the pear.", "ði ˈæpᵊl ænd ðə pˈɛɹ."),
        ("I want to eat, to sleep, and to.", "ˌI wˈɑnt tʊ ˈit, tə slˈip, ænd tu."),
        ("Go to it. What is it? Is it there?", "ɡˌO tʊ ɪt. wˌʌt ɪz ɪt? ɪz ɪt ðˈɛɹ?"),
        ("I know that. That is it, and that works.", "ˌI nˈO ðˈæt. ðˈæt ɪz ɪt, ænd ðæt wˈɜɹks."),
        ("Come in. In or out?", "kˈʌm ˈɪn. ɪn ɔɹ ˈWt?"),
        ("Can you? Yes, I can.", "kæn ju? jˈɛs, ˌI kˈæn."),
        ("You're right, he's late, and there's more.", "jʊɹ ɹˈIt, hiz lˈAt, ænd ðɛɹz mˈɔɹ."),
        (
            "You used to use it, and it was used to sort.",
            "ju jˈust tə jˈuz ɪt, ænd ɪt wʌz jˈuzd tə sˈɔɹt.",
        ),
    ]);
}

#[test]
fn a_word_said_in_two_ways_is_read_by_its_neighbours() {
    check(&[
        (
            "I read the report, and I'll read it to you.",
            "ˌI ɹˈɛd ðə ɹipˈɔɹt, ænd ˌIl ɹˈid ɪt tə ju.",
        ),
        ("Please read the file.", "plˈiz ɹˈid ðə fˈIl."),
        ("I have read it.", "ˌI hæv ɹˈɛd ɪt."),
        ("We live near a live volcano.", "wi lˈɪv nˌɪɹ ɐ lˈIv vɑlkˈAnO."),
        ("They record a record every week.", "ðA ɹəkˈɔɹd ɐ ɹˈɛkəɹd ˈɛvəɹi wˈik."),
        ("Record the call.", "ɹəkˈɔɹd ðə kˈɔl."),
        ("The record is new.", "ðə ɹˈɛkəɹd ɪz nˈu."),
        ("I object to that object.", "ˌI əbʤˈɛkt tə ðæt ˈɑbʤɛkt."),
        ("It is too close to close.", "ɪt ɪz tˈu klˈOs tə klˈOz."),
        ("Close the window.", "klˈOz ðə wˈɪndO."),
        ("The wind was too strong to wind up.", "ðə wˈɪnd wʌz tˈu stɹˈɔŋ tə wˈInd ˌʌp."),
        ("He wound the clock after the wound healed.", "hi wˈWnd ðə klˈɑk ˈæftəɹ ðə wˈund hˈild."),
        ("Use the use case.", "jˈuz ðə jˈus kˈAs."),
        ("There are two separate files to separate.", "ðɛɹ ɑɹ tˈu sˈɛpəɹət fˈIlz tə sˈɛpəɹˌAt."),
        ("The estimate is what I estimate.", "ði ˈɛstəmət ɪz wˌʌt ˌI ˈɛstəmˌAt."),
        ("We lead with a lead pipe.", "wi lˈid wɪð ɐ lˈɛd pˈIp."),
        ("A resume lets me resume.", "ɐ ɹˈɛzəmˌA lˈɛts mˌi ɹəzˈum."),
        ("I'm content with the content.", "ˌIm kəntˈɛnt wɪð ðə kˈɑntˌɛnt."),
        ("Tears fell where I tear it.", "tˈɪɹz fˈɛl wˌɛɹ ˌI tˈɛɹ ɪt."),
        ("He lives here, and cats have nine lives.", "hi lˈɪvz hˈɪɹ, ænd kˈæts hæv nˈIn lˈIvz."),
        ("Tear gas made me tear.", "tˈɪɹ ɡˈæs mˌAd mˌi tˈɛɹ."),
    ]);
}

#[test]
fn a_known_word_with_an_ending_keeps_its_sound() {
    check(&[
        ("chats lunches brick's", "ʧˈæts lˈʌnʧᵻz bɹˈɪks"),
        ("bedded bricks", "bˈɛdᵻd bɹˈɪks"),
        ("regexes and emojis", "ɹˈɛʤˌɛksᵻz ænd ɪmˈOʤiz"),
        ("pixels jumped", "pˈɪksᵊlz ʤˈʌmpt"),
        ("chatted lunged refactored", "ʧˈæTᵻd lˈʌnʤd ɹifˈæktəɹd"),
        ("chatting refactoring", "ʧˈæTɪŋ ɹifˈæktəɹɪŋ"),
    ]);
}

/// The excerpt teaches less than the whole dictionary, so these are easy ones.
#[test]
fn an_unknown_word_is_said_as_it_is_spelled() {
    check(&[
        ("the trank's blicks", "ðə tɹˈæŋks blˈɪks"),
        ("Gort and shubs spinned", "ɡˈɔɹt ænd ʃˈʊbz spˈɪnd"),
        ("pre-trank", "pɹˌitɹˈæŋk"),
        ("the blitch's", "ðə blˈɪʧᵻz"),
        ("bzzt, hmph", "bˌizˌizˌitˈi, ˌAʧˌɛmpˌiˈAʧ"),
    ]);
}

#[test]
fn small_words_and_names_need_no_dictionary() {
    let front = FrontEnd::new("cat K AE1 T").unwrap();
    assert_eq!(front.phonemes("The cat has Kokoro."), "ðə kˈæt hæz kˈOkəɹO.");
}

#[test]
fn a_clause_with_nothing_to_say_has_no_run() {
    let front = front();
    for silent in ["", " ", "...", "\u{1f600}", "---", "\u{4f60}\u{597d}", "\0"] {
        assert!(front.runs(silent).is_empty(), "{silent:?}");
    }
}

#[test]
fn a_run_is_the_ids_of_its_phonemes() {
    let hello = vec![50, 83, 54, 156, 31, 3, 16, 65, 156, 87, 123, 54, 46, 4];
    assert_eq!(front().runs("Hello, world."), [hello]);
}

#[test]
fn no_run_is_longer_than_the_model_takes() {
    let front = front();
    for text in ["Hello, world. ".repeat(300), "9 ".repeat(2_000), "jump ".repeat(900)] {
        let runs = front.runs(&text);
        assert!(runs.len() > 1);
        assert!(runs.iter().all(|run| (1..=MAX_IDS).contains(&run.len())));
    }
}

#[test]
fn a_dictionary_that_cannot_be_read_is_an_error() {
    assert_eq!(FrontEnd::new("").map(|_| ()), Err(LexiconError::Empty));
}

#[test]
fn the_tables_are_in_order_and_in_the_models_phonemes() {
    for table in words::tables() {
        assert!(table.is_sorted_by(|(a, _), (b, _)| a < b), "a table is out of order");
        for (word, sound) in table {
            assert!(sound.chars().all(|c| tokens::id(c).is_some()), "{word}: {sound}");
        }
    }
    let letters = words::spelled("abcdefghijklmnopqrstuvwxyz");
    assert_eq!(letters.matches(['ˈ', 'ˌ']).count(), 26);
    assert!(letters.chars().all(|c| tokens::id(c).is_some()));
}
