//! The suite on `LinuxShell` through a bridge on the private bus, against the fake logind (its
//! manager and the caller's session), GNOME session manager and notification server of the
//! clients' own tests, on `shell_host`'s runtime. The test's thread calls the shell as the core
//! does, blocking; the shell drops before the fakes and the bus. A request's drop returns once
//! its holds have ended, GNOME's `Uninhibit` answered after logind's lock closed, so the stage
//! counts at once.

use std::sync::atomic::Ordering;

use eileen_dbus_linux::DEFAULT_DEADLINE;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_shell_linux::LinuxShell;

use super::suite::{self, ShellStage};
use super::verdict::{Lacks, Verdict};
use crate::keep_awake::{FakeGnome, FakeManager, GNOME, GNOME_PATH, still_held};
use crate::notifications::{FakeServer, NAME, PATH, Recorder};
use crate::session_lock::FakeSession;
use crate::shell_host::{Fakes, shell_on};

/// `LinuxShell` on a private bus, with the fakes it calls and what they record.
struct OnFakeServices {
    shell: LinuxShell,
    _fakes: Fakes,
    _bus: PrivateBus,
    manager: FakeManager,
    gnome: FakeGnome,
    session: FakeSession,
    notifications: Recorder,
}

impl OnFakeServices {
    fn new() -> Self {
        let bus = PrivateBus::start();
        let mut fakes = Fakes::new();
        let (manager, session, gnome) =
            (FakeManager::default(), FakeSession::default(), FakeGnome::default());
        fakes.logind(&bus, manager.clone(), session.clone());
        fakes.serve(&bus, GNOME, GNOME_PATH, gnome.clone());
        let (server, notifications) = FakeServer::new(&["body"]);
        fakes.serve(&bus, NAME, PATH, server);
        let shell = shell_on(&bus, DEFAULT_DEADLINE);
        Self { shell, _fakes: fakes, _bus: bus, manager, gnome, session, notifications }
    }
}

impl ShellStage for OnFakeServices {
    type Shell = LinuxShell;

    fn shell(&self) -> &LinuxShell {
        &self.shell
    }

    fn last_toast(&mut self) -> Result<Option<(String, String)>, Lacks> {
        Ok(self.notifications.notifies().pop().map(|call| (call.summary, call.body)))
    }

    fn system_holds(&mut self, _settled: u32) -> Result<u32, Lacks> {
        // logind's ends of the locks still held: those whose caller's end is open.
        let mut held = 0;
        for watch in self.manager.watches.lock().unwrap().iter_mut() {
            watch.set_nonblocking(true).unwrap();
            held += u32::from(still_held(watch));
        }
        Ok(held)
    }

    fn display_holds(&mut self, _settled: u32) -> Result<u32, Lacks> {
        let taken = self.gnome.calls.lock().unwrap().len();
        let ended = self.gnome.uninhibits.lock().unwrap().len();
        Ok(u32::try_from(taken - ended).unwrap())
    }

    fn session_locks(&mut self, locked: bool) -> Result<(), Lacks> {
        self.session.locked.store(locked, Ordering::SeqCst);
        Ok(())
    }

    fn lock_asks(&mut self) -> Result<u32, Lacks> {
        Ok(self.session.locks.load(Ordering::SeqCst))
    }
}

#[test]
fn toast_shows_the_toast() {
    let verdict = suite::toast_shows_the_toast(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "one Notify, with the toast's title and body");
}

#[test]
fn keep_awake_holds_the_system_until_the_request_drops() {
    let mut stage = OnFakeServices::new();
    let verdict = suite::keep_awake_holds_the_system_until_the_request_drops(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "logind's lock, closed once the request dropped");
}

#[test]
fn keep_awake_holds_the_display_until_the_request_drops() {
    let mut stage = OnFakeServices::new();
    let verdict = suite::keep_awake_holds_the_display_until_the_request_drops(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "GNOME's inhibitor, ended once the request dropped");
}

#[test]
fn dropping_a_power_request_releases_it_alone() {
    let verdict = suite::dropping_a_power_request_releases_it_alone(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "each request's own logind lock");
}

#[test]
fn session_locked_reads_the_session_lock_state() {
    let mut stage = OnFakeServices::new();
    let verdict = suite::session_locked_reads_the_session_lock_state(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the session's LockedHint, read afresh");
}

#[test]
fn lock_workstation_asks_the_session_to_lock() {
    let verdict = suite::lock_workstation_asks_the_session_to_lock(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "the session's Lock(), once");
}
