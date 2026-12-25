//! A key in the terminal that mutes and unmutes a console run on a Mac, where no menu bar and no
//! mute hotkey run yet (WP13 builds them), so that "Eileen, mute" no longer needs a restart. A
//! press of `m` in the terminal `eileen run --console` runs in is a press of the mute, as the
//! Windows hotkey's is (BUILD.md section 2.9): it goes to the core as `UserInput::MutePress`,
//! numbered above the last press the core took, carrying the mute the console has printed and the
//! number of that mute (`MuteMark::epoch`), once that line has been on the terminal for
//! [`REACTION`], or nothing. The core's compare and set (`eileen_core`'s `mute` module) does the
//! rest unchanged: it unmutes only the mute the press names and mutes on every other press, so a
//! stale press, one within the second after a mute, and one that saw the microphone on all mute.
//!
//! - **What counts.** A read of one byte, `m` or `M` ([`asks`]). A paste, an escape sequence and
//!   Alt with a key come as several bytes and do nothing; so does every other key. The terminal
//!   module ([`super::tty`]) reads only a terminal that is the run's own and in the foreground,
//!   and only while stdout is a terminal too, so piped stdin never presses and the person can see
//!   the line that names the key.
//! - **What it saw.** The console says what it printed, after the write and its flush
//!   ([`crate::console::Printed`]), and the component takes the time it heard that from its own
//!   clock, never sooner. A new mute, or a core that started again (its number or its answer goes
//!   back), starts the second again.
//! - **Bounds.** [`PRESSES_MAX`] presses wait for the component; a key past them is dropped, and
//!   so is a press the core's full queue refuses: nothing changes, and the line says so by not
//!   changing, so the person presses again. Mute is always one press away.
//!
//! Prior art, read in its source for this design. The console of the voice agents framework
//! (`livekit/agents` at `a1e3c415`, `livekit-agents/livekit/agents/cli/readchar.py` and
//! `cli/_legacy.py`) reads one key at a time with line editing and echo off and `ISIG` on, so
//! Ctrl+C stays the terminal's signal, toggles text and audio with Ctrl+T, lists its keys on the
//! screen, and restores the saved modes in a `finally`. The streamed voice example of the agents SDK
//! (`openai/openai-agents-python` at `e5a888ce`, `examples/voice/streamed/main.py`)
//! starts and stops recording with K and says so on its status line. Codex's TUI (`openai/codex`
//! at `f8cc658d`, `codex-rs/tui/src/tui.rs`) refuses to start unless stdin and stdout are both
//! terminals and restores the terminal from a panic hook. Taken: the cbreak mode with `ISIG`, a
//! letter that says what it does, the line that names it, the check of both ends, the restore on
//! every way out. Better here: the agents console sets and restores the modes around every key, flushing
//! what was typed between keys (`TCSAFLUSH`), and any process that types into the terminal
//! toggles its mode; here the mode is set once, a key is one byte alone, and the key only
//! proposes: the core decides against the mute the person saw, by its number.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use eileen_contracts::core_io::{EffectFamily, Input, UserInput};
use eileen_contracts::hud::MuteSeen;
use eileen_contracts::ids::{Envelope, MonoTime, PressId, TraceCtx, WallTime};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError};
use eileen_platform::shell_component::REACTION;
use eileen_stdx::clock::Clock;
use tokio::sync::{mpsc, watch};

use crate::console::Printed;

/// The component's name.
const NAME: &str = "console-keys";

/// The most presses that wait for the component.
#[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "only a Mac run reads the key"))]
pub(super) const PRESSES_MAX: usize = 8;

/// Whether one read from the terminal is a press of the key: `m` alone, or `M` with Shift or Caps
/// Lock. More bytes in one read are a paste, an escape sequence or Alt with a key.
#[cfg_attr(
    all(not(test), not(target_os = "macos")),
    expect(dead_code, reason = "only a Mac run and the tests read the key")
)]
pub(crate) const fn asks(read: &[u8]) -> bool {
    matches!(read, [b'm' | b'M'])
}

/// The presses of the key, numbered, and the mute the console printed.
#[derive(Debug, Default)]
pub(crate) struct Presses {
    /// The mute the console printed last, and when the component heard it was.
    printed: Option<(MuteSeen, MonoTime)>,
    /// The last press the core took.
    answers: Option<PressId>,
    /// The next press's number: above every one the core has answered.
    next: u64,
}

impl Presses {
    /// The console printed `printed`, as heard at `at`.
    pub(crate) fn printed(&mut self, printed: Printed, at: MonoTime) {
        let Printed { mark, answers } = printed;
        let old = self.printed.map(|(old, _)| old);
        let again = old.is_some_and(|old| mark.epoch < old.epoch) || answers < self.answers;
        if let Some(PressId(answered)) = answers {
            self.next = self.next.max(answered.saturating_add(1));
        }
        self.answers = answers;
        if again || old != Some(mark) {
            self.printed = Some((mark, at));
        }
    }

    /// A press of the key at `now`: numbered, and carrying the mute the console has printed for
    /// [`REACTION`], if any.
    pub(crate) fn press(&mut self, now: MonoTime) -> UserInput {
        let press = PressId(self.next);
        self.next = self.next.saturating_add(1);
        let known = |at: MonoTime| u128::from(now.0.saturating_sub(at.0)) >= REACTION.as_nanos();
        let seen = self.printed.filter(|(mark, at)| mark.muted && known(*at)).map(|(mark, _)| mark);
        UserInput::MutePress { press, seen }
    }
}

