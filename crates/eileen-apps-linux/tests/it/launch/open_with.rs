//! `LinuxApps::open_path` with an app that takes no file over D-Bus, one that is not D-Bus
//! activatable or one that is packaged, against the fake systemd manager (`launch::fake`): the
//! same transient unit as a launch, its `Exec` line given the file as the entry's field codes
//! ask (`%f` and `%F` its path, `%u` and `%U` its `file:` URI). Opening needs no process ID, so
//! the unit is let go unread.

use eileen_dbus_linux::testing::PrivateBus;
use eileen_platform::{Apps, PlatformError};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::fake::{Call, Job, Started, manager, next};
use super::{BUDGET, Stage, is_unit_of};
use crate::apps::Fakes;

/// Opens `path` with the app installed as `id` from `lines`, which the fake manager starts, and
/// answers the start it was asked for, once the unit was let go with no read of it.
fn opened(
    stage: &Stage,
    fakes: &Fakes,
    seen: &mut mpsc::Receiver<Call>,
    (id, lines): (&str, &str),
    path: &str,
) -> Started {
    let app = stage.install(id, lines);
    assert_eq!(stage.apps.open_path(path, Some(&app)), Ok(()), "{id} opened {path}");
    let started = Started::of(fakes.run(next(seen)));
    match fakes.run(next(seen)) {
        Call::Unref(let_go) => assert_eq!(let_go, started.name, "{id}'s unit let go unread"),
        other @ (Call::Start { .. } | Call::GetUnit(_)) => {
            panic!("not {id}'s unit let go, unread: {other:?}")
        }
    }
    started
}

/// The arguments of the one command `started` runs, after its program, which is `program`.
fn arguments(started: &Started, program: &str) -> Vec<String> {
    let mut commands = started.exec_start().into_iter();
    let (path, argv, ignored) = commands.next().expect("a command");
    assert!(commands.next().is_none(), "one command");
    assert_eq!((path.as_str(), ignored), (program, false), "the program, its failure not ignored");
    assert_eq!(argv.first().map(String::as_str), Some(program), "the program first");
    argv.into_iter().skip(1).collect()
}

#[test]
fn each_file_field_code_passes_the_file_as_its_path_or_its_uri() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    let tool = stage.program("tool");
    let file = stage.data.write("notes.txt", "a fixture document");
    let path = file.to_str().unwrap();
    // The scratch folder's path holds only unreserved bytes and `/`, which a URI keeps.
    let uri = format!("file://{path}");
    for (id, code, given) in [
        ("f.desktop", "%f", path.to_owned()),
        ("big-f.desktop", "%F", path.to_owned()),
        ("u.desktop", "%u", uri.clone()),
        ("big-u.desktop", "%U", uri.clone()),
        ("in-f.desktop", "--open=%f", format!("--open={path}")),
        ("in-u.desktop", "--open=%u", format!("--open={uri}")),
    ] {
        let lines = format!("Name=Tool\nExec=tool --new %c {code}");
        let started = opened(&stage, &fakes, &mut seen, (id, &lines), path);
        assert_eq!(
            arguments(&started, &tool),
            ["--new", "Tool", given.as_str()],
            "{code}: the file once, as one argument, with the other codes as for a launch"
        );
    }
    let lines = "Name=Tool\nExec=tool %U";
    let started = opened(&stage, &fakes, &mut seen, ("org.example.Tool.desktop", lines), path);
    assert!(
        is_unit_of(&started.name, "org.example.Tool"),
        "a launch's unit name: {}",
        started.name
    );
    assert_eq!(started.text("Type").as_deref(), Some("exec"), "the job ends once the program runs");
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
        "a launch's properties: no Environment, so none of Eileen's variables reach the app"
    );
}

#[test]
fn a_path_with_spaces_and_characters_outside_ascii_is_one_argument_and_escaped_in_its_uri() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    let tool = stage.program("tool");
    let file = stage.data.write("R\u{e9}sum\u{e9} 2026 %c $HOME.odt", "a fixture document");
    let path = file.to_str().unwrap();
    let lines = "Name=Tool\nExec=tool %F";
    let started = opened(&stage, &fakes, &mut seen, ("paths.desktop", lines), path);
    assert_eq!(
        arguments(&started, &tool),
        [path.replace('$', "$$")],
        "one argument, its `%c` not expanded again and its `$` doubled, as systemd expands `$`"
    );
    let lines = "Name=Tool\nExec=tool %U";
    let started = opened(&stage, &fakes, &mut seen, ("uris.desktop", lines), path);
    let folder = stage.data.path().to_str().unwrap();
    assert_eq!(
        arguments(&started, &tool),
        [format!("file://{folder}/R%C3%A9sum%C3%A9%202026%20%25c%20%24HOME.odt")],
        "RFC 8089's file URI, each byte outside the unreserved characters and `/` escaped"
    );
}

