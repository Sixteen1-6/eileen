//! The `Apps` conformance suite (`tests/conformance/`, docs/LINUX.md section 6) on `LinuxApps`
//! through a bridge on the private bus, for each of the two ways `launch` starts an app. The
//! stage installs each app as a desktop entry in a data folder of its own, the session's only
//! one, and uninstalls it by removing the entry and what serves it. The opener's fake `OpenURI`
//! portal stands in for the desktop that hands each target to its app, so what a browser, a
//! scheme's handler or a file's default app received is what the portal was asked. The private
//! bus starts no service, so an app runs while a fake serves it. The bridge drops before the
//! fakes and the bus.
//!
//! By default each entry has `DBusActivatable=true` and the opener's fake app (`open`) serves its
//! name, in the test's own process. As that process is the caller's too, the stage cannot tell a
//! pid `launch` finds for the app from its own, so the launch case is unchecked from that step.
//!
//! On the user manager's route (`user_manager`) no entry is D-Bus activatable: each `Exec` line
//! runs one launcher in the session's `PATH`, a folder of the stage's own, with the app's ID, as
//! `flatpak run` runs a Flatpak app, and `launch` asks the fake systemd user manager
//! (`launch::fake`) for a transient unit that runs it. Uninstalling an app removes its entry and
//! leaves the launcher, as uninstalling a Flatpak app leaves `flatpak`. The fake runs no program
//! and gives the unit a main process of its own choosing, so the launch case is unchecked at the
//! pid there too: the answer could be matched only against the fake's number, never a process
//! the app runs in. Only the four cases that start an app run there: the index and the opening of
//! a target with its default handler do not depend on how an app starts. A file opened with such
//! an app reaches it in the command of the unit the fake is asked for, as the `file:` URI the
//! entry's `%U` gives after the app's ID, so what the app received is the path in that URI, as
//! the fake portal's calls stand in for the desktop's above.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use eileen_apps_linux::{LinuxApps, Session};
use eileen_contracts::desktop::WindowRef;
use eileen_dbus_linux::Bridge;
use eileen_dbus_linux::testing::PrivateBus;
use tokio::sync::mpsc;

use super::Fakes;
use crate::conformance::apps_suite::{self as suite, AppsStage, Handler};
use crate::conformance::verdict::{Lacks, Verdict};
use crate::launch::fake::{Call, Job, Started, manager};
use crate::open::{Answer, AppCall, Behaviour, Event, PortalCall, Scratch, app, app_seen, next};

/// What `LinuxApps` does not serve yet, and what the stage lacks, as the cases' verdicts name it.
const MAIN_WINDOW: &str = "main_window: LinuxApps answers Unavailable until phase L2 finds \
                           windows through AT-SPI2 and the compositor";
const NO_WINDOW: &str = "a window: the private bus has no compositor";
const SAME_PROCESS: &str = "an app in a process of its own: the stage's fake apps run in the \
                            test's process, the caller's, so no pid could tell the app's from \
                            the caller's, and the private bus starts no service";
const UNIT_PID: &str = "the process an app runs in: the fake user manager runs no program and \
                        gives the app's unit a main process of its own choosing, so the answer \
                        could be matched only against the fake's number";

/// The launcher that every entry runs on the user manager's route, with the app's ID.
const LAUNCHER: &str = "conformance-launcher";

/// An installed app: the name its fake owns, the fake, and the calls the fake has taken.
struct Installed {
    name: String,
    service: zbus::Connection,
    seen: mpsc::Receiver<AppCall>,
    calls: Vec<AppCall>,
}

impl Installed {
    /// Takes the calls the fake has seen so far, without waiting.
    fn take_seen(&mut self) {
        while let Ok(call) = self.seen.try_recv() {
            self.calls.push(call);
        }
    }

    /// The calls of `method` taken so far.
    fn calls_of(&self, method: &str) -> impl Iterator<Item = &AppCall> {
        self.calls.iter().filter(move |call| call.method == method)
    }
}

/// The user manager's route: the launcher's path, the calls the fake manager takes, and the
/// units it was asked to start so far.
struct UserManager {
    launcher: String,
    calls: mpsc::Receiver<Call>,
    started: Vec<Started>,
}

