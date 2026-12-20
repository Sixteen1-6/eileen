//! What vouches for a press of the mute hotkey, with the times Raw Input would give.

use eileen_contracts::core_io::UserInput;
use eileen_platform::PlatformError;
use eileen_platform::chord::Chord;

use super::{HELD_MS, Part, Presses, REPEAT_MS, chord};
use crate::edges::VOUCH_MS;

const CTRL: Part = Part::Modifier(0);
const ALT: Part = Part::Modifier(1);

/// The default mute hotkey, with nothing pressed.
fn mute() -> Presses {
    Presses::new(chord("ctrl+alt+m").expect("the default"))
}

/// Presses the chord from a device, its key at `at`.
fn press(presses: &mut Presses, at: u32) {
    presses.key_edge(CTRL, true, true, at.wrapping_sub(300));
    presses.key_edge(ALT, true, true, at.wrapping_sub(200));
    presses.key_edge(Part::Key, true, true, at);
}

#[test]
fn a_press_a_device_made_toggles_mute() {
    let mut presses = mute();
    press(&mut presses, 1_000);
    assert_eq!(presses.pressed(1_000, false), UserInput::ToggleMute, "physical");
    presses.key_edge(Part::Key, false, true, 1_080);
    presses.key_edge(Part::Key, true, true, 1_500);
    assert_eq!(presses.pressed(1_501, false), UserInput::ToggleMute, "the modifiers stayed down");
}

#[test]
fn an_injected_chord_can_mute_but_never_unmute() {
    let mut presses = mute();
    assert_eq!(presses.pressed(1_000, false), UserInput::SetMute(true), "no key at all");
    presses.key_edge(CTRL, true, false, 2_000);
    presses.key_edge(ALT, true, false, 2_000);
    presses.key_edge(Part::Key, true, false, 2_000);
    assert_eq!(presses.pressed(2_000, false), UserInput::SetMute(true), "every key injected");
}

#[test]
fn a_typed_key_does_not_vouch_for_injected_modifiers() {
    let mut presses = mute();
    presses.key_edge(CTRL, true, false, 1_000);
    presses.key_edge(ALT, true, false, 1_000);
    presses.key_edge(Part::Key, true, true, 1_010);
    assert_eq!(presses.pressed(1_010, false), UserInput::SetMute(true), "the user typed an M");
    presses.key_edge(CTRL, true, true, 2_000);
    presses.key_edge(Part::Key, true, true, 2_010);
    assert_eq!(presses.pressed(2_010, false), UserInput::SetMute(true), "Alt was still injected");
}

#[test]
fn an_injected_release_does_not_take_a_held_modifier_away() {
    let mut presses = mute();
    presses.key_edge(CTRL, true, true, 1_000);
    presses.key_edge(ALT, true, true, 1_000);
    presses.key_edge(CTRL, false, false, 1_005);
    presses.key_edge(Part::Key, true, true, 1_010);
    assert_eq!(presses.pressed(1_010, false), UserInput::ToggleMute, "the device still holds it");
}

#[test]
fn a_released_modifier_no_longer_vouches() {
    let mut presses = mute();
    press(&mut presses, 1_000);
    assert_eq!(presses.pressed(1_000, false), UserInput::ToggleMute, "the first press");
    presses.key_edge(ALT, false, true, 1_050);
    presses.key_edge(Part::Key, true, true, 1_100);
    assert_eq!(presses.pressed(1_100, false), UserInput::SetMute(true), "Alt is up");
}

#[test]
fn a_tap_let_go_before_the_message_is_handled_still_toggles() {
    let mut presses = mute();
    press(&mut presses, 1_000);
    presses.key_edge(Part::Key, false, true, 1_020);
    presses.key_edge(ALT, false, true, 1_025);
    presses.key_edge(CTRL, false, true, 1_030);
    assert_eq!(presses.pressed(1_001, false), UserInput::ToggleMute, "held as the key went down");
}

