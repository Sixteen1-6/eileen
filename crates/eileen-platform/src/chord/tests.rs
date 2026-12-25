//! Tests of the chord grammar and the events that press a chord.

use proptest::prelude::*;

use super::{Chord, ChordError, MAX_CHORD_BYTES, MODIFIERS, Modifiers};
use crate::{InputEvent, VirtualKey};

fn chord(text: &str) -> Chord {
    Chord::parse(text).unwrap_or_else(|error| panic!("{text:?}: {error}"))
}

#[test]
fn reads_every_spelling_of_a_chord_as_one_chord() {
    for text in ["ctrl+s", "Ctrl+S", " ctrl + s ", "control+s", "CONTROL+s"] {
        assert_eq!(chord(text), chord("ctrl+s"), "{text:?}");
    }
    let full = chord("Win + Shift + Alt + Ctrl + Page_Down");
    assert_eq!(full.to_string(), "ctrl+alt+shift+win+pagedown", "canonical order");
    assert_eq!(chord("super+e"), chord("win+e"), "super");
    assert_eq!(chord("meta+e"), chord("logo+e"), "meta and logo");
}

#[test]
fn names_keys_by_word_character_and_number() {
    let cases = [
        ("a", 0x41),
        ("Z", 0x5A),
        ("7", 0x37),
        ("f1", 0x70),
        ("F24", 0x87),
        ("enter", 0x0D),
        ("return", 0x0D),
        ("del", 0x2E),
        ("page down", 0x22),
        ("pgdn", 0x22),
        ("esc", 0x1B),
        ("num0", 0x60),
        ("decimal", 0x6E),
        ("plus", 0xBB),
        ("=", 0xBB),
        ("-", 0xBD),
        ("/", 0xBF),
        ("rctrl", 0xA3),
        ("media_play_pause", 0xB3),
    ];
    for (text, code) in cases {
        assert_eq!(chord(text).key(), VirtualKey(code), "{text:?}");
        assert_eq!(chord(text).modifiers(), Modifiers::NONE, "{text:?} has no modifier");
    }
}

#[test]
fn presses_the_last_modifier_as_the_key_when_no_other_key_follows() {
    assert_eq!(chord("alt").key(), VirtualKey(0x12), "alt alone");
    assert!(chord("alt").modifiers().is_empty(), "alt alone holds nothing");
    assert_eq!(chord("win").key(), VirtualKey(0x5B), "the Start menu");
    let ctrl_shift = chord("ctrl+shift");
    assert_eq!(ctrl_shift.key(), VirtualKey(0x10), "shift is the key");
    assert_eq!(ctrl_shift.modifiers(), Modifiers::CTRL, "ctrl is held");
    assert_eq!(ctrl_shift.to_string(), "ctrl+shift", "written back");
}

#[test]
fn refuses_text_that_is_not_one_chord() {
    let cases = [
        ("", ChordError::EmptyPart),
        ("+", ChordError::EmptyPart),
        ("ctrl+", ChordError::EmptyPart),
        ("ctrl++", ChordError::EmptyPart),
        ("ctrl+ctrl+s", ChordError::RepeatedModifier),
        ("ctrl+control+s", ChordError::RepeatedModifier),
        ("s+ctrl", ChordError::ModifierAfterKey),
        ("a+b", ChordError::SecondKey),
        ("ctrl+k ctrl+c", ChordError::UnknownKey),
        ("f25", ChordError::UnknownKey),
        ("f0", ChordError::UnknownKey),
        ("hyper+s", ChordError::UnknownKey),
        ("é", ChordError::UnknownKey),
        ("rctrl+c", ChordError::SecondKey),
    ];
    for (text, error) in cases {
        assert_eq!(Chord::parse(text), Err(error), "{text:?}");
    }
    let long = format!("ctrl+{}", " ".repeat(MAX_CHORD_BYTES));
    assert_eq!(Chord::parse(&long), Err(ChordError::TooLong), "bounded before it is read");
}

#[test]
fn presses_modifiers_first_and_releases_them_in_reverse() {
    let down = |code| InputEvent::Key { key: VirtualKey(code), down: true };
    let up = |code| InputEvent::Key { key: VirtualKey(code), down: false };
    assert_eq!(
        chord("shift+ctrl+t").events(),
        [down(0x11), down(0x10), down(0x54), up(0x54), up(0x10), up(0x11)],
        "ctrl, then shift, then T"
    );
    assert_eq!(chord("enter").events(), [down(0x0D), up(0x0D)], "a key alone");
}

