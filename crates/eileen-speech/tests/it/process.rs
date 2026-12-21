//! The binary started wrongly: it says what is missing and ends.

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
