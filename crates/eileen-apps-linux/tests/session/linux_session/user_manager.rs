//! The `Apps` suite's four cases that start an app (`tests/conformance/`, docs/LINUX.md section
//! 6) on `LinuxApps`' second launch route, against the runner's own systemd user manager: the
//! `user@<uid>.service` that `pam_systemd` starts for the lane's login, on its own bus at
//! `/run/user/<uid>/bus`. The session's bus is `dbus-run-session`'s, which has no
//! `org.freedesktop.systemd1`, and its `XDG_RUNTIME_DIR` a fresh folder (`session.sh`), so the
//! stage builds the bus's path from the uid, checks that the manager answers there, and gives
//! `LinuxApps` a bridge whose session bus is that one.
//!
//! The stage's apps are desktop entries that are not D-Bus activatable, in a data folder of its
//! own, the only one of the `Session` it gives `LinuxApps`, so each start is a transient unit the
//! manager runs as a process of its own, apart from the test's. The launching stage's apps run
//! `sleep 300`, which stays until stopped. The opening stage's apps have `busctl` hand the path
//! their `%f` gives, with their ID, to an object of the stage's own connection on that bus, so the
//! stage waits for what the app took, as the session's other `Apps` stage waits for its apps'
//! calls. The manager runs both programs; the test starts none.
//!
//! A start of an app is a unit the manager lists by the name systemd's convention gives the app's
//! service, `app-<ID>@*.service`. The app's process is the one process in that unit's cgroup, read
//! from the kernel's `cgroup.procs` under `user@<uid>.service/app.slice`, whose `/proc` entry names
//! the program and that cgroup: never the unit's `MainPID` or `ExecMainPID`, which `launch`
//! answers, so the pid step checks the answer against the process the kernel ran.
//!
//! When the stage drops, a panicking test's included, it stops each unit of its apps that the
//! manager still lists, waiting for each stop job, and removes its folder; then, unless the test
//! has already failed, it fails it if a unit is left running or the folder stays. Without the bus,
//! or without the manager on it, every case is unchecked from its first step. Each test writes the
//! branch the stage took (the manager's systemd version, or which of the two the runner lacks) and
//! the verdict it found to its output and, in CI, to the run's step summary, which a passing run
//! keeps too, since nextest shows no output of a test that passes.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use eileen_apps_linux::{LinuxApps, Session};
use eileen_contracts::desktop::WindowRef;
use eileen_dbus_linux::{Bridge, DbusError, METHOD_TIMEOUT, bus_at_within, subscribe};
use tokio::sync::mpsc;
use zbus::message::Type;
use zbus::{MatchRule, OwnedObjectPath, OwnedVariant};

use super::apps_suite::{self as suite, AppsStage, Handler};
use super::judged;
use super::verdict::{Lacks, Verdict};

/// The manager's bus name, object and interface, and the interface of its properties.
const MANAGER: &str = "org.freedesktop.systemd1";
const MANAGER_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER_INTERFACE: &str = "org.freedesktop.systemd1.Manager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// The system bus, which the bridge needs an address for and the cases never use.
const SYSTEM_BUS: &str = "unix:path=/run/dbus/system_bus_socket";

/// The object on the stage's connection that an opening app hands its path to.
const TRACE_PATH: &str = "/org/eileen/ConformanceTrace";
const TRACE_INTERFACE: &str = "org.eileen.ConformanceTrace";

/// How long the stage waits for what it caused: the path an app took, a unit's stop.
const WAIT: Duration = Duration::from_secs(20);

/// What the runner lacks, what `LinuxApps` does not serve yet and what the stage leaves out, as
/// the cases' verdicts name it.
const NO_USER_BUS: &str = "the user's systemd manager on its own bus, /run/user/<uid>/bus: the \
                           runner has no bus there, or no org.freedesktop.systemd1 on it";
const MAIN_WINDOW: &str = "main_window: LinuxApps answers Unavailable until phase L2 finds \
                           windows through AT-SPI2 and the compositor";
const NO_WINDOW: &str = "a window: the stage's apps are sleep and busctl, which show none";
const APPS_ONLY: &str = "a handler other than an installed app: the stage runs the cases that \
                         start an app, and the session's other Apps stage the rest";