#[test]
fn reads_the_key_names_hotkey_libraries_write() {
    let cases = [
        ("Control+KeyM", "ctrl+m"),
        ("CmdOrCtrl+Digit1", "ctrl+1"),
        ("Option+ArrowUp", "alt+up"),
        ("Super+ArrowRight", "win+right"),
        ("Numpad0", "num0"),
        ("NumpadDecimal", "decimal"),
        ("NumpadEnter", "enter"),
        ("ControlLeft", "lctrl"),
        ("MetaRight", "rwin"),
        ("ctrl+Equal", "ctrl+plus"),
    ];
    for (text, canonical) in cases {
        assert_eq!(chord(text).to_string(), canonical, "{text:?}");
    }
    for text in ["Key", "KeyMM", "Digit10", "Arrow", "Numpad", "NumpadX1"] {
        assert_eq!(Chord::parse(text), Err(ChordError::UnknownKey), "{text:?}");
    }
}

/// `lwin` and `metaleft` are the code the Win modifier presses, written back as `win`, so a
/// chord holding Win with one of them as its key names the Win key twice. It was read as such a
/// chord, which wrote back as `shift+win+win` and did not read back (#1188).
#[test]
fn refuses_the_win_key_named_as_the_key_while_win_is_held() {
    let cases = ["win+lwin", "Win + Shift + L Win", "super+MetaLeft", "win+ctrl+lwin"];
    for text in cases {
        assert_eq!(Chord::parse(text), Err(ChordError::RepeatedModifier), "{text:?}");
    }
    for text in ["shift+lwin", "ctrl+metaleft"] {
        let read = chord(text);
        assert_eq!(read.key(), VirtualKey(0x5B), "{text:?} presses the Win key");
        assert_eq!(Chord::parse(&read.to_string()), Ok(read), "{text:?} reads back");
    }
    let right = chord("win+rwin");
    assert_eq!(Chord::parse(&right.to_string()), Ok(right), "the right Win key is its own key");
}

#[test]
fn holds_a_modifier_once_when_it_is_the_key() {
    let ctrl = chord("ctrl");
    assert_eq!(ctrl.holding(Modifiers::CTRL), ctrl, "not ctrl+ctrl");
    let held = ctrl.holding(Modifiers::CTRL.with(Modifiers::ALT));
    assert_eq!(held.to_string(), "alt+ctrl", "the other modifier is held");
    assert_eq!(Chord::parse(&held.to_string()), Ok(held), "and reads back");
}

/// Chord text: modifier and key words, joined by `+`, or any text.
fn chord_text() -> impl Strategy<Value = String> {
    let word = prop::sample::select(vec![
        "ctrl", "alt", "shift", "win", "l", "r", "x", "esc", "delete", "decimal", "end", "f4",
        "f13", "m", "y", "b", "enter", "rctrl", "rwin", "lwin", "", " ",
    ]);
    prop_oneof![
        prop::collection::vec(word, 0..6).prop_map(|words| words.join("+")),
        any::<String>(),
    ]
}

proptest! {
    #[test]
    fn no_text_panics_and_every_chord_reads_back_canonically(text in chord_text()) {
        let Ok(parsed) = Chord::parse(&text) else { return Ok(()) };
        let written = parsed.to_string();
        prop_assert_eq!(Chord::parse(&written), Ok(parsed), "{} read back", written);
        let events = parsed.events();
        let pressed = u32::try_from(events.len()).unwrap();
        prop_assert_eq!(pressed, 2 * (parsed.modifiers().len() + 1), "every key let go");
    }

    #[test]
    fn a_chord_holding_another_modifier_reads_back(text in chord_text(), extra in 0_usize..4) {
        let Ok(parsed) = Chord::parse(&text) else { return Ok(()) };
        let (modifier, _, _) = MODIFIERS[extra];
        let more = parsed.holding(modifier);
        prop_assert_eq!(Chord::parse(&more.to_string()), Ok(more), "{} read back", more);
    }
}
