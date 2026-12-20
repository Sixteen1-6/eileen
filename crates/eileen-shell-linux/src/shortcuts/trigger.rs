//! The triggers a shortcut is offered with, in the form of the XDG shortcuts specification
//! ([version 0.1][spec]), which GNOME's and KDE's portal backends both read: modifiers, each
//! named `CTRL`, `ALT`, `SHIFT` or `LOGO`, then one xkbcommon keysym name, joined by `+`, such
//! as `CTRL+ALT+m`. A trigger is only the app's preference: the desktop's dialog lets the user
//! choose another, and the desktop keeps that choice.
//!
//! - [`trigger_of_chord`] reads a hotkey chord with [`eileen_platform::chord`]'s grammar, which
//!   the Windows shell and the desktop server read too, so every spelling of a key there
//!   (`ctrl+alt+enter`, `cmdorctrl+m`, `ctrl+KeyM`, `ctrl+,`) means the same key on Linux. It
//!   admits what the Windows shell admits, less its F12 rule, which is Windows' alone: a key
//!   that is not a modifier, held with Ctrl, Alt or Super, or an F-key held with Shift. A chord
//!   whose key is a modifier would fire as the user reaches for another shortcut, and one
//!   without those would take a key the user types from every app. The trigger names the
//!   modifiers in the order above and the key by its keysym: a letter in lower case, as the
//!   specification's base layer does, and a punctuation key by the symbol the US layout gives
//!   it, as Windows names the key ([`KEYSYMS`]). So a chord's spelling never changes its
//!   trigger.
//! - [`trigger_of_key`] names the Windows virtual-key code of a dictation key alone, without
//!   modifiers; a code it does not know gives no trigger, and the user picks one in the dialog.
//!
//! [spec]: https://specifications.freedesktop.org/shortcuts/latest/

use eileen_platform::VirtualKey;
use eileen_platform::chord::{Chord, Modifiers};

use crate::DbusError;

/// What a chord's errors name.
const CHORD: &str = "hotkey chord";

/// Why a chord the grammar reads gives no trigger: its key is a modifier, it holds none of the
/// modifiers a hotkey needs, or no keysym names its key.
const MODIFIER_KEY: &str = "a hotkey needs a key besides its modifiers";
const NO_COMMAND: &str = "a hotkey must hold ctrl, alt or super, or shift with a function key";
const NO_KEYSYM: &str = "a key no trigger can name";

/// The modifiers in the order a trigger names them, each with its name there.
const MODIFIERS: [(Modifiers, &str); 4] = [
    (Modifiers::CTRL, "CTRL"),
    (Modifiers::ALT, "ALT"),
    (Modifiers::SHIFT, "SHIFT"),
    (Modifiers::WIN, "LOGO"),
];

/// The keysyms of the keys a chord may name besides letters, digits, F-keys, the keypad's digits
/// and [`NAVIGATION`], by virtual-key code. The punctuation keys from 0xBA are named by the
/// symbol the US layout gives them, as Windows names the keys.
const KEYSYMS: &[(u16, &str)] = &[
    (0x08, "BackSpace"),
    (0x09, "Tab"),
    (0x0D, "Return"),
    (0x13, "Pause"),
    (0x14, "Caps_Lock"),
    (0x1B, "Escape"),
    (0x20, "space"),
    (0x2C, "Print"),
    (0x2D, "Insert"),
    (0x2E, "Delete"),
    (0x5D, "Menu"),
    (0x6A, "KP_Multiply"),
    (0x6B, "KP_Add"),
    (0x6D, "KP_Subtract"),
    (0x6E, "KP_Decimal"),
    (0x6F, "KP_Divide"),
    (0x90, "Num_Lock"),
    (0x91, "Scroll_Lock"),
    (0xAD, "XF86AudioMute"),
    (0xAE, "XF86AudioLowerVolume"),
    (0xAF, "XF86AudioRaiseVolume"),
    (0xB0, "XF86AudioNext"),
    (0xB1, "XF86AudioPrev"),
    (0xB2, "XF86AudioStop"),
    (0xB3, "XF86AudioPlay"),
    (0xBA, "semicolon"),
    (0xBB, "equal"),
    (0xBC, "comma"),
    (0xBD, "minus"),
    (0xBE, "period"),
    (0xBF, "slash"),
    (0xC0, "grave"),
    (0xDB, "bracketleft"),
    (0xDC, "backslash"),
    (0xDD, "bracketright"),
    (0xDE, "apostrophe"),
];

