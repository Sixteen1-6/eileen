//! Key chords (BUILD.md section 2.6): the chord a `desktop_press_keys` call names, the input
//! events that press it, and what the server's safety rules make of it.
//!
//! A chord is written the way Eileen's settings write a hotkey (`ctrl+alt+m`): parts split on
//! `+`, trimmed, in any case, with `_` and inner spaces ignored. The modifiers are `ctrl` (or
//! `control`), `alt`, `shift` and `win` (or `super`, `logo` or `meta`), with the spellings
//! hotkey libraries add in [`MODIFIERS`], each at most once, then one
//! key: a letter, a digit, `f1` to `f24`, or a name in [`NAMED`] such as `enter`, `delete` or
//! `pagedown`. The key names of the web's `KeyboardEvent.code`, which hotkey libraries use, are
//! read too (`KeyM`, `Digit1`, `ArrowUp`, `Numpad0`, `ControlLeft`). A chord of modifiers alone
//! presses its last modifier as the key, so `alt` opens a menu bar and `win` the Start menu.
//! Anything else is a [`ChordError`], which never repeats the text, because the text comes from
//! a model.
//!
//! [`KeyPolicy`] holds the combos the server refuses: `Win+L`, `Win+R`, `Win+X`,
//! `Ctrl+Shift+Esc`, `Win+Ctrl+Shift+B`, `Ctrl+Alt+Del` with its numeric keypad and remote
//! desktop forms, `Alt+F4` on a window the job did not open, and every hotkey Eileen has
//! registered, pushed from the current settings. A combo matches a chord with the same key that
//! holds at least the combo's modifiers, because some of Windows' own shortcuts ignore an extra
//! modifier, and refusing `ctrl+alt+shift+m` beside a `ctrl+alt+m` mute costs a worker nothing.
//! A modifier a chord holds is a key it presses too, and a left or right modifier key counts as
//! the modifier itself, so a dictation key on the right Ctrl refuses `ctrl+c` as well as `rctrl`.
//! `Shift+Delete`, which deletes past the Recycle Bin, is tier 2 by the same rule. While a hotkey
//! in the settings cannot be read, any chord might press it, so every chord is tier 2 until the
//! settings are fixed.

use std::fmt;

use eileen_contracts::config::{DictationConfig, HotkeysConfig};
use eileen_contracts::jobs::Tier;
use eileen_platform::{InputEvent, VirtualKey};

/// The longest chord text read, in bytes. The longest valid chord is far shorter.
pub const MAX_CHORD_BYTES: usize = 64;

/// The modifiers, in the order a chord is written back and pressed, each with its virtual-key
/// code and the words a chord may give it.
const MODIFIERS: [(Modifiers, u16, &[&str]); 4] = [
    (Modifiers::CTRL, 0x11, &["ctrl", "control", "cmdorctrl", "commandorcontrol"]),
    (Modifiers::ALT, 0x12, &["alt", "option"]),
    (Modifiers::SHIFT, 0x10, &["shift"]),
    (Modifiers::WIN, 0x5B, &["win", "super", "logo", "meta", "cmd", "command"]),
];

