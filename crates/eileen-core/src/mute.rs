//! The core's half of a mute press that names what it saw (BUILD.md sections 2.9 and 3.3.3,
//! `UserInput::MutePress`): every change of the core's mute is numbered, the HUD state carries the
//! number and the last press taken (`HudState::mute`), and a press undoes a mute only when it saw
//! that very mute.
//!
//! The rule is a compare and set: a press may unmute only a mute whose number it names, and every
//! other press mutes. A press tells what the user saw, never what the core holds now, so only the
//! core can compare the two, and it does so in the step that reads the press: nothing can come
//! between. The answer names the press even when it changed nothing (a stale unmute that became a
//! mute of a muted core), so the shell knows it was read. `ToggleMute`, the plain flip, stays for
//! the Linux shell until it moves over. The HUD's mic button says which of the two it is instead:
//! a click on it while it shows the microphone on mutes, whoever made it, and one on "Muted" ends
//! the mute whose number that picture had, when it was the person's own hand
//! ([`Core::unmute_click`]). Prior art, read for this design: the Language Server
//! Protocol's request ids (`vscode-languageserver-node`, `jsonrpc/src/common/connection.ts`,
//! 8c3cad4a14, `handleResponse`) tie each answer to its request, and Redux Toolkit's
//! `createAsyncThunk` (e688790c50) carries a `requestId` and a `condition` checked before the
//! request runs. Home Assistant's `Context` (`homeassistant/core.py`, 825424ff94) names what
//! changed a state but keeps the old one when a set changes nothing, the blind spot `answers`
//! closes. Here the condition is checked by the side that holds the state, so the shell needs no
//! answer to be safe.

use eileen_contracts::hud::MuteSeen;
use eileen_contracts::ids::PressId;

use crate::{Core, Cx};

/// The key that ends a mute in a run, whoever made it. Where a click may not do that, the HUD sends
/// the user to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MuteKey {
    /// The mute hotkey of the system's shell.
    Hotkey,
    /// `m` in the terminal that the run has to itself.
    Terminal,
}

/// The number of the core's mute: how many times it has changed. It is unique within one life
/// of the core. It is kept in the snapshot's counters, but a core resumed from a snapshot older
/// than its last change gives that change's number again, so a shell forgets what it saw when the
/// core starts again. At its top it stays there, and [`press_leaves`] then never unmutes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct MuteEpoch(pub(crate) u64);

impl MuteEpoch {
    /// The highest number: every later change shares it, so it names no one mute.
    const STUCK: Self = Self(u64::MAX);

    /// The number after one more change, never wrapping back to an old one.
    pub(crate) const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// What a press saw: the mute the tray showed and the number the core gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seen {
    /// Whether the tray showed the microphone muted.
    pub(crate) muted: bool,
    /// The number of that mute.
    pub(crate) epoch: MuteEpoch,
}

/// Whether the core is muted after a press that saw `seen`, when it is `muted` now at `epoch`.
/// It unmutes only a mute the press saw, by its number; a press that saw nothing, saw the
/// microphone on, saw a mute that has since changed, or saw a stuck number mutes, which is the
/// reading that is always safe.
pub(crate) fn press_leaves(muted: bool, epoch: MuteEpoch, seen: Option<Seen>) -> bool {
    !(muted && epoch != MuteEpoch::STUCK && seen == Some(Seen { muted: true, epoch }))
}

impl From<MuteSeen> for Seen {
    fn from(seen: MuteSeen) -> Self {
        Self { muted: seen.muted, epoch: MuteEpoch(seen.epoch) }
    }
}

impl Core {
    /// A press of the mute hotkey or the tray's item that saw `seen`: it unmutes only the mute
    /// it names, by its number, and is answered whether or not it changed the mute.
    pub(crate) fn mute_press(&mut self, cx: &mut Cx<'_>, press: PressId, seen: Option<MuteSeen>) {
        let muted = press_leaves(self.turns.muted(), self.mute_epoch, seen.map(Seen::from));
        self.set_mute(cx, muted, false);
        self.mute_answers = Some(press);
    }

    /// The person's own click on the HUD's "Muted", which showed the mute numbered `epoch`: it
    /// ends that mute and no other. One that comes too late changes nothing, where a press would
    /// mute: this button said that the microphone was off, so nobody clicked it to turn it off.
    pub(crate) fn unmute_click(&mut self, cx: &mut Cx<'_>, epoch: MuteEpoch) {
        let shown = Some(Seen { muted: true, epoch });
        if !press_leaves(self.turns.muted(), self.mute_epoch, shown) {
            self.set_mute(cx, false, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MuteEpoch, Seen, press_leaves};

    const NOW: MuteEpoch = MuteEpoch(7);

    #[test]
    fn a_press_unmutes_only_the_mute_it_saw() {
        let saw = |epoch| Some(Seen { muted: true, epoch });
        assert!(!press_leaves(true, NOW, saw(NOW)), "the very mute the tray showed");
        assert!(press_leaves(true, NOW, saw(MuteEpoch(6))), "a mute that came after it");
        assert!(press_leaves(true, NOW, saw(MuteEpoch(8))), "a number the core never gave");
        assert!(press_leaves(false, NOW, saw(NOW)), "the core is not muted: the press mutes");
    }

    #[test]
    fn a_press_that_saw_no_mute_mutes() {
        for muted in [false, true] {
            assert!(press_leaves(muted, NOW, None), "saw nothing, now muted {muted}");
            let on = Some(Seen { muted: false, epoch: NOW });
            assert!(press_leaves(muted, NOW, on), "saw the microphone on, now muted {muted}");
        }
    }

    #[test]
    fn a_number_at_its_top_is_stuck_and_never_unmutes() {
        assert_eq!(MuteEpoch(1).next(), MuteEpoch(2));
        let top = MuteEpoch(u64::MAX);
        assert_eq!(top.next(), top, "it never wraps back to an old mute");
        let saw = Some(Seen { muted: true, epoch: top });
        assert!(press_leaves(true, top, saw), "every later mute shares it, so a press mutes");
    }
}
