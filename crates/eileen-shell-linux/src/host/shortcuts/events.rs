//! What the shell's events say and the settings name the shortcuts by: [`LinuxShellEvent`] and
//! the shortcuts in it, each with the ID the portal knows it by.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use eileen_contracts::ids::{MonoTime, Untrusted};

use crate::{BoundShortcut, DbusError, Shortcut};

/// The ID the desktop keeps the dictation key's trigger under, and the prefix of each hotkey's.
const DICTATION: &str = "dictation";
const HOTKEY: &str = "hotkey-";

/// What the shell reports beyond `ShellHost`'s answers, to the sink of
/// [`LinuxShell::with_events`](crate::LinuxShell::with_events).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinuxShellEvent {
    /// The hotkey `register_hotkey` was given this ID for went down: once for each press. An
    /// `Activated` is a press when the hotkey was up, or when none came for it in the last
    /// [`PRESS_GAP`](super::PRESS_GAP), since GNOME repeats it while the key is held and sends no
    /// `Deactivated` for a key let go after one of its chord's modifiers.
    ///
    /// A press names no device. The portal does not say whether a keyboard sent the chord
    /// (xdg-desktop-portal-gnome drops the device gnome-shell names), and input injected through
    /// libei, as the `RemoteDesktop` portal hands it to Eileen's desktop server or any app the
    /// user granted it, fires the shortcut too. So on Linux a press counts as the user's for
    /// unmute alone (BUILD.md section 2.9). The shell itself makes that input of one of
    /// [`MUTE_HOTKEY`](crate::MUTE_HOTKEY), with every doubt left a mute
    /// ([`LinuxShell::with_inputs`](crate::LinuxShell::with_inputs)), so a root must not map one to
    /// an input that can unmute, and never to `Approve` or `Deny`, which stay voice only.
    Hotkey {
        /// The ID `register_hotkey` was given.
        id: u32,
        /// When the press was made, by the shell's clock, where the portal's times vouch that it
        /// is a new press made just now; `None` where they cannot, as for the session's first, a
        /// replay, one read over a second late, one too soon after the last, and what may be a held
        /// key's repeat (the module `times` says how). One with `None` must never unmute.
        made: Option<MonoTime>,
    },
    /// The shortcuts the desktop binds, each with its trigger: a bind's answer, and again the
    /// whole list each time the portal's `ShortcutsChanged` changes it, as when the user changes
    /// a trigger in the desktop's settings. The latest replaces any before.
    ShortcutsBound(Vec<BoundHotkey>),
    /// The desktop binds none now: the user dismissed its dialog or the portal refused, both of
    /// which GNOME answers with 2 ("refused or cancelled"), no answer to the bind came within
    /// [`CONSENT_WAIT`](super::CONSENT_WAIT), or a new session could not open. Or the portal left
    /// the bus or a backend went again soon after a restart (`Unavailable`), or the portal left a
    /// new session's calls unanswered (`DeadlineExceeded`): the holder then binds the set again
    /// once a portal answers, within the limits that the shell module's doc gives ("Hotkeys and
    /// the dictation key"). Or the portal closed the session (`Io`): the shortcuts then stay off
    /// until the next call.
    ///
    /// A changed set is bound in a new session once the one before has closed, so the shortcuts
    /// bound before are off while its dialog waits. Once the desktop refuses the changed set, the
    /// holder binds the set it had again, which GNOME answers from what it stored, without a
    /// dialog, and the new shortcut waits for the next call. When a call came while the refused
    /// dialog waited, the holder binds the whole set instead, with its dialog, as it does for a
    /// call after the refusal.
    ShortcutsRefused(DbusError),
    /// The user chose the tray menu's item with this `TrayItem::id` (dbusmenu's `clicked`).
    ///
    /// Nothing says that a person chose it. Any program on the session bus may send the menu the
    /// same event, and the item cannot tell a device's click from it, so a choice cannot meet the
    /// rule that the shell emits `Approve`, `Deny` and `MutePress` from the tray only when the
    /// click came from a device (BUILD.md section 3.3, beside `UserInput`). The shell itself maps a
    /// choice of [`MUTE_ITEM`](crate::MUTE_ITEM) to `SetMute(true)` alone
    /// ([`LinuxShell::with_inputs`](crate::LinuxShell::with_inputs)), and a root must never map one
    /// to `Approve`, `Deny` or any input that can unmute.
    TrayChoice(String),
}

/// One of Eileen's shortcuts, as the desktop bound it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundHotkey {
    /// Which one.
    pub id: ShortcutId,
    /// How to trigger it, in the desktop's words, such as GNOME's "Press Ctrl+Alt+M"; empty when
    /// it has none yet.
    pub trigger: Untrusted<String>,
}

/// Which of Eileen's shortcuts a bound one is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShortcutId {
    /// The hotkey `register_hotkey` was given this ID for: the portal's `hotkey-<id>`.
    Hotkey(u32),
    /// The dictation key of `watch_input`: the portal's `dictation`.
    Dictation,
}

impl ShortcutId {
    /// The shortcut a portal ID names; `None` for one Eileen does not bind.
    pub(super) fn of(id: &str) -> Option<Self> {
        if id == DICTATION {
            return Some(Self::Dictation);
        }
        id.strip_prefix(HOTKEY)?.parse().ok().map(Self::Hotkey)
    }
}

/// What the desktop's dialog shows beside each of Eileen's shortcuts: `ShellHost` gives a
/// chord and an ID, and no description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutNames {
    /// Each hotkey's description, by its `register_hotkey` ID; one not listed is `Eileen
    /// shortcut 7` for the ID 7.
    pub hotkeys: BTreeMap<u32, String>,
    /// The dictation key's: "Hold to dictate" by default.
    pub dictation: String,
}

impl Default for ShortcutNames {
    fn default() -> Self {
        Self { hotkeys: BTreeMap::new(), dictation: "Hold to dictate".to_owned() }
    }
}

impl ShortcutNames {
    /// The shortcut `id` stands for, under the ID the portal knows it by, offered with `trigger`.
    pub(in crate::host) fn shortcut(&self, id: ShortcutId, trigger: Option<String>) -> Shortcut {
        let (id, description) = match id {
            ShortcutId::Hotkey(n) => {
                let named = self.hotkeys.get(&n).cloned();
                (format!("{HOTKEY}{n}"), named.unwrap_or_else(|| format!("Eileen shortcut {n}")))
            }
            ShortcutId::Dictation => (DICTATION.to_owned(), self.dictation.clone()),
        };
        Shortcut { id, description, trigger }
    }
}

/// The composition root's sink for [`LinuxShellEvent`]s, shown by its type alone.
#[derive(Clone)]
pub(in crate::host) struct EventSink(
    pub(in crate::host) Arc<dyn Fn(LinuxShellEvent) + Send + Sync>,
);

impl fmt::Debug for EventSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EventSink")
    }
}

/// Eileen's shortcuts among `bound`, each with its trigger.
pub(super) fn hotkeys(bound: Vec<BoundShortcut>) -> Vec<BoundHotkey> {
    let hotkey = |bound: BoundShortcut| {
        Some(BoundHotkey { id: ShortcutId::of(&bound.id)?, trigger: bound.trigger })
    };
    bound.into_iter().filter_map(hotkey).collect()
}
