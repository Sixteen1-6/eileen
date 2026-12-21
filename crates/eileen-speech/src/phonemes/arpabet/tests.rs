//! Each mapping rule on a word it is for and, where one is easy to confuse, a word it is not.

use super::*;

fn said(word: &str, phones: &str) -> String {
    let phones: Vec<Phone> = phones.split(' ').map(|name| Phone::read(name).unwrap()).collect();
    phonemes(&phones, word)
}

fn check(rows: &[(&str, &str, &str)]) {
    for (word, phones, expected) in rows {
        assert_eq!(said(word, phones), *expected, "{word}: {phones}");
    }
}

#[test]
fn every_sound_has_its_symbol_and_the_stress_goes_before_the_vowel() {
    check(&[
        ("vision", "V IH1 ZH AH0 N", "vˈɪʒən"),
        ("choice", "CH OY1 S", "ʧˈYs"),
        ("thatch", "TH AE1 CH", "θˈæʧ"),
        ("goat", "G OW1 T", "ɡˈOt"),
        ("hutch", "HH AH1 CH", "hˈʌʧ"),
        ("yawn", "Y AO1 N", "jˈɔn"),
        ("bird", "B ER1 D", "bˈɜɹd"),
        ("outweigh", "AW2 T W EY1", "ˌWtwˈA"),
        ("birdhouse", "B ER1 D HH AW2 S", "bˈɜɹdhˌWs"),
        ("push", "P UH1 SH", "pˈʊʃ"),
    ]);
}

#[test]
fn a_t_between_vowels_is_a_tap() {
    check(&[
        ("city", "S IH1 T IY0", "sˈɪTi"),
        ("party", "P AA1 R T IY0", "pˈɑɹTi"),
        ("water", "W AO1 T ER0", "wˈɔTəɹ"),
        ("attack", "AH0 T AE1 K", "ətˈæk"),
        ("after", "AE1 F T ER0", "ˈæftəɹ"),
        ("button", "B AH1 T AH0 N", "bˈʌtn"),
        ("important", "IH2 M P AO1 R T AH0 N T", "ɪmpˈɔɹtᵊnt"),
    ]);
}

#[test]
fn endings_have_the_vowel_of_the_ending() {
    check(&[
        ("wanted", "W AO1 N T IH0 D", "wˈɔntᵻd"),
        ("needed", "N IY1 D AH0 D", "nˈidᵻd"),
        ("splendid", "S P L EH1 N D IH0 D", "splˈɛndɪd"),
        ("boxes", "B AA1 K S AH0 Z", "bˈɑksᵻz"),
        ("fastest", "F AE1 S T AH0 S T", "fˈæstᵻst"),
        ("taxi", "T AE1 K S IY2", "tˈæksi"),
        ("cities", "S IH1 T IY2 Z", "sˈɪTiz"),
    ]);
}

#[test]
fn a_weak_vowel_shrinks_before_n_and_l() {
    check(&[
        ("listen", "L IH1 S AH0 N", "lˈɪsᵊn"),
        ("moment", "M OW1 M AH0 N T", "mˈOmᵊnt"),
        ("little", "L IH1 T AH0 L", "lˈɪTᵊl"),
        ("travels", "T R AE1 V AH0 L Z", "tɹˈævᵊlz"),
        ("quickly", "K W IH1 K AH0 L IY0", "kwˈɪkᵊli"),
        ("barrel", "B AE1 R AH0 L", "bˈɛɹəl"),
        ("lemon", "L EH1 M AH0 N", "lˈɛmən"),
        ("belong", "B AH0 L AO1 NG", "bəlˈɔŋ"),
    ]);
}

#[test]
fn a_weak_vowel_is_i_or_schwa_by_what_follows() {
    check(&[
        ("music", "M Y UW1 Z IH0 K", "mjˈuzɪk"),
        ("public", "P AH1 B L AH0 K", "pˈʌblɪk"),
        ("stomach", "S T AH1 M AH0 K", "stˈʌmək"),
        ("finish", "F IH1 N IH0 SH", "fˈɪnɪʃ"),
        ("running", "R AH1 N IH0 NG", "ɹˈʌnɪŋ"),
        ("washington", "W AA1 SH IH0 NG T AH0 N", "wˈɑʃɪŋtᵊn"),
        ("message", "M EH1 S AH0 JH", "mˈɛsɪʤ"),
        ("active", "AE1 K T IH0 V", "ˈæktɪv"),
        ("artist", "AA1 R T IH0 S T", "ˈɑɹTɪst"),
        ("mistake", "M IH0 S T EY1 K", "məstˈAk"),
        ("office", "AO1 F IH0 S", "ˈɔfəs"),
        ("invite", "IH0 N V AY1 T", "ɪnvˈIt"),
        ("sofa", "S OW1 F AH0", "sˈOfə"),
    ]);
}

#[test]
fn the_start_of_a_word_is_lighter_than_the_dictionary_writes_it() {
    check(&[
        ("include", "IH2 N K L UW1 D", "ɪnklˈud"),
        ("introduce", "IH2 N T R AH0 D UW1 S", "ˌɪntɹədˈus"),
        ("exam", "EH0 G Z AE1 M", "ɪɡzˈæm"),
        ("advice", "AE0 D V AY1 S", "ədvˈIs"),
        ("undo", "AH0 N D UW1", "ˌʌndˈu"),
        ("announce", "AH0 N AW1 N S", "ənˈWns"),
    ]);
}

#[test]
fn a_vowel_before_r_or_a_vowel_changes() {
    check(&[
        ("carry", "K AE1 R IY0", "kˈɛɹi"),
        ("near", "N IY1 R", "nˈɪɹ"),
        ("situation", "S IH2 CH UW0 EY1 SH AH0 N", "sˌɪʧəwˈAʃən"),
        ("letter", "L EH1 T ER0", "lˈɛTəɹ"),
    ]);
}

#[test]
fn only_the_dictionarys_own_phones_are_read() {
    for name in ["", "0", "AH", "AH3", "AH00", "B1", "XX", "ah0", "AH0 "] {
        assert_eq!(Phone::read(name), None, "{name:?}");
    }
    assert!(Phone::read("NG").is_some_and(|phone| !phone.is_vowel()));
    for (index, (name, sound, symbol)) in SOUNDS.iter().enumerate() {
        assert_eq!(usize::from(*sound as u8), index, "{name} is out of order");
        assert!(symbol.chars().all(|c| super::super::tokens::id(c).is_some()), "{symbol}");
    }
}
