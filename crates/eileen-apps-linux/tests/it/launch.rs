//! `LinuxApps::launch` of apps that are not D-Bus activatable, against a fake of the user's
//! systemd manager on the private bus: the transient unit it is asked for (`StartTransientUnit`'s
//! name, mode and properties), the start job's `JobRemoved`, and the unit's `ExecMainPID`. The
//! apps are desktop entries in a data folder of the test's own, and their programs executable
//! files in a `PATH` folder of its own, so the fake (`fake`) starts nothing. It runs on the `apps`
//! tests' runtime of their own while the test's thread calls the trait and blocks, as its caller
//! does. No real manager is reached: the desktop lane's session bus has none (LINUX.md section 6).
//! `open_with` opens files with such apps through the same fake.

pub(crate) mod fake;
mod open_with;

use std::os::unix::fs::PermissionsExt as _;
use std::time::Duration;

use eileen_apps_linux::{LinuxApps, Session};
use eileen_dbus_linux::Bridge;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_platform::{AppEntry, Apps, PlatformError};
use tokio::time::Instant;

use self::fake::{Call, Job, PID, Started, manager, next};
use crate::apps::Fakes;
use crate::open::Scratch;

/// What a launch's own deadline leaves of the bridge's: `REQUEST_BUDGET`, 5 s.
const BUDGET: Duration = Duration::from_secs(5);

/// The apps of a session of the test's own: desktop entries in a data folder and programs in a
/// `PATH` folder, on a bridge to the private bus.
struct Stage {
    apps: LinuxApps,
    data: Scratch,
    bin: Scratch,
}

impl Stage {
    fn new(bus: &PrivateBus) -> Self {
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
        Self { apps: LinuxApps::new(Bridge::on_private_bus(bus).unwrap(), session), data, bin }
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
fn an_app_whose_entry_says_terminal_as_1_is_refused_before_any_call() {
    // GLib reads `Terminal=1` as true, and runs the app in a terminal.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    stage.program("htop");
    let htop = stage.install("htop.desktop", "Name=Htop\nExec=htop\nTerminal=1");
    let in_a_terminal = PlatformError::Unavailable { what: "apps that run in a terminal" };
    assert_eq!(stage.apps.launch(&htop), Err(in_a_terminal.clone()), "no terminal is chosen yet");
    let file = stage.data.write("notes.txt", "a fixture document");
    let path = file.to_str().unwrap();
    assert_eq!(stage.apps.open_path(path, Some(&htop)), Err(in_a_terminal), "nor with a file");
    // The fake records a call before it answers, so a call made would be here by now.
    assert!(seen.try_recv().is_err(), "the manager was asked nothing");
}

#[test]
fn an_activatable_entry_whose_file_name_is_no_bus_name_starts_from_exec_as_glib_starts_it() {
    // GLib activates an entry over D-Bus only at its file's own name less `.desktop`, and only
    // when that is a well-known name (gdesktopappinfo.c); any other it starts from `Exec`.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    let tool = stage.program("tool");
    let editor = stage.install("editor.desktop", "Name=Editor\nExec=tool %f\nDBusActivatable=true");
    assert_eq!(stage.apps.launch(&editor), Ok(PID), "started by the user's systemd manager");
    let started = Started::of(fakes.run(next(&mut seen)));
    assert!(is_unit_of(&started.name, "editor"), "systemd's convention: {}", started.name);
    assert_eq!(started.exec_start(), [(tool.clone(), vec![tool.clone()], false)], "its Exec line");
    let _unit = (fakes.run(next(&mut seen)), fakes.run(next(&mut seen)));
    let file = stage.data.write("notes.txt", "a fixture document");
    let path = file.to_str().unwrap();
    assert_eq!(stage.apps.open_path(path, Some(&editor)), Ok(()), "and so it opens a file");
    let opened = Started::of(fakes.run(next(&mut seen)));
    let argv = vec![tool.clone(), path.to_owned()];
    assert_eq!(opened.exec_start(), [(tool, argv, false)], "the file's path where `%f` stands");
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
