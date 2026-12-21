//! The suite on `FakeShellHost`. The fake keeps one record for both kinds of hold, and its
//! session locks only through `lock_workstation` and never unlocks (finding CS2 in
//! docs/wp/WP10-linux.md), so the stage locks it that way. It shows its tray to no other
//! process, and records its hotkeys with no way to press one or to give another app a chord
//! (CS15), so the cases that need those are unchecked; the stage hands the input watchers the
//! user's input through the fake's own `send_input`.

use std::time::Duration;

use eileen_contracts::core_io::KeyEdge;
use eileen_platform::{FakeShellHost, ShellHost, ShellInputEvent, TrayState, VirtualKey};

use super::suite::{self, ShellStage};
use super::verdict::{Lacks, Verdict};

/// What the fake lacks, should a case unlock it.
const NEVER_UNLOCKS: &str = "an unlock: FakeShellHost's session never unlocks once locked";
/// What the fake lacks for the tray's deadline.
const NO_TRAY_HOST: &str = "a tray host to hang: FakeShellHost shows its tray to no other process";
/// What the fake lacks for its hotkeys (CS15).
const NO_PRESS: &str = "a press: FakeShellHost records its hotkeys and cannot be pressed";
const NO_OTHER_APP: &str =
    "another app's chord: FakeShellHost refuses only a chord registered through itself";

/// The name the stage gives the fake's one tray.
const TRAY: &str = "FakeShellHost's tray";

/// `FakeShellHost`, whose own records are what the stage reads.
#[derive(Debug, Default)]
struct OnTheFake {
    shell: FakeShellHost,
}

impl ShellStage for OnTheFake {
    type Shell = FakeShellHost;

    fn shell(&self) -> &FakeShellHost {
        &self.shell
    }

    fn last_toast(&mut self) -> Result<Option<(String, String)>, Lacks> {
        Ok(self.shell.toasts().pop().map(|toast| (toast.title, toast.body)))
    }

    fn system_holds(&mut self, _settled: u32) -> Result<u32, Lacks> {
        Ok(self.shell.power_requests())
    }

    fn display_holds(&mut self, _settled: u32) -> Result<u32, Lacks> {
        Ok(self.shell.power_requests())
    }

    fn session_locks(&mut self, locked: bool) -> Result<(), Lacks> {
        let now = self.shell.session_locked().unwrap();
        if locked && !now {
            self.shell.lock_workstation().unwrap();
        }
        if now && !locked { Err(Lacks(NEVER_UNLOCKS)) } else { Ok(()) }
    }

    fn lock_asks(&mut self) -> Result<u32, Lacks> {
        // The fake records a request to lock as its session's state alone.
        Ok(u32::from(self.shell.session_locked().unwrap()))
    }

    fn trays(&mut self) -> Result<Vec<(String, TrayState)>, Lacks> {
        Ok(self.shell.tray().map(|state| (TRAY.to_owned(), state)).into_iter().collect())
    }

    fn tray_host_hangs(&mut self) -> Result<Duration, Lacks> {
        Err(Lacks(NO_TRAY_HOST))
    }

    fn shortcuts_granted(&mut self) -> Result<(), Lacks> {
        // The fake asks no one: it takes every chord it has not taken before.
        Ok(())
    }

    fn press_chord(&mut self, _chord: &str) -> Result<u32, Lacks> {
        Err(Lacks(NO_PRESS))
    }

    fn another_app_takes(&mut self, _chord: &str) -> Result<(), Lacks> {
        Err(Lacks(NO_OTHER_APP))
    }

    fn dictation_key(&mut self, _key: VirtualKey, edge: KeyEdge) -> Result<(), Lacks> {
        self.shell.send_input(ShellInputEvent::DictationKey(edge));
        Ok(())
    }

    fn physical_input(&mut self) -> Result<(), Lacks> {
        self.shell.send_input(ShellInputEvent::PhysicalActivity);
        Ok(())
    }

