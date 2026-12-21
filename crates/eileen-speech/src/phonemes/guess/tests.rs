use super::*;
use crate::phonemes::arpabet::phonemes;

const EXCERPT: &str = include_str!("../../../tests/fixtures/cmudict-excerpt.dict");

fn phones(text: &str) -> Vec<Phone> {
    text.split_ascii_whitespace().map(|name| Phone::read(name).unwrap()).collect()
}

fn learned(text: &str) -> Guesser {
    Guesser::learn(&Lexicon::read(text).unwrap())
}

#[test]
fn each_letter_is_lined_up_with_what_it_says() {
    let chances = Chances::of(&lined_up(&Lexicon::read(EXCERPT).unwrap()));
    for (word, said, expected) in [
        ("phone", "F OW1 N", "p:F h: o:OW n:N e:"),
        ("use", "Y UW1 Z", "u:Y+UW s:Z e:"),
        ("light", "L AY1 T", "l:L i:AY g: h: t:T"),
        ("back", "B AE1 K", "b:B a:AE c:K k:"),
    ] {
        let mut read = Vec::new();
        chances.line_up(word, &phones(said), &mut Vec::new(), &mut read);
        assert_eq!(read.pop(), Some(Pair::new(END, &[])));
        let shown: Vec<String> = read
            .iter()
            .map(|pair| {
                let said: Vec<String> =
                    pair.phones().map(|p| format!("{:?}", p.sound).to_uppercase()).collect();
                format!("{}:{}", char::from(pair.letter), said.join("+"))
            })
            .collect();
        assert_eq!(shown.join(" "), expected);
    }
}

#[test]
fn a_new_word_is_said_like_words_spelled_like_it() {
    let guesser = learned(EXCERPT);
    for (word, expected) in [
        ("blick", "blˈɪk"),
        ("trank", "tɹˈæŋk"),
        ("gort", "ɡˈɔɹt"),
        ("shub", "ʃˈʌb"),
        ("quint", "kwˈɪnt"),
        ("spinning", "spˈɪnɪŋ"),
        ("hatter", "hˈæTəɹ"),
        ("sanding", "sˈændɪŋ"),
    ] {
        assert_eq!(phonemes(&guesser.guess(word).unwrap(), word), expected);
    }
}

/// On the whole dictionary 69 of 100 words it has not seen get the right sounds
/// (docs/wp/WP4-voice.md). The excerpt has 1 word in 70, so here a third is expected.
#[test]
fn words_it_has_not_seen_are_often_right() {
    let (mut kept, mut held) = (String::new(), Vec::new());
    let plain = |word: &str| word.len() > 1 && word.bytes().all(|b| b.is_ascii_lowercase());
    for (at, line) in EXCERPT.lines().enumerate() {
        match line.split_once(' ') {
            Some((word, said)) if at % 10 == 0 && plain(word) => held.push((word, phones(said))),
            Some(_) | None => kept.extend([line, "\n"]),
        }
    }
    let guesser = learned(&kept);
    let sounds = |phones: &[Phone]| phones.iter().map(|phone| phone.sound).collect::<Vec<_>>();
    let right = held
        .iter()
        .filter(|(word, said)| guesser.guess(word).is_some_and(|g| sounds(&g) == sounds(said)));
    let right = right.count();
    assert!(right * 10 >= held.len() * 3, "{right} of {}", held.len());
}

#[test]
fn every_guess_has_one_full_stress() {
    let guesser = learned(EXCERPT);
    let long = "strength".repeat(20);
    for word in ["a", "aeiou", "qqqa", "xkcdy", "frobnicate", "yyyyyyyyyy", long.as_str()] {
        let guess = guesser.guess(word).unwrap();
        let full = guess.iter().filter(|phone| phone.stress == Stress::Primary);
        assert_eq!(full.count(), 1, "{word}");
        assert!(guess.len() <= 2 * MAX_LETTERS, "{word}");
    }
    for (said, expected) in [
        ("AH0 B AW2 T", Some("AH0 B AW1 T")),
        ("L AH0 N AH0", Some("L AH1 N AH0")),
        ("B EY1 S B AO1 L", Some("B EY1 S B AO2 L")),
        ("S T", None),
        ("", None),
    ] {
        let mut said = phones(said);
        let bears = stress(&mut said);
        assert_eq!(bears.then_some(said), expected.map(phones));
    }
}

#[test]
fn a_letter_the_dictionary_never_had_is_silent() {
    let guesser = learned("ab AE1 B\nba B AA1\n");
    assert_eq!(guesser.guess("azb"), guesser.guess("ab"));
    assert_eq!(guesser.guess("zzz"), None);
}

/// What follows a context the dictionary has shown adds up to a whole.
#[test]
fn the_odds_after_any_context_add_up_to_one() {
    let guesser = learned(EXCERPT);
    let all = 1..u16::try_from(guesser.pairs.len()).unwrap() + 1;
    let mut odds = Vec::new();
    for level in &guesser.levels {
        for (context, _, _) in level.contexts.iter().step_by(97) {
            guesser.odds(*context, &all, &mut odds);
            let sum: f64 = odds.iter().sum();
            assert!((sum - 1.0).abs() < 1e-9, "{context:x}: {sum}");
        }
    }
    // By hand: the 4 pairs were seen 10 times, and "b" 2 of them. The context of a first "a" is
    // the same at three lengths: "b" came after it twice and "d" once.
    let guesser = learned("ab AE1 B\nabd AE1 B D\nad AE1 D\n");
    let numbered =
        |name: u8, said: &str| number(&guesser.pairs, Pair::new(name, &phones(said))).unwrap();
    let (a, b) = (numbered(b'a', "AE1"), numbered(b'b', "B"));
    guesser.odds(follow(0, a), &(b..b + 1), &mut odds);
    let mut expected = (2.0 + 4.0 * 0.25) / (10.0 + 4.0);
    for _ in 0..3 {
        expected = (2.0 + 2.0 * expected) / (3.0 + 2.0);
    }
    assert!((odds[0] - expected).abs() < 1e-9, "{} is not {expected}", odds[0]);
}

#[test]
fn the_order_of_the_dictionary_changes_nothing() {
    let lines: Vec<&str> = EXCERPT.lines().filter(|line| !line.contains('(')).collect();
    let backwards: Vec<&str> = lines.iter().rev().copied().collect();
    let (one, other) = (learned(&lines.join("\n")), learned(&backwards.join("\n")));
    for word in ["frobnicate", "kettleman", "dreck", "wenton", "tranner"] {
        assert_eq!(one.guess(word), other.guess(word), "{word}");
    }
}
