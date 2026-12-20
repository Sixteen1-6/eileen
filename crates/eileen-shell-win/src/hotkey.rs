//! What counts as a physical press of the mute hotkey, and what a press asks of the core.
//!
//! `RegisterHotKey` fires for its chord however it was pressed, `SendInput` included. Raw Input
//! names the device of a real key press and none for an injected one, so a press is physical
//! only when a device pressed the chord's key just before the hotkey message, while a device
//! held each of its modifiers (BUILD.md section 2.9). The modifiers count too: otherwise a
//! program could hold Ctrl and Alt by injection and wait for the user to type an M. Any other
//! press can only mute, which is always safe.

use eileen_contracts::core_io::UserInput;
use eileen_platform::PlatformError;
use eileen_platform::chord::{Chord, Modifiers};

use crate::edges::Edges;

/// The id `register_hotkey` takes for the hotkey that mutes and unmutes.
pub const MUTE_HOTKEY: u32 = 1;

/// The modifiers a chord can hold, in the order [`Presses`] keeps them.
const MODIFIERS: [Modifiers; 4] =
    [Modifiers::CTRL, Modifiers::ALT, Modifiers::SHIFT, Modifiers::WIN];

/// How long a modifier counts as held after a device pressed it, in milliseconds. Windows
/// reports no key while the lock screen or a consent prompt has the keyboard, so a release can
/// be missed; without a bound that modifier would count as held until it was pressed again.
/// Three seconds is longer than anyone holds Ctrl and Alt on the way to the M.
const HELD_MS: u32 = 3_000;

/// How soon a key that stays down is reported again at the latest, in milliseconds: the
/// Filter Keys setting can slow the first repeat and each one after it to two seconds. A down that follows another
/// within this long, with no release between them, is the same press.
const REPEAT_MS: u32 = 2_500;

/// The part of the registered chord a key is. It names no other key, so nothing the user types
/// leaves the Raw Input module (check 25).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// The chord's modifier at this place in the list of four.
    Modifier(usize),
    /// The chord's key.
    Key,
}

impl Part {
    /// Which part of `chord` the key with virtual-key code `code` is, counting a left or right
    /// modifier key as the modifier.
    pub(crate) const fn of(chord: Chord, code: u16) -> Option<Self> {
        let (place, modifier) = match code {
            0x11 | 0xA2 | 0xA3 => (0, Modifiers::CTRL),
            0x12 | 0xA4 | 0xA5 => (1, Modifiers::ALT),
            0x10 | 0xA0 | 0xA1 => (2, Modifiers::SHIFT),
            0x5B | 0x5C => (3, Modifiers::WIN),
            _ if code == chord.key().0 => return Some(Self::Key),
            _ => return None,
        };
        if chord.modifiers().contains(modifier) { Some(Self::Modifier(place)) } else { None }
    }
}

/// The chord a hotkey's `text` names, when Eileen may register it. A chord whose key is itself
/// a modifier would fire as the user reaches for any other shortcut, and a typing key without
/// Ctrl, Alt or the Windows key would be taken away from every app.
pub(crate) fn chord(text: &str) -> Result<Chord, PlatformError> {
    let invalid =
        |detail: &str| PlatformError::Invalid { what: "hotkey", detail: detail.to_owned() };
    let chord = Chord::parse(text).map_err(|error| invalid(&error.to_string()))?;
    let key = chord.key().0;
    if matches!(key, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5) {
        return Err(invalid("a hotkey needs a key besides its modifiers"));
    }
    let commands = [Modifiers::CTRL, Modifiers::ALT, Modifiers::WIN];
    let holds_one = commands.into_iter().any(|modifier| chord.modifiers().contains(modifier));
    if key == 0x7B {
        return Err(invalid("Windows keeps f12 for debuggers"));
    }
    if !holds_one && !(0x70..=0x87).contains(&key) {
        return Err(invalid("a hotkey must hold ctrl, alt or win, or be a function key"));
    }
    Ok(chord)
}

/// What a device did with the keys of one registered chord: times only, and only of the
/// chord's own keys.
#[derive(Debug)]
pub(crate) struct Presses {
    chord: Chord,
    /// When a device last pressed each of [`MODIFIERS`] that it has not released.
    held: [Option<u32>; MODIFIERS.len()],
    /// When a device last said the chord's key was down, if it has not released it since.
    key_down: Option<u32>,
    /// When a device pressed the chord's key while it held all the chord's modifiers.
    chord_edges: Edges,
}

impl Presses {
    pub(crate) fn new(chord: Chord) -> Self {
        Self { chord, held: [None; MODIFIERS.len()], key_down: None, chord_edges: Edges::default() }
    }

    pub(crate) const fn chord(&self) -> Chord {
        self.chord
    }

    /// Notes that `part` of the chord went down or up at message time `at`. An injected edge
    /// leaves no trace: it neither presses a key nor releases one a device holds.
    ///
    /// The modifiers are judged here, as the key goes down, and not when the hotkey message is
    /// handled: by then the user may have let go of a chord they only tapped. A key held down
    /// says so again and again and Windows sends one hotkey message for all of it, so only the
    /// first down is an edge: the others would each vouch for a message a program posts.
    pub(crate) fn key_edge(&mut self, part: Part, down: bool, from_device: bool, at: u32) {
        if !from_device {
            return;
        }
        match part {
            Part::Modifier(place) => {
                if let Some(held) = self.held.get_mut(place) {
                    *held = down.then_some(at);
                }
            }
            Part::Key => {
                let last = std::mem::replace(&mut self.key_down, down.then_some(at));
                let repeats = last.is_some_and(|last| at.wrapping_sub(last) <= REPEAT_MS);
                if down && !repeats && self.modifiers_held(at) {
                    self.chord_edges.note(at);
                }
            }
        }
    }

    /// Whether a device holds every modifier of the chord at `at`.
    fn modifiers_held(&self, at: u32) -> bool {
        MODIFIERS.into_iter().zip(self.held).all(|(modifier, since)| {
            !self.chord.modifiers().contains(modifier)
                || since.is_some_and(|since| at.wrapping_sub(since) <= HELD_MS)
        })
    }

    /// What the hotkey message at message time `at` asks of the core: a toggle when a device
    /// vouches for it, otherwise only ever a mute. A message another thread `sent` never
    /// vouches: Windows posts the real one, and a sent message has no time of its own.
    pub(crate) fn pressed(&mut self, at: u32, sent: bool) -> UserInput {
        let vouched = self.chord_edges.vouch(at);
        if vouched && !sent { UserInput::ToggleMute } else { UserInput::SetMute(true) }
    }
}

#[cfg(test)]
mod tests;