/// A row of the manager's `ListUnitsByPatterns`, `(ssssssouso)`: the unit's name, description,
/// load, active and sub states, the unit it follows, its object, and its job's ID, type and object.
type UnitRow =
    (String, String, String, String, String, String, OwnedObjectPath, u32, String, OwnedObjectPath);

/// What the stage's apps run.
#[derive(Debug, Clone, Copy)]
enum Program {
    /// `sleep 300`, for the cases that launch an app.
    Stays,
    /// `busctl`, handing the stage the path it opens, for the case that opens a file with an app.
    Reports,
}

/// The object an opening app calls: it keeps each app ID and path it is handed.
struct Trace {
    took: mpsc::Sender<(String, String)>,
}

#[zbus::interface(name = "org.eileen.ConformanceTrace")]
impl Trace {
    async fn took(&self, app: String, path: String) {
        // The stage keeps the receiver while any of its apps runs.
        let _ignored = self.took.send((app, path)).await;
    }
}

/// The test's own connection to the user manager's bus, which serves the trace, and what the
/// trace took.
struct UserManager {
    address: String,
    connection: zbus::Connection,
    seen: mpsc::Receiver<(String, String)>,
    taken: Vec<(String, String)>,
}

impl UserManager {
    /// The manager on the bus at `socket`, with the trace served, and the branch the stage takes,
    /// as its tests report it: the manager's systemd version, or, with no manager, which of a bus
    /// and a manager on it the runner lacks. Any other failure fails the test.
    async fn find(socket: &str) -> (Option<Self>, String) {
        if !Path::new(socket).exists() {
            return (None, format!("no user bus: {socket} is not there"));
        }
        let address = format!("unix:path={socket}");
        let connection = match bus_at_within(&address, "the user bus", METHOD_TIMEOUT).await {
            Ok(connection) => connection,
            Err(DbusError::Unavailable { .. }) => {
                return (None, format!("no user bus: nothing answers at {socket}"));
            }
            Err(error) => panic!("the user bus at {socket} answered {error:?}"),
        };
        let version = (MANAGER_INTERFACE, "Version");
        let asked =
            connection.call_method(Some(MANAGER), MANAGER_PATH, Some(PROPERTIES), "Get", &version);
        let reply = match asked.await.map_err(|error| DbusError::from_zbus(MANAGER, &error)) {
            Ok(reply) => reply,
            Err(DbusError::Unavailable { .. }) => {
                return (None, format!("no user manager: {MANAGER} is not on the bus at {socket}"));
            }
            Err(error) => panic!("the user manager at {socket} answered {error:?}"),
        };
        let version = String::try_from(reply.body().deserialize::<OwnedVariant>().unwrap());
        let branch = format!("the user manager answers at {socket}: systemd {}", version.unwrap());
        let (took, seen) = mpsc::channel(16);
        connection.object_server().at(TRACE_PATH, Trace { took }).await.unwrap();
        (Some(Self { address, connection, seen, taken: Vec::new() }), branch)
    }

    /// The names and active states of the units the manager lists that `pattern` matches; an
    /// error as the stage's drop reports it.
    async fn units(&self, pattern: &str) -> Result<Vec<(String, String)>, String> {
        let arguments = (Vec::<&str>::new(), vec![pattern]);
        let reply = self
            .connection
            .call_method(
                Some(MANAGER),
                MANAGER_PATH,
                Some(MANAGER_INTERFACE),
                "ListUnitsByPatterns",
                &arguments,
            )
            .await
            .map_err(text)?;
        let rows: Vec<UnitRow> = reply.body().deserialize().map_err(text)?;
        Ok(rows.into_iter().map(|row| (row.0, row.3)).collect())
    }