impl UserManager {
    /// The units the manager was asked to start so far, of any app. The fake records a start
    /// before it answers, so a launch that returned is here.
    fn started(&mut self) -> &[Started] {
        while let Ok(call) = self.calls.try_recv() {
            if let start @ Call::Start { .. } = call {
                self.started.push(Started::of(start));
            }
        }
        &self.started
    }

    /// How many units the manager was asked to start that run the app `id`: the launcher with the
    /// app's ID, and no file.
    fn starts_of(&mut self, id: &str) -> usize {
        self.started();
        let app = id.strip_suffix(".desktop").unwrap();
        let argv = [self.launcher.as_str(), "run", app].map(str::to_owned).to_vec();
        let command = [(self.launcher.clone(), argv, false)];
        self.started.iter().filter(|unit| unit.exec_start() == command).count()
    }

    /// The paths in the `file:` URIs that the units the manager was asked to start so far handed
    /// the app `id`, in order: each unit whose one command is the launcher with the app's ID and
    /// one more argument, which must be such a URI. The stage's scratch paths hold only bytes a
    /// URI keeps as they are. The fake records a start before it answers, so an open that
    /// returned is here.
    fn opened_in(&mut self, id: &str) -> Vec<String> {
        self.started();
        let app = id.strip_suffix(".desktop").unwrap();
        let mut opened = Vec::new();
        for unit in &self.started {
            let commands = unit.exec_start();
            let [(program, argv, false)] = commands.as_slice() else { continue };
            let [first, run, named, uri] = argv.as_slice() else { continue };
            if *program == self.launcher && first == program && run == "run" && named == app {
                opened.push(uri.strip_prefix("file://").unwrap().to_owned());
            }
        }
        opened
    }
}

/// `LinuxApps` over the stage's data and `PATH` folders and the private bus, with the fake
/// portal, the fake apps installed on it, and on the user manager's route the fake manager.
struct OnFakeServices {
    apps: LinuxApps,
    fakes: Fakes,
    bus: PrivateBus,
    data: Scratch,
    bin: Scratch,
    portal: mpsc::Receiver<Event>,
    asked: Vec<PortalCall>,
    installed: BTreeMap<String, Installed>,
    manager: Option<UserManager>,
    count: usize,
}

impl OnFakeServices {
    /// The stage whose apps are D-Bus activatable; its `PATH` folder is empty.
    fn new() -> Self {
        let bus = PrivateBus::start();
        let mut fakes = Fakes::start();
        let portal = fakes.portal(&bus, Answer::Now(0));
        let (data, bin) = (Scratch::new(), Scratch::new());
        fs::create_dir_all(data.path().join("applications")).unwrap();
        let session = Session {
            data_home: None,
            cache_home: None,
            data_dirs: vec![data.path().to_owned()],
            locales: Vec::new(),
            desktops: Vec::new(),
            path: vec![bin.path().to_owned()],
        };
        let apps = LinuxApps::new(Bridge::on_private_bus(&bus).unwrap(), session);
        let (asked, installed, manager) = (Vec::new(), BTreeMap::new(), None);
        Self { apps, fakes, bus, data, bin, portal, asked, installed, manager, count: 0 }
    }

    /// The stage whose apps the fake user manager starts, from the launcher in its `PATH` folder.
    fn with_user_manager() -> Self {
        let mut stage = Self::new();
        let launcher = stage.bin.write(LAUNCHER, "#!/bin/sh\n");
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        let launcher = launcher.to_str().unwrap().to_owned();
        let calls = manager(&mut stage.fakes, &stage.bus, Job::Done);
        stage.manager = Some(UserManager { launcher, calls, started: Vec::new() });
        stage
    }

    /// The desktop entry file of the app `id`.
    fn entry_file(&self, id: &str) -> PathBuf {
        self.data.path().join("applications").join(id)
    }

    /// Writes the application entry `id` called `name`, with `lines` after its name.
    fn write_entry(&self, id: &str, name: &str, lines: &str) {
        let entry = format!("[Desktop Entry]\nType=Application\nName={name}\n{lines}\n");
        fs::write(self.entry_file(id), entry).unwrap();
    }

    /// The targets of every call of `method` the portal took, once it has taken `expected`.
    fn asked(&mut self, method: &str, expected: usize) -> Vec<String> {
        loop {
            while let Ok(event) = self.portal.try_recv() {
                self.take(event);
            }
            let calls = self.asked.iter().filter(|call| call.method == method);
            let targets: Vec<String> = calls.map(|call| call.target.clone()).collect();
            if targets.len() >= expected {
                return targets;
            }
            let event = self.fakes.run(next(&mut self.portal));
            self.take(event);
        }
    }

