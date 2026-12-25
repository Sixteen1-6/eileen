//! What the shell component logs: `shell.mutes`, which of the hotkey and the tray are there, and
//! `shell.unserved`, what the run lacks, with a portal, a tray watcher and a notification server
//! that are there, not there, late, or gone and back, on the private bus. The component runs on a
//! thread of the test's own, whose log is a channel of its lines, so each test waits for a line,
//! and gives up only after [`WITHIN`], and once the component has ended the channel has every line
//! it wrote.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_contracts::core_io::Effect;
use eileen_contracts::ids::Envelope;
use eileen_contracts::ports::ComponentError;
use eileen_dbus_linux::testing::{PrivateBus, SilentBus};
use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE};
use eileen_shell_linux::ShellConfig;
use eileen_trace::names;
use tokio::sync::{mpsc, watch};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

use crate::portal_returns::{Starts, retrying};
use crate::shell_component::{REFUSED, SHOWN, Started, desktop_on, following, notify, start};
use crate::shell_host::Fakes;
use crate::shell_shortcuts::{bind_of, key};
use crate::shortcuts::{FakeShortcuts, Mode, Modes, end_session};
use crate::tray::Rig;

/// A wait before a later try, short enough for a test.
const SOON: Duration = Duration::from_millis(20);
/// How long a line that never comes is waited for.
const WITHIN: Duration = Duration::from_secs(20);
/// The fields of a hotkey and a tray that are there, and of a hotkey no tray stands beside.
const READY: &str = "ready";
const MUTES_ONLY: &str = "it mutes, and unmutes once the tray shows the mute";

/// One line of the crate's, its fields as the console prints them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    level: Level,
    name: &'static str,
    fields: BTreeMap<&'static str, String>,
}

impl Line {
    /// Its field `name`, empty when it has none.
    fn field(&self, name: &str) -> &str {
        self.fields.get(name).map_or("", String::as_str)
    }

    /// The hotkey's and the tray's fields of a `shell.mutes` at `level`.
    fn mutes(&self, level: Level) -> (&str, &str) {
        assert_eq!((self.level, self.name), (level, names::SHELL_MUTES), "{self:?}");
        (self.field("hotkey"), self.field("tray"))
    }

    /// The part and the reason of a `shell.unserved`.
    fn unserved(&self) -> (&str, &str) {
        assert_eq!((self.level, self.name), (Level::WARN, names::SHELL_UNSERVED), "{self:?}");
        (self.field("part"), self.field("reason"))
    }
}

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.fields.insert(field.name(), format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.fields.insert(field.name(), value.to_owned());
    }
}

/// The log of the thread the component runs on: each of the crate's lines, as it comes.
struct Log(SyncSender<Line>);

impl Subscriber for Log {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("eileen_shell_linux")
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let (level, name) = (*event.metadata().level(), event.metadata().name());
        let mut line = Line { level, name, fields: BTreeMap::new() };
        event.record(&mut line);
        self.0.try_send(line).unwrap();
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// A component running on a thread of its own, and its log.
struct Logged {
    run: JoinHandle<Result<(), ComponentError>>,
    effects: mpsc::Sender<Envelope<Effect>>,
    shutdown: watch::Sender<bool>,
    lines: Receiver<Line>,
}

impl Logged {
    fn start(config: ShellConfig) -> Self {
        let Started { run, effects, shutdown, .. } = start(config);
        let (log, lines) = sync_channel(64);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let logged = move || tracing::subscriber::with_default(Log(log), || runtime.block_on(run));
        let run = eileen_stdx::thread::spawn_named("component-run", logged).unwrap();
        Self { run, effects, shutdown, lines }
    }

    /// The next line, once it comes.
    fn line(&self) -> Line {
        self.lines.recv_timeout(WITHIN).expect("no line came")
    }

    /// Has the component show a toast titled `title`.
    fn toast(&self, title: &str) {
        self.effects.blocking_send(notify(title)).unwrap();
    }

