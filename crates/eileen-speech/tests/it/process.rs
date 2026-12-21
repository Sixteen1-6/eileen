//! The binary started wrongly: it says what is missing and ends. And `setup` with nobody to ask.

use std::ffi::OsStr;
use std::time::Duration;

use eileen_supervisor::{ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// What the binary says on stderr when started with `args` and `envs`; it must fail.
async fn refused(args: &[&str], envs: &[(&str, &str)]) -> String {
    let spec = ChildSpec::new("eileen-speech", env!("CARGO_BIN_EXE_eileen-speech"))
        .args(args)
        .envs(envs.iter().copied());
    let mut child = spawn(&ChildSpec { raw_stderr: true, ..spec }).unwrap();
    let mut said = String::new();
    let mut stderr = child.take_stderr().unwrap();
    timeout(HANG, stderr.read_to_string(&mut said)).await.expect("a hang").unwrap();
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    assert!(!status.success(), "{status:?}");
    said
}

#[tokio::test]
async fn started_by_hand_it_says_what_is_missing() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let run = ["--pipe", "any", "--stub", file];
    for (args, envs, expected) in [
        (&run[..0], &[][..], "--pipe"),
        (&run[..2], &[], "--stub"),
        (&run, &[], "EILEEN_SPEECH_TOKEN"),
        (&run, &[("EILEEN_SPEECH_TOKEN", "a-secret")], "EILEEN_CORE_PID"),
        (&run, &[("EILEEN_SPEECH_TOKEN", "a-secret"), ("EILEEN_CORE_PID", "x")], "EILEEN_CORE_PID"),
    ] {
        let said = refused(args, envs).await;
        assert!(said.contains(expected), "{args:?}: {said}");
        assert!(!said.contains("a-secret"), "{said}");
    }
}

/// Runs the binary's `setup` with nobody to ask. Returns its exit code and what it printed.
async fn setup(data: &OsStr) -> (Option<i32>, String, String) {
    // The binary knows the real addresses. Should it ever go on without a yes, this proxy, a port
    // nobody serves, keeps it from fetching a real model.
    let nobody = "http://127.0.0.1:1";
    let spec = ChildSpec::new("eileen-speech", env!("CARGO_BIN_EXE_eileen-speech"))
        .args(["setup"])
        .envs([("EILEEN_DATA_DIR", data), ("LOCALAPPDATA", OsStr::new(""))])
        .envs([("HTTPS_PROXY", nobody), ("https_proxy", nobody)])
        .envs([("NO_PROXY", ""), ("no_proxy", "")]);
    let mut child = spawn(&ChildSpec { raw_stderr: true, ..spec }).unwrap();
    let (mut out, mut err) = (String::new(), String::new());
    let (mut stdout, mut stderr) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    timeout(HANG, stdout.read_to_string(&mut out)).await.expect("a hang").unwrap();
    timeout(HANG, stderr.read_to_string(&mut err)).await.expect("a hang").unwrap();
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    (status.code(), out, err)
}

#[tokio::test]
async fn setup_with_nobody_to_ask_says_what_it_would_fetch_and_makes_nothing() {
    let data = std::env::temp_dir().join(format!("eileen-setup-process-{}", std::process::id()));
    let (code, out, err) = setup(data.as_os_str()).await;
    assert_eq!(code, Some(3), "{out}{err}");
    assert!(out.contains("silero-vad: 2.3 MB, MIT"), "{out}");
    assert!(out.contains("from https://github.com/snakers4/silero-vad/"), "{out}");
    assert!(out.contains("by way of raw.githubusercontent.com"), "{out}");
    assert!(err.contains("--yes"), "{err}");
    assert!(!data.exists(), "a folder was made before the yes");
}

#[tokio::test]
async fn setup_that_cannot_work_exits_with_1() {
    let (code, out, err) = setup(OsStr::new("")).await;
    assert_eq!(code, Some(1), "{out}{err}");
    assert!(err.contains("EILEEN_DATA_DIR"), "{err}");
}
