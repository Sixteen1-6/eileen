//! `LinuxApps::launch` of apps that are not D-Bus activatable, against a fake of the user's
//! systemd manager on the private bus: the transient unit it is asked for (`StartTransientUnit`'s
//! name, mode and properties), the start job's `JobRemoved`, and the unit's `ExecMainPID`. The
//! apps are desktop entries in a data folder of the test's own, and their programs executable
//! files in a `PATH` folder of its own, so the fake starts nothing. It runs on the `apps` tests'
//! runtime of their own while the test's thread calls the trait and blocks, as its caller does.
//! No real manager is reached: the desktop lane's session bus has none (LINUX.md section 6).

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt as _;
use std::time::Duration;

use eileen_apps_linux::{LinuxApps, Session};
use eileen_dbus_linux::Bridge;
use eileen_dbus_linux::testing::{PrivateBus, round_trip};
use eileen_platform::{AppEntry, Apps, PlatformError};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use zbus::message::Header;
use zbus::{OwnedObjectPath, OwnedVariant};

use crate::apps::Fakes;
use crate::open::{Scratch, one_blocking_thread};

/// The manager's names.
const MANAGER: &str = "org.freedesktop.systemd1";
const MANAGER_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER_INTERFACE: &str = "org.freedesktop.systemd1.Manager";
/// The job the fake starts every unit with, and another job whose end it announces first.
const JOB: &str = "/org/freedesktop/systemd1/job/7";
const OTHER_JOB: &str = "/org/freedesktop/systemd1/job/6";
/// The unit the fake's `GetUnit` names, and its main process.
const UNIT_PATH: &str = "/org/freedesktop/systemd1/unit/app";
const PID: u32 = 4242;
/// What a launch's own deadline leaves of the bridge's: `REQUEST_BUDGET`, 5 s.
const BUDGET: Duration = Duration::from_secs(5);
/// How long a test holds the read pool's one thread: past `CLOSE_MARGIN`, the half second beyond
/// the budget, and well inside the read's own 5.5 s bound.
const HOLD: Duration = Duration::from_secs(3);

/// How the fake ends a start job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    /// `done`, after another job's `failed`, which the launch passes over.
    Done,
    /// `failed`, after an impostor's `done` for the same job, sent to the caller alone, which the
    /// launch passes over as it does every signal not from the manager.
    Failed,
    /// Never: no `JobRemoved` comes.
    Silent,
    /// `done`, as `Done`, but `GetUnit` never answers, so the unit cannot be read.
    Unread,
}

/// What the fake was asked.
#[derive(Debug)]
enum Call {
    Start { name: String, mode: String, properties: HashMap<String, OwnedVariant>, aux: usize },
    GetUnit(String),
    Unref(String),
}

/// The fake manager. It sends the job's `JobRemoved` before it replies, so a launch that
/// subscribed only after its call would miss it.
struct FakeManager {
    job: Job,
    calls: mpsc::Sender<Call>,
    /// Another connection on the bus, which owns none of the manager's names.
    impostor: zbus::Connection,
}

#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl FakeManager {
    #[expect(
        clippy::too_many_arguments,
        reason = "the method's four D-Bus arguments, and the header and connection zbus gives"
    )]
    async fn start_transient_unit(
        &self,
        name: String,
        mode: String,
        properties: Vec<(String, OwnedVariant)>,
        aux: Vec<(String, Vec<(String, OwnedVariant)>)>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
    ) -> OwnedObjectPath {
        match self.job {
            Job::Done | Job::Unread => {
                job_removed(connection, None, OTHER_JOB, "other.service", "failed").await;
                job_removed(connection, None, JOB, &name, "done").await;
            }
            Job::Failed => {
                let caller = header.sender().unwrap().to_string();
                job_removed(&self.impostor, Some(&caller), JOB, &name, "done").await;
                // The bus has passed the impostor's signal on once it answers its next call, so
                // the caller has it before the manager's.
                round_trip(&self.impostor, None).await;
                job_removed(connection, None, JOB, &name, "failed").await;
            }
            Job::Silent => {}
        }
        let properties = properties.into_iter().collect();
        self.calls.send(Call::Start { name, mode, properties, aux: aux.len() }).await.unwrap();
        OwnedObjectPath::try_from(JOB).unwrap()
    }

    async fn get_unit(&self, name: String) -> OwnedObjectPath {
        self.calls.send(Call::GetUnit(name)).await.unwrap();
        if self.job == Job::Unread {
            std::future::pending::<()>().await;
        }
        OwnedObjectPath::try_from(UNIT_PATH).unwrap()
    }

    async fn unref_unit(&self, name: String) {
        self.calls.send(Call::Unref(name)).await.unwrap();
    }
}

