//! The `eileen` binary itself, started through the supervisor as every child of Eileen is.

use std::fs;
use std::path::Path;
use std::time::Duration;

use eileen_supervisor::{ChildSpec, spawn};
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
    run_with(args, &[("EILEEN_DATA_DIR", root)]).await
}

async fn run_with(args: &[&str], vars: &[(&str, &Path)]) -> (bool, String, String) {
    let spec = ChildSpec {
        raw_stderr: true,
        ..ChildSpec::new("eileen", env!("CARGO_BIN_EXE_eileen"))
            .args(args.iter().copied())
            .envs(vars.iter().copied())
    };
    let mut child = spawn(&spec).unwrap();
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
    (status.success(), stdout, stderr)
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

#[tokio::test]
async fn a_flag_with_a_missing_file_ends_the_run_at_its_start() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("run-without-its-file");
    let run = ["run", "--data-dir", root.to_str().unwrap(), "--audio-source", "wav:not-there.wav"];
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
            let run = [&["run", "--data-dir", folder.to_str().unwrap()][..], stub].concat();
            let (success, _, stderr) = run_with(&run, &vars).await;
            assert!(!success && stderr.contains(refused), "{folder:?} {stub:?}: {stderr}");
        }
        for folder in [&usual, &unset] {
            assert!(fs::read_dir(folder).unwrap().next().is_none(), "nothing was written there");
        }
    }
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
