//! What vouches for a press of the mute hotkey, with the times Windows would give.

use eileen_contracts::core_io::UserInput;
use eileen_platform::PlatformError;
use eileen_platform::chord::Chord;

use super::{HELD_MS, Presses, chord, modifier_of};

const CTRL: usize = 0;
const ALT: usize = 1;

/// The default mute hotkey, with nothing pressed.
fn mute() -> Presses {
    Presses::new(chord("ctrl+alt+m").expect("the default"))
}

/// The default mute hotkey with its modifiers held by a device from `at` on.
fn held_from(at: u32) -> Presses {
    let mut presses = mute();
    presses.modifier_edge(CTRL, true, true, at);
    presses.modifier_edge(ALT, true, true, at);
    presses
}

#[test]
fn a_press_on_a_keyboard_toggles_mute_each_time() {
    let presses = held_from(1_000);
    assert_eq!(presses.pressed(1_200, true), UserInput::ToggleMute, "physical");
    assert_eq!(presses.pressed(1_700, true), UserInput::ToggleMute, "the modifiers stayed down");
}

#[test]
fn a_press_no_keyboard_made_can_mute_but_never_unmute() {
    assert_eq!(held_from(1_000).pressed(1_200, false), UserInput::SetMute(true), "held by hand");
    assert_eq!(mute().pressed(1_200, false), UserInput::SetMute(true), "nothing held");
}

#[test]
fn a_typed_key_does_not_vouch_for_injected_modifiers() {
    let mut presses = mute();
    presses.modifier_edge(CTRL, true, false, 1_000);
    presses.modifier_edge(ALT, true, false, 1_000);
    assert_eq!(presses.pressed(1_010, true), UserInput::SetMute(true), "the user typed an M");
    presses.modifier_edge(CTRL, true, true, 2_000);
    assert_eq!(presses.pressed(2_010, true), UserInput::SetMute(true), "Alt was still injected");
    presses.modifier_edge(ALT, true, true, 2_020);
    assert_eq!(presses.pressed(2_030, true), UserInput::ToggleMute, "now a device holds both");
}

#[test]
fn an_injected_release_lets_go_of_a_modifier_a_device_pressed() {
    let mut presses = held_from(1_000);
    presses.modifier_edge(CTRL, false, false, 1_005);
    presses.modifier_edge(CTRL, true, false, 1_008);
    assert_eq!(
        presses.pressed(1_010, true),
        UserInput::SetMute(true),
        "a hook swallowed the user's own release, and now a program holds the key"
    );
    presses.modifier_edge(CTRL, true, true, 1_020);
    assert_eq!(presses.pressed(1_030, true), UserInput::ToggleMute, "the device's next press");
}

#[test]
fn an_injected_release_cannot_hide_the_devices_own_by_claiming_a_later_time() {
    let mut presses = held_from(1_000);
    for place in [CTRL, ALT] {
        presses.modifier_edge(place, false, false, 61_000);
        presses.modifier_edge(place, false, true, 1_100);
        presses.modifier_edge(place, true, false, 1_200);
    }
    assert_eq!(presses.pressed(1_300, true), UserInput::SetMute(true), "only a program holds them");
}

#[test]
fn a_tap_let_go_before_the_message_is_judged_still_toggles() {
    let mut presses = held_from(1_000);
    presses.modifier_edge(ALT, false, true, 1_025);
    presses.modifier_edge(CTRL, false, true, 1_030);
    assert_eq!(presses.pressed(1_020, true), UserInput::ToggleMute, "down as the key was pressed");
    assert_eq!(presses.pressed(1_026, true), UserInput::SetMute(true), "Alt was up by then");
}

#[test]
fn a_second_release_does_not_move_the_first() {
    let mut presses = held_from(1_000);
    presses.modifier_edge(ALT, false, true, 1_100);
    presses.modifier_edge(ALT, false, true, 1_500);
    assert_eq!(presses.pressed(1_300, true), UserInput::SetMute(true), "it was up in between");
}

#[test]
fn modifiers_pressed_after_the_key_do_not_vouch_for_it() {
    assert_eq!(held_from(1_000).pressed(999, true), UserInput::SetMute(true), "too late");
}

#[test]
fn a_modifier_whose_release_was_missed_stops_counting() {
    let presses = held_from(1_000);
    assert_eq!(presses.pressed(1_000 + HELD_MS, true), UserInput::ToggleMute, "at the bound");
    assert_eq!(presses.pressed(1_001 + HELD_MS, true), UserInput::SetMute(true), "past it");
}

#[test]
fn the_times_may_wrap_between_the_keys() {
    let mut presses = held_from(u32::MAX - 3);
    presses.modifier_edge(CTRL, false, true, 9);
    assert_eq!(presses.pressed(5, true), UserInput::ToggleMute, "released after it");
    presses.modifier_edge(ALT, false, true, u32::MAX);
    assert_eq!(presses.pressed(5, true), UserInput::SetMute(true), "released before it");
}

#[test]
fn only_the_chords_own_modifiers_leave_the_raw_input_module() {
    let chord = Chord::parse("ctrl+alt+m").expect("a chord");
    for (code, place) in [(0x11, CTRL), (0xA3, CTRL), (0x12, ALT), (0xA4, ALT)] {
        assert_eq!(modifier_of(chord, code), Some(place), "{code:#x}");
    }
    for code in [u16::from(b'M'), 0x10, 0x5B, u16::from(b'A'), 0x0D] {
        assert_eq!(modifier_of(chord, code), None, "{code:#x}");
    }
}

#[test]
fn a_hotkey_needs_a_key_and_a_modifier_that_leaves_typing_alone() {
    for good in ["ctrl+alt+m", "win+shift+f5", "alt+space", "Shift+F13", "shift+f9"] {
        assert!(chord(good).is_ok(), "{good}");
    }
    for bad in
        ["m", "shift+m", "f13", "ctrl", "ctrl+alt", "ctrl+rshift", "", "ctrl+wibble", "ctrl+f12"]
    {
        let refused = chord(bad);
        assert!(
            matches!(refused, Err(PlatformError::Invalid { what: "hotkey", .. })),
            "{bad}: {refused:?}"
        );
    }
}
