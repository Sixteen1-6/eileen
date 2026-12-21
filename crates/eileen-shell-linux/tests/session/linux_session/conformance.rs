//! The `ShellHost` conformance suite (`tests/conformance/`, docs/LINUX.md section 6) on
//! `LinuxShell` against the session's real services. The stage reads what they did through
//! connections of the test's own: the `Notify` calls the session bus carries, through a monitor
//! connection (`org.freedesktop.DBus.Monitoring`); the locks logind lists for this process, and
//! its manager's `PropertiesChanged`, which follows each lock that starts or stops; and logind's
//! `Lock` signals for this process's session. It locks and unlocks the session as a screen locker
//! does, with logind's `SetLockedHint`, which logind allows the session's owner, and sets the
//! hint back when it drops, a panicking test's included. The shell writes Eileen's autostart
//! entry in the session's own autostart folder, which the stage reads as a session's autostart
//! does, and puts back as it found it when it drops.
//!
//! What the stage lacks the session lacks: a display hold, a tray host, global shortcuts and
//! physical activity.
//! Nothing owns `org.freedesktop.ScreenSaver` in the session, so the Inhibit portal's GTK backend
//! takes the desktop's request and holds nothing (`keep_awake`'s doc); the private bus's GNOME
//! session manager shows that hold in CI. The lane starts no tray host, so nothing there owns
//! `org.kde.StatusNotifierWatcher`, and the portal's GTK backend serves no `GlobalShortcuts`, so
//! no dialog grants a shortcut; the private bus's fake watcher and portal show both in CI. Its
//! weston serves no `org.gnome.Mutter.IdleMonitor`, and its headless backend has no seat, so no
//! device moves; the private bus's fake idle monitor shows the activity in CI.
//!
//! The `SystemMemory` suite (`memory`) and the `MachineProbe` suite (`machine`) run here too, on
//! the runner's own machine and, for the power facts, the session's real daemons, and the
//! `PathProbe` suite (`paths`) on its file systems.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_contracts::core_io::KeyEdge;
use eileen_dbus_linux::testing::{next_message, ready_now, round_trip};
use eileen_dbus_linux::{Bridge, session_bus};
use eileen_platform::{TrayState, VirtualKey};
use eileen_shell_linux::{LinuxShell, LinuxShellSettings, default_autostart_dir};
use zbus::message::Type;
use zbus::{MatchRule, MessageStream, OwnedObjectPath, OwnedVariant};

use super::keep_awake::locks_of_this_process;
use super::{LOGIND, MANAGER, MANAGER_PATH, Session, settings};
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

/// What the session lacks, as the verdicts name it.
const NO_SCREENSAVER: &str = "a display hold: nothing owns org.freedesktop.ScreenSaver here";
const NO_TRAY_HOST: &str = "a tray host: the lane starts none";
const NO_SHORTCUTS: &str = "global shortcuts: the portal's GTK backend serves no GlobalShortcuts";
const NO_ACTIVITY: &str = "physical activity: weston serves no org.gnome.Mutter.IdleMonitor";
const NO_HOME: &str = "an autostart folder: the session has no home folder";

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
    /// The session's autostart entry as the stage found it; `None` without a home folder.
    autostart: Option<EntryBack>,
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
        // The shell writes the entry in the session's own autostart folder, as Eileen's would.
        let folder = default_autostart_dir();
        let settings = LinuxShellSettings { autostart_dir: folder.clone(), ..settings() };
        let autostart = folder.map(|folder| EntryBack::new(&folder, &settings));
        let shell = LinuxShell::new(Bridge::start().unwrap(), settings);
        let (lock_asks, hinted) = (0, false);
        Self { shell, session, path, notifies, locks, lock_asks, inhibitors, hinted, autostart }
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

    fn trays(&mut self) -> Result<Vec<(String, TrayState)>, Lacks> {
        Err(Lacks(NO_TRAY_HOST))
    }

    fn tray_host_hangs(&mut self) -> Result<Duration, Lacks> {
        Err(Lacks(NO_TRAY_HOST))
    }

    fn shortcuts_granted(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_SHORTCUTS))
    }

    fn press_chord(&mut self, _chord: &str) -> Result<u32, Lacks> {
        Err(Lacks(NO_SHORTCUTS))
    }

    fn another_app_takes(&mut self, _chord: &str) -> Result<(), Lacks> {
        Err(Lacks(NO_SHORTCUTS))
    }

    fn dictation_key(&mut self, _key: VirtualKey, _edge: KeyEdge) -> Result<(), Lacks> {
        Err(Lacks(NO_SHORTCUTS))
    }

    fn physical_input(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_ACTIVITY))
    }

    fn runs_at_sign_in(&mut self) -> Result<bool, Lacks> {
        let autostart = self.autostart.as_ref().ok_or(Lacks(NO_HOME))?;
        Ok(autostart.starts_eileen())
    }
}