/// The fake unit's service.
struct FakeService {
    pid: u32,
}

#[zbus::interface(name = "org.freedesktop.systemd1.Service")]
impl FakeService {
    #[zbus(property, name = "ExecMainPID")]
    fn exec_main_pid(&self) -> u32 {
        self.pid
    }
}

/// Emits `JobRemoved` for `job` from `connection`: broadcast without a `destination`, else
/// addressed to that connection, which the bus delivers whatever its match rules say.
async fn job_removed(
    connection: &zbus::Connection,
    destination: Option<&str>,
    job: &str,
    unit: &str,
    result: &str,
) {
    let body = (7_u32, OwnedObjectPath::try_from(job).unwrap(), unit, result);
    connection
        .emit_signal(destination, MANAGER_PATH, MANAGER_INTERFACE, "JobRemoved", &body)
        .await
        .unwrap();
}

/// Serves the fake manager on `bus` from `fakes`' runtime, ending jobs as `job` says, and returns
/// what it is asked.
fn manager(fakes: &mut Fakes, bus: &PrivateBus, job: Job) -> mpsc::Receiver<Call> {
    let (calls, seen) = mpsc::channel(16);
    let impostor = fakes.run(bus.connect());
    let fake = FakeManager { job, calls, impostor: impostor.clone() };
    let service = fakes.run(
        zbus::connection::Builder::address(bus.address())
            .name(MANAGER)
            .serve_at(MANAGER_PATH, fake)
            .serve_at(UNIT_PATH, FakeService { pid: PID })
            .build(),
    );
    fakes.keep(service.unwrap());
    fakes.keep(impostor);
    seen
}

/// The next call the fake took. No timer: nextest's slow-timeout ends a test that waits for good.
async fn next(seen: &mut mpsc::Receiver<Call>) -> Call {
    seen.recv().await.expect("the fake manager is still on the bus")
}

/// The apps of a session of the test's own: desktop entries in a data folder and programs in a
/// `PATH` folder, on a bridge to the private bus.
struct Stage {
    apps: LinuxApps,
    data: Scratch,
    bin: Scratch,
}

impl Stage {
    fn new(bus: &PrivateBus) -> Self {
        Self::reading_on(bus, None)
    }

    /// The same, its reads of the index and of `PATH` run on `pool`'s blocking pool when given.
    fn reading_on(bus: &PrivateBus, pool: Option<Handle>) -> Self {
        let (data, bin) = (Scratch::new(), Scratch::new());
        std::fs::create_dir_all(data.path().join("applications")).unwrap();
        let session = Session {
            data_home: None,
            cache_home: None,
            data_dirs: vec![data.path().to_owned()],
            locales: Vec::new(),
            desktops: Vec::new(),
            path: vec![bin.path().to_owned()],
        };
        let apps = LinuxApps::new(Bridge::on_private_bus(bus).unwrap(), session);
        let apps = match pool {
            Some(pool) => apps.reading_files_on(pool),
            None => apps,
        };
        Self { apps, data, bin }
    }

    /// The desktop entry file `id`.
    fn entry_file(&self, id: &str) -> String {
        self.data.path().join("applications").join(id).to_str().unwrap().to_owned()
    }

    /// Installs the application entry `id` with `lines` after its `Type`, and answers the app the
    /// index lists for it.
    fn install(&self, id: &str, lines: &str) -> AppEntry {
        let entry = format!("[Desktop Entry]\nType=Application\n{lines}\n");
        std::fs::write(self.entry_file(id), entry).unwrap();
        let listed = self.apps.index().unwrap().into_iter().find(|app| app.id == id);
        listed.unwrap_or_else(|| panic!("{id} is not listed"))
    }

