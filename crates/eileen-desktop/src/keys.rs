//! Which key chords the desktop server refuses (BUILD.md section 2.6). The chord itself, its
//! grammar and the events that press it are [`eileen_platform::chord`]'s, so that a shell that
//! registers Eileen's hotkeys can read them the same way.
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

use eileen_contracts::config::{DictationConfig, HotkeysConfig};
use eileen_contracts::jobs::Tier;
use eileen_platform::VirtualKey;
pub use eileen_platform::chord::{Chord, ChordError, Modifiers};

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
const CLOSE_WINDOW: Chord = Chord::new(Modifiers::ALT, VirtualKey(0x73));

/// `Shift+Delete`.
const PERMANENT_DELETE: Chord = Chord::new(Modifiers::SHIFT, VirtualKey(0x2E));

/// The chords the server refuses or raises, with Eileen's own hotkeys from the current settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyPolicy {
    hotkeys: Vec<(Chord, HotkeyRole)>,
    unreadable: Vec<HotkeyRole>,
}

impl KeyPolicy {
    /// The policy for these settings. The dictation key is `dictation.key`, or the `dictation`
    /// hotkey when that is unset. A hotkey the chord grammar cannot read is listed by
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
        let system = SYSTEM_COMBOS
            .iter()
            .find(|(modifiers, key, _)| chord.presses(Chord::new(*modifiers, VirtualKey(*key))));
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