    /// Shuts the component down, and answers every line it wrote since the last one taken.
    fn end(self) -> Vec<Line> {
        let Self { run, effects: _effects, shutdown, lines } = self;
        shutdown.send(true).unwrap();
        assert_eq!(run.join().unwrap(), Ok(()), "nothing the shell lacks fails the run");
        lines.into_iter().collect()
    }
}

#[test]
fn a_run_with_a_portal_and_a_tray_logs_once_that_both_are_there() {
    let mut rig = Rig::new();
    let mut registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&rig.bus, fake);
    let mut asked = desktop_on(&rig.bus, &mut fakes);
    let logged = Logged::start(following(&rig.bus, DEFAULT_DEADLINE));
    let bind = bind_of(&mut reports, 1);
    rig.registered(&mut registrations);
    assert_eq!(logged.line().mutes(Level::INFO), (READY, READY), "both answers are in");
    key(&fakes, &portal, &bind, "Activated", "hotkey-1");
    logged.toast(SHOWN);
    assert_eq!(asked.blocking_recv().unwrap().summary, SHOWN, "the toast is shown");
    assert_eq!(logged.end(), [], "a press, a toast shown and the run's end change nothing");
}

#[test]
fn a_run_with_no_portal_warns_once_of_the_hotkey() {
    let mut rig = Rig::new();
    let _registrations = rig.watcher();
    let logged = Logged::start(following(&rig.bus, DEFAULT_DEADLINE));
    let line = logged.line();
    let (hotkey, tray) = line.mutes(Level::WARN);
    assert!(hotkey.contains("portal for global shortcuts is not there"), "{hotkey}");
    assert_eq!(tray, READY, "the tray is there");
    assert_eq!(logged.end(), [], "and nothing else");
}

#[test]
fn a_run_with_no_tray_warns_once_of_the_tray() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, _reports) = FakeShortcuts::new(Modes::GRANT);
    let _portal = fakes.shortcuts(&bus, fake);
    let logged = Logged::start(following(&bus, DEFAULT_DEADLINE));
    let line = logged.line();
    let (hotkey, tray) = line.mutes(Level::WARN);
    assert_eq!(hotkey, MUTES_ONLY, "nothing shows the user a mute to undo");
    assert!(tray.contains("AppIndicator extension must be on"), "{tray}");
    assert_eq!(logged.end(), [], "and nothing else");
}

/// The bus starts a program for each call to the portal, and none becomes one, so each of the
/// hotkey's tries fails after its two calls, `Register` and `CreateSession`.
#[test]
fn a_hotkey_bound_at_a_later_try_logs_a_second_line_and_the_tries_between_none() {
    let (mut starts, bus) = Starts::exiting("mutes-late", 1);
    let mut fakes = Fakes::new();
    let logged = Logged::start(retrying(&bus, DEFAULT_DEADLINE, vec![SOON; 1_000]));
    let first = logged.line();
    assert!(first.mutes(Level::WARN).0.contains("is not there"), "{first:?}");
    for _ in 0..8 {
        starts.next();
    }
    let (fake, _reports) = FakeShortcuts::new(Modes::GRANT);
    let _portal = fakes.shortcuts(&bus, fake);
    let second = logged.line();
    assert_eq!(second.mutes(Level::WARN).0, MUTES_ONLY, "bound, after three tries more at least");
    assert_eq!(second.field("tray"), first.field("tray"), "the tray is missing still");
    assert_eq!(logged.end(), [], "and nothing else");
}

#[test]
fn a_tray_that_goes_and_comes_back_logs_each_change() {
    let mut rig = Rig::new();
    let _registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let (fake, _reports) = FakeShortcuts::new(Modes::GRANT);
    let _portal = fakes.shortcuts(&rig.bus, fake);
    let logged = Logged::start(following(&rig.bus, DEFAULT_DEADLINE));
    assert_eq!(logged.line().mutes(Level::INFO), (READY, READY), "at start");
    rig.stop_watchers();
    let gone = logged.line();
    assert_eq!(gone.mutes(Level::WARN).0, MUTES_ONLY, "the hotkey is left alone");
    let _registrations = rig.watcher();
    assert_eq!(logged.line().mutes(Level::INFO), (READY, READY), "a new watcher took the item");
    assert_eq!(logged.end(), [], "and nothing else");
}