    /// An executable program `name` in the `PATH` folder; answers its path.
    fn program(&self, name: &str) -> String {
        let path = self.bin.write(name, "#!/bin/sh\n");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

/// A started unit's name, mode and properties.
struct Started {
    name: String,
    mode: String,
    properties: HashMap<String, OwnedVariant>,
    aux: usize,
}

impl Started {
    /// The start the fake took next.
    fn of(call: Call) -> Self {
        match call {
            Call::Start { name, mode, properties, aux } => Self { name, mode, properties, aux },
            other @ (Call::GetUnit(_) | Call::Unref(_)) => panic!("not a start: {other:?}"),
        }
    }

    /// The text property `key`.
    fn text(&self, key: &str) -> Option<String> {
        self.properties.get(key).map(|value| String::try_from(value.try_clone().unwrap()).unwrap())
    }

    /// `ExecStart`: each command's path, arguments and whether its failure is ignored.
    fn exec_start(&self) -> Vec<(String, Vec<String>, bool)> {
        Vec::try_from(self.properties["ExecStart"].try_clone().unwrap()).unwrap()
    }

    /// The properties' names, sorted.
    fn keys(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = self.properties.keys().map(String::as_str).collect();
        keys.sort_unstable();
        keys
    }
}

/// Whether `name` is the unit name systemd's convention gives an app whose escaped ID is `app`:
/// `app-<app>@<random>.service`, the random part 16 hex digits.
fn is_unit_of(name: &str, app: &str) -> bool {
    let random = name.strip_prefix(&format!("app-{app}@")).and_then(|n| n.strip_suffix(".service"));
    random.is_some_and(|random| random.len() == 16 && random.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[test]
fn a_desktop_app_that_is_not_dbus_activatable_starts_through_the_user_manager() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    let firefox = stage.program("firefox");
    let app = stage.install("firefox.desktop", "Name=Firefox\nExec=firefox %u\nIcon=firefox");
    assert_eq!(
        stage.apps.launch(&app),
        Ok(PID),
        "the unit's main process, read once the manager said its job was done, another job's end \
         passed over"
    );
    let started = Started::of(fakes.run(next(&mut seen)));
    assert!(is_unit_of(&started.name, "firefox"), "systemd's convention: {}", started.name);
    assert_eq!((started.mode.as_str(), started.aux), ("fail", 0), "a name taken fails; no aux");
    assert_eq!(
        started.exec_start(),
        [(firefox.clone(), vec![firefox], false)],
        "the program found in PATH, `%u` giving nothing with no files"
    );
    let text = |key: &str| started.text(key);
    assert_eq!(text("Type").as_deref(), Some("exec"), "the job ends once the program runs");
    assert_eq!(text("ExitType").as_deref(), Some("cgroup"), "the unit lasts while its app does");
    assert_eq!(text("CollectMode").as_deref(), Some("inactive-or-failed"), "a failed one goes");
    assert_eq!(text("Slice").as_deref(), Some("app.slice"), "among the desktop's apps");
    assert_eq!(text("Description").as_deref(), Some("Firefox"), "the app's name");
    let entry = stage.entry_file("firefox.desktop");
    assert_eq!(text("SourcePath"), Some(entry), "its desktop entry");
    let held = bool::try_from(started.properties["AddRef"].try_clone().unwrap());
    assert_eq!(held, Ok(true), "held for the caller until it has read the unit");
    assert_eq!(
        started.keys(),
        [
            "AddRef",
            "CollectMode",
            "Description",
            "ExecStart",
            "ExitType",
            "Slice",
            "SourcePath",
            "Type"
        ],
        "no Environment, so none of Eileen's variables reach the app, and no WorkingDirectory \
         without a Path"
    );
    match (fakes.run(next(&mut seen)), fakes.run(next(&mut seen))) {
        (Call::GetUnit(looked_up), Call::Unref(let_go)) => {
            assert_eq!(
                (&looked_up, &let_go),
                (&started.name, &started.name),
                "the unit it started"
            );
        }
        other => panic!("not the unit looked up, then let go: {other:?}"),
    }
}

#[test]
fn the_field_codes_expand_for_a_launch_with_no_files() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    let tool = stage.program("fieldtool");
    let folder = stage.data.path().to_str().unwrap().to_owned();
    let app = stage.install(
        "org.example.FieldTool.desktop",
        &format!(
            "Name=Field Tool\nIcon=field-tool\nPath={folder}\nExec=fieldtool --name %c %i \
             --file=%f %k 100%% %U \"quoted \\\\$HOME\" @@u %u @@ %d"
        ),
    );
    assert_eq!(stage.apps.launch(&app), Ok(PID), "started");
    let started = Started::of(fakes.run(next(&mut seen)));
    let entry = stage.entry_file("org.example.FieldTool.desktop");
    let argv = [
        tool.as_str(),
        "--name",
        "Field Tool",
        "--icon",
        "field-tool",
        "--file=",
        &entry,
        "100%",
        "quoted $$HOME",
    ];
    assert_eq!(
        started.exec_start(),
        [(tool.clone(), argv.map(str::to_owned).to_vec(), false)],
        "%c the name, %i --icon and the Icon, %f nothing inside an argument, %k the entry, %% a \
         %, %U nothing, a quoted $ as $$ (systemd expands $), Flatpak's markers and the \
         deprecated %d dropped"
    );
    assert_eq!(started.text("WorkingDirectory"), Some(folder), "the entry's absolute Path");
}

#[test]
fn the_unit_name_escapes_the_desktop_file_id_and_one_too_long_is_refused_first() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    stage.program("tool");
    let my_app = stage.install("org.example.my-app_2.desktop", "Name=Dashed\nExec=tool");
    assert_eq!(stage.apps.launch(&my_app), Ok(PID), "started");
    let name = Started::of(fakes.run(next(&mut seen))).name;
    assert!(is_unit_of(&name, r"org.example.my\x2dapp_2"), "each - as \\x2d: {name}");
    let _unit = (fakes.run(next(&mut seen)), fakes.run(next(&mut seen)));
    // 29 bytes beside the ID: `app-`, `@`, 16 hex digits and `.service`.
    let longest = "a".repeat(255 - 29);
    let at_limit = stage.install(&format!("{longest}.desktop"), "Name=Longest\nExec=tool");
    assert_eq!(stage.apps.launch(&at_limit), Ok(PID), "a name of 255 bytes, systemd's limit");
    assert_eq!(Started::of(fakes.run(next(&mut seen))).name.len(), 255, "at the limit");
    let _unit = (fakes.run(next(&mut seen)), fakes.run(next(&mut seen)));
    let too_long = PlatformError::Invalid {
        what: "desktop file ID",
        detail: "too long for a unit name once escaped".to_owned(),
    };
    let over = stage.install(&format!("{longest}a.desktop"), "Name=Over\nExec=tool");
    assert_eq!(stage.apps.launch(&over), Err(too_long.clone()), "one byte over");
    let dashes = stage.install(&format!("{}.desktop", "a-".repeat(60)), "Name=Dashes\nExec=tool");
    assert_eq!(stage.apps.launch(&dashes), Err(too_long), "120 bytes, 300 once escaped");
    // The fake records a call before it answers, so a call made would be here by now.
    assert!(seen.try_recv().is_err(), "the manager was asked nothing for either");
}

#[test]
fn a_start_job_that_fails_is_refused_and_a_job_removed_from_another_sender_is_passed_over() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Failed);
    let stage = Stage::new(&bus);
    stage.program("tool");
    let app = stage.install("org.example.Tool.desktop", "Name=Tool\nExec=tool");
    assert_eq!(
        stage.apps.launch(&app),
        Err(PlatformError::Refused { what: "app start job", reason: "the app did not start" }),
        "the manager's `failed`, not the impostor's `done` that came first"
    );
    let name = Started::of(fakes.run(next(&mut seen))).name;
    match fakes.run(next(&mut seen)) {
        Call::Unref(let_go) => assert_eq!(let_go, name, "the failed unit let go, never read"),
        other @ (Call::Start { .. } | Call::GetUnit(_)) => panic!("not the unit let go: {other:?}"),
    }
}

