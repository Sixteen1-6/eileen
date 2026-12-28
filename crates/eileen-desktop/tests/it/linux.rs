//! The program itself on Linux, away from any desktop: what it lists on one is seen in the Linux
//! desktop lane (`eileen-desktop-linux`'s `tests/session/`).

use std::time::Duration;

use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// The session bus is one that is not there, so this never reads the desktop of whoever runs it.
#[tokio::test]
async fn a_call_asks_the_desktop_and_says_when_there_is_none() {
    let bus = format!("unix:path={}/no-bus", env!("CARGO_TARGET_TMPDIR"));
    let spec = ChildSpec::new("eileen-desktop", env!("CARGO_BIN_EXE_eileen-desktop"))
        .args(["call", "desktop_windows"])
        .envs([("DBUS_SESSION_BUS_ADDRESS", bus)])
        .class(ChildClass::Tool);
    let mut child = spawn(&ChildSpec { raw_stderr: true, ..spec }).unwrap();
    let (mut out, mut err) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    let (mut said, mut wrong) = (String::new(), String::new());
    let read = async {
        tokio::try_join!(out.read_to_string(&mut said), err.read_to_string(&mut wrong)).unwrap()
    };
    timeout(HANG, read).await.expect("a hang");
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    assert_eq!((status.code(), said.as_str()), (Some(1), ""), "{wrong}");
    assert_eq!(wrong, "Error: the session bus is not available here\n");
}