#[test]
fn a_shortcut_the_user_refuses_warns_that_a_new_start_asks_again() {
    let mut rig = Rig::new();
    let _registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let refusing = Modes { bind: Mode::Code(1), ..Modes::GRANT };
    let (fake, _reports) = FakeShortcuts::new(refusing);
    let _portal = fakes.shortcuts(&rig.bus, fake);
    let logged = Logged::start(following(&rig.bus, DEFAULT_DEADLINE));
    let refused = logged.line();
    let (hotkey, tray) = refused.mutes(Level::WARN);
    assert!(hotkey.contains("start Eileen again to be asked again"), "{hotkey}");
    assert_eq!(tray, READY, "the tray is there");
    assert_eq!(logged.end(), [], "and nothing else");
}

#[test]
fn a_hotkey_whose_session_the_portal_closes_logs_that_it_is_gone() {
    let mut rig = Rig::new();
    let _registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&rig.bus, fake);
    let logged = Logged::start(following(&rig.bus, DEFAULT_DEADLINE));
    let bind = bind_of(&mut reports, 1);
    assert_eq!(logged.line().mutes(Level::INFO), (READY, READY), "bound");
    fakes.runtime.block_on(end_session(&portal, &bind.caller, &bind.session));
    let closed = logged.line();
    let hotkey = closed.mutes(Level::WARN).0;
    assert!(hotkey.contains("stopped serving it"), "{hotkey}");
    assert_eq!(logged.end(), [], "and nothing else");
}

#[test]
fn a_run_with_no_session_bus_warns_once_that_it_has_no_shell() {
    let silent = SilentBus::start();
    let nowhere = format!("unix:path={}", silent.dir().join("no-bus-here").display());
    let bridge = Bridge::on_addresses(&nowhere, &nowhere).unwrap();
    let logged = Logged::start(ShellConfig { bridge: Some(bridge), ..ShellConfig::default() });
    let line = logged.line();
    let (part, reason) = line.unserved();
    assert_eq!(part, "shell", "the whole of it");
    assert!(reason.contains("start Eileen from the desktop session"), "{reason}");
    logged.toast(SHOWN);
    logged.toast(SHOWN);
    let folder = silent.dir().display().to_string();
    assert!(!format!("{line:?}").contains(&folder), "no path: {line:?}");
    assert_eq!(logged.end(), [], "and nothing of the toasts, the hotkey or the tray");
}

/// The component's task takes one effect at a time and writes what the thread has told it before it
/// takes the next, so once the last of three toasts after a refusal has reached the server, the
/// log has every line of the refusals.
#[test]
fn toasts_not_shown_are_one_warning_until_one_is_shown_and_never_name_their_text() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let logged = Logged::start(following(&bus, DEFAULT_DEADLINE));
    // First, since the thread takes toasts once it has shown the tray.
    logged.line().mutes(Level::WARN);
    for title in [REFUSED, REFUSED, SHOWN, SHOWN, SHOWN] {
        logged.toast(title);
        assert_eq!(asked.blocking_recv().unwrap().summary, title, "it reached the server");
    }
    let refused: Vec<Line> = logged.lines.try_iter().collect();
    assert_eq!(refused.len(), 1, "the second in a row is no news: {refused:?}");
    logged.toast(REFUSED);
    for line in [&refused[0], &logged.line()] {
        let (part, reason) = line.unserved();
        assert_eq!(part, "toasts", "{line:?}");
        assert!(reason.contains("notification service did not take it"), "{reason}");
        assert!(!format!("{line:?}").contains(REFUSED), "the toast's title: {line:?}");
    }
    assert_eq!(logged.end(), [], "and nothing else");
}
