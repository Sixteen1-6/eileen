//! The `eileen` binary itself, started through the supervisor as every child of Eileen is.

use std::fs;
use std::path::Path;
use std::process::ExitStatus;
use std::time::Duration;

use eileen_supervisor::{Child, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

use crate::support;

/// A guard against a hung binary, far above anything a working one needs.
const HANG: Duration = Duration::from_secs(20);

/// What keeps a run that is refused at its start from the speakers, had it not been: a capture
/// that is never made, since the refusal comes first.
const SILENT: [&str; 2] = ["--audio-sink", "capture:never-made.wav"];

/// Runs `eileen` with `args` and returns its exit success, stdout and stderr. Stderr comes as
/// the raw pipe (`raw_stderr`), which the supervisor would otherwise forward into tracing. Both
/// pipes are read at once, so a child that fills one while the test waits on the other cannot
/// deadlock.
async fn eileen(args: &[&str]) -> (bool, String, String) {
    run_in(args, Path::new(env!("CARGO_TARGET_TMPDIR"))).await
}

async fn run_in(args: &[&str], root: &Path) -> (bool, String, String) {
    run_with(args, &[("EILEEN_DATA_DIR", root)]).await
}

async fn run_with(args: &[&str], vars: &[(&str, &Path)]) -> (bool, String, String) {
    support::no_real_device(args.iter().copied());
    start("eileen", args, vars).await
}

/// Runs `program`, `eileen` or one beside it, as [`eileen`] does.
async fn start(
    program: &'static str,
    args: &[&str],
    vars: &[(&str, &Path)],
) -> (bool, String, String) {
    let file = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    let file = Path::new(env!("CARGO_BIN_EXE_eileen")).with_file_name(file);
    let spec = ChildSpec {
        raw_stderr: true,
        ..ChildSpec::new(program, file).args(args.iter().copied()).envs(vars.iter().copied())
    };
    let (status, stdout, stderr) = ended(spawn(&spec).unwrap()).await;
    (status.success(), stdout, stderr)
}

/// Reads `child`'s stdout and stderr to their end, then waits for it to exit.
async fn ended(mut child: Child) -> (ExitStatus, String, String) {
    let mut stdout_pipe = child.take_stdout().unwrap();
    let mut stderr_pipe = child.take_stderr().unwrap();
    let mut stdout = String::new();
    let mut stderr = String::new();
    let reads = async {
        tokio::try_join!(
            stdout_pipe.read_to_string(&mut stdout),
            stderr_pipe.read_to_string(&mut stderr)
        )
    };
    timeout(HANG, reads).await.expect("eileen hung").unwrap();
    let status = timeout(HANG, child.wait()).await.expect("eileen did not exit").unwrap();
    (status, stdout, stderr)
}

#[tokio::test]
async fn eileen_version_runs() {
    let (success, stdout, _) = eileen(&["--version"]).await;
    assert!(success, "--version exits 0");
    assert_eq!(stdout.trim(), concat!("eileen ", env!("CARGO_PKG_VERSION")), "the version");
}

#[tokio::test]
async fn a_command_says_it_is_not_built_yet_and_fails() {
    let (success, _, stderr) = eileen(&["status"]).await;
    assert!(!success, "a command that is not built yet exits with a failure");
    assert!(stderr.contains("`eileen status` is not built yet"), "it said: {stderr}");
}

#[tokio::test]
async fn eileen_run_says_why_it_cannot_start() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("run-on-a-file");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("not-a-folder");
    fs::write(&file, "").unwrap();
    let data_dir = file.join("eileen");
    // The flag comes after the data folder in a run's start, so its value is never looked at.
    let run = ["run", "--data-dir", data_dir.to_str().unwrap(), "--audio-sink", "capture:unused"];
    let (success, _, stderr) = run_in(&run, &root).await;
    assert!(!success, "a run that cannot start exits with a failure");
    assert!(stderr.contains("Eileen could not start: the data folder"), "it said: {stderr}");
    assert!(!stderr.contains("not-a-folder"), "the path stays out of the message: {stderr}");
}

