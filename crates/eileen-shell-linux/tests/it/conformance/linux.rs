//! The suite on `LinuxShell` through a bridge on the private bus, against the fakes of the clients'
//! own tests: logind (its manager and the caller's session), GNOME's session manager, the
//! notification server, the `GlobalShortcuts` portal, which grants every request, GNOME's idle
//! monitor, and a tray watcher that takes every item, with the tray rig's connection playing the
//! tray's host; and an autostart folder of the stage's own. The test's thread calls the shell as
//! the core does, blocking; the shell drops before the fakes and the bus. A request's drop returns
//! once its holds have ended, GNOME's `Uninhibit` answered after logind's lock closed, so the
//! stage counts at once.
//!
//! The stage plays the desktop: it presses a shortcut in the session of the last bind the portal
//! was asked for that offers the key's trigger, which it names itself, fires every idle watch the
//! monitor holds as Mutter does at an input event, and reads a tray item's menu ids by clicking
//! each item. What `LinuxShell` hears of a press or a click reaches the shell's events, where the
//! stage reads it, since no `ShellHost` method returns it. What the stage lacks: another app that
//! owns a chord, since the portal settles a clash in its dialog (CS16 in docs/wp/WP10-linux.md).

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use eileen_contracts::core_io::KeyEdge;
use eileen_dbus_linux::{DEFAULT_DEADLINE, Names, name_owner, owner_changes};
use eileen_platform::{Deadline, TrayItem, TrayState, VirtualKey};
use eileen_shell_linux::{LinuxShell, LinuxShellEvent, TraySettings};
use tokio::sync::mpsc;
use zbus::fdo::RequestNameFlags;

use super::suite::{self, ShellStage};
use super::verdict::{Lacks, Verdict};
use crate::autostart::{Scratch, exec_line};
use crate::keep_awake::{FakeGnome, FakeManager, GNOME, GNOME_PATH, still_held};
use crate::notifications::{FakeServer, NAME, PATH, Recorder};
use crate::session_lock::FakeSession;
use crate::shell_activity::{FakeIdleMonitor, MONITOR, MONITOR_PATH, Watch, fire};
use crate::shell_host::{Fakes, settings};
use crate::shortcuts::{Bind, FakeShortcuts, Listed, Modes, Report, press};
use crate::tray::{ITEM, ITEM_PATH, Registration, Rig};

/// The tray watcher's name.
const WATCHER: &str = "org.kde.StatusNotifierWatcher";

/// The deadline of the stage whose tray host hangs: `set_tray` answers by half of it, and a short
/// one keeps the case short.
const HUNG: Deadline = Deadline::after(Duration::from_secs(1));

/// What the stage lacks.
const NO_OTHER_APP: &str = "an app that owns a chord: the GlobalShortcuts portal settles a clash \
                            in its dialog, and the stage's portal grants every shortcut";

/// The number of the next stage in this process, which names its autostart folder.
static NEXT_STAGE: AtomicU32 = AtomicU32::new(0);

/// `LinuxShell` on a private bus, with the fakes it calls and what they record.
struct OnFakeServices {
    shell: LinuxShell,
    /// The shell's events: each hotkey's press, the desktop's answers, each tray choice.
    events: mpsc::Receiver<LinuxShellEvent>,
    deadline: Deadline,
    /// The portal's connection, which its signals go out on, and what the portal reports. Before
    /// the fakes, so that their drop is the connection's last, inside their runtime's context.
    portal: zbus::Connection,
    reports: mpsc::Receiver<Report>,
    /// The last bind the portal was asked for.
    bind: Option<Bind>,
    /// The idle monitor's connection, which its `WatchFired` goes out on, what it reports, and the
    /// watches it holds, by ID with their callers: added, and not yet fired or removed.
    monitor: zbus::Connection,
    watches: mpsc::Receiver<Watch>,
    held: BTreeMap<u32, String>,
    fakes: Fakes,
    manager: FakeManager,
    gnome: FakeGnome,
    session: FakeSession,
    notifications: Recorder,
    /// The watcher's registrations, and the items registered so far.
    registrations: mpsc::Receiver<Registration>,
    items: Vec<String>,
    /// The tray's icon while muted, which the stage reads the mute state by.
    muted_icon: String,
    /// The autostart folder, and the `Exec` line of an entry that starts the settings' program
    /// with their arguments.
    autostart: PathBuf,
    exec: String,
    _scratch: Scratch,
    /// The bus, the watcher and the tray's host, last.
    rig: Rig,
}