#[test]
fn with_no_user_manager_on_the_bus_a_launch_is_unavailable() {
    let bus = PrivateBus::start();
    let stage = Stage::new(&bus);
    stage.program("tool");
    let app = stage.install("org.example.Tool.desktop", "Name=Tool\nExec=tool");
    assert_eq!(
        stage.apps.launch(&app),
        Err(PlatformError::Unavailable { what: "the user's systemd manager" }),
        "the private bus starts no service, as a session without a systemd user manager has none"
    );
}

#[test]
fn a_manager_that_never_ends_the_job_is_given_up_within_the_deadline() {
    // A real wait: the launch's own deadline, what the bridge's leaves, is real time, and the
    // call waits all of it. Checked from below only, which no slow machine can break.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Silent);
    let stage = Stage::new(&bus);
    stage.program("tool");
    let app = stage.install("org.example.Tool.desktop", "Name=Tool\nExec=tool");
    let started = Instant::now();
    assert_eq!(
        stage.apps.launch(&app),
        Err(PlatformError::DeadlineExceeded { call: "app start job" }),
        "the launch's own deadline ended the wait for `JobRemoved`, inside the bridge's"
    );
    let waited = started.elapsed();
    assert!(waited >= BUDGET, "it waited its whole budget, not less: {waited:?}");
    assert!(matches!(fakes.run(next(&mut seen)), Call::Start { .. }), "the unit was asked for");
}