#[tokio::test]
async fn a_flag_with_a_missing_file_ends_the_run_at_its_start() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("run-without-its-file");
    let data_dir = root.to_str().unwrap();
    let run = [
        "run",
        "--data-dir",
        data_dir,
        "--audio-source",
        "wav:not-there.wav",
        SILENT[0],
        SILENT[1],
    ];
    let (success, _, stderr) = run_in(&run, &root).await;
    assert!(!success, "a run without its recording exits with a failure");
    let expected = "Eileen could not start: --audio-source: its file cannot be read";
    assert!(stderr.contains(expected), "it said: {stderr}");
    assert!(!stderr.contains("not-there"), "the path stays out of the message: {stderr}");
}

#[tokio::test]
async fn a_stub_is_refused_in_the_data_folder_of_a_normal_run() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("run-among-the-users");
    let _left_by_an_earlier_run = fs::remove_dir_all(&root);
    let usual = root.join("usual");
    fs::create_dir_all(&usual).unwrap();
    // The same folder by another of its names, the one a terminal without the variable has, and
    // one that is another.
    let (same, unset) = (usual.join("..").join("usual"), root.join("eileen"));
    let other = root.join("other");
    let needs_its_own = "Eileen could not start: --data-dir: a stub needs a folder of its own";
    let cases =
        [(&same, needs_its_own), (&unset, needs_its_own), (&other, "its file cannot be read")];
    // The variable that gives the data folder without `EILEEN_DATA_DIR` (BUILD.md 2.15).
    let base = if cfg!(windows) { "LOCALAPPDATA" } else { "XDG_DATA_HOME" };
    let vars = [("EILEEN_DATA_DIR", &*usual), (base, &*root)];
    let stubs: [&[&str]; 2] = [
        &["--stub-harness", "not-there.ndjson"],
        &["--stub-speech", "not-there.txt", "--audio-source", "wav:not-there.wav"],
    ];
    for stub in stubs {
        for (folder, refused) in cases {
            let run =
                [&["run", "--data-dir", folder.to_str().unwrap()][..], stub, &SILENT].concat();
            let (success, _, stderr) = run_with(&run, &vars).await;
            assert!(!success && stderr.contains(refused), "{folder:?} {stub:?}: {stderr}");
        }
        for folder in [&usual, &unset] {
            assert!(fs::read_dir(folder).unwrap().next().is_none(), "nothing was written there");
        }
    }
}

/// A log out, `systemctl --user stop` and `kill` send SIGTERM: `eileen run` stops at it as at
/// Ctrl+C, so the components get the driver's stop, the process exits 0 and the log's last
/// lines are written, the signal's own among them.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn eileen_run_stops_at_sigterm_and_writes_its_last_lines() {
    use rustix::process::Signal;

    let (child, root) = wired_run("sigterm", None).await;
    let lines = signalled(child, &root, &[Signal::TERM]).await;
    assert!(lines.lines().any(received("sigterm")), "the log says what stopped the run: {lines}");
    fs::remove_dir_all(root).unwrap();
}

/// `nohup` starts the run with SIGHUP ignored, so its terminal can close under it: the run
/// leaves SIGHUP ignored and still stops at Ctrl+C. The kernel drops an ignored signal as it is
/// sent. A SIGHUP the run listened for would have been heard and logged: the kernel delivers
/// SIGHUP before SIGINT, and the run takes a pending SIGHUP before a pending SIGINT.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn eileen_run_under_nohup_leaves_sighup_ignored() {
    use rustix::process::Signal;

    let (child, root) = wired_run("nohup", Some("/usr/bin/nohup")).await;
    let lines = signalled(child, &root, &[Signal::HUP, Signal::INT]).await;
    assert!(!lines.lines().any(received("sighup")), "SIGHUP stays ignored: {lines}");
    assert!(lines.lines().any(received("sigint")), "SIGINT still stops the run: {lines}");
    fs::remove_dir_all(root).unwrap();
}