impl OnFakeServices {
    fn new() -> Self {
        Self::within(DEFAULT_DEADLINE)
    }

    /// The stage, with a shell whose calls wait at most `deadline`.
    fn within(deadline: Deadline) -> Self {
        let mut rig = Rig::new();
        let registrations = rig.watcher();
        let mut fakes = Fakes::new();
        let (manager, session, gnome) =
            (FakeManager::default(), FakeSession::default(), FakeGnome::default());
        fakes.logind(&rig.bus, manager.clone(), session.clone());
        fakes.serve(&rig.bus, GNOME, GNOME_PATH, gnome.clone());
        let (server, notifications) = FakeServer::new(&["body"]);
        fakes.serve(&rig.bus, NAME, PATH, server);
        let (portal, reports) = FakeShortcuts::new(Modes::GRANT);
        let portal = fakes.shortcuts(&rig.bus, portal);
        let (monitor, watches) = FakeIdleMonitor::new(1);
        let flag = RequestNameFlags::DO_NOT_QUEUE;
        let monitor = fakes.serve_with(&rig.bus, MONITOR, MONITOR_PATH, monitor, flag);
        // Each test's own folder, whether the tests run in one process or one each.
        let stage = NEXT_STAGE.fetch_add(1, Ordering::SeqCst);
        let scratch = Scratch::new(&format!("conformance-{}-{stage}", std::process::id()));
        let settings = settings(deadline, Some(scratch.autostart()));
        let (autostart, exec) =
            (scratch.autostart(), exec_line(&settings.program, &settings.arguments));
        let muted_icon = TraySettings::default().muted_icon;
        let (shell, events) = rig.shell_with(settings);
        Self {
            shell,
            events,
            deadline,
            portal,
            reports,
            bind: None,
            monitor,
            watches,
            held: BTreeMap::new(),
            fakes,
            manager,
            gnome,
            session,
            notifications,
            registrations,
            items: Vec::new(),
            muted_icon,
            autostart,
            exec,
            _scratch: scratch,
            rig,
        }
    }

    /// The state the tray item `item` shows, as its host reads it.
    fn shown(&mut self, item: &str) -> TrayState {
        let icon = self.rig.property(item, ITEM_PATH, ITEM, "IconName");
        let tooltip = self.rig.property(item, ITEM_PATH, ITEM, "ToolTip");
        let (_icon, _pixmaps, _title, tooltip) =
            <(String, Vec<(i32, i32, Vec<u8>)>, String, String)>::try_from(tooltip).unwrap();
        let (_revision, root) = self.rig.layout(item, 0, -1);
        let mut menu = Vec::new();
        for node in root.children {
            let id = self.chosen(item, node.id);
            let label = node.label.unwrap_or_default();
            menu.push(TrayItem { id, label, checked: node.check.map(|state| state == 1) });
        }
        TrayState { muted: String::try_from(icon).unwrap() == self.muted_icon, tooltip, menu }
    }

    /// The id the shell hears for a click on the menu item `node` of the tray item `item`.
    fn chosen(&mut self, item: &str, node: i32) -> String {
        self.rig.menu_event(item, node, "clicked").unwrap();
        loop {
            if let LinuxShellEvent::TrayChoice(id) = self.rig.event(&mut self.events) {
                return id;
            }
        }
    }