/// The keys a chord names by a word or a character, with their virtual-key codes. The first
/// spelling of a code is the one a chord is written back with. The punctuation keys from
/// `semicolon` on are named by their place in the US layout, as Windows names them.
pub const NAMED: &[(&str, u16)] = &[
    ("backspace", 0x08),
    ("tab", 0x09),
    ("enter", 0x0D),
    ("return", 0x0D),
    ("pause", 0x13),
    ("capslock", 0x14),
    ("escape", 0x1B),
    ("esc", 0x1B),
    ("space", 0x20),
    ("pageup", 0x21),
    ("pgup", 0x21),
    ("pagedown", 0x22),
    ("pgdn", 0x22),
    ("end", 0x23),
    ("home", 0x24),
    ("left", 0x25),
    ("up", 0x26),
    ("right", 0x27),
    ("down", 0x28),
    ("printscreen", 0x2C),
    ("print", 0x2C),
    ("prtsc", 0x2C),
    ("insert", 0x2D),
    ("ins", 0x2D),
    ("delete", 0x2E),
    ("del", 0x2E),
    ("rwin", 0x5C),
    ("menu", 0x5D),
    ("apps", 0x5D),
    ("num0", 0x60),
    ("num1", 0x61),
    ("num2", 0x62),
    ("num3", 0x63),
    ("num4", 0x64),
    ("num5", 0x65),
    ("num6", 0x66),
    ("num7", 0x67),
    ("num8", 0x68),
    ("num9", 0x69),
    ("multiply", 0x6A),
    ("add", 0x6B),
    ("subtract", 0x6D),
    ("decimal", 0x6E),
    ("divide", 0x6F),
    ("numlock", 0x90),
    ("scrolllock", 0x91),
    ("lshift", 0xA0),
    ("rshift", 0xA1),
    ("lctrl", 0xA2),
    ("rctrl", 0xA3),
    ("lalt", 0xA4),
    ("ralt", 0xA5),
    ("volumemute", 0xAD),
    ("volumedown", 0xAE),
    ("volumeup", 0xAF),
    ("medianext", 0xB0),
    ("mediaprevious", 0xB1),
    ("mediastop", 0xB2),
    ("mediaplaypause", 0xB3),
    ("plus", 0xBB),
    ("=", 0xBB),
    ("comma", 0xBC),
    (",", 0xBC),
    ("minus", 0xBD),
    ("-", 0xBD),
    ("period", 0xBE),
    (".", 0xBE),
    ("semicolon", 0xBA),
    (";", 0xBA),
    ("slash", 0xBF),
    ("/", 0xBF),
    ("backquote", 0xC0),
    ("`", 0xC0),
    ("bracketleft", 0xDB),
    ("[", 0xDB),
    ("backslash", 0xDC),
    ("\\", 0xDC),
    ("bracketright", 0xDD),
    ("]", 0xDD),
    ("quote", 0xDE),
    ("'", 0xDE),
    ("lwin", 0x5B),
    ("metaleft", 0x5B),
    ("metaright", 0x5C),
    ("shiftleft", 0xA0),
    ("shiftright", 0xA1),
    ("controlleft", 0xA2),
    ("controlright", 0xA3),
    ("altleft", 0xA4),
    ("altright", 0xA5),
    ("equal", 0xBB),
    ("numpadenter", 0x0D),
];

/// A set of the four modifiers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Modifiers(u8);

impl Modifiers {
    /// No modifier.
    pub const NONE: Self = Self(0);
    /// Ctrl.
    pub const CTRL: Self = Self(1);
    /// Alt.
    pub const ALT: Self = Self(2);
    /// Shift.
    pub const SHIFT: Self = Self(4);
    /// The Windows key.
    pub const WIN: Self = Self(8);

    /// Both sets together.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every modifier of `other` is in this set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// How many modifiers the set holds.
    #[must_use]
    pub const fn len(self) -> u32 {
        self.0.count_ones()
    }

    /// Whether the set holds no modifier.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Why chord text is not a chord. None repeats the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ChordError {
    /// The text is longer than [`MAX_CHORD_BYTES`].
    #[error("the chord is longer than {MAX_CHORD_BYTES} bytes")]
    TooLong,
    /// A part between two `+` is empty, or the text is (write `plus` for the + key).
    #[error("the chord has an empty part (write `plus` for the + key)")]
    EmptyPart,
    /// A part names no key or modifier this server knows.
    #[error("the chord names a key this server does not know")]
    UnknownKey,
    /// A modifier is named twice.
    #[error("the chord names a modifier twice")]
    RepeatedModifier,
    /// A modifier comes after the key.
    #[error("the chord names a modifier after its key")]
    ModifierAfterKey,
    /// More than one key is named.
    #[error("the chord names more than one key")]
    SecondKey,
}

/// One key pressed with a set of modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Chord {
    modifiers: Modifiers,
    key: VirtualKey,
}