    /// Stops `unit` and waits, within [`WAIT`], for its stop job to end. A unit the manager let go
    /// of since it was listed has nothing to stop. Answers what went wrong, for the stage's drop.
    async fn stop(&self, unit: String) -> Result<(), String> {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(MANAGER)
            .path(MANAGER_PATH)
            .interface(MANAGER_INTERFACE)
            .member("JobRemoved")
            .build();
        let mut removed = subscribe(&self.connection, rule, "a stop job").await.map_err(text)?;
        let arguments = (unit.as_str(), "replace");
        let stop = self.connection.call_method(
            Some(MANAGER),
            MANAGER_PATH,
            Some(MANAGER_INTERFACE),
            "StopUnit",
            &arguments,
        );
        let job: OwnedObjectPath = match stop.await {
            Ok(reply) => reply.body().deserialize().map_err(text)?,
            Err(zbus::Error::MethodError(name, _, _)) if name.ends_with(".NoSuchUnit") => {
                return Ok(());
            }
            Err(error) => return Err(text(error)),
        };
        let ended = tokio::time::timeout(WAIT, async {
            while let Some(signal) = removed.next().await {
                let body = signal.body();
                let (_id, ended, _unit, _result): (u32, OwnedObjectPath, String, String) =
                    body.deserialize().map_err(text)?;
                if ended == job {
                    return Ok(());
                }
            }
            Err(format!("the bus closed before {unit}'s stop job ended"))
        });
        ended.await.unwrap_or_else(|_late| Err(format!("{unit}'s stop job lasted past {WAIT:?}")))
    }

    /// The paths the app `id` has taken, in order, once it has taken `expected`, waiting up to
    /// [`WAIT`] for each one more.
    async fn took_by(&mut self, id: &str, expected: usize) -> Vec<String> {
        loop {
            while let Ok(took) = self.seen.try_recv() {
                self.taken.push(took);
            }
            let mine = self.taken.iter().filter(|(app, _path)| app == id);
            let paths: Vec<String> = mine.map(|(_app, path)| path.clone()).collect();
            if paths.len() >= expected {
                return paths;
            }
            let next = tokio::time::timeout(WAIT, self.seen.recv()).await;
            let next = next.unwrap_or_else(|_late| panic!("{id} took no path within {WAIT:?}"));
            self.taken.push(next.unwrap());
        }
    }
}

/// `LinuxApps` over a data folder of the stage's own, on a bridge whose session bus is the user
/// manager's, with that manager reached through a connection of the stage's own when it answers.
struct OnUserManager {
    apps: LinuxApps,
    runtime: tokio::runtime::Runtime,
    /// `None` when the runner has no user manager on its own bus, and while the stage drops.
    manager: Option<UserManager>,
    /// The branch the stage took, as its tests report it.
    branch: String,
    program: Program,
    uid: u32,
    folder: PathBuf,
    /// What every app ID of the stage's starts with, unique to the stage on the manager.
    prefix: String,
    count: usize,
}

impl OnUserManager {
    fn new(program: Program) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let folder = std::env::temp_dir().join(format!("eileen-apps-unit-{pid}-{n}"));
        fs::create_dir_all(folder.join("applications")).unwrap();
        let uid = real_uid();
        let socket = format!("/run/user/{uid}/bus");
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
        let runtime = runtime.unwrap();
        let (manager, branch) = runtime.block_on(UserManager::find(&socket));
        let session = Session {
            data_home: None,
            cache_home: None,
            data_dirs: vec![folder.clone()],
            locales: Vec::new(),
            desktops: Vec::new(),
            path: Session::from_env().path,
        };
        let bridge = Bridge::on_addresses(&format!("unix:path={socket}"), SYSTEM_BUS).unwrap();
        Self {
            apps: LinuxApps::new(bridge, session),
            runtime,
            manager,
            branch,
            program,
            uid,
            folder,
            prefix: format!("org.eileen.ConformanceUnitP{pid}S{n}A"),
            count: 0,
        }
    }

    /// `kept` where the runner has the user manager, else unchecked from the case's first step.
    fn expected(&self, kept: Verdict) -> Verdict {
        if self.manager.is_some() { kept } else { Verdict::Unchecked(NO_USER_BUS) }
    }

    /// Judges the case `test` found `found` as `judged` does, after writing the branch the stage
    /// took and that verdict to the test's output and the run's step summary.
    fn judge(&self, test: &str, found: &Verdict, expected: &Verdict) {
        let line = format!("user_manager::{test}: {}; found {found:?}", self.branch);
        eprintln!("{line}");
        summary(&line);
        judged(found, expected);
    }

    /// The manager, or what the runner lacks without one.
    fn manager(&self) -> Result<&UserManager, Lacks> {
        self.manager.as_ref().ok_or(Lacks(NO_USER_BUS))
    }

    /// The names and active states of the units of the stage's apps that the manager lists, none
    /// without a manager.
    fn all_units(&self) -> Result<Vec<(String, String)>, String> {
        let pattern = format!("app-{}*@*.service", self.prefix);
        let Ok(manager) = self.manager() else {
            return Ok(Vec::new());
        };
        self.runtime.block_on(manager.units(&pattern))
    }

    /// The desktop entry file of the app `id`.
    fn entry_file(&self, id: &str) -> PathBuf {
        self.folder.join("applications").join(id)
    }

    /// Stops every unit of the stage's apps; answers what went wrong, each unit left running
    /// after among it. It panics at nothing, as it runs while a failed test unwinds.
    fn stop_all(&self) -> Vec<String> {
        let Ok(manager) = self.manager() else {
            return Vec::new();
        };
        let units = match self.all_units() {
            Ok(units) => units,
            Err(error) => return vec![error],
        };
        let stops = units.into_iter().map(|(unit, _state)| manager.stop(unit));
        let mut left: Vec<String> =
            stops.filter_map(|stop| self.runtime.block_on(stop).err()).collect();
        match self.all_units() {
            Ok(units) => {
                let running = units.into_iter().filter(|(_unit, state)| !ended(state));
                left.extend(running.map(|(unit, state)| format!("{unit} is {state}")));
            }
            Err(error) => left.push(error),
        }
        left
    }
}

