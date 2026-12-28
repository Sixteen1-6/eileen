//! `eileen-desktop call` beside zenity, a small GTK 4 app. GTK 4 puts its windows on the
//! accessibility bus whether or not the person has turned accessibility on.

use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// The program, which the lane builds with the workspace's tests.
fn program() -> PathBuf {
    let this = std::env::current_exe().unwrap();
    let program = this.parent().and_then(Path::parent).unwrap().join("eileen-desktop");
    assert!(
        program.is_file(),
        "build {} first: cargo xtask test -p eileen-desktop",
        program.display()
    );
    program
}

/// What the program prints when it is asked one tool, or what it says when it fails.
async fn call(tool: &str, args: &str) -> Result<String, String> {
    let spec = ChildSpec::new("eileen-desktop", program()).args(["call", tool, args]);
    let spec = ChildSpec { raw_stderr: true, ..spec.class(ChildClass::Tool) };
    let mut child = spawn(&spec).unwrap();
    let (mut out, mut err) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    let (mut answer, mut complaint) = (String::new(), String::new());
    let read = async {
        tokio::try_join!(out.read_to_string(&mut answer), err.read_to_string(&mut complaint))
            .unwrap()
    };
    timeout(HANG, read).await.expect("a hang");
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    if status.success() { Ok(answer) } else { Err(complaint) }
}

/// Whether the window is in front is the compositor's word, which this does not check.
#[tokio::test]
async fn the_program_lists_the_window_of_an_app_and_sees_it_close() {
    let title = format!("Eileen's window {}", std::process::id());
    let text = "A test of Eileen has opened this.";
    let app =
        ChildSpec::new("zenity", "zenity").args(["--info", "--title", &title, "--text", text]);
    let app = spawn(&app.class(ChildClass::Tool)).unwrap();
    let mut found = Err(String::new());
    let listed = async {
        loop {
            found = call("desktop_windows", "{}").await;
            let line =
                found.iter().flat_map(|list| list.lines()).find(|line| line.contains(&title));
            if let Some(line) = line {
                break line.to_owned();
            }
        }
    };
    let line = timeout(HANG, listed).await.unwrap_or_else(|_| panic!("not listed: {found:?}"));
    let number = line.split(' ').nth(2).unwrap();
    let line = line.strip_suffix(", in front").unwrap_or(&line);
    assert_eq!(line, format!(" hwnd {number} zenity \"{title}\""), "no place and no screen");
    let list = found.unwrap();
    assert!(list.contains("Not known right now: monitors.\n"), "{list}");
    assert!(list.contains("Windows, in no particular order:\n"), "{list}");

    drop(app);
    let closes = format!(r#"{{ "window_closed": {{ "hwnd": {number} }} }}"#);
    let args = format!(r#"{{ "conditions": [{closes}], "timeout_ms": 10000 }}"#);
    let told = call("desktop_wait_for", &args).await.unwrap();
    assert!(told.starts_with("conditions[0] h"), "it has closed: {told}");
}
