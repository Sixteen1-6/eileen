//! Tests of the key policy. The chord's own tests are in `eileen-platform`.

use eileen_contracts::config::{DictationConfig, HotkeysConfig};
use eileen_contracts::jobs::Tier;
use proptest::prelude::*;

use super::{Blocked, Chord, HotkeyRole, KeyPolicy, KeyVerdict, Modifiers};

fn chord(text: &str) -> Chord {
    Chord::parse(text).unwrap_or_else(|error| panic!("{text:?}: {error}"))
}

fn defaults() -> KeyPolicy {
    KeyPolicy::new(&HotkeysConfig::default(), &DictationConfig::default())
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
    fn another_modifier_never_lowers_a_tier(text in chord_text(), extra in 0_usize..4) {
        let Ok(parsed) = Chord::parse(&text) else { return Ok(()) };
        let modifiers = [Modifiers::CTRL, Modifiers::ALT, Modifiers::SHIFT, Modifiers::WIN];
        let more = parsed.holding(modifiers[extra]);
        let policy = defaults();
        for opened in [false, true] {
            let before = policy.verdict(parsed, opened).tier(Tier::Reversible);
            let after = policy.verdict(more, opened).tier(Tier::Reversible);
            prop_assert!(after >= before, "{} then {}", parsed, more);
        }
    }
}
