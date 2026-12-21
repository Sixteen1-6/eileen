use super::*;

/// The sounds of a word's phones, as the dictionary writes them.
fn said(lexicon: &Lexicon, word: &str, role: Option<Role>) -> String {
    let phones = lexicon.phones(word, role).unwrap_or_default();
    super::super::arpabet::phonemes(phones, word)
}

#[test]
fn it_reads_words_variants_and_comments_in_any_order() {
    let text = "# a comment\n\nzoo Z UW1\r\nread R EH1 D\nread(2) R IY1 D # present\nant AE1 N T\n";
    let lexicon = Lexicon::read(text).unwrap();
    assert!(lexicon.has("zoo") && lexicon.has("ant") && lexicon.has("read"));
    for unknown in ["", "zo", "zoos", "read(2)", "comment"] {
        assert!(!lexicon.has(unknown), "{unknown:?}");
    }
    assert_eq!(said(&lexicon, "read", None), "ɹˈɛd");
    let words: Vec<&str> = lexicon.words().map(|(word, _)| word).collect();
    assert_eq!(words, ["ant", "read", "zoo"]);
}

#[test]
fn a_role_picks_the_pronunciation_whatever_their_order() {
    let lexicon = Lexicon::read(
        "record R AH0 K AO1 R D\nrecord(2) R EH1 K ER0 D\n\
         permit P ER1 M IH2 T\npermit(2) P ER0 M IH1 T\n\
         separate S EH1 P ER0 EY2 T\nseparate(2) S EH1 P R AH0 T\n\
         uses Y UW1 S AH0 Z\nuses(2) Y UW1 Z AH0 Z\n\
         tomato T AH0 M EY1 T OW2\n",
    )
    .unwrap();
    for (word, name, act) in [
        ("record", "ɹˈɛkəɹd", "ɹəkˈɔɹd"),
        ("permit", "pˈɜɹmˌɪt", "pəɹmˈɪt"),
        ("separate", "sˈɛpɹət", "sˈɛpəɹˌAt"),
        ("uses", "jˈusᵻz", "jˈuzᵻz"),
        ("tomato", "təmˈAtˌO", "təmˈAtˌO"),
    ] {
        assert_eq!(said(&lexicon, word, Some(Role::Name)), name);
        assert_eq!(said(&lexicon, word, Some(Role::Act)), act);
    }
}

#[test]
fn the_rounded_vowel_is_taken_only_where_the_spelling_has_it() {
    let lexicon = Lexicon::read(
        "awful AA1 F AH0 L\nawful(2) AO1 F AH0 L\nwatch W AA1 CH\nwatch(2) W AO1 CH\n",
    )
    .unwrap();
    assert_eq!(said(&lexicon, "awful", None), "ˈɔfᵊl");
    assert_eq!(said(&lexicon, "watch", None), "wˈɑʧ");
}

#[test]
fn a_text_that_is_no_dictionary_is_refused() {
    let read = |text: &str| Lexicon::read(text).map(|_| ());
    assert_eq!(read(""), Err(LexiconError::Empty));
    assert_eq!(read("# only a comment\n"), Err(LexiconError::Empty));
    let long = format!("long {}", "AH0 ".repeat(MAX_PHONES + 1));
    for bad in ["zoo", "zoo Q", "zoo Z UW", "(2) Z", "<html> <body>", long.as_str()] {
        assert_eq!(read(&format!("ant AE1 N T\n{bad}")), Err(LexiconError::BadLine { line: 2 }));
    }
    let bytes = MAX_TEXT + 1;
    assert_eq!(read(&"#".repeat(bytes)), Err(LexiconError::TooLarge { bytes }));
}