/// Starts `eileen run`, through `wrapper` when one is given, in a fresh folder of its own named
/// by `name` and this process, and waits until the run is wired, and so listening: its owner's
/// socket in the run's own runtime folder says so. The run gets a `PATH` and home with no
/// `claude` in them, so it starts no Claude session. It plays into a capture of its own, and its
/// emptied environment has no `PULSE_SERVER` and its runtime folder no `pulse/native`, the two
/// places the audio server's client looks, so nothing it does reaches the devices of whoever runs
/// the test. Linux only: elsewhere the run makes no sockets.
#[cfg(target_os = "linux")]
async fn wired_run(name: &str, wrapper: Option<&str>) -> (Child, std::path::PathBuf) {
    use std::ffi::OsStr;

    let root =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    // A folder an earlier failed run left behind could hold another run's log.
    if let Err(error) = fs::remove_dir_all(&root) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "{error}");
    }
    let (runtime_dir, data_dir, empty) =
        (root.join("runtime"), root.join("data"), root.join("bin"));
    for dir in [&runtime_dir, &empty] {
        fs::create_dir_all(dir).unwrap();
    }
    let eileen = OsStr::new(env!("CARGO_BIN_EXE_eileen"));
    let capture = format!("capture:{}", root.join("says.wav").display());
    let run = [OsStr::new("run"), OsStr::new("--data-dir"), data_dir.as_os_str()];
    let run = support::no_real_device(
        run.into_iter().chain([OsStr::new(SILENT[0]), OsStr::new(&capture)]),
    );
    let base = match wrapper {
        Some(wrapper) => {
            ChildSpec::new("eileen", wrapper).args(std::iter::once(eileen.to_owned()).chain(run))
        }
        None => ChildSpec::new("eileen", eileen).args(run),
    };
    let spec = ChildSpec {
        raw_stderr: true,
        env_clear: true,
        ..base.envs([("XDG_RUNTIME_DIR", &runtime_dir), ("HOME", &root), ("PATH", &empty)])
    };
    let mut child = spawn(&spec).unwrap();
    let socket = runtime_dir.join("eileen").join("eileen-dispatch-owner");
    let wired = async {
        while !socket.exists() {
            assert_eq!(child.try_wait().unwrap(), None, "the run ended before it was wired");
            tokio::task::yield_now().await;
        }
    };
    timeout(HANG, wired).await.expect("the run made no owner's socket");
    (child, root)
}

/// Sends `child` each of `signals` in turn, expects it to exit 0, and returns its log's lines.
#[cfg(target_os = "linux")]
async fn signalled(child: Child, root: &Path, signals: &[rustix::process::Signal]) -> String {
    use rustix::process::{Pid, kill_process};

    let pid = Pid::from_raw(child.id().unwrap().try_into().unwrap()).unwrap();
    for &signal in signals {
        kill_process(pid, signal).unwrap();
    }
    let (status, _, stderr) = ended(child).await;
    assert!(status.success(), "a stop signal stops the run, not the process: {status:?} {stderr}");
    let mut lines = String::new();
    for file in fs::read_dir(root.join("data").join("logs")).unwrap() {
        lines.push_str(&fs::read_to_string(file.unwrap().path()).unwrap());
    }
    lines
}