    /// Keeps a call the portal took; a `Close` asks nothing.
    fn take(&mut self, event: Event) {
        if let Event::Call(call) = event {
            self.asked.push(call);
        }
    }

    /// The paths in the URIs of every `Open` the app `id` took, once it has taken `expected`.
    fn opened_in(&mut self, id: &str, expected: usize) -> Vec<String> {
        let app = self.installed.get_mut(id).unwrap();
        app.take_seen();
        while app.calls_of("Open").count() < expected {
            app.calls.push(self.fakes.run(app_seen(&mut app.seen)));
        }
        let uris = app.calls_of("Open").flat_map(|call| call.uris.iter());
        uris.map(|uri| uri.strip_prefix("file://").unwrap().to_owned()).collect()
    }
}

impl Drop for OnFakeServices {
    fn drop(&mut self) {
        // The fake apps' connections end inside their runtime's context, a panicking test's
        // included.
        let _context = self.fakes.runtime.enter();
        self.installed.clear();
    }
}

impl AppsStage for OnFakeServices {
    type Apps = LinuxApps;

    fn apps(&self) -> &LinuxApps {
        &self.apps
    }

    fn install(&mut self, name: &str) -> Result<String, Lacks> {
        self.count += 1;
        let bus_name = format!("org.eileen.ConformanceApp{}", self.count);
        let id = format!("{bus_name}.desktop");
        if self.manager.is_some() {
            self.write_entry(&id, name, &format!("Exec={LAUNCHER} run {bus_name} %U"));
            return Ok(id);
        }
        self.write_entry(&id, name, "Exec=conformance-app %U\nDBusActivatable=true");
        let object = format!("/{}", bus_name.replace('.', "/"));
        let (service, seen) = self.fakes.run(app(&self.bus, &bus_name, &object, Behaviour::Answer));
        let app = Installed { name: bus_name, service, seen, calls: Vec::new() };
        self.installed.insert(id.clone(), app);
        Ok(id)
    }

    fn uninstall(&mut self, id: &str) -> Result<(), Lacks> {
        fs::remove_file(self.entry_file(id)).unwrap();
        if self.manager.is_some() {
            // The launcher stays, as `flatpak` does once an app it runs is uninstalled.
            return Ok(());
        }
        let app = self.installed.remove(id).unwrap();
        // The bus has let the name go once it answers, so no later call can reach the fake.
        let released = self.fakes.run(app.service.release_name(app.name.as_str()));
        assert!(released.unwrap(), "the fake app gave up its name");
        let _context = self.fakes.runtime.enter();
        drop(app);
        Ok(())
    }

    fn starts(&mut self, id: &str) -> Result<usize, Lacks> {
        if let Some(manager) = &mut self.manager {
            return Ok(manager.starts_of(id));
        }
        // The fake records an Activate before it answers, so a launch that returned is here.
        let app = self.installed.get_mut(id).unwrap();
        app.take_seen();
        Ok(app.calls_of("Activate").count())
    }

    fn process(&mut self, _id: &str) -> Result<u32, Lacks> {
        Err(Lacks(if self.manager.is_some() { UNIT_PID } else { SAME_PROCESS }))
    }

    fn shows_window(&mut self, _id: &str, _pid: u32) -> Result<WindowRef, Lacks> {
        Err(Lacks(NO_WINDOW))
    }

    fn received(&mut self, handler: Handler<'_>, expected: usize) -> Result<Vec<String>, Lacks> {
        if let (Handler::App(id), Some(manager)) = (handler, &mut self.manager) {
            return Ok(manager.opened_in(id));
        }
        Ok(match handler {
            Handler::Browser | Handler::Scheme => self.asked("OpenURI", expected),
            Handler::DefaultApp => self.asked("OpenFile", expected),
            Handler::App(id) => self.opened_in(id, expected),
        })
    }

    fn handled_uri(&mut self) -> Result<String, Lacks> {
        Ok("eileen-conformance:item/1".to_owned())
    }

    fn file(&mut self) -> Result<String, Lacks> {
        Ok(self.data.file("report.txt").to_str().unwrap().to_owned())
    }