/// The session's autostart entry for Eileen as the stage found it, put back when the guard drops,
/// a panicking test's included: its text, or no entry, and no folder above it that was missing.
/// Best effort: a test that nextest's slow-timeout ends is killed, guard and all.
struct EntryBack {
    entry: PathBuf,
    /// The `Exec` line of an entry that starts the shell's program with its arguments, each word
    /// in double quotes, as the shell writes a word that needs no escape.
    exec: String,
    found: Option<Vec<u8>>,
    /// The folders that were missing, the autostart folder first, which a write makes.
    missing: Vec<PathBuf>,
}

impl EntryBack {
    /// A guard on the entry in `folder` that starts the program of `settings` with their
    /// arguments, `run` for Eileen's.
    fn new(folder: &Path, settings: &LinuxShellSettings) -> Self {
        let entry = folder.join("eileen.desktop");
        let found = match fs::read(&entry) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => panic!("the autostart entry could not be read: {error}"),
        };
        let missing = folder.ancestors().take_while(|dir| !dir.exists()).map(Path::to_owned);
        let program = std::iter::once(settings.program.display().to_string());
        let words = program.chain(settings.arguments.iter().cloned());
        let quoted: Vec<String> = words.map(|word| format!("\"{word}\"")).collect();
        let exec = format!("Exec={}", quoted.join(" "));
        Self { entry, exec, found, missing: missing.collect() }
    }

    /// Whether the folder holds an entry that a session's autostart reads, and that starts the
    /// shell's program with its arguments.
    fn starts_eileen(&self) -> bool {
        match fs::read_to_string(&self.entry) {
            Ok(entry) => entry.lines().any(|line| line == self.exec),
            Err(error) if error.kind() == ErrorKind::NotFound => false,
            Err(error) => panic!("the autostart entry could not be read: {error}"),
        }
    }
}

impl Drop for EntryBack {
    fn drop(&mut self) {
        if fs::read(&self.entry).ok() != self.found {
            let _ignored = match &self.found {
                Some(text) => fs::write(&self.entry, text),
                None => fs::remove_file(&self.entry),
            };
        }
        // A folder that holds anything is kept.
        for folder in &self.missing {
            let _ignored = fs::remove_dir(folder);
        }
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

#[test]
fn set_tray_shows_the_state() {
    let found = suite::set_tray_shows_the_state(&mut RealServices::new());
    judged(&found, &Verdict::Unchecked(NO_TRAY_HOST));
}

#[test]
fn set_tray_again_shows_the_new_state_in_the_same_tray() {
    let mut stage = RealServices::new();
    let found = suite::set_tray_again_shows_the_new_state_in_the_same_tray(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_TRAY_HOST));
}

#[test]
fn set_tray_answers_within_its_deadline_while_the_host_hangs() {
    let mut stage = RealServices::new();
    let found = suite::set_tray_answers_within_its_deadline_while_the_host_hangs(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_TRAY_HOST));
}

#[test]
fn register_hotkey_hears_a_press_of_its_chord() {
    let found = suite::register_hotkey_hears_a_press_of_its_chord(&mut RealServices::new());
    judged(&found, &Verdict::Unchecked(NO_SHORTCUTS));
}

#[test]
fn register_hotkey_fails_for_a_chord_another_app_owns() {
    let found = suite::register_hotkey_fails_for_a_chord_another_app_owns(&mut RealServices::new());
    judged(&found, &Verdict::Unchecked(NO_SHORTCUTS));
}

#[test]
fn watch_input_takes_the_dictation_keys_edges() {
    let found = suite::watch_input_takes_the_dictation_keys_edges(&mut RealServices::new());
    judged(&found, &Verdict::Unchecked(NO_SHORTCUTS));
}

#[test]
fn watch_input_takes_physical_activity() {
    let found = suite::watch_input_takes_physical_activity(&mut RealServices::new());
    judged(&found, &Verdict::Unchecked(NO_SHORTCUTS));
}

#[test]
fn watch_input_takes_nothing_but_the_dictation_key_and_activity() {
    let mut stage = RealServices::new();
    let found = suite::watch_input_takes_nothing_but_the_dictation_key_and_activity(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_SHORTCUTS));
}

#[test]
fn dropping_the_input_watch_ends_its_calls() {
    let found = suite::dropping_the_input_watch_ends_its_calls(&mut RealServices::new());
    judged(&found, &Verdict::Unchecked(NO_SHORTCUTS));
}

#[test]
fn set_run_at_sign_in_adds_and_removes_the_entry() {
    let found = suite::set_run_at_sign_in_adds_and_removes_the_entry(&mut RealServices::new());
    judged(&found, &Verdict::Kept);
}