/// Whether a log line is the `signal.received` that names `signal`: the files keep an event's
/// fields and level, not its name.
#[cfg(target_os = "linux")]
fn received(signal: &str) -> impl Fn(&str) -> bool {
    let fields = format!(r#""fields":{{"signal":"{signal}"}}"#);
    move |line| line.contains(&fields) && line.contains(r#""level":"INFO""#)
}

/// The arguments go on as they are, and what `eileen-speech` says comes back as its own.
#[tokio::test]
async fn a_voice_command_is_the_speech_process_s() {
    if !support::beside_eileen(&["eileen-speech"]) {
        return;
    }
    let (done, _, said) = eileen(&["voice", "list"]).await;
    assert!(!done && said.contains("`eileen-speech voice` is not built yet"), "{said}");
    let (done, _, said) = eileen(&["voice", "render", "private words", "--no-such-flag"]).await;
    assert!(!done && said.contains("--no-such-flag"), "{said}");
    let (done, said, _) = eileen(&["voice", "render", "--help"]).await;
    assert!(done && said.contains("--out"), "{said}");
}

/// Two programs of their own, each with its own copy of the rule: a model fetched by hand must be
/// where Eileen starts the speech process.
#[tokio::test]
async fn setup_by_hand_and_a_run_find_the_same_data_folder() {
    if !support::beside_eileen(&["eileen-speech"]) {
        return;
    }
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("same-{}", std::process::id()));
    let _left_by_a_crash = fs::remove_dir_all(&root);
    // The later ones count only off Windows, and there each only without those before it.
    let known = ["EILEEN_DATA_DIR", "LOCALAPPDATA", "XDG_DATA_HOME", "HOME"];
    let known = if cfg!(windows) { &known[..2] } else { &known[..] };
    let empty = Path::new("");
    for (index, variable) in known.iter().enumerate() {
        let home = root.join(variable);
        let vars: Vec<(&str, &Path)> = ["EILEEN_DATA_DIR", "LOCALAPPDATA", "XDG_DATA_HOME", "HOME"]
            .into_iter()
            .map(|name| (name, if known[index..].contains(&name) { &*home } else { empty }))
            .collect();
        // It asks for a yes that nobody gives, so it fetches nothing. Should it ever go on
        // without one, this proxy, a port nobody serves, keeps it from the network.
        let nobody = ["HTTPS_PROXY", "https_proxy"].map(|name| (name, Path::new(NOBODY)));
        let offline = [&vars[..], &nobody, &[("NO_PROXY", empty), ("no_proxy", empty)]].concat();
        let (_, said, _) = start("eileen-speech", &["setup"], &offline).await;
        let folder = said.lines().next().and_then(|line| line.split_once(" go to "));
        let folder = Path::new(folder.expect("the folder of the models").1).parent().unwrap();
        assert!(folder.starts_with(&home) && !folder.exists(), "{variable}: {folder:?}");
        // The run makes its data folder, then finds that its recording is not there.
        let run = ["run", "--audio-source", "wav:not-there.wav", SILENT[0], SILENT[1]];
        let (_, _, refused) = run_with(&run, &vars).await;
        assert!(refused.contains("--audio-source: its file cannot be read"), "{refused}");
        assert!(folder.join("logs").is_dir(), "{variable}: the run used another folder");
    }
    fs::remove_dir_all(root).unwrap();
}

/// A port nobody serves.
const NOBODY: &str = "http://127.0.0.1:1";

const NEWEST: &str = "inc_01K82Q8V7T0J4X3M2N8A5B6C7D";
const OLDER: &str = "inc_01K82Q9V7T0J4X3M2N8A5B6C7D";

fn capture(incidents: &Path, day: u8, id: &str) -> std::path::PathBuf {
    let dir = incidents.join(format!("2026-10-{day}T15-31-02Z_{id}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("manifest.toml"),
        format!(
            r#"id = "{id}"
trigger = "user_report"
note = "private note"
at = 1792510262000000
session = "sess_01K82Q8V7T0J4X3M2N8A5B6C7D"
turns = []
jobs = []
eileen_version = "0.1.0"
recorded_at_commit = "3108de0"
build_profile = "debug"
os = "test"
cpu_load_pct = 20
free_ram_mb = 1024
processes = ["eileen"]
contains_personal = true
contains_audio = false
redactions = 0
dumps = []
"#
        ),
    )
    .unwrap();
    fs::write(
        dir.join("events.jsonl"),
        r#"{"t":"event","process":"eileen","level":"ERROR","fields":{"message":"private error"}}"#,
    )
    .unwrap();
    dir
}

#[tokio::test]
async fn incident_show_last_reads_the_newest_bundle_in_the_selected_data_dir() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("show-{}", std::process::id()));
    let incidents = root.join("incidents");
    fs::create_dir_all(incidents.join("pending")).unwrap();
    let partial = incidents.join(format!("2026-10-22T15-31-02Z_{OLDER}"));
    fs::create_dir_all(&partial).unwrap();
    fs::write(partial.join("events.jsonl"), "unfinished").unwrap();
    let (success, stdout, stderr) = run_in(&["incident", "show", "last"], &root).await;
    assert!(!success && stdout.is_empty(), "no incident yet");
    assert!(stderr.contains("No incident"), "{stderr}");

    // A copy or a restore can change directory timestamps.
    let newest = capture(&incidents, 21, NEWEST);
    for day in [20, 32] {
        capture(&incidents, day, OLDER);
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        incidents.join(format!("2026-10-20T15-31-02Z_{OLDER}")),
        incidents.join(format!("2026-10-23T15-31-02Z_{OLDER}")),
    )
    .unwrap();
    for args in [&["incident", "show", "last"][..], &["incident", "show"][..]] {
        let (success, stdout, stderr) = run_in(args, &root).await;
        assert!(success && stderr.is_empty(), "{args:?} failed with {stderr}");
        assert!(stdout.contains(NEWEST) && !stdout.contains(OLDER), "{stdout}");
        assert!(stdout.lines().any(|line| line == "Trigger user_report"), "{stdout}");
        let manifest = format!("incidents/2026-10-21T15-31-02Z_{NEWEST}/manifest.toml");
        assert!(
            stdout.contains(&manifest) && !stdout.contains(root.to_string_lossy().as_ref()),
            "{stdout}"
        );
        assert!(stdout.contains("Errors 1") && !stdout.contains("private"), "{stdout}");
    }
    fs::write(newest.join("events.jsonl"), "damaged").unwrap();
    let (success, stdout, stderr) = run_in(&["incident", "show", "last"], &root).await;
    assert!(!success && stdout.is_empty(), "a broken capture must not select an older one");
    assert!(stderr.contains("no readable spans or events"), "{stderr}");
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn incident_show_checks_the_manifest_without_echoing_private_text() {
    let root =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("manifest-{}", std::process::id()));
    let incidents = root.join("incidents");
    capture(&incidents, 20, OLDER);
    let dir = capture(&incidents, 21, NEWEST);
    let path = dir.join("manifest.toml");
    let manifest = fs::read_to_string(&path).unwrap();
    fs::write(&path, manifest.replace("user_report", "private\\ntrigger")).unwrap();
    let (success, stdout, stderr) = run_in(&["incident", "show"], &root).await;
    assert!(success && stderr.is_empty(), "{stderr}");
    assert!(stdout.contains("Errors 1") && !stdout.contains("private"), "{stdout}");

    for invalid in [
        manifest.replace(NEWEST, OLDER),
        String::from("note = 'private"),
        format!("{manifest}{}", " ".repeat(1024 * 1024)),
    ] {
        fs::write(&path, invalid).unwrap();
        let (success, stdout, stderr) = run_in(&["incident", "show"], &root).await;
        assert!(!success && stdout.is_empty(), "invalid manifest accepted: {stdout}");
        assert!(stderr.contains("manifest") && !stderr.contains("private"), "{stderr}");
    }
    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn only_an_unreadable_newer_directory_blocks_the_report() {
    use std::os::unix::fs::PermissionsExt as _;

    let root =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("access-{}", std::process::id()));
    let incidents = root.join("incidents");
    let older = capture(&incidents, 20, OLDER);
    let newer = capture(&incidents, 21, NEWEST);
    for locked in [&older, &newer] {
        let permissions = fs::metadata(locked).unwrap().permissions();
        fs::set_permissions(locked, fs::Permissions::from_mode(0o000)).unwrap();
        // A privileged test runner can still search a mode-zero directory.
        let denied = locked.join("manifest.toml").try_exists().is_err();
        let (success, stdout, stderr) = run_in(&["incident", "show"], &root).await;
        fs::set_permissions(locked, permissions).unwrap();
        if denied && locked == &newer {
            assert!(!success && stdout.is_empty() && stderr.contains("Could not read"), "{stderr}");
        } else {
            assert!(success && stdout.contains(NEWEST), "{stdout} {stderr}");
        }
    }
    fs::remove_dir_all(root).unwrap();
}