impl Chord {
    /// The chord `text` names; the module's doc gives the rules.
    pub fn parse(text: &str) -> Result<Self, ChordError> {
        if text.len() > MAX_CHORD_BYTES {
            return Err(ChordError::TooLong);
        }
        let mut modifiers = Modifiers::NONE;
        // The last modifier named, which is the key when no other key follows.
        let mut last_modifier = None;
        let mut key = None;
        for part in text.split('+') {
            let word: String = part
                .trim()
                .chars()
                .filter(|c| *c != '_' && *c != ' ')
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if word.is_empty() {
                return Err(ChordError::EmptyPart);
            }
            if let Some((modifier, code, _)) =
                MODIFIERS.iter().find(|(_, _, words)| words.contains(&word.as_str()))
            {
                if key.is_some() {
                    return Err(ChordError::ModifierAfterKey);
                }
                if modifiers.contains(*modifier) {
                    return Err(ChordError::RepeatedModifier);
                }
                modifiers = modifiers.with(*modifier);
                last_modifier = Some((*modifier, *code));
            } else if key.is_some() {
                return Err(ChordError::SecondKey);
            } else {
                key = Some(key_code(&word).ok_or(ChordError::UnknownKey)?);
            }
        }
        match (key, last_modifier) {
            (Some(code), _) => Ok(Self { modifiers, key: VirtualKey(code) }),
            (None, Some((modifier, code))) => {
                Ok(Self { modifiers: Modifiers(modifiers.0 & !modifier.0), key: VirtualKey(code) })
            }
            (None, None) => Err(ChordError::EmptyPart),
        }
    }

    /// The modifiers held while the key is pressed.
    #[must_use]
    pub const fn modifiers(self) -> Modifiers {
        self.modifiers
    }

    /// The key.
    #[must_use]
    pub const fn key(self) -> VirtualKey {
        self.key
    }

    /// The same key with `extra` held as well. A modifier that is the key itself, as in
    /// `ctrl` alone, is not held twice.
    #[must_use]
    pub const fn holding(self, extra: Modifiers) -> Self {
        let extra = match generic_modifier(self.key) {
            Some(own) => Modifiers(extra.0 & !own.0),
            None => extra,
        };
        Self { modifiers: self.modifiers.with(extra), key: self.key }
    }

    /// The events that press the chord: each modifier down in the order of [`MODIFIERS`], the
    /// key down and up, then the modifiers up in reverse, so nothing is left held.
    #[must_use]
    pub fn events(self) -> Vec<InputEvent> {
        let held: Vec<VirtualKey> = MODIFIERS
            .iter()
            .filter(|(modifier, _, _)| self.modifiers.contains(*modifier))
            .map(|(_, code, _)| VirtualKey(*code))
            .collect();
        let mut events = Vec::with_capacity(held.len() * 2 + 2);
        events.extend(held.iter().map(|&key| InputEvent::Key { key, down: true }));
        events.push(InputEvent::Key { key: self.key, down: true });
        events.push(InputEvent::Key { key: self.key, down: false });
        events.extend(held.iter().rev().map(|&key| InputEvent::Key { key, down: false }));
        events
    }

    /// Whether this chord presses `combo`: it presses the combo's key, as its own key or as a
    /// modifier it holds, counting a left or right modifier key as the modifier itself, and it
    /// holds at least the combo's modifiers, its own key counted when that is a modifier.
    #[must_use]
    pub const fn presses(self, combo: Self) -> bool {
        let held = match any_modifier(self.key) {
            Some(own) => self.modifiers.with(own),
            None => self.modifiers,
        };
        let key_pressed = same_key(self.key, combo.key)
            || match any_modifier(combo.key) {
                Some(modifier) => self.modifiers.contains(modifier),
                None => false,
            };
        key_pressed && held.contains(combo.modifiers)
    }
}

impl fmt::Display for Chord {
    /// The canonical spelling, which [`Chord::parse`] reads back to the same chord.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (modifier, _, words) in MODIFIERS {
            if self.modifiers.contains(modifier) {
                f.write_str(words.first().copied().unwrap_or_default())?;
                f.write_str("+")?;
            }
        }
        write_key(f, self.key)
    }
}

/// The virtual-key code of a key `word`, in lower case without `_` or spaces.
fn key_code(word: &str) -> Option<u16> {
    let mut chars = word.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c.is_ascii_alphanumeric()
    {
        return u8::try_from(c.to_ascii_uppercase()).ok().map(u16::from);
    }
    // `KeyboardEvent.code` names: `KeyM`, `Digit1`, `ArrowUp`, `Numpad0`, `NumpadDecimal`.
    let web = [("key", "", 1), ("digit", "", 1), ("arrow", "", 5), ("numpad", "num", 1)]
        .into_iter()
        .find_map(|(prefix, ours, longest)| {
            let rest = word.strip_prefix(prefix)?;
            (rest.chars().count() <= longest).then(|| format!("{ours}{rest}"))
        })
        .or_else(|| word.strip_prefix("numpad").map(str::to_owned));
    if let Some(ours) = web.filter(|ours| !ours.is_empty() && ours != word) {
        return key_code(&ours);
    }
    let function = word.strip_prefix('f').and_then(|number| number.parse::<u16>().ok());
    if let Some(number) = function.filter(|number| (1..=24).contains(number)) {
        return Some(0x6F + number);
    }
    NAMED.iter().find(|(name, _)| *name == word).map(|(_, code)| *code)
}

