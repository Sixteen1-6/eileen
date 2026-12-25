//! Texts and lists that keep to their room.

use eileen_contracts::tools::ResultBudget;
use eileen_stdx::rng::CoreRng;

use super::Maker;
use crate::tools::fit::{name, quoted, room, several, shares, text, written};
use crate::tools::trouble::Trouble;

#[test]
fn the_room_of_a_text_is_what_the_budget_counts_for_it() {
    let letters = (0..=0x2100_u32).chain([0xfeff, 0xfffd, 0x1_f642, 0x10_ffff]);
    for letter in letters.filter_map(char::from_u32) {
        let text = letter.to_string();
        assert_eq!(room(&text) + 2, written(&text), "{letter:?}");
        let json = serde_json::to_string(&text).unwrap();
        assert_eq!(written(&text).div_ceil(2), ResultBudget::count(&json), "{letter:?}");
    }
}

#[test]
fn a_text_that_is_too_long_keeps_its_start_and_its_end() {
    let long = "The plan. ".repeat(30) + "It worked.";
    assert_eq!(text(&long, room(&long)), long);
    let cut = text(&long, room(&long) - 1);
    let (start, rest) = cut.split_once(" [... ").unwrap();
    let (left_out, end) = rest.split_once(" characters left out ...] ").unwrap();
    assert!(start.starts_with("The plan. The plan.") && end.ends_with("The plan. It worked."));
    assert_eq!(start.len() + left_out.parse::<usize>().unwrap() + end.len(), long.len());
    assert!(start.len().abs_diff(end.len()) <= 1, "{cut}");
    assert_eq!(name("/home/me/projects/notes", 12), "/home…notes");
    // In little room the text itself says more than how much of it is left out.
    assert!(text(&long, 70).contains(" characters left out "));
    assert_eq!(text(&long, 69), name(&long, 69));
    assert_eq!(text(&long, 30), "The plan. The …an. It worked.");
    assert_eq!((text(&long, 2).as_str(), text(&long, 1).as_str()), ("…", ""));
}

#[test]
fn no_text_takes_more_than_its_room() {
    let mut make = Maker(CoreRng::from_seed(7));
    for _ in 0..200 {
        let words = make.text();
        for most in (0..70).chain([200, 1_000, room(&words)]) {
            for cut in [text(&words, most), name(&words, most)] {
                assert!(room(&cut) <= most, "{most}: {cut:?}");
                assert_eq!(cut == words, room(&words) <= most, "{most}: {words:?}");
            }
        }
    }
}

#[test]
fn a_quoted_text_is_cut_like_any_other_and_a_list_of_names_between_them() {
    assert_eq!(quoted("/home/me/projects/notes", 27), "\"/home/me/projects/notes\"");
    assert_eq!(quoted("/home/me/projects/notes", 26), "\"/home/me/p…ects/notes\"");
    // Each quote in it takes four, and an escape is left whole or left out.
    assert_eq!(quoted("a\"\"\"\"b", 15), r#""a\"…b""#);
    assert_eq!(quoted("a\"\"\"\"b", 11), r#""a…b""#);
    let names = ["one", "two", "three", "four"].map(str::to_owned);
    assert_eq!(several(&names, 21), "one, two, three, four");
    assert_eq!(several(&names, 20), "one, …, four");
    let mut make = Maker(CoreRng::from_seed(9));
    for _ in 0..200 {
        let words = make.text();
        for most in (6..70).chain([200, 1_000]) {
            let cut = quoted(&words, most);
            assert!(room(&cut) <= most, "{most}: {cut}");
            assert_eq!(cut == format!("{words:?}"), room(&format!("{words:?}")) <= most, "{most}");
        }
    }
}

#[test]
fn an_error_that_names_many_computers_keeps_to_its_room() {
    let known: Vec<_> = (0..500).map(|number| format!("computer {number}")).collect();
    let words = Trouble::NoMachine { asked: "x".repeat(5_000), known }.to_string();
    assert!(words.contains("\"computer 0\"") && words.contains("\"computer 499\""), "{words}");
    assert!(room(&words) <= 300 + 1_600 + 60, "{}", room(&words));
}

#[test]
fn who_wants_little_gets_it_all_and_the_others_get_the_same() {
    assert_eq!(shares(&[50, 5, 70, 10], 75), [30, 5, 30, 10]);
    assert_eq!(shares(&[50, 5], 100), [50, 5]);
    assert_eq!(shares(&[9, 9, 9], 10), [3, 3, 4]);
    assert_eq!(shares(&[4, 4], 0), [0, 0]);
    assert_eq!(shares(&[], 10), [0_usize; 0]);
}
