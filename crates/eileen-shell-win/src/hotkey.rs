//! What counts as a physical press of the mute hotkey, and what a press asks of the core.
//!
//! `RegisterHotKey` fires for its chord however it was pressed, `SendInput` included, and gives
//! the key's press to nobody else, Raw Input included. What Windows does say is where the
//! hotkey's message came from: hardware, or a program. So the message itself vouches for the key,
//! and Raw Input, which names the device of a real key press and none for an injected one, for
//! the modifiers (BUILD.md section 2.9). They count too: otherwise a program could hold Ctrl and
//! Alt by injection and wait for the user to type an M. Any other press can only mute, which is
//! always safe.

use eileen_contracts::core_io::UserInput;
use eileen_platform::PlatformError;
use eileen_platform::chord::{Chord, Modifiers};

/// The id `register_hotkey` takes for the hotkey that mutes and unmutes.
pub const MUTE_HOTKEY: u32 = 1;

/// The modifiers a chord can hold, in the order [`Presses`] keeps them.
const MODIFIERS: [Modifiers; 4] =
    [Modifiers::CTRL, Modifiers::ALT, Modifiers::SHIFT, Modifiers::WIN];

/// How long a modifier counts as held after a device pressed it, in milliseconds. Windows
/// reports no key while the lock screen or a consent prompt has the keyboard, so a release can
/// be missed, and a program with a keyboard hook can swallow one; without a bound that modifier
/// would count as held until it was pressed again. Two seconds is longer than anyone holds Ctrl
/// and Alt on the way to the M; a press after that only mutes.
const HELD_MS: u32 = 2_000;

/// Which modifier of `chord` the key with virtual-key code `code` is, as its place in
/// [`MODIFIERS`]; a left or right key counts as the modifier. `None` for any other key, the
/// chord's own included, so nothing the user types leaves the Raw Input module (check 25).
pub(crate) const fn modifier_of(chord: Chord, code: u16) -> Option<usize> {
    let (place, modifier) = match code {
        0x11 | 0xA2 | 0xA3 => (0, Modifiers::CTRL),
        0x12 | 0xA4 | 0xA5 => (1, Modifiers::ALT),
        0x10 | 0xA0 | 0xA1 => (2, Modifiers::SHIFT),
        0x5B | 0x5C => (3, Modifiers::WIN),
        _ => return None,
    };
    if chord.modifiers().contains(modifier) { Some(place) } else { None }
}

/// The chord a hotkey's `text` names, when Eileen may register it. A chord whose key is itself
/// a modifier would fire as the user reaches for any other shortcut, a typing key without Ctrl,
/// Alt or the Windows key would be taken away from every app, and a key with no modifier at all
/// would have nothing but its message's source to vouch for it.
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
    let shifted_function_key =
        (0x70..=0x87).contains(&key) && chord.modifiers().contains(Modifiers::SHIFT);
    if !holds_one && !shifted_function_key {
        return Err(invalid("a hotkey must hold ctrl, alt or win, or shift with a function key"));
    }
    Ok(chord)
}

/// A device's latest press of one modifier, in the wrapping milliseconds of `GetMessageTime`.
#[derive(Debug, Clone, Copy)]
struct Press {
    down: u32,
    up: Option<u32>,
}

impl Press {
    /// Whether the modifier was down at `at`. The hotkey's message overtakes the Raw Input of the
    /// keys pressed with it, so by the time it is judged a tapped chord may be up again.
    fn holds(self, at: u32) -> bool {
        at.wrapping_sub(self.down) <= HELD_MS
            && self.up.is_none_or(|up| up.wrapping_sub(at) < 1 << 31)
    }
}

/// What a device did with the modifiers of one registered chord.
#[derive(Debug)]
pub(crate) struct Presses {
    chord: Chord,
    /// For each of [`MODIFIERS`].
    held: [Option<Press>; MODIFIERS.len()],
}

impl Presses {
    pub(crate) const fn new(chord: Chord) -> Self {
        Self { chord, held: [None; MODIFIERS.len()] }
    }

    pub(crate) const fn chord(&self) -> Chord {
        self.chord
    }

    /// Notes that the chord's modifier at `place` went down or up at message time `at`. Only a
    /// device presses a modifier, but anything lets go of it: a keyboard hook can swallow the
    /// release of the user's Ctrl and inject another, and then nobody holds the key any more. An
    /// injected release forgets the press altogether, because the program that injects it also
    /// chooses its time stamp, and a later one would hide the user's own release.
    pub(crate) fn modifier_edge(&mut self, place: usize, down: bool, from_device: bool, at: u32) {
        let Some(held) = self.held.get_mut(place) else { return };
        if down {
            if from_device {
                *held = Some(Press { down: at, up: None });
            }
        } else if !from_device {
            *held = None;
        } else if let Some(press) = held {
            press.up.get_or_insert(at);
        }
    }

    /// What the hotkey's message at message time `at` asks of the core: a toggle when it came
    /// `from_a_keyboard` while a device held every modifier, otherwise only ever a mute.
    pub(crate) fn pressed(&self, at: u32, from_a_keyboard: bool) -> UserInput {
        let held = MODIFIERS.into_iter().zip(self.held).all(|(modifier, press)| {
            !self.chord.modifiers().contains(modifier) || press.is_some_and(|press| press.holds(at))
        });
        if from_a_keyboard && held { UserInput::ToggleMute } else { UserInput::SetMute(true) }
    }
}

#[cfg(test)]
mod tests;