/// Writes the canonical spelling of `key`.
fn write_key(f: &mut fmt::Formatter<'_>, key: VirtualKey) -> fmt::Result {
    let code = key.0;
    if let Ok(byte) = u8::try_from(code)
        && (byte.is_ascii_uppercase() || byte.is_ascii_digit())
    {
        return write!(f, "{}", char::from(byte.to_ascii_lowercase()));
    }
    if (0x70..=0x87).contains(&code) {
        return write!(f, "f{}", code - 0x6F);
    }
    if let Some((_, _, words)) = MODIFIERS.iter().find(|(_, c, _)| *c == code) {
        return f.write_str(words.first().copied().unwrap_or_default());
    }
    match NAMED.iter().find(|(_, c)| *c == code) {
        Some((name, _)) => f.write_str(name),
        None => write!(f, "vk{code:#04x}"),
    }
}

/// The modifier `key` presses when it is the generic modifier key itself, as in `ctrl` alone.
const fn generic_modifier(key: VirtualKey) -> Option<Modifiers> {
    match key.0 {
        0x10 => Some(Modifiers::SHIFT),
        0x11 => Some(Modifiers::CTRL),
        0x12 => Some(Modifiers::ALT),
        0x5B => Some(Modifiers::WIN),
        _ => None,
    }
}

/// The modifier `key` presses, counting a left or right modifier key as the modifier.
const fn any_modifier(key: VirtualKey) -> Option<Modifiers> {
    match key.0 {
        0xA0 | 0xA1 => Some(Modifiers::SHIFT),
        0xA2 | 0xA3 => Some(Modifiers::CTRL),
        0xA4 | 0xA5 => Some(Modifiers::ALT),
        0x5C => Some(Modifiers::WIN),
        _ => generic_modifier(key),
    }
}

/// Whether two keys are the same key, counting a left or right modifier key as the modifier.
const fn same_key(a: VirtualKey, b: VirtualKey) -> bool {
    const fn generic(code: u16) -> u16 {
        match code {
            0xA0 | 0xA1 => 0x10,
            0xA2 | 0xA3 => 0x11,
            0xA4 | 0xA5 => 0x12,
            0x5C => 0x5B,
            other => other,
        }
    }
    generic(a.0) == generic(b.0)
}

/// Which of Eileen's own hotkeys a chord would press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HotkeyRole {
    /// Mute and unmute.
    Mute,
    /// Save an incident report.
    Report,
    /// Approve the pending question.
    Approve,
    /// Deny the pending question.
    Deny,
    /// Hands off: stop every desktop job.
    HandsOff,
    /// Hold to dictate.
    Dictation,
}

/// Why a chord is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Blocked {
    /// `Win+L` locks the session.
    LockScreen,
    /// `Win+R` opens the Run dialog.
    RunDialog,
    /// `Win+X` opens the quick link menu.
    QuickLinkMenu,
    /// `Ctrl+Shift+Esc` opens Task Manager.
    TaskManager,
    /// `Win+Ctrl+Shift+B` resets the graphics driver.
    GraphicsReset,
    /// `Ctrl+Alt+Del`, on either Delete key, or `Ctrl+Alt+End`, its remote desktop form.
    SecureAttention,
    /// `Alt+F4` on a window the job did not open.
    CloseUnopenedWindow,
    /// One of Eileen's own hotkeys.
    EileenHotkey(HotkeyRole),
}

/// What the safety rules make of a chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyVerdict {
    /// Nothing about the chord itself changes the tool's tier.
    Ordinary,
    /// `Shift+Delete` deletes without the Recycle Bin: tier 2.
    PermanentDelete,
    /// A hotkey in the settings could not be read, so this chord might press it: tier 2 until
    /// the settings are fixed.
    UnreadableHotkey,
    /// Refused.
    Blocked(Blocked),
}

impl KeyVerdict {
    /// The tier of a call whose tier is `base` before the chord is looked at.
    #[must_use]
    pub fn tier(self, base: Tier) -> Tier {
        match self {
            Self::Ordinary => base,
            Self::PermanentDelete | Self::UnreadableHotkey => base.max(Tier::Consequential),
            Self::Blocked(_) => Tier::Blocked,
        }
    }
}