    fn runs_at_sign_in(&mut self) -> Result<bool, Lacks> {
        Ok(self.shell.runs_at_sign_in())
    }
}

#[test]
fn toast_shows_the_toast() {
    let verdict = suite::toast_shows_the_toast(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake records each toast");
}

#[test]
fn keep_awake_holds_the_system_until_the_request_drops() {
    let mut stage = OnTheFake::default();
    let verdict = suite::keep_awake_holds_the_system_until_the_request_drops(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the fake counts the requests it holds");
}

#[test]
fn keep_awake_holds_the_display_until_the_request_drops() {
    let mut stage = OnTheFake::default();
    let verdict = suite::keep_awake_holds_the_display_until_the_request_drops(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the same count");
}

#[test]
fn dropping_a_power_request_releases_it_alone() {
    let verdict = suite::dropping_a_power_request_releases_it_alone(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "each request releases its own count");
}

#[test]
fn session_locked_reads_the_session_lock_state() {
    let verdict = suite::session_locked_reads_the_session_lock_state(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "unlocked, then locked through lock_workstation");
}

#[test]
fn lock_workstation_asks_the_session_to_lock() {
    let verdict = suite::lock_workstation_asks_the_session_to_lock(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake's session reads locked once asked");
}

#[test]
fn set_tray_shows_the_state() {
    let verdict = suite::set_tray_shows_the_state(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake keeps the state it was given");
}

#[test]
fn set_tray_again_shows_the_new_state_in_the_same_tray() {
    let mut stage = OnTheFake::default();
    let verdict = suite::set_tray_again_shows_the_new_state_in_the_same_tray(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the fake keeps the last state, in its one tray");
}

#[test]
fn set_tray_answers_within_its_deadline_while_the_host_hangs() {
    let mut stage = OnTheFake::default();
    let verdict = suite::set_tray_answers_within_its_deadline_while_the_host_hangs(&mut stage);
    assert_eq!(verdict, Verdict::Unchecked(NO_TRAY_HOST), "the fake calls no other process");
}

#[test]
fn register_hotkey_hears_a_press_of_its_chord() {
    let verdict = suite::register_hotkey_hears_a_press_of_its_chord(&mut OnTheFake::default());
    // FIXME(CS15): checked once the fake can be pressed.
    assert_eq!(verdict, Verdict::Unchecked(NO_PRESS), "the chord is registered, and unpressed");
}

#[test]
fn register_hotkey_fails_for_a_chord_another_app_owns() {
    let mut stage = OnTheFake::default();
    let verdict = suite::register_hotkey_fails_for_a_chord_another_app_owns(&mut stage);
    // FIXME(CS15): checked once the fake can be given another app's chord.
    assert_eq!(verdict, Verdict::Unchecked(NO_OTHER_APP), "no other app to take the chord");
}

#[test]
fn watch_input_takes_the_dictation_keys_edges() {
    let verdict = suite::watch_input_takes_the_dictation_keys_edges(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake hands each watcher the edges sent to it");
}

#[test]
fn watch_input_takes_physical_activity() {
    let verdict = suite::watch_input_takes_physical_activity(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "and the activity sent to it");
}

#[test]
fn watch_input_takes_nothing_but_the_dictation_key_and_activity() {
    let mut stage = OnTheFake::default();
    let verdict = suite::watch_input_takes_nothing_but_the_dictation_key_and_activity(&mut stage);
    // FIXME(CS15): checked once the fake can be pressed.
    assert_eq!(verdict, Verdict::Unchecked(NO_PRESS), "the key's Down taken, the chord unpressed");
}

#[test]
fn dropping_the_input_watch_ends_its_calls() {
    let verdict = suite::dropping_the_input_watch_ends_its_calls(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "a dropped watcher is taken out of the fake's sinks");
}

#[test]
fn set_run_at_sign_in_adds_and_removes_the_entry() {
    let verdict = suite::set_run_at_sign_in_adds_and_removes_the_entry(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake records the entry's presence");
}
