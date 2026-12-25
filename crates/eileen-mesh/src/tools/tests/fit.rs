//! Texts and lists that keep to their room.

use eileen_contracts::tools::ResultBudget;
use eileen_stdx::rng::CoreRng;

use super::Maker;
use crate::tools::fit::{name, room, shares, written};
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
fn a_path_that_is_too_long_keeps_its_start_and_its_end() {
    assert_eq!(name("/home/me/projects/notes", 23), "/home/me/projects/notes");
    assert_eq!(name("/home/me/projects/notes", 22), "/home/me/p…ects/notes");
    assert_eq!(name("/home/me/projects/notes", 12), "/home…notes");
}

#[test]
fn no_text_takes_more_than_its_room() {
    let mut make = Maker(CoreRng::from_seed(7));
    for _ in 0..200 {
        let words = make.text();
        for most in (0..70).chain([200, 1_000, room(&words)]) {
            let cut = name(&words, most);
            assert!(room(&cut) <= most, "{most}: {cut:?}");
            assert_eq!(cut == words, room(&words) <= most, "{most}: {words:?}");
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
