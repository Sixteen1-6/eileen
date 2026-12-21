//! The `eileen` binary itself, started through the supervisor as every child of Eileen is.

use std::fs;
use std::path::Path;
use std::process::ExitStatus;
use std::time::Duration;

use eileen_supervisor::{Child, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// A guard against a hung binary, far above anything a working one needs.
const HANG: Duration = Duration::from_secs(20);

/// Runs `eileen` with `args` and returns its exit success, stdout and stderr. Stderr comes as
/// the raw pipe (`raw_stderr`), which the supervisor would otherwise forward into tracing. Both
/// pipes are read at once, so a child that fills one while the test waits on the other cannot
/// deadlock.
async fn eileen(args: &[&str]) -> (bool, String, String) {
    run_in(args, Path::new(env!("CARGO_TARGET_TMPDIR"))).await
}

async fn run_in(args: &[&str], root: &Path) -> (bool, String, String) {
    let spec = ChildSpec {
        raw_stderr: true,
        ..ChildSpec::new("eileen", env!("CARGO_BIN_EXE_eileen"))
            .args(args.iter().copied())
            .envs([("EILEEN_DATA_DIR", root)])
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
    let (success, _, stderr) =
        run_in(&["run", "--data-dir", data_dir.to_str().unwrap()], &root).await;
    assert!(!success, "a run that cannot start exits with a failure");
    assert!(stderr.contains("Eileen could not start: the data folder"), "it said: {stderr}");
    assert!(!stderr.contains("not-a-folder"), "the path stays out of the message: {stderr}");
}

/// A log out, `systemctl --user stop` and `kill` send SIGTERM: `eileen run` stops at it as at
/// Ctrl+C, so the components get the driver's stop, the process exits 0 and the log's last
/// lines are written, the signal's own among them. The run has its own runtime folder, whose
/// owner's socket says the run is wired, and so listening, and a `PATH` and home with no
/// `claude` in them, so it starts no Claude session. Linux only: elsewhere the run makes no
/// sockets.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn eileen_run_stops_at_sigterm_and_writes_its_last_lines() {
    use std::ffi::OsStr;

    use rustix::process::{Pid, Signal, kill_process};

    let root =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("sigterm-{}", std::process::id()));
    let (runtime_dir, data_dir, empty) =
        (root.join("runtime"), root.join("data"), root.join("bin"));
    for dir in [&runtime_dir, &empty] {
        fs::create_dir_all(dir).unwrap();
    }
    let spec = ChildSpec {
        raw_stderr: true,
        env_clear: true,
        ..ChildSpec::new("eileen", env!("CARGO_BIN_EXE_eileen"))
            .args([OsStr::new("run"), OsStr::new("--data-dir"), data_dir.as_os_str()])
            .envs([("XDG_RUNTIME_DIR", &runtime_dir), ("HOME", &root), ("PATH", &empty)])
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
    let pid = Pid::from_raw(child.id().unwrap().try_into().unwrap()).unwrap();
    kill_process(pid, Signal::TERM).unwrap();

    let (status, _, stderr) = ended(child).await;
    assert!(status.success(), "SIGTERM stops the run, not the process: {status:?} {stderr}");
    let mut lines = String::new();
    for file in fs::read_dir(data_dir.join("logs")).unwrap() {
        lines.push_str(&fs::read_to_string(file.unwrap().path()).unwrap());
    }
    // `signal.received`: the files keep an event's fields and level, not its name.
    let received = |line: &str| {
        line.contains(r#""fields":{"signal":"sigterm"}"#) && line.contains(r#""level":"INFO""#)
    };
    assert!(lines.lines().any(received), "the log says what stopped the run: {lines}");
    fs::remove_dir_all(root).unwrap();
}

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