#[test]
fn a_modifier_whose_release_was_missed_stops_counting() {
    let mut presses = mute();
    presses.key_edge(CTRL, true, true, 1_000);
    presses.key_edge(ALT, true, true, 1_000);
    presses.key_edge(Part::Key, true, true, 1_000 + HELD_MS);
    assert_eq!(presses.pressed(1_000 + HELD_MS, false), UserInput::ToggleMute, "at the bound");
    presses.key_edge(Part::Key, false, true, 1_000 + HELD_MS);
    presses.key_edge(Part::Key, true, true, 1_001 + HELD_MS);
    assert_eq!(presses.pressed(1_001 + HELD_MS, false), UserInput::SetMute(true), "past it");
}

#[test]
fn a_press_vouches_once_and_only_just_before_its_message() {
    let mut presses = mute();
    press(&mut presses, 1_000);
    assert_eq!(presses.pressed(1_001, false), UserInput::ToggleMute, "the press");
    assert_eq!(presses.pressed(1_002, false), UserInput::SetMute(true), "a message riding on it");
    press(&mut presses, 5_000);
    assert_eq!(presses.pressed(5_001 + VOUCH_MS, false), UserInput::SetMute(true), "too late");
    press(&mut presses, 9_000);
    assert_eq!(presses.pressed(9_000, true), UserInput::SetMute(true), "sent by another thread");
    assert_eq!(presses.pressed(9_001, false), UserInput::SetMute(true), "which spent the press");
}

#[test]
fn two_quick_presses_toggle_twice_when_both_are_read_late() {
    let mut presses = mute();
    press(&mut presses, 1_000);
    presses.key_edge(Part::Key, false, true, 1_020);
    press(&mut presses, 1_030);
    assert_eq!(presses.pressed(1_000, false), UserInput::ToggleMute, "the first");
    assert_eq!(presses.pressed(1_030, false), UserInput::ToggleMute, "the second");
}

#[test]
fn a_key_held_down_is_one_press() {
    let mut presses = mute();
    press(&mut presses, 1_000);
    for at in [1_250, 1_280, 1_310, 1_340, 1_370] {
        presses.key_edge(Part::Key, true, true, at);
    }
    assert_eq!(presses.pressed(1_000, false), UserInput::ToggleMute, "its repeats read first");
    presses.key_edge(Part::Key, true, true, 1_400);
    assert_eq!(presses.pressed(1_401, false), UserInput::SetMute(true), "a message on a repeat");
}

#[test]
fn a_key_whose_release_was_missed_can_be_pressed_again() {
    let mut presses = mute();
    press(&mut presses, 1_000);
    assert_eq!(presses.pressed(1_000, false), UserInput::ToggleMute, "then the screen locks");
    press(&mut presses, 1_001 + REPEAT_MS);
    assert_eq!(presses.pressed(1_001 + REPEAT_MS, false), UserInput::ToggleMute, "a new press");
}

#[test]
fn a_key_is_matched_only_to_the_chords_own_parts() {
    let chord = Chord::parse("ctrl+alt+m").expect("a chord");
    for (code, part) in [(0x11, 0), (0xA3, 0), (0x12, 1), (0xA4, 1)] {
        assert_eq!(Part::of(chord, code), Some(Part::Modifier(part)), "{code:#x}");
    }
    assert_eq!(Part::of(chord, u16::from(b'M')), Some(Part::Key), "its key");
    for code in [0x10, 0x5B, u16::from(b'A'), 0x0D] {
        assert_eq!(Part::of(chord, code), None, "{code:#x} is no part of it");
    }
}

#[test]
fn a_hotkey_needs_a_key_and_a_modifier_that_leaves_typing_alone() {
    for good in ["ctrl+alt+m", "win+shift+f5", "alt+space", "F13", "shift+f9"] {
        assert!(chord(good).is_ok(), "{good}");
    }
    for bad in
        ["m", "shift+m", "enter", "ctrl", "ctrl+alt", "ctrl+rshift", "", "ctrl+wibble", "ctrl+f12"]
    {
        let refused = chord(bad);
        assert!(
            matches!(refused, Err(PlatformError::Invalid { what: "hotkey", .. })),
            "{bad}: {refused:?}"
        );
    }
}