/// Whether a unit in the active state `state` runs nothing.
fn ended(state: &str) -> bool {
    state == "inactive" || state == "failed"
}

impl Drop for OnUserManager {
    fn drop(&mut self) {
        let left = self.stop_all();
        if let Some(manager) = self.manager.take() {
            // The connection ends inside its runtime's context.
            let _context = self.runtime.enter();
            drop(manager);
        }
        let removed = fs::remove_dir_all(&self.folder);
        // Not while a panic unwinds: a second one would abort the test.
        if !std::thread::panicking() {
            assert!(left.is_empty(), "the stage's units after their stop: {left:?}");
            assert!(removed.is_ok() && !self.folder.exists(), "the stage's folder: {removed:?}");
        }
    }
}

impl AppsStage for OnUserManager {
    type Apps = LinuxApps;

    fn apps(&self) -> &LinuxApps {
        &self.apps
    }

    fn install(&mut self, name: &str) -> Result<String, Lacks> {
        let manager = self.manager()?;
        let id = format!("{}{}.desktop", self.prefix, self.count + 1);
        let exec = match self.program {
            Program::Stays => "sleep 300".to_owned(),
            Program::Reports => {
                let (own, address) = (manager.connection.unique_name().unwrap(), &manager.address);
                let call = format!("call {own} {TRACE_PATH} {TRACE_INTERFACE} Took");
                format!("busctl --address={address} {call} ss {id} %f")
            }
        };
        let entry = format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n");
        fs::write(self.entry_file(&id), entry).unwrap();
        self.count += 1;
        Ok(id)
    }

    fn uninstall(&mut self, id: &str) -> Result<(), Lacks> {
        // None of the cases uninstalls an app it started, so no unit of it runs.
        fs::remove_file(self.entry_file(id)).unwrap();
        Ok(())
    }

    fn starts(&mut self, id: &str) -> Result<usize, Lacks> {
        let manager = self.manager()?;
        Ok(self.runtime.block_on(manager.units(&unit_pattern(id))).unwrap().len())
    }

    fn process(&mut self, id: &str) -> Result<u32, Lacks> {
        let manager = self.manager()?;
        let units = self.runtime.block_on(manager.units(&unit_pattern(id))).unwrap();
        let [(unit, _state)] = units.as_slice() else {
            panic!("{id} has not one unit but {units:?}");
        };
        let uid = self.uid;
        let cgroup = format!("/user.slice/user-{uid}.slice/user@{uid}.service/app.slice/{unit}");
        let procs = fs::read_to_string(format!("/sys/fs/cgroup{cgroup}/cgroup.procs")).unwrap();
        let pids: Vec<u32> = procs.lines().map(|pid| pid.parse().unwrap()).collect();
        let [pid] = pids.as_slice() else {
            panic!("{unit}'s cgroup holds not one process but {pids:?}");
        };
        let program = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap();
        assert_eq!(program.trim_end(), "sleep", "the program in {unit}'s cgroup");
        let groups = fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap();
        let own = format!("0::{cgroup}");
        assert!(groups.lines().any(|line| line == own), "process {pid} is in {groups:?}");
        Ok(*pid)
    }