/// The combos Windows reserves, refused on every window.
const SYSTEM_COMBOS: [(Modifiers, u16, Blocked); 8] = [
    (Modifiers::WIN, 0x4C, Blocked::LockScreen),
    (Modifiers::WIN, 0x52, Blocked::RunDialog),
    (Modifiers::WIN, 0x58, Blocked::QuickLinkMenu),
    (Modifiers::CTRL.with(Modifiers::SHIFT), 0x1B, Blocked::TaskManager),
    (Modifiers::WIN.with(Modifiers::CTRL).with(Modifiers::SHIFT), 0x42, Blocked::GraphicsReset),
    (Modifiers::CTRL.with(Modifiers::ALT), 0x2E, Blocked::SecureAttention),
    (Modifiers::CTRL.with(Modifiers::ALT), 0x6E, Blocked::SecureAttention),
    (Modifiers::CTRL.with(Modifiers::ALT), 0x23, Blocked::SecureAttention),
];

/// `Alt+F4`.
const CLOSE_WINDOW: Chord = Chord { modifiers: Modifiers::ALT, key: VirtualKey(0x73) };

/// `Shift+Delete`.
const PERMANENT_DELETE: Chord = Chord { modifiers: Modifiers::SHIFT, key: VirtualKey(0x2E) };

/// The chords the server refuses or raises, with Eileen's own hotkeys from the current settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyPolicy {
    hotkeys: Vec<(Chord, HotkeyRole)>,
    unreadable: Vec<HotkeyRole>,
}

impl KeyPolicy {
    /// The policy for these settings. The dictation key is `dictation.key`, or the `dictation`
    /// hotkey when that is unset. A hotkey this module cannot read is listed by
    /// [`KeyPolicy::unreadable`], and while one is, every chord is at least tier 2
    /// ([`KeyVerdict::UnreadableHotkey`]), since the shell may still register that hotkey under
    /// a spelling a worker's chord can reach.
    #[must_use]
    pub fn new(hotkeys: &HotkeysConfig, dictation: &DictationConfig) -> Self {
        let dictation_key = dictation.key.as_ref().or(hotkeys.dictation.as_ref());
        let roles = [
            (&hotkeys.mute, HotkeyRole::Mute),
            (&hotkeys.report, HotkeyRole::Report),
            (&hotkeys.approve, HotkeyRole::Approve),
            (&hotkeys.deny, HotkeyRole::Deny),
            (&hotkeys.hands_off, HotkeyRole::HandsOff),
        ];
        let bound = roles
            .into_iter()
            .filter_map(|(chord, role)| chord.as_ref().map(|chord| (chord, role)))
            .chain(dictation_key.map(|chord| (chord, HotkeyRole::Dictation)));
        let mut policy = Self::default();
        for (text, role) in bound {
            match Chord::parse(text) {
                Ok(chord) => policy.hotkeys.push((chord, role)),
                Err(_) => policy.unreadable.push(role),
            }
        }
        policy
    }

    /// The hotkeys that could not be read, which make every chord tier 2.
    #[must_use]
    pub fn unreadable(&self) -> &[HotkeyRole] {
        &self.unreadable
    }

    /// What the rules make of `chord`, sent to a window the job opened itself or not.
    #[must_use]
    pub fn verdict(&self, chord: Chord, job_opened_window: bool) -> KeyVerdict {
        let system = SYSTEM_COMBOS.iter().find(|(modifiers, key, _)| {
            chord.presses(Chord { modifiers: *modifiers, key: VirtualKey(*key) })
        });
        if let Some((_, _, blocked)) = system {
            return KeyVerdict::Blocked(*blocked);
        }
        if let Some((_, role)) = self.hotkeys.iter().find(|(hotkey, _)| chord.presses(*hotkey)) {
            return KeyVerdict::Blocked(Blocked::EileenHotkey(*role));
        }
        if !job_opened_window && chord.presses(CLOSE_WINDOW) {
            return KeyVerdict::Blocked(Blocked::CloseUnopenedWindow);
        }
        if !self.unreadable.is_empty() {
            return KeyVerdict::UnreadableHotkey;
        }
        if chord.presses(PERMANENT_DELETE) {
            return KeyVerdict::PermanentDelete;
        }
        KeyVerdict::Ordinary
    }
}

#[cfg(test)]
mod tests;
