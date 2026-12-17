//! The `ShellHost` conformance suite (`tests/conformance/`, docs/LINUX.md section 6) on
//! `LinuxShell` against the session's real services. The stage reads what they did through
//! connections of the test's own: the `Notify` calls the session bus carries, through a monitor
//! connection (`org.freedesktop.DBus.Monitoring`); the locks logind lists for this process, and
//! its manager's `PropertiesChanged`, which follows each lock that starts or stops; and logind's
//! `Lock` signals for this process's session. It locks and unlocks the session as a screen locker
//! does, with logind's `SetLockedHint`, which logind allows the session's owner, and sets the
//! hint back when it drops, a panicking test's included.
//!
//! What the stage lacks the session lacks: a display hold. Nothing owns
//! `org.freedesktop.ScreenSaver` in the session, so the Inhibit portal's GTK backend takes the
//! desktop's request and holds nothing (`keep_awake`'s doc); the private bus's GNOME session
//! manager shows that hold in CI.
//!
//! The `SystemMemory` suite (`memory`) and the `MachineProbe` suite (`machine`) run here too, on
//! the runner's own machine and, for the power facts, the session's real daemons, and the
//! `PathProbe` suite (`paths`) on its file systems.

use std::collections::HashMap;

use eileen_dbus_linux::session_bus;
use eileen_dbus_linux::testing::{next_message, ready_now, round_trip};
use eileen_shell_linux::LinuxShell;
use zbus::message::Type;
use zbus::{MatchRule, MessageStream, OwnedObjectPath, OwnedVariant};

use super::keep_awake::locks_of_this_process;
use super::{LOGIND, MANAGER, MANAGER_PATH, Session, shell};
use suite::ShellStage;
use verdict::{Lacks, Verdict};

mod machine;
mod memory;
mod paths;

#[path = "../../conformance/verdict.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod verdict;

#[path = "../../conformance/shell_host.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;

/// The interface of a logind session object, and of the notification server.
const SESSION: &str = "org.freedesktop.login1.Session";
const NOTIFICATIONS: &str = "org.freedesktop.Notifications";

/// What the session lacks, as the display case's verdict names it.
const NO_SCREENSAVER: &str = "a display hold: nothing owns org.freedesktop.ScreenSaver here";

/// A `Notify` call's arguments: app name, replaced id, icon, summary, body, actions, hints and
/// timeout.
type Notify =
    (String, u32, String, String, String, Vec<String>, HashMap<String, OwnedVariant>, i32);

/// `LinuxShell` on the session's real buses, and what the test's own connections see.
struct RealServices {
    shell: LinuxShell,
    session: Session,
    /// This process's logind session.
    path: OwnedObjectPath,
    /// The `Notify` calls on the session bus, from the monitor; `None` only while the stage drops.
    notifies: Option<MessageStream>,
    /// The session's `Lock` signals, and how many have come.
    locks: Option<MessageStream>,
    lock_asks: u32,
    /// logind's manager's `PropertiesChanged`.
    inhibitors: Option<MessageStream>,
    /// Whether the stage has set the session's locked hint, to set it back.
    hinted: bool,
}

impl RealServices {
    fn new() -> Self {
        let session = Session::new();
        let system = session.system();
        let (path, notifies, locks, inhibitors) = session.block_on(async {
            let pid = std::process::id();
            let reply = system
                .call_method(Some(LOGIND), MANAGER_PATH, Some(MANAGER), "GetSessionByPID", &(pid,))
                .await
                .unwrap();
            let path: OwnedObjectPath = reply.body().deserialize().unwrap();
            let lock = signal(path.as_str(), SESSION).member("Lock").build().unwrap();
            let locks = MessageStream::for_match_rule(lock, system, None).await.unwrap();
            let changed = signal(MANAGER_PATH, "org.freedesktop.DBus.Properties");
            let changed = changed.member("PropertiesChanged").arg(0, MANAGER).build().unwrap();
            let inhibitors = MessageStream::for_match_rule(changed, system, None).await;
            (path, monitor().await, locks, inhibitors.unwrap())
        });
        let (notifies, locks, inhibitors) = (Some(notifies), Some(locks), Some(inhibitors));
        let shell = shell();
        Self { shell, session, path, notifies, locks, lock_asks: 0, inhibitors, hinted: false }
    }
}

/// A rule for logind's signals from `path` on `interface`.
fn signal<'p>(path: &'p str, interface: &'static str) -> zbus::match_rule::Builder<'p> {
    MatchRule::builder().msg_type(Type::Signal).sender(LOGIND).path(path).interface(interface)
}

/// Sets the locked hint of the logind session at `path`, as its screen locker does.
async fn locked_hint(
    system: &zbus::Connection,
    path: &OwnedObjectPath,
    locked: bool,
) -> zbus::Result<()> {
    let hint = (locked,);
    let reply =
        system.call_method(Some(LOGIND), path.as_str(), Some(SESSION), "SetLockedHint", &hint);
    reply.await.map(|_reply| ())
}