    fn shows_window(&mut self, _id: &str, _pid: u32) -> Result<WindowRef, Lacks> {
        Err(Lacks(NO_WINDOW))
    }

    fn received(&mut self, handler: Handler<'_>, expected: usize) -> Result<Vec<String>, Lacks> {
        let Handler::App(id) = handler else {
            return Err(Lacks(APPS_ONLY));
        };
        let manager = self.manager.as_mut().ok_or(Lacks(NO_USER_BUS))?;
        Ok(self.runtime.block_on(manager.took_by(id, expected)))
    }

    fn handled_uri(&mut self) -> Result<String, Lacks> {
        Err(Lacks(APPS_ONLY))
    }

    fn file(&mut self) -> Result<String, Lacks> {
        let path = self.folder.join("report.txt");
        fs::write(&path, "a fixture document").unwrap();
        Ok(path.to_str().unwrap().to_owned())
    }

    fn missing_file(&mut self) -> String {
        self.folder.join("gone.txt").to_str().unwrap().to_owned()
    }

    fn unserved(&self, method: &str) -> Option<Lacks> {
        (method == "main_window").then_some(Lacks(MAIN_WINDOW))
    }
}

/// This process's real user ID, from the `Uid:` line of `/proc/self/status`, with std alone.
fn real_uid() -> u32 {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let ids = status.lines().find_map(|line| line.strip_prefix("Uid:")).unwrap();
    ids.split_whitespace().next().unwrap().parse().unwrap()
}

/// The pattern of the units the manager starts for the app `id`, as `launch` names them.
fn unit_pattern(id: &str) -> String {
    format!("app-{}@*.service", id.strip_suffix(".desktop").unwrap())
}

/// Appends `line` to the run's step summary when CI names one (`.github/linux-desktop/session.sh`
/// passes `GITHUB_STEP_SUMMARY` into the session, `/dev/null` outside CI), so a passing run keeps
/// the stage's branch and verdicts too, as `eileen-shell-linux`'s machine stage keeps its time.
fn summary(line: &str) {
    let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") else {
        return;
    };
    if path == "/dev/null" {
        return;
    }
    let file = fs::OpenOptions::new().append(true).open(path);
    let _ignored = file.and_then(|mut file| writeln!(file, "\n{line}"));
}

/// An error as the stage's drop reports it.
fn text(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

#[test]
fn launch_starts_the_app_and_answers_its_process_id() {
    let mut stage = OnUserManager::new(Program::Stays);
    let expected = stage.expected(Verdict::Kept);
    let found = suite::launch_starts_the_app_and_answers_its_process_id(&mut stage);
    stage.judge("launch_starts_the_app_and_answers_its_process_id", &found, &expected);
}

#[test]
fn launch_of_an_uninstalled_app_is_not_found() {
    let mut stage = OnUserManager::new(Program::Stays);
    let expected = stage.expected(Verdict::Kept);
    let found = suite::launch_of_an_uninstalled_app_is_not_found(&mut stage);
    stage.judge("launch_of_an_uninstalled_app_is_not_found", &found, &expected);
    let started = stage.all_units().unwrap();
    assert!(started.is_empty(), "units started for the uninstalled app: {started:?}");
}

#[test]
fn main_window_finds_the_window_once_the_app_shows_it() {
    let mut stage = OnUserManager::new(Program::Stays);
    let expected = stage.expected(Verdict::Unchecked(MAIN_WINDOW));
    let found = suite::main_window_finds_the_window_once_the_app_shows_it(&mut stage);
    stage.judge("main_window_finds_the_window_once_the_app_shows_it", &found, &expected);
}

#[test]
fn open_path_with_an_app_opens_the_file_in_that_app() {
    let mut stage = OnUserManager::new(Program::Reports);
    let expected = stage.expected(Verdict::Kept);
    let found = suite::open_path_with_an_app_opens_the_file_in_that_app(&mut stage);
    stage.judge("open_path_with_an_app_opens_the_file_in_that_app", &found, &expected);
}