/// The keysyms of keys whose virtual-key codes run in order: the navigation keys from 0x21, the
/// Windows and menu keys from 0x5B, and the left and right Shift, Ctrl and Alt from 0xA0.
const NAVIGATION: [&str; 8] =
    ["Page_Up", "Page_Down", "End", "Home", "Left", "Up", "Right", "Down"];
const WINDOWS: [&str; 3] = ["Super_L", "Super_R", "Menu"];
const SIDES: [&str; 6] = ["Shift_L", "Shift_R", "Control_L", "Control_R", "Alt_L", "Alt_R"];

/// The trigger a hotkey chord stands for, such as `CTRL+ALT+m` for `ctrl+alt+m`; the module's
/// doc gives the rules. Text the grammar does not read, which [`Chord::parse`] bounds at
/// [`MAX_CHORD_BYTES`](eileen_platform::chord::MAX_CHORD_BYTES), and a chord it does not admit
/// are [`DbusError::Invalid`], before the portal is asked anything. The detail never repeats the
/// text, which can come from a model.
pub fn trigger_of_chord(chord: &str) -> Result<String, DbusError> {
    let chord = Chord::parse(chord).map_err(|error| invalid(&error.to_string()))?;
    trigger_of(chord)
}

/// The trigger of `chord`, once admitted.
fn trigger_of(chord: Chord) -> Result<String, DbusError> {
    let (modifiers, code) = (chord.modifiers(), chord.key().0);
    if matches!(code, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5) {
        return Err(invalid(MODIFIER_KEY));
    }
    let commands = [Modifiers::CTRL, Modifiers::ALT, Modifiers::WIN];
    let holds_one = commands.into_iter().any(|modifier| modifiers.contains(modifier));
    let shifted_function_key =
        (0x70..=0x87).contains(&code) && modifiers.contains(Modifiers::SHIFT);
    if !holds_one && !shifted_function_key {
        return Err(invalid(NO_COMMAND));
    }
    let key = keysym(code).ok_or_else(|| invalid(NO_KEYSYM))?;
    let mut trigger = String::new();
    for (modifier, name) in MODIFIERS {
        if modifiers.contains(modifier) {
            trigger.push_str(name);
            trigger.push('+');
        }
    }
    trigger.push_str(&key);
    Ok(trigger)
}

/// A chord's [`DbusError::Invalid`], for `detail`.
fn invalid(detail: &str) -> DbusError {
    DbusError::Invalid { what: CHORD, detail: detail.to_owned() }
}

/// The keysym of a chord's key, the virtual-key code `code`.
fn keysym(code: u16) -> Option<String> {
    match u8::try_from(code).ok()? {
        byte @ (b'0'..=b'9' | b'A'..=b'Z') => Some(char::from(byte.to_ascii_lowercase()).into()),
        byte @ 0x70..=0x87 => Some(format!("F{}", byte - 0x6F)),
        byte @ 0x60..=0x69 => Some(format!("KP_{}", byte - 0x60)),
        byte @ 0x21..=0x28 => {
            NAVIGATION.get(usize::from(byte - 0x21)).map(|name| (*name).to_owned())
        }
        _ => KEYSYMS.iter().find(|(key, _)| *key == code).map(|(_, name)| (*name).to_owned()),
    }
}