#[test]
fn a_flatpak_app_gets_the_file_between_the_markers_flatpak_run_forwards() {
    // Flatpak exports an entry with `--file-forwarding` and its file code between `@@u` and `@@`
    // for a URI, or `@@` and `@@` for a path; `flatpak run` hands what lies between to the
    // document portal. Its program is absolute, so none is looked up.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    let file = stage.data.write("clip.mkv", "a fixture video");
    let path = file.to_str().unwrap();
    let run = "/usr/bin/flatpak run --branch=stable --arch=x86_64";
    let vlc = format!(
        "Name=VLC media player\nX-Flatpak=org.videolan.VLC\n\
         Exec={run} --command=vlc --file-forwarding org.videolan.VLC @@u %U @@"
    );
    let started = opened(&stage, &fakes, &mut seen, ("org.videolan.VLC.desktop", &vlc), path);
    let uri = format!("file://{path}");
    let flags = ["run", "--branch=stable", "--arch=x86_64"];
    assert_eq!(
        arguments(&started, "/usr/bin/flatpak"),
        [
            &flags[..],
            &["--command=vlc", "--file-forwarding", "org.videolan.VLC", "@@u", &uri, "@@"]
        ]
        .concat(),
        "the URI between the markers, which a launch with no file drops"
    );
    // D-Bus activatable, but packaged: the app's own `Open` would give the sandbox a path it
    // cannot read, so the file goes through the `Exec` line too. No fake app is on the bus.
    let editor = format!(
        "Name=Text Editor\nDBusActivatable=true\nX-Flatpak=org.gnome.TextEditor\n\
         Exec={run} --command=gnome-text-editor --file-forwarding org.gnome.TextEditor @@ %F @@"
    );
    let started =
        opened(&stage, &fakes, &mut seen, ("org.gnome.TextEditor.desktop", &editor), path);
    let app = "org.gnome.TextEditor";
    assert_eq!(
        arguments(&started, "/usr/bin/flatpak"),
        [&flags[..], &["--command=gnome-text-editor", "--file-forwarding", app, "@@", path, "@@"]]
            .concat(),
        "the path between the markers"
    );
}

#[test]
fn an_entry_with_no_file_field_code_starts_without_the_file() {
    // The specification passes files only through `%f`, `%F`, `%u` and `%U`.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    let tool = stage.program("tool");
    let file = stage.data.write("notes.txt", "a fixture document");
    let path = file.to_str().unwrap();
    let lines = "Name=Tool\nExec=tool --new-window @@u @@";
    let started = opened(&stage, &fakes, &mut seen, ("org.example.Tool.desktop", lines), path);
    assert_eq!(
        arguments(&started, &tool),
        ["--new-window"],
        "started as a launch is, the file in no argument and Flatpak's markers dropped with it"
    );
}

#[test]
fn a_path_the_checks_refuse_or_an_entry_with_two_file_codes_never_reaches_the_manager() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    stage.program("tool");
    let app = stage.install("org.example.Tool.desktop", "Name=Tool\nExec=tool %f");
    let file = stage.data.write("notes.txt", "a fixture document");
    let gone = file.with_file_name("gone.txt");
    let fifo = stage.data.fifo("pipe");
    let invalid = |detail: &str| PlatformError::Invalid { what: "path", detail: detail.to_owned() };
    for (path, refused, why) in [
        ("notes.txt", invalid("not absolute"), "a relative path"),
        (
            gone.to_str().unwrap(),
            PlatformError::NotFound { what: "file to open" },
            "a missing file",
        ),
        (
            fifo.to_str().unwrap(),
            invalid("not a file or folder"),
            "a FIFO, which nothing writes to",
        ),
    ] {
        assert_eq!(stage.apps.open_path(path, Some(&app)), Err(refused), "{why}");
    }
    let path = file.to_str().unwrap();
    let two = stage.install("org.example.Two.desktop", "Name=Two\nExec=tool %f %u");
    assert_eq!(
        stage.apps.open_path(path, Some(&two)),
        Err(PlatformError::Refused {
            what: "desktop entry",
            reason: "more than one file field code"
        }),
        "the specification allows a command line one"
    );
    let htop = stage.install("htop.desktop", "Name=Htop\nExec=tool %f\nTerminal=true");
    assert_eq!(
        stage.apps.open_path(path, Some(&htop)),
        Err(PlatformError::Unavailable { what: "apps that run in a terminal" }),
        "no terminal is chosen yet, as for a launch"
    );
    // The fake records a call before it answers, so a call made would be here by now.
    assert!(seen.try_recv().is_err(), "the manager was asked nothing");
}

#[test]
fn an_app_uninstalled_since_the_index_is_not_found_and_is_not_started() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Done);
    let stage = Stage::new(&bus);
    stage.program("tool");
    let app = stage.install("org.example.Gone.desktop", "Name=Gone\nExec=tool %f");
    let file = stage.data.write("notes.txt", "a fixture document");
    std::fs::remove_file(stage.entry_file("org.example.Gone.desktop")).unwrap();
    assert_eq!(
        stage.apps.open_path(file.to_str().unwrap(), Some(&app)),
        Err(PlatformError::NotFound { what: "desktop entry" }),
        "the entry kept by the index is gone, and a new index no longer lists the app"
    );
    // The fake records a call before it answers, so a call made would be here by now.
    assert!(seen.try_recv().is_err(), "the manager was asked nothing");
}

#[test]
fn a_manager_that_never_ends_the_job_is_given_up_within_the_deadline() {
    // A real wait, as for a launch: the open's own deadline, what the bridge's leaves, is real
    // time, and the call waits all of it. Checked from below only.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = manager(&mut fakes, &bus, Job::Silent);
    let stage = Stage::new(&bus);
    stage.program("tool");
    let app = stage.install("org.example.Tool.desktop", "Name=Tool\nExec=tool %f");
    let file = stage.data.write("notes.txt", "a fixture document");
    let started = Instant::now();
    assert_eq!(
        stage.apps.open_path(file.to_str().unwrap(), Some(&app)),
        Err(PlatformError::DeadlineExceeded { call: "app start job" }),
        "the open's own deadline ended the wait for `JobRemoved`, inside the bridge's"
    );
    let waited = started.elapsed();
    assert!(waited >= BUDGET, "it waited its whole budget, not less: {waited:?}");
    let name = Started::of(fakes.run(next(&mut seen))).name;
    match fakes.run(next(&mut seen)) {
        Call::Unref(let_go) => assert_eq!(let_go, name, "the unit let go all the same"),
        other @ (Call::Start { .. } | Call::GetUnit(_)) => panic!("not the unit let go: {other:?}"),
    }
}
