//! The program itself on a real screen, on which it changes nothing.

use std::time::Duration;

use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// The first display as another program reads it, in the words of `desktop_state`.
const FIRST: &str = "ObjC.import('AppKit'); const screen = $.NSScreen.screens.objectAtIndex(0); \
    const size = screen.frame.size; \
    `Screen 1: \"${screen.localizedName.js}\", at 0,0 ${size.width}x${size.height}`";

/// What a program prints, which has to end by itself and well.
async fn printed(name: &'static str, program: &str, args: &[&str]) -> String {
    let spec = ChildSpec::new(name, program).args(args).class(ChildClass::Tool);
    let mut child = spawn(&ChildSpec { raw_stderr: true, ..spec }).unwrap();
    let (mut out, mut err) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    let (mut said, mut wrong) = (String::new(), String::new());
    let read = async {
        tokio::try_join!(out.read_to_string(&mut said), err.read_to_string(&mut wrong)).unwrap()
    };
    timeout(HANG, read).await.expect("a hang");
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    assert!(status.success(), "{name}: {status:?}: {said}{wrong}");
    said
}

/// `AppKit` tells of the screens only on the first thread of a process, which a test does not have.
#[tokio::test]
async fn a_call_tells_what_is_on_the_screen() {
    let first =
        printed("osascript", "/usr/bin/osascript", &["-l", "JavaScript", "-e", FIRST]).await;
    let line = ["call", "desktop_state", r#"{"detail":"full"}"#];
    let told = printed("eileen-desktop", env!("CARGO_BIN_EXE_eileen-desktop"), &line).await;
    assert!(told.lines().any(|line| line == first.trim()), "{first} is not in {told}");
}