/// The keysym of the Windows virtual-key code `key`, as the dictation key alone: letters,
/// digits, F1 to F24, Space, Caps Lock, Scroll Lock, Pause, Insert, the navigation keys, the
/// Windows and menu keys, and the left and right Ctrl, Alt and Shift. `None` for any other.
#[must_use]
pub fn trigger_of_key(key: VirtualKey) -> Option<String> {
    let code = u8::try_from(key.0).ok()?;
    let name = match code {
        b'0'..=b'9' | b'A'..=b'Z' => return Some(char::from(code.to_ascii_lowercase()).into()),
        0x70..=0x87 => return Some(format!("F{}", code - 0x6F)),
        0x21..=0x28 => *NAVIGATION.get(usize::from(code - 0x21))?,
        0x5B..=0x5D => *WINDOWS.get(usize::from(code - 0x5B))?,
        0xA0..=0xA5 => *SIDES.get(usize::from(code - 0xA0))?,
        0x13 => "Pause",
        0x14 => "Caps_Lock",
        0x20 => "space",
        0x2D => "Insert",
        0x91 => "Scroll_Lock",
        _ => return None,
    };
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use eileen_platform::VirtualKey;
    use eileen_platform::chord::{Chord, ChordError, MAX_CHORD_BYTES, Modifiers, NAMED};
    use proptest::prelude::*;

    use super::{
        CHORD, KEYSYMS, MODIFIER_KEY, MODIFIERS, NAVIGATION, NO_COMMAND, NO_KEYSYM, trigger_of,
        trigger_of_chord, trigger_of_key,
    };
    use crate::DbusError;

    /// A chord's refusal, for `detail`.
    fn refused(detail: &str) -> Result<String, DbusError> {
        Err(DbusError::Invalid { what: CHORD, detail: detail.to_owned() })
    }

    #[test]
    fn chords_become_xdg_triggers_with_modifiers_in_order() {
        let cases = [
            ("ctrl+alt+m", "CTRL+ALT+m"),
            ("Ctrl+Alt+Shift+B", "CTRL+ALT+SHIFT+b"),
            ("super+space", "LOGO+space"),
            ("ctrl+f13", "CTRL+F13"),
            (" Control + Win + Page_Up ", "CTRL+LOGO+Page_Up"),
            ("meta+RETURN", "LOGO+Return"),
            ("alt+capslock", "ALT+Caps_Lock"),
            ("shift+alt+super+ctrl+z", "CTRL+ALT+SHIFT+LOGO+z"),
        ];
        for (chord, trigger) in cases {
            assert_eq!(trigger_of_chord(chord).as_deref(), Ok(trigger), "{chord}");
        }
    }

    /// Each spelling of `eileen_platform::chord`'s grammar gives the trigger of the grammar's
    /// other spellings of its key, and an F-key held with Shift alone is admitted, as the Windows
    /// shell admits it.
    #[test]
    fn the_shared_grammars_spellings_give_one_trigger_per_key() {
        let cases = [
            ("ctrl+alt+enter", "CTRL+ALT+Return"),
            ("ctrl+,", "CTRL+comma"),
            ("ctrl+comma", "CTRL+comma"),
            ("cmdorctrl+m", "CTRL+m"),
            ("ctrl+KeyM", "CTRL+m"),
            ("ctrl+alt+del", "CTRL+ALT+Delete"),
            ("option+command+ArrowUp", "ALT+LOGO+Up"),
            ("ctrl+num0", "CTRL+KP_0"),
            ("ctrl+Numpad9", "CTRL+KP_9"),
            ("shift+f5", "SHIFT+F5"),
            ("shift+F24", "SHIFT+F24"),
        ];
        for (chord, trigger) in cases {
            assert_eq!(trigger_of_chord(chord).as_deref(), Ok(trigger), "{chord}");
        }
    }

    /// The chords the Windows shell refuses to register, for the same reasons, but its F12 rule.
    #[test]
    fn chords_that_would_take_a_key_from_every_app_are_refused() {
        let cases = [
            ("7", NO_COMMAND),
            ("shift+a", NO_COMMAND),
            ("f5", NO_COMMAND),
            ("shift+space", NO_COMMAND),
            ("volumemute", NO_COMMAND),
            ("ctrl", MODIFIER_KEY),
            ("ctrl+alt", MODIFIER_KEY),
            ("alt+rshift", MODIFIER_KEY),
            ("ctrl+lwin", MODIFIER_KEY),
            ("ctrl+rwin", MODIFIER_KEY),
            ("shift+ControlLeft", MODIFIER_KEY),
            ("win+lwin", MODIFIER_KEY),
        ];
        for (chord, reason) in cases {
            assert_eq!(trigger_of_chord(chord), refused(reason), "{chord:?}");
        }
        for code in [0x10, 0x11, 0x12, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5] {
            let chord = Chord::new(Modifiers::CTRL, VirtualKey(code));
            assert_eq!(trigger_of(chord), refused(MODIFIER_KEY), "{code:#04X}");
        }
        assert_eq!(trigger_of_chord("ctrl+f12").as_deref(), Ok("CTRL+F12"), "F12 is Windows' own");
    }

    /// The grammar's bound holds: a chord padded to `MAX_CHORD_BYTES` is read, and one byte more
    /// is refused unread.
    #[test]
    fn a_chord_past_the_grammars_bound_is_refused() {
        let padded = |bytes: usize| format!("ctrl+alt+{}m", " ".repeat(bytes - 10));
        let (longest, past) = (padded(MAX_CHORD_BYTES), padded(MAX_CHORD_BYTES + 1));
        assert_eq!(longest.len(), MAX_CHORD_BYTES, "the longest chord read");
        assert_eq!(trigger_of_chord(&longest).as_deref(), Ok("CTRL+ALT+m"), "at the bound");
        assert_eq!(trigger_of_chord(&past), refused(&ChordError::TooLong.to_string()), "past it");
    }

    #[test]
    fn a_chord_without_exactly_one_known_key_is_invalid() {
        let cases = [
            ("ctrl+m+k", ChordError::SecondKey),
            ("ctrl+ctrl+m", ChordError::RepeatedModifier),
            ("m+ctrl", ChordError::ModifierAfterKey),
            ("hyper+m", ChordError::UnknownKey),
            ("ctrl+f25", ChordError::UnknownKey),
            // A keysym is not a spelling of the grammar.
            ("ctrl+KP_Add", ChordError::UnknownKey),
            ("ctrl++m", ChordError::EmptyPart),
            ("", ChordError::EmptyPart),
        ];
        for (chord, error) in cases {
            assert_eq!(trigger_of_chord(chord), refused(&error.to_string()), "{chord:?}");
        }
    }

    /// Every key of the table and every navigation key, by a spelling of the grammar, gives its
    /// exact xkbcommon keysym name, whose case the desktop's parser keeps.
    #[test]
    fn each_named_key_gives_its_exact_keysym() {
        let keysyms = [
            ("space", "space"),
            ("return", "Return"),
            ("tab", "Tab"),
            ("escape", "Escape"),
            ("backspace", "BackSpace"),
            ("delete", "Delete"),
            ("insert", "Insert"),
            ("home", "Home"),
            ("end", "End"),
            ("pageup", "Page_Up"),
            ("pagedown", "Page_Down"),
            ("up", "Up"),
            ("down", "Down"),
            ("left", "Left"),
            ("right", "Right"),
            ("pause", "Pause"),
            ("print", "Print"),
            ("menu", "Menu"),
            ("capslock", "Caps_Lock"),
            ("scrolllock", "Scroll_Lock"),
            ("multiply", "KP_Multiply"),
            ("add", "KP_Add"),
            ("subtract", "KP_Subtract"),
            ("decimal", "KP_Decimal"),
            ("divide", "KP_Divide"),
            ("numlock", "Num_Lock"),
            ("volumemute", "XF86AudioMute"),
            ("volumedown", "XF86AudioLowerVolume"),
            ("volumeup", "XF86AudioRaiseVolume"),
            ("medianext", "XF86AudioNext"),
            ("mediaprevious", "XF86AudioPrev"),
            ("mediastop", "XF86AudioStop"),
            ("mediaplaypause", "XF86AudioPlay"),
            (";", "semicolon"),
            ("=", "equal"),
            (",", "comma"),
            ("-", "minus"),
            (".", "period"),
            ("/", "slash"),
            ("`", "grave"),
            ("[", "bracketleft"),
            ("\\", "backslash"),
            ("]", "bracketright"),
            ("'", "apostrophe"),
        ];
        assert_eq!(keysyms.len(), KEYSYMS.len() + NAVIGATION.len(), "one case for each key");
        let named: Vec<&str> = keysyms.iter().map(|(_, keysym)| *keysym).collect();
        for keysym in KEYSYMS.iter().map(|(_, keysym)| *keysym).chain(NAVIGATION) {
            assert!(named.contains(&keysym), "{keysym} has a case");
        }
        for (key, keysym) in keysyms {
            let trigger = format!("CTRL+{keysym}");
            assert_eq!(trigger_of_chord(&format!("ctrl+{key}")), Ok(trigger), "{key}");
        }
    }

    /// A key no keysym names is refused. No spelling of the grammar names one today, so a key
    /// the grammar learns later is refused until the table names it.
    #[test]
    fn a_key_no_keysym_names_is_invalid() {
        // An unassigned code, Clear, the keypad's separator, a reserved code, the code just past
        // F24, the browser's Back key, another reserved code, and one past a byte, though its low
        // byte is the A key's.
        for code in [0x07, 0x0C, 0x6C, 0x5E, 0x88, 0xA6, 0xC1, 0x0141] {
            let chord = Chord::new(Modifiers::CTRL, VirtualKey(code));
            assert_eq!(trigger_of(chord), refused(NO_KEYSYM), "{code:#x}");
        }
    }

    #[test]
    fn windows_key_codes_name_their_keysyms() {
        let named = [
            // Pause, Caps Lock, Space, Insert and Scroll Lock.
            (0x13, "Pause"),
            (0x14, "Caps_Lock"),
            (0x20, "space"),
            (0x2D, "Insert"),
            (0x91, "Scroll_Lock"),
            // VK_PRIOR to VK_DOWN.
            (0x21, "Page_Up"),
            (0x22, "Page_Down"),
            (0x23, "End"),
            (0x24, "Home"),
            (0x25, "Left"),
            (0x26, "Up"),
            (0x27, "Right"),
            (0x28, "Down"),
            // VK_LWIN, VK_RWIN and VK_APPS.
            (0x5B, "Super_L"),
            (0x5C, "Super_R"),
            (0x5D, "Menu"),
            // VK_LSHIFT to VK_RMENU.
            (0xA0, "Shift_L"),
            (0xA1, "Shift_R"),
            (0xA2, "Control_L"),
            (0xA3, "Control_R"),
            (0xA4, "Alt_L"),
            (0xA5, "Alt_R"),
            // Both ends of the F-keys, the letters and the digits.
            (0x70, "F1"),
            (0x7C, "F13"),
            (0x87, "F24"),
            (0x41, "a"),
            (0x5A, "z"),
            (0x30, "0"),
            (0x39, "9"),
        ];
        for (code, keysym) in named {
            assert_eq!(trigger_of_key(VirtualKey(code)).as_deref(), Some(keysym), "{code:#x}");
        }
        // No name: an unassigned code, Backspace, the codes just past F24, the menu key and the
        // right Alt, and one past a byte, though its low byte is Caps Lock's.
        for code in [0x07, 0x08, 0x88, 0x5E, 0xA6, 0x0114] {
            assert_eq!(trigger_of_key(VirtualKey(code)), None, "{code:#x}");
        }
    }

    /// Chord text: words a chord uses and fragments around them, joined by `+`, or any text.
    fn chord_text() -> impl Strategy<Value = String> {
        let words = vec![
            "ctrl", "Control", "ALT", "shift", "super", "Win", "logo", "meta", "m", "B", "7", "f1",
            "F24", "f25", "space", "page_up", "Enter", "hyper", "", " ",
        ];
        let part =
            prop_oneof![prop::sample::select(words).prop_map(str::to_owned), "[ a-zA-Z0-9_]{0,6}"];
        let joined = prop::collection::vec(part, 0..6).prop_map(|parts| parts.join("+"));
        prop_oneof![joined, any::<String>()]
    }

    /// Chord text the grammar reads, and some it does not: up to three modifier words, perhaps
    /// one twice, then a key named by a letter, a digit, an F-key, a word of the grammar's
    /// `NAMED` or a `KeyboardEvent.code` name, or no key, so that the last modifier is the key.
    fn grammar_text() -> impl Strategy<Value = String> {
        let modifiers = vec![
            "ctrl",
            "Control",
            "cmdorctrl",
            "ALT",
            "option",
            "shift",
            "Win",
            "super",
            "logo",
            "meta",
            "cmd",
            "command",
        ];
        let named: Vec<&str> = NAMED.iter().map(|(name, _)| *name).collect();
        let web = vec![
            "KeyM",
            "Digit1",
            "ArrowUp",
            "Numpad0",
            "NumpadAdd",
            "NumpadDecimal",
            "ShiftLeft",
            "MetaRight",
        ];
        let key = prop_oneof![
            "[a-zA-Z0-9]",
            (1_u8..=26).prop_map(|number| format!("f{number}")),
            prop::sample::select(named).prop_map(str::to_owned),
            prop::sample::select(web).prop_map(str::to_owned),
            Just(String::new()),
        ];
        let held = prop::collection::vec(prop::sample::select(modifiers), 0..4);
        (held, key).prop_map(|(held, key)| {
            let mut parts = held;
            if !key.is_empty() {
                parts.push(&key);
            }
            parts.join("+")
        })
    }

    /// Whether `trigger` is canonical and admitted: it names its modifiers in the
    /// specification's order, each at most once, among them `CTRL`, `ALT` or `LOGO`, or `SHIFT`
    /// before an F-key; it ends in one keysym name; and where the grammar reads it as a chord, it
    /// reads back as itself.
    fn canonical(trigger: &str) -> bool {
        let parts: Vec<&str> = trigger.split('+').collect();
        let Some((key, modifiers)) = parts.split_last() else { return false };
        let mut order = MODIFIERS.iter().map(|(_, name)| *name);
        let in_order = modifiers.iter().all(|modifier| order.any(|name| name == *modifier));
        let named = !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        let number = key.strip_prefix('F').and_then(|number| number.parse::<u8>().ok());
        let function_key = number.is_some_and(|number| (1..=24).contains(&number));
        let holds = |name: &str| modifiers.contains(&name);
        let admitted =
            holds("CTRL") || holds("ALT") || holds("LOGO") || (function_key && holds("SHIFT"));
        let reads_back =
            Chord::parse(trigger).is_err() || trigger_of_chord(trigger).as_deref() == Ok(trigger);
        in_order && named && admitted && reads_back
    }

    proptest! {
        #[test]
        fn no_text_makes_the_chord_parser_panic_and_every_trigger_is_canonical(
            chord in chord_text()
        ) {
            if let Ok(trigger) = trigger_of_chord(&chord) {
                prop_assert!(canonical(&trigger), "{:?} gave {:?}", chord, trigger);
            }
        }

        /// Text the grammar does not read is refused with the grammar's reason. A chord it reads
        /// gives a canonical trigger or one of the named refusals, and its canonical spelling,
        /// where the grammar reads that back as the chord, gives the same answer as the text.
        #[test]
        fn every_chord_the_grammar_reads_gives_a_trigger_or_a_named_refusal(
            text in prop_oneof![grammar_text(), chord_text()]
        ) {
            let answer = trigger_of_chord(&text);
            match Chord::parse(&text) {
                Err(error) => {
                    prop_assert_eq!(answer, refused(&error.to_string()), "{:?}", text);
                }
                Ok(chord) => {
                    let named = [MODIFIER_KEY, NO_COMMAND, NO_KEYSYM].map(refused);
                    let fits = match &answer {
                        Ok(trigger) => canonical(trigger),
                        Err(_) => named.contains(&answer),
                    };
                    prop_assert!(fits, "{:?} gave {:?}", text, answer);
                    // The Windows key held with itself (`win+lwin`) is written `win+win`, which
                    // the grammar refuses (Findings for other packages in WP10's record).
                    let written = chord.to_string();
                    if Chord::parse(&written) == Ok(chord) {
                        let again = trigger_of_chord(&written);
                        prop_assert_eq!(again, answer, "{:?} as {:?}", text, written);
                    }
                }
            }
        }
    }
}