    /// The last bind the portal was asked for that offers a shortcut with `trigger`, and that
    /// shortcut's ID, waiting for the next bind while the last offers none.
    fn bound(&mut self, trigger: &str) -> (Bind, String) {
        let offers = |(_id, _description, offered): &Listed| offered.as_deref() == Some(trigger);
        loop {
            while let Ok(report) = self.reports.try_recv() {
                if let Report::Bound(bind) = report {
                    self.bind = Some(bind);
                }
            }
            if let Some(bind) = &self.bind
                && let Some((id, ..)) = bind.shortcuts.iter().find(|listed| offers(listed))
            {
                return (bind.clone(), id.clone());
            }
            if let Report::Bound(bind) = self.reports.blocking_recv().unwrap() {
                self.bind = Some(bind);
            }
        }
    }

    /// Takes the idle monitor's report `watch` into the watches it holds.
    fn watched(&mut self, watch: Watch) {
        match watch {
            Watch::Added { id, caller } => drop(self.held.insert(id, caller)),
            Watch::Removed { id, .. } => drop(self.held.remove(&id)),
            Watch::Refused { .. } => {}
        }
    }

    /// Sends the portal's `member`, `Activated` or `Deactivated`, for the shortcut `id` of `bind`.
    fn press(&self, bind: &Bind, member: &str, id: &str) {
        let pressed = press(&self.portal, &bind.caller, member, &bind.session, id);
        self.fakes.runtime.block_on(pressed);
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

    fn trays(&mut self) -> Result<Vec<(String, TrayState)>, Lacks> {
        // The watcher reports a registration before it answers it, and `set_tray` answers `Ok`
        // once a watcher has the item: every registration made by then is in the channel.
        while let Ok(Registration { service, .. }) = self.registrations.try_recv() {
            if !self.items.contains(&service) {
                self.items.push(service);
            }
        }
        let mut trays = Vec::new();
        for item in self.items.clone() {
            // The watcher forgets an item that leaves the bus.
            let owner = self.rig.runtime.block_on(name_owner(self.rig.host(), &item)).unwrap();
            if owner.is_some() {
                let shown = self.shown(&item);
                trays.push((item, shown));
            }
        }
        Ok(trays)
    }

    fn tray_host_hangs(&mut self) -> Result<Duration, Lacks> {
        // The watcher leaves, and a connection that answers nothing takes its name.
        let runtime = self.rig.runtime.handle().clone();
        let _context = runtime.enter();
        let watchers = owner_changes(self.rig.host(), Names::Name(WATCHER));
        let mut watchers = runtime.block_on(watchers).unwrap();
        self.rig.stop_watchers();
        while runtime.block_on(watchers.next()).unwrap().new.is_some() {}
        let _silent = self.fakes.owner(&self.rig.bus, WATCHER, RequestNameFlags::DO_NOT_QUEUE);
        Ok(self.deadline.budget())
    }

    fn shortcuts_granted(&mut self) -> Result<(), Lacks> {
        // The portal grants every request (`Modes::GRANT`).
        Ok(())
    }

    fn press_chord(&mut self, chord: &str) -> Result<u32, Lacks> {
        let (bind, id) = self.bound(&trigger(chord));
        self.press(&bind, "Activated", &id);
        self.press(&bind, "Deactivated", &id);
        loop {
            if let LinuxShellEvent::Hotkey { id: heard, .. } = self.rig.event(&mut self.events) {
                return Ok(heard);
            }
        }
    }

    fn another_app_takes(&mut self, _chord: &str) -> Result<(), Lacks> {
        Err(Lacks(NO_OTHER_APP))
    }

    fn dictation_key(&mut self, key: VirtualKey, edge: KeyEdge) -> Result<(), Lacks> {
        let (bind, id) = self.bound(keysym(key));
        let member = if edge == KeyEdge::Down { "Activated" } else { "Deactivated" };
        self.press(&bind, member, &id);
        Ok(())
    }

    fn physical_input(&mut self) -> Result<(), Lacks> {
        // Mutter fires every user-active watch at the next input event, once; a stage whose shell
        // holds none yet waits for its next.
        while let Ok(watch) = self.watches.try_recv() {
            self.watched(watch);
        }
        while self.held.is_empty() {
            let watch = self.watches.blocking_recv().unwrap();
            self.watched(watch);
        }
        for (id, caller) in std::mem::take(&mut self.held) {
            self.fakes.runtime.block_on(fire(&self.monitor, &caller, id));
        }
        Ok(())
    }

    fn runs_at_sign_in(&mut self) -> Result<bool, Lacks> {
        // An entry that a session's autostart reads, and that starts the settings' program with
        // their arguments, `run` for Eileen's.
        match fs::read_to_string(self.autostart.join("eileen.desktop")) {
            Ok(entry) => Ok(entry.lines().any(|line| line == self.exec)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => panic!("the autostart entry could not be read: {error}"),
        }
    }
}

/// The trigger the desktop binds a press of `chord` to, in the XDG shortcuts specification's
/// form, as the stage's desktop names it: the modifiers in the specification's order, then the
/// key, a letter in lower case.
fn trigger(chord: &str) -> String {
    let parts: Vec<String> = chord.split('+').map(|part| part.trim().to_lowercase()).collect();
    let (key, modifiers) = parts.split_last().unwrap();
    let named = [("ctrl", "CTRL"), ("alt", "ALT"), ("shift", "SHIFT"), ("super", "LOGO")];
    let mut trigger: Vec<&str> = named
        .iter()
        .filter(|(word, _name)| modifiers.iter().any(|modifier| modifier == word))
        .map(|(_word, name)| *name)
        .collect();
    trigger.push(key);
    trigger.join("+")
}

/// The keysym the desktop binds a press of the key `key` alone to: the stage knows the suite's
/// dictation key, Caps Lock.
fn keysym(key: VirtualKey) -> &'static str {
    assert_eq!(key, VirtualKey(0x14), "the stage knows the keysym of Caps Lock alone");
    "Caps_Lock"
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

#[test]
fn set_tray_shows_the_state() {
    let verdict = suite::set_tray_shows_the_state(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "one item, registered, showing the state");
}

#[test]
fn set_tray_again_shows_the_new_state_in_the_same_tray() {
    let mut stage = OnFakeServices::new();
    let verdict = suite::set_tray_again_shows_the_new_state_in_the_same_tray(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the holder's one item, its properties and menu changed");
}

#[test]
fn set_tray_answers_within_its_deadline_while_the_host_hangs() {
    let mut stage = OnFakeServices::within(HUNG);
    let verdict = suite::set_tray_answers_within_its_deadline_while_the_host_hangs(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "Unavailable, while the registration goes on");
}

#[test]
fn register_hotkey_hears_a_press_of_its_chord() {
    let verdict = suite::register_hotkey_hears_a_press_of_its_chord(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "bound with the chord's trigger, and its press heard");
}

#[test]
fn register_hotkey_fails_for_a_chord_another_app_owns() {
    let mut stage = OnFakeServices::new();
    let verdict = suite::register_hotkey_fails_for_a_chord_another_app_owns(&mut stage);
    // FIXME(CS16): LinuxShell answers `Ok` for such a chord, since the desktop settles the clash.
    assert_eq!(verdict, Verdict::Unchecked(NO_OTHER_APP), "the portal grants every shortcut");
}

#[test]
fn watch_input_takes_the_dictation_keys_edges() {
    let verdict = suite::watch_input_takes_the_dictation_keys_edges(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "the dictation shortcut's Activated and Deactivated");
}

#[test]
fn watch_input_takes_physical_activity() {
    let verdict = suite::watch_input_takes_physical_activity(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "the idle monitor's WatchFired for the watch's own watch");
}

#[test]
fn watch_input_takes_nothing_but_the_dictation_key_and_activity() {
    let mut stage = OnFakeServices::new();
    let verdict = suite::watch_input_takes_nothing_but_the_dictation_key_and_activity(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "a hotkey's Activated and Deactivated reach no listener");
}

#[test]
fn dropping_the_input_watch_ends_its_calls() {
    let verdict = suite::dropping_the_input_watch_ends_its_calls(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "the dropped watch's listener is let go");
}

#[test]
fn set_run_at_sign_in_adds_and_removes_the_entry() {
    let mut stage = OnFakeServices::new();
    let verdict = suite::set_run_at_sign_in_adds_and_removes_the_entry(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the entry in the settings' folder, then none");
}