    fn missing_file(&mut self) -> String {
        self.data.path().join("gone.txt").to_str().unwrap().to_owned()
    }

    fn unserved(&self, method: &str) -> Option<Lacks> {
        (method == "main_window").then_some(Lacks(MAIN_WINDOW))
    }
}

#[test]
fn index_lists_every_app_the_menu_knows() {
    let verdict = suite::index_lists_every_app_the_menu_knows(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "the entry written to the data folder, by its file ID");
}

#[test]
fn index_leaves_out_an_uninstalled_app() {
    let verdict = suite::index_leaves_out_an_uninstalled_app(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "each index reads the entries again");
}

#[test]
fn launch_starts_the_app_and_answers_its_process_id() {
    let verdict =
        suite::launch_starts_the_app_and_answers_its_process_id(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Unchecked(SAME_PROCESS), "one Activate, then no process apart");
}

#[test]
fn launch_of_an_uninstalled_app_is_not_found() {
    let verdict = suite::launch_of_an_uninstalled_app_is_not_found(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "gone from a new index: NotFound, not Unavailable");
}

#[test]
fn main_window_finds_the_window_once_the_app_shows_it() {
    let verdict =
        suite::main_window_finds_the_window_once_the_app_shows_it(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Unchecked(MAIN_WINDOW), "Unavailable until phase L2");
}

#[test]
fn open_url_opens_the_address_in_the_default_browser() {
    let verdict =
        suite::open_url_opens_the_address_in_the_default_browser(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "OpenURI with the address, as given");
}

#[test]
fn open_uri_opens_the_uri_with_its_registered_handler() {
    let verdict =
        suite::open_uri_opens_the_uri_with_its_registered_handler(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "OpenURI with the URI, as given");
}

#[test]
fn open_path_opens_the_file_with_its_default_app() {
    let verdict = suite::open_path_opens_the_file_with_its_default_app(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "OpenFile with a descriptor of the file");
}

#[test]
fn open_path_with_an_app_opens_the_file_in_that_app() {
    let verdict =
        suite::open_path_with_an_app_opens_the_file_in_that_app(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "the app's own Open with the file's URI");
}

#[test]
fn open_path_of_a_file_that_is_gone_is_not_found() {
    let verdict = suite::open_path_of_a_file_that_is_gone_is_not_found(&mut OnFakeServices::new());
    assert_eq!(verdict, Verdict::Kept, "the path is checked before the portal is asked");
}

/// The cases that start an app, on apps that start as units of the fake systemd user manager.
mod user_manager {
    use super::{MAIN_WINDOW, OnFakeServices, UNIT_PID, Verdict, suite};

    #[test]
    fn launch_starts_the_app_and_answers_its_process_id() {
        let mut stage = OnFakeServices::with_user_manager();
        let verdict = suite::launch_starts_the_app_and_answers_its_process_id(&mut stage);
        assert_eq!(
            verdict,
            Verdict::Unchecked(UNIT_PID),
            "one unit that runs the app's command, then a main process the fake chose"
        );
    }

    #[test]
    fn launch_of_an_uninstalled_app_is_not_found() {
        let mut stage = OnFakeServices::with_user_manager();
        let verdict = suite::launch_of_an_uninstalled_app_is_not_found(&mut stage);
        assert_eq!(verdict, Verdict::Kept, "its entry gone and its launcher still there: NotFound");
        let started = stage.manager.as_mut().unwrap().started().len();
        assert_eq!(started, 0, "no unit started for the uninstalled app");
    }

    #[test]
    fn main_window_finds_the_window_once_the_app_shows_it() {
        let mut stage = OnFakeServices::with_user_manager();
        let verdict = suite::main_window_finds_the_window_once_the_app_shows_it(&mut stage);
        assert_eq!(
            verdict,
            Verdict::Unchecked(MAIN_WINDOW),
            "started as a unit, then main_window Unavailable until phase L2"
        );
    }

    #[test]
    fn open_path_with_an_app_opens_the_file_in_that_app() {
        let mut stage = OnFakeServices::with_user_manager();
        let verdict = suite::open_path_with_an_app_opens_the_file_in_that_app(&mut stage);
        assert_eq!(
            verdict,
            Verdict::Kept,
            "one unit that runs the app's command with the file's URI where its %U stands"
        );
    }
}
