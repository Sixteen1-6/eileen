//! The suite on `FakeShellHost`. The fake keeps one record for both kinds of hold, and its
//! session locks only through `lock_workstation` and never unlocks (finding CS2 in
//! docs/wp/WP10-linux.md), so the stage locks it that way.

use eileen_platform::{FakeShellHost, ShellHost};

use super::suite::{self, ShellStage};
use super::verdict::{Lacks, Verdict};

/// What the fake lacks, should a case unlock it.
const NEVER_UNLOCKS: &str = "an unlock: FakeShellHost's session never unlocks once locked";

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