/// The `Notify` calls the session bus carries from now on, seen by a connection that becomes a
/// monitor for them alone: the bus sends it a copy of each, and `last_toast` waits for the next.
async fn monitor() -> MessageStream {
    let monitor = session_bus().await.unwrap();
    let rule = MatchRule::builder().msg_type(Type::MethodCall).interface(NOTIFICATIONS);
    let rule = rule.member("Notify").build().unwrap();
    let proxy = zbus::fdo::MonitoringProxy::new(&monitor).await.unwrap();
    proxy.become_monitor(&[rule], 0).await.unwrap();
    MessageStream::from(&monitor)
}

impl Drop for RealServices {
    fn drop(&mut self) {
        if self.hinted {
            let unlocked = locked_hint(self.session.system(), &self.path, false);
            let _ignored = self.session.block_on(unlocked);
        }
        // The streams end inside their runtime's context; the session's own drop ends its
        // connection there too.
        let _context = self.session.runtime.enter();
        self.notifies = None;
        self.locks = None;
        self.inhibitors = None;
    }
}

impl ShellStage for RealServices {
    type Shell = LinuxShell;

    fn shell(&self) -> &LinuxShell {
        &self.shell
    }

    fn last_toast(&mut self) -> Result<Option<(String, String)>, Lacks> {
        let notifies = self.notifies.as_mut().unwrap();
        let toast = self.session.block_on(async {
            loop {
                let call = next_message(notifies).await;
                let notify = call.body().deserialize::<Notify>();
                if let Ok((app, _replaces, _icon, summary, body, ..)) = notify
                    && app == "Eileen"
                {
                    break (summary, body);
                }
            }
        });
        Ok(Some(toast))
    }

    fn system_holds(&mut self, settled: u32) -> Result<u32, Lacks> {
        let (system, changes) = (self.session.system(), self.inhibitors.as_mut().unwrap());
        let held = self.session.block_on(async {
            loop {
                let locks = locks_of_this_process(system).await;
                let held = locks.iter().filter(|[_what, who, ..]| who == "Eileen").count();
                if held == usize::try_from(settled).unwrap() {
                    break held;
                }
                // logind says so in its manager's properties once a lock starts or stops.
                let _changed = next_message(changes).await;
            }
        });
        Ok(u32::try_from(held).unwrap())
    }

    fn display_holds(&mut self, _settled: u32) -> Result<u32, Lacks> {
        Err(Lacks(NO_SCREENSAVER))
    }

    fn session_locks(&mut self, locked: bool) -> Result<(), Lacks> {
        self.session.block_on(locked_hint(self.session.system(), &self.path, locked)).unwrap();
        self.hinted = locked;
        Ok(())
    }

    fn lock_asks(&mut self) -> Result<u32, Lacks> {
        let (system, locks) = (self.session.system(), self.locks.as_mut().unwrap());
        let seen = self.session.block_on(async {
            // logind sends the signal before it answers `Lock()`, so after a round trip to logind
            // every signal it sent is in the stream.
            round_trip(system, Some(LOGIND)).await;
            let mut seen = 0;
            while let Some(lock) = ready_now(locks) {
                lock.unwrap();
                seen += 1;
            }
            seen
        });
        self.lock_asks += seen;
        Ok(self.lock_asks)
    }
}

/// Asserts that a case found `expected`, and says in the run's log what the session lacked.
fn judged(found: &Verdict, expected: &Verdict) {
    if let Verdict::Unchecked(lacks) = found {
        eprintln!("unchecked from the step that needs {lacks}");
    }
    assert_eq!(found, expected, "the case's verdict against the session's services");
}

#[test]
fn toast_shows_the_toast() {
    judged(&suite::toast_shows_the_toast(&mut RealServices::new()), &Verdict::Kept);
}

#[test]
fn keep_awake_holds_the_system_until_the_request_drops() {
    let mut stage = RealServices::new();
    let found = suite::keep_awake_holds_the_system_until_the_request_drops(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn keep_awake_holds_the_display_until_the_request_drops() {
    let mut stage = RealServices::new();
    let found = suite::keep_awake_holds_the_display_until_the_request_drops(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_SCREENSAVER));
}

#[test]
fn dropping_a_power_request_releases_it_alone() {
    let found = suite::dropping_a_power_request_releases_it_alone(&mut RealServices::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn session_locked_reads_the_session_lock_state() {
    let found = suite::session_locked_reads_the_session_lock_state(&mut RealServices::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn lock_workstation_asks_the_session_to_lock() {
    let found = suite::lock_workstation_asks_the_session_to_lock(&mut RealServices::new());
    judged(&found, &Verdict::Kept);
}
