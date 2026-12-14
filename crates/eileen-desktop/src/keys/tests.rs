//! Tests of the chord grammar, the events and the key policy.

use eileen_contracts::config::{DictationConfig, HotkeysConfig};
use eileen_contracts::jobs::Tier;
use eileen_platform::{InputEvent, VirtualKey};
use proptest::prelude::*;

use super::{Blocked, Chord, ChordError, HotkeyRole, KeyPolicy, KeyVerdict, Modifiers};

fn chord(text: &str) -> Chord {
    Chord::parse(text).unwrap_or_else(|error| panic!("{text:?}: {error}"))
}

fn defaults() -> KeyPolicy {
    KeyPolicy::new(&HotkeysConfig::default(), &DictationConfig::default())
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
    let long = format!("ctrl+{}", " ".repeat(super::MAX_CHORD_BYTES));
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
fn refuses_the_combos_windows_reserves_with_or_without_extra_modifiers() {
    let policy = defaults();
    let cases = [
        ("win+l", Blocked::LockScreen),
        ("WIN+shift+l", Blocked::LockScreen),
        ("win+r", Blocked::RunDialog),
        ("win+x", Blocked::QuickLinkMenu),
        ("ctrl+shift+esc", Blocked::TaskManager),
        ("ctrl+alt+shift+escape", Blocked::TaskManager),
        ("win+ctrl+shift+b", Blocked::GraphicsReset),
        ("ctrl+alt+del", Blocked::SecureAttention),
        ("ctrl+alt+delete", Blocked::SecureAttention),
        ("ctrl+alt+shift+delete", Blocked::SecureAttention),
        ("ctrl+alt+decimal", Blocked::SecureAttention),
        ("ctrl+alt+end", Blocked::SecureAttention),
    ];
    for (text, blocked) in cases {
        for opened in [false, true] {
            let verdict = policy.verdict(chord(text), opened);
            assert_eq!(verdict, KeyVerdict::Blocked(blocked), "{text:?}, opened {opened}");
            assert_eq!(verdict.tier(Tier::Reversible), Tier::Blocked, "{text:?} tier");
        }
    }
}

#[test]
fn leaves_neighbours_of_the_reserved_combos_alone() {
    let policy = defaults();
    for text in [
        "l",
        "ctrl+l",
        "alt+l",
        "win",
        "win+e",
        "win+left",
        "ctrl+esc",
        "shift+esc",
        "ctrl+del",
        "alt+del",
        "ctrl+alt+b",
        "ctrl+shift+b",
        "ctrl+s",
        "enter",
        "alt+tab",
    ] {
        assert_eq!(policy.verdict(chord(text), false), KeyVerdict::Ordinary, "{text:?}");
    }
}

#[test]
fn refuses_every_hotkey_eileen_registered_with_the_approve_chord_included() {
    let hotkeys = HotkeysConfig {
        approve: Some("ctrl+alt+y".to_owned()),
        deny: Some("ctrl+alt+n".to_owned()),
        hands_off: Some("ctrl+alt+h".to_owned()),
        dictation: Some("f13".to_owned()),
        ..HotkeysConfig::default()
    };
    let policy = KeyPolicy::new(&hotkeys, &DictationConfig::default());
    let cases = [
        ("ctrl+alt+m", HotkeyRole::Mute),
        ("ctrl+alt+shift+m", HotkeyRole::Mute),
        ("ctrl+alt+shift+b", HotkeyRole::Report),
        ("ctrl+alt+y", HotkeyRole::Approve),
        ("ctrl+alt+win+y", HotkeyRole::Approve),
        ("ctrl+alt+n", HotkeyRole::Deny),
        ("ctrl+alt+h", HotkeyRole::HandsOff),
        ("f13", HotkeyRole::Dictation),
        ("shift+f13", HotkeyRole::Dictation),
    ];
    for (text, role) in cases {
        let verdict = policy.verdict(chord(text), true);
        assert_eq!(verdict, KeyVerdict::Blocked(Blocked::EileenHotkey(role)), "{text:?}");
    }
    assert_eq!(policy.verdict(chord("alt+y"), true), KeyVerdict::Ordinary, "fewer modifiers");
    assert!(policy.unreadable().is_empty(), "every hotkey was read");
}

#[test]
fn takes_the_dictation_key_from_dictation_before_the_hotkey() {
    let hotkeys = HotkeysConfig { dictation: Some("f13".to_owned()), ..HotkeysConfig::default() };
    let dictation = DictationConfig { key: Some("rctrl".to_owned()), ..DictationConfig::default() };
    let policy = KeyPolicy::new(&hotkeys, &dictation);
    let dictating = KeyVerdict::Blocked(Blocked::EileenHotkey(HotkeyRole::Dictation));
    for text in ["rctrl", "lctrl", "ctrl", "shift+rctrl"] {
        assert_eq!(policy.verdict(chord(text), true), dictating, "{text:?}: either Ctrl key");
    }
    assert_eq!(policy.verdict(chord("f13"), true), KeyVerdict::Ordinary, "the hotkey is unused");
    assert_eq!(policy.verdict(chord("ctrl+c"), true), dictating, "holding Ctrl presses it");
    assert_eq!(policy.verdict(chord("alt+c"), true), KeyVerdict::Ordinary, "no Ctrl held");
}

#[test]
fn raises_every_chord_to_tier_two_while_a_hotkey_cannot_be_read() {
    let hotkeys = HotkeysConfig {
        approve: Some("ctrl+alt+oem_3".to_owned()),
        deny: Some(String::new()),
        ..HotkeysConfig::default()
    };
    let policy = KeyPolicy::new(&hotkeys, &DictationConfig::default());
    assert_eq!(policy.unreadable(), [HotkeyRole::Approve, HotkeyRole::Deny], "listed");
    let muted = KeyVerdict::Blocked(Blocked::EileenHotkey(HotkeyRole::Mute));
    assert_eq!(policy.verdict(chord("ctrl+alt+m"), true), muted, "mute still refused");
    let verdict = policy.verdict(chord("ctrl+s"), true);
    assert_eq!(verdict, KeyVerdict::UnreadableHotkey, "any chord might be the approve chord");
    assert_eq!(verdict.tier(Tier::Reversible), Tier::Consequential, "tier 2");
    assert_eq!(defaults().verdict(chord("ctrl+s"), true), KeyVerdict::Ordinary, "readable");
}

#[test]
fn counts_a_held_modifier_as_a_pressed_key() {
    let dictating = KeyVerdict::Blocked(Blocked::EileenHotkey(HotkeyRole::Dictation));
    let on = |key: &str| {
        let dictation = DictationConfig { key: Some(key.to_owned()), ..DictationConfig::default() };
        KeyPolicy::new(&HotkeysConfig::default(), &dictation)
    };
    for text in ["ctrl+c", "lctrl", "ctrl+shift+t"] {
        assert_eq!(on("lctrl").verdict(chord(text), true), dictating, "{text:?} on left Ctrl");
    }
    for text in ["shift+a", "ctrl+shift", "shift+ctrl", "shift"] {
        assert_eq!(on("shift").verdict(chord(text), true), dictating, "{text:?} on Shift");
    }
    assert_eq!(on("shift").verdict(chord("ctrl+a"), true), KeyVerdict::Ordinary, "no Shift");
    let both = HotkeysConfig { hands_off: Some("ctrl+alt".to_owned()), ..HotkeysConfig::default() };
    let policy = KeyPolicy::new(&both, &DictationConfig::default());
    let hands_off = KeyVerdict::Blocked(Blocked::EileenHotkey(HotkeyRole::HandsOff));
    for text in ["ctrl+alt", "alt+ctrl", "ctrl+alt+s"] {
        assert_eq!(policy.verdict(chord(text), true), hands_off, "{text:?}, either order");
    }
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

#[test]
fn holds_a_modifier_once_when_it_is_the_key() {
    let ctrl = chord("ctrl");
    assert_eq!(ctrl.holding(Modifiers::CTRL), ctrl, "not ctrl+ctrl");
    let held = ctrl.holding(Modifiers::CTRL.with(Modifiers::ALT));
    assert_eq!(held.to_string(), "alt+ctrl", "the other modifier is held");
    assert_eq!(Chord::parse(&held.to_string()), Ok(held), "and reads back");
}

#[test]
fn closes_only_windows_the_job_opened() {
    let policy = defaults();
    let refused = KeyVerdict::Blocked(Blocked::CloseUnopenedWindow);
    assert_eq!(policy.verdict(chord("alt+f4"), false), refused, "someone else's window");
    assert_eq!(policy.verdict(chord("shift+alt+f4"), false), refused, "extra modifier");
    assert_eq!(policy.verdict(chord("alt+f4"), true), KeyVerdict::Ordinary, "its own window");
    assert_eq!(policy.verdict(chord("ctrl+f4"), false), KeyVerdict::Ordinary, "a tab");
}

#[test]
fn raises_shift_delete_to_tier_two() {
    let policy = defaults();
    for text in ["shift+delete", "shift+del", "ctrl+shift+delete"] {
        let verdict = policy.verdict(chord(text), true);
        assert_eq!(verdict, KeyVerdict::PermanentDelete, "{text:?}");
        assert_eq!(verdict.tier(Tier::Reversible), Tier::Consequential, "{text:?} tier");
        assert_eq!(verdict.tier(Tier::Blocked), Tier::Blocked, "never lowers a tier");
    }
    assert_eq!(policy.verdict(chord("delete"), true), KeyVerdict::Ordinary, "plain Delete");
    assert_eq!(KeyVerdict::Ordinary.tier(Tier::Reversible), Tier::Reversible, "base kept");
}

/// Chord text: modifier and key words, joined by `+`, or any text.
fn chord_text() -> impl Strategy<Value = String> {
    let word = prop::sample::select(vec![
        "ctrl", "alt", "shift", "win", "l", "r", "x", "esc", "delete", "decimal", "end", "f4",
        "f13", "m", "y", "b", "enter", "rctrl", "rwin", "", " ",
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
    fn another_modifier_never_lowers_a_tier(text in chord_text(), extra in 0_usize..4) {
        let Ok(parsed) = Chord::parse(&text) else { return Ok(()) };
        let (modifier, _, _) = super::MODIFIERS[extra];
        let more = parsed.holding(modifier);
        prop_assert_eq!(Chord::parse(&more.to_string()), Ok(more), "{} read back", more);
        let policy = defaults();
        for opened in [false, true] {
            let before = policy.verdict(parsed, opened).tier(Tier::Reversible);
            let after = policy.verdict(more, opened).tier(Tier::Reversible);
            prop_assert!(after >= before, "{} then {}", parsed, more);
        }
    }
}