#[test]
fn a_unit_unread_once_its_job_is_done_names_the_read_and_is_still_let_go() {
    // A real wait, as when a manager never ends the job.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Unread);
    let stage = Stage::new(&bus);
    stage.program("tool");
    let app = stage.install("org.example.Tool.desktop", "Name=Tool\nExec=tool");
    assert_eq!(
        stage.apps.launch(&app),
        Err(PlatformError::DeadlineExceeded { call: "app unit read" }),
        "the app started and only its process ID is unknown, which a caller tells apart from a \
         start that did not end in time"
    );
    let name = Started::of(fakes.run(next(&mut seen))).name;
    match (fakes.run(next(&mut seen)), fakes.run(next(&mut seen))) {
        (Call::GetUnit(looked_up), Call::Unref(let_go)) => {
            assert_eq!(
                (&looked_up, &let_go),
                (&name, &name),
                "looked up, then let go all the same"
            );
        }
        other => panic!("not the unit looked up, then let go: {other:?}"),
    }
}

#[test]
fn an_app_in_a_terminal_or_whose_command_a_launcher_reads_otherwise_is_refused_first() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    stage.program("tool");
    let refused = |reason| Err(PlatformError::Refused { what: "desktop entry", reason });
    let launch = |id: &str, lines: &str| stage.apps.launch(&stage.install(id, lines));
    assert_eq!(
        launch("htop.desktop", "Name=Htop\nExec=tool\nTerminal=true"),
        Err(PlatformError::Unavailable { what: "apps that run in a terminal" }),
        "no terminal is chosen yet"
    );
    for (id, exec, reason) in [
        ("a.desktop", "tool ~/notes", "a reserved character outside Exec quotes"),
        ("b.desktop", "./tool", "a relative program"),
        ("c.desktop", "%U", "a field code in the program"),
        ("d.desktop", "tool %x", "a field code Exec does not allow here"),
        ("e.desktop", "tool --files=%F", "a field code Exec does not allow here"),
        ("f.desktop", "tool 100%", "a field code Exec does not allow here"),
    ] {
        assert_eq!(launch(id, &format!("Name=App\nExec={exec}")), refused(reason), "{exec}");
    }
    assert_eq!(
        launch("g.desktop", "Name=App\nExec=tool\nPath=relative/folder"),
        refused("a relative Path"),
        "a working folder the manager could only guess"
    );
    assert_eq!(
        launch("h.desktop", "Name=App\nExec=missing-tool"),
        Err(PlatformError::NotFound { what: "app program" }),
        "a program in none of the PATH folders"
    );
    // The fake records a call before it answers, so a call made would be here by now.
    assert!(seen.try_recv().is_err(), "the manager was asked nothing");
}

#[test]
fn an_app_whose_entry_file_has_gone_since_the_index_is_not_found_and_is_not_started() {
    // Its program outlives it, as `/usr/bin/flatpak` does a Flatpak app's exported entry and
    // `env` a removed Snap's.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    stage.program("tool");
    let app = stage.install("org.example.Gone.desktop", "Name=Gone\nExec=tool");
    std::fs::remove_file(stage.entry_file("org.example.Gone.desktop")).unwrap();
    assert_eq!(
        stage.apps.launch(&app),
        Err(PlatformError::NotFound { what: "desktop entry" }),
        "the entry kept by the index is gone, and a new index no longer lists the app"
    );
    // The fake records a call before it answers, so a call made would be here by now.
    assert!(seen.try_recv().is_err(), "the manager was asked nothing");
}

#[test]
fn the_start_gets_what_the_read_before_it_leaves_of_the_budget() {
    // A real wait, as when a manager never ends the job: the read of PATH waits behind a pool
    // thread held for `HOLD`, as a hung mount would hold it, and the start then gets what is
    // left of the budget, so the call ends at the budget. A start given the whole budget afresh
    // would end `HOLD` later. The upper bound leaves `HOLD` of slack for a slow machine.
    let pool = one_blocking_thread();
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Silent);
    let stage = Stage::reading_on(&bus, Some(pool.handle().clone()));
    stage.program("tool");
    let app = stage.install("org.example.Tool.desktop", "Name=Tool\nExec=tool");
    let (holding, held) = oneshot::channel();
    let _held = pool.spawn_blocking(move || {
        let _ignored = holding.send(());
        eileen_stdx::thread::sleep(HOLD);
    });
    assert_eq!(held.blocking_recv(), Ok(()), "the pool's thread held");
    let started = Instant::now();
    assert_eq!(
        stage.apps.launch(&app),
        Err(PlatformError::DeadlineExceeded { call: "app start job" }),
        "the start's own deadline ended the wait for `JobRemoved`"
    );
    let waited = started.elapsed();
    assert!(waited >= BUDGET, "it waited its whole budget, not less: {waited:?}");
    assert!(waited < BUDGET + HOLD, "the read's time came out of the budget: {waited:?}");
    assert!(matches!(fakes.run(next(&mut seen)), Call::Start { .. }), "the unit was asked for");
}