/// Where the key's presses come from, and what keeps the terminal in its mode until the view ends.
pub(in crate::cli::run) struct KeySource {
    /// A message for each press of the key.
    pub(super) pressed: mpsc::Receiver<()>,
    /// Restores the terminal when dropped.
    pub(super) held: Box<dyn Send>,
    /// The process's clock.
    pub(super) clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for KeySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeySource").finish_non_exhaustive()
    }
}

/// The component that sends the core a press for each key, with what the console printed. It
/// claims no effect: what it knows of the mute comes from the console.
pub(super) struct Keys {
    pub(super) pressed: mpsc::Receiver<()>,
    pub(super) printed: watch::Receiver<Option<Printed>>,
    pub(super) clock: Arc<dyn Clock>,
}

impl Component for Keys {
    fn name(&self) -> &'static str {
        NAME
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[]
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(run(*self, ctx))
    }
}

/// Sends a press for each key until shutdown, or until the terminal's reader has gone.
async fn run(keys: Keys, ctx: ComponentCtx) -> Result<(), ComponentError> {
    let Keys { mut pressed, mut printed, clock } = keys;
    let mut presses = Presses::default();
    let mut stop = ctx.shutdown.wait();
    loop {
        tokio::select! {
            biased;
            () = &mut stop => return Ok(()),
            // What was printed goes first, so a press after it saw it.
            Ok(()) = printed.changed() => {
                let now = *printed.borrow_and_update();
                if let Some(now) = now {
                    presses.printed(now, clock.mono());
                }
            }
            key = pressed.recv() => {
                let Some(()) = key else { return Ok(()) };
                let body = Input::User(presses.press(clock.mono()));
                // The driver stamps it.
                let (at, mono, trace) = (WallTime(0), MonoTime(0), TraceCtx::default());
                let _refused = ctx.inputs.send(Envelope { seq: 0, at, mono, ctx: trace, body });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::core_io::UserInput;
    use eileen_contracts::hud::MuteSeen;
    use eileen_contracts::ids::{MonoTime, PressId};

    use super::{Presses, REACTION, asks};
    use crate::console::Printed;

    fn at(ms: u64) -> MonoTime {
        MonoTime(ms * 1_000_000)
    }

    fn muted(epoch: u64, answers: Option<u64>) -> Printed {
        Printed { mark: MuteSeen { muted: true, epoch }, answers: answers.map(PressId) }
    }

    fn seen(input: &UserInput) -> Option<MuteSeen> {
        let UserInput::MutePress { seen, .. } = input else { panic!("a press: {input:?}") };
        *seen
    }

    fn number(input: &UserInput) -> u64 {
        let UserInput::MutePress { press, .. } = input else { panic!("a press: {input:?}") };
        press.0
    }

    #[test]
    fn only_m_alone_in_one_read_is_a_press() {
        assert!(asks(b"m") && asks(b"M"), "the key, with or without Shift");
        for read in [&b" "[..], b"\n", b"\x03", b"q", b"mm", b"am", b"\x1bm", b"\x1b[M", b""] {
            assert!(!asks(read), "{read:?}: another key, a paste, Alt+m or an escape sequence");
        }
    }

    #[test]
    fn a_press_names_the_printed_mute_only_after_the_second() {
        let mut presses = Presses::default();
        assert_eq!(seen(&presses.press(at(0))), None, "nothing printed yet");
        presses.printed(muted(4, None), at(1_000));
        let reaction = u64::try_from(REACTION.as_millis()).unwrap();
        assert_eq!(seen(&presses.press(at(1_000 + reaction - 1))), None, "within the second");
        let late = presses.press(at(1_000 + reaction));
        assert_eq!(seen(&late), Some(MuteSeen { muted: true, epoch: 4 }), "after it");
        let on = Printed { mark: MuteSeen { muted: false, epoch: 5 }, answers: None };
        presses.printed(on, at(5_000));
        assert_eq!(seen(&presses.press(at(9_000))), None, "the microphone on: the press mutes");
    }

    #[test]
    fn a_new_mute_or_a_core_that_started_again_starts_the_second_again() {
        let mut presses = Presses::default();
        presses.printed(muted(4, None), at(0));
        presses.printed(muted(4, None), at(5_000));
        assert!(seen(&presses.press(at(5_000))).is_some(), "the same mute, printed again");
        presses.printed(muted(6, Some(0)), at(6_000));
        assert_eq!(seen(&presses.press(at(6_500))), None, "a mute since: its own second");
        presses.printed(muted(2, None), at(8_000));
        assert_eq!(seen(&presses.press(at(8_500))), None, "a core that started again");
    }

    #[test]
    fn presses_are_numbered_above_every_answered_one() {
        let mut presses = Presses::default();
        assert_eq!(number(&presses.press(at(0))), 0);
        presses.printed(muted(1, Some(7)), at(0));
        assert_eq!(number(&presses.press(at(0))), 8, "above the answered press");
        assert_eq!(number(&presses.press(at(0))), 9, "then in the order heard");
    }
}
