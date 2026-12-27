//! The program itself on a real screen. It changes a window that the test has opened, and no other.

use std::env::{temp_dir, var_os};
use std::path::PathBuf;
use std::time::Duration;

use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// The end of the line on the display with the menu bar, as another program reads it, in the words of
/// `desktop_state`. Which number it has depends on where the others are.
const FIRST: &str = "ObjC.import('AppKit'); const screen = $.NSScreen.screens.objectAtIndex(0); \
    const size = screen.frame.size; \
    `: \"${screen.localizedName.js}\", at 0,0 ${size.width}x${size.height}`";

/// What the menu bar and the Dock leave free of it: its place from the top left, and its size.
const FREE: &str = "ObjC.import('AppKit'); const screen = $.NSScreen.screens.objectAtIndex(0); \
    const {origin, size} = screen.visibleFrame; \
    const top = screen.frame.size.height - origin.y - size.height; \
    [origin.x, top, size.width, size.height].map(Math.round).join(' ')";

/// What a program that ends by itself prints, or what it says when it fails.
async fn ran(name: &'static str, program: &str, args: &[&str]) -> Result<String, String> {
    let spec = ChildSpec::new(name, program).args(args).class(ChildClass::Tool);
    let mut child = spawn(&ChildSpec { raw_stderr: true, ..spec }).unwrap();
    let (mut out, mut err) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    let (mut said, mut wrong) = (String::new(), String::new());
    let read = async {
        tokio::try_join!(out.read_to_string(&mut said), err.read_to_string(&mut wrong)).unwrap()
    };
    timeout(HANG, read).await.expect("a hang");
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    if status.success() { Ok(said) } else { Err(wrong) }
}

/// The same for a script that asks macOS.
async fn asked(script: &str) -> String {
    ran("osascript", "/usr/bin/osascript", &["-l", "JavaScript", "-e", script]).await.unwrap()
}

/// The numbers in a text, one after the other.
fn numbers(text: &str) -> Vec<i32> {
    let parts = text.split(|it: char| !it.is_ascii_digit()).filter(|part| !part.is_empty());
    parts.map(|part| part.parse().unwrap()).collect()
}

/// What comes of one call of the program. While somebody is at the keyboard, as another test can just
/// have been, it is made again.
async fn call(tool: &str, args: Value) -> Result<String, String> {
    let args = args.to_string();
    let line = ["call", tool, &args];
    let called = async {
        loop {
            let told = ran("eileen-desktop", env!("CARGO_BIN_EXE_eileen-desktop"), &line).await;
            let is_busy = |wrong: &String| wrong.contains("the user is at the keyboard");
            if !told.as_ref().is_err_and(is_busy) {
                return told;
            }
        }
    };
    timeout(HANG, called).await.expect("somebody is at the keyboard")
}

/// A window that is open until its program's standard input ends.
struct Window {
    folder: PathBuf,
    program: Child,
    hwnd: i64,
}

impl Window {
    async fn open() -> Self {
        let folder = temp_dir().join(format!("eileen-window-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("window");
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/mac/window.m");
        let line = ["-fobjc-arc", "-framework", "Cocoa", "-o", program.to_str().unwrap(), source];
        ran("cc", "/usr/bin/cc", &line).await.unwrap();
        let mut program =
            spawn(&ChildSpec::new("window", program).class(ChildClass::Tool)).unwrap();
        let mut says = BufReader::new(program.take_stdout().unwrap()).lines();
        let number = timeout(HANG, says.next_line()).await.expect("a hang").unwrap();
        Self { folder, program, hwnd: number.unwrap().parse().unwrap() }
    }

    async fn change(&self, action: Value) -> Result<String, String> {
        call("desktop_window", json!({ "hwnd": self.hwnd, "action": action })).await
    }

    /// The line on it in the list, if it is there.
    async fn listed(&self, include_minimized: bool) -> Option<String> {
        let list = json!({ "include_minimized": include_minimized });
        let told = call("desktop_windows", list).await.unwrap();
        let its = format!("hwnd {} ", self.hwnd);
        told.lines().find(|line| line.contains(&its)).map(str::to_owned)
    }

    async fn close(mut self) {
        drop(self.program.take_stdin());
        let status = timeout(HANG, self.program.wait()).await.expect("a hang").unwrap();
        assert!(status.success(), "{status:?}");
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.folder);
    }
}

/// `AppKit` tells of the screens only on the first thread of a process, which a test does not have.
#[tokio::test]
async fn a_call_tells_what_is_on_the_screen() {
    let first = asked(FIRST).await;
    let told = call("desktop_state", json!({ "detail": "full" })).await.unwrap();
    let is_it = |line: &str| line.starts_with("Screen ") && line.ends_with(first.trim());
    assert!(told.lines().any(is_it), "{first} is not in {told}");
}

/// A program that says nothing of itself may hold work that nobody has saved.
#[tokio::test]
async fn a_call_changes_a_window_and_leaves_closing_it_to_the_user() {
    let window = Window::open().await;
    let hwnd = window.hwnd;
    let to = json!({ "move": { "rect": { "x": 140, "y": 160, "w": 480, "h": 320 } } });
    let told = window.change(to).await;
    assert_eq!(told, Ok(format!("hwnd {hwnd} is at 140,160 480x320.\n")));
    let told = window.change(json!("maximize")).await.unwrap();
    let (start, free) = (format!("hwnd {hwnd} is maximized, at "), numbers(&asked(FREE).await));
    let at = numbers(told.strip_prefix(&start).unwrap_or_else(|| panic!("{told}")));
    // An app leaves a line free above the Dock.
    let is_near = at.iter().zip(&free).all(|(at, free)| at.abs_diff(*free) <= 2);
    assert!(is_near && (at.len(), free.len()) == (4, 4), "{at:?} is not {free:?}");
    assert_eq!(window.change(json!("focus")).await, Ok(format!("hwnd {hwnd} is in front.\n")));
    let line = window.listed(false).await.unwrap();
    assert!(line.contains(" window \"To change\", in front"), "{line}");
    let asks = window.change(json!("close")).await.unwrap_err();
    assert!(asks.contains("the user has to say yes first, so nothing was done"), "{asks}");
    let told = window.change(json!("minimize")).await;
    assert_eq!(told, Ok(format!("hwnd {hwnd} is minimized.\n")));
    assert_eq!(window.listed(false).await, None);
    let line = window.listed(true).await.unwrap();
    assert!(line.contains(" window \"To change\", minimized"), "{line}");
    window.close().await;
}

#[tokio::test]
async fn a_call_shows_what_is_in_a_window() {
    let window = Window::open().await;
    let told = call("desktop_tree", json!({ "hwnd": window.hwnd })).await.unwrap();
    let lines = "0 Window \"To change\"\n 1 Button \"Do it\" click";
    assert!(told.contains(lines), "{told}");
    window.close().await;
}

/// Nothing opens: it is somebody else's app.
#[tokio::test]
async fn a_call_finds_an_app_by_its_name() {
    let find =
        async |name| call("desktop_launch_app", json!({ "name": name, "dry_run": true })).await;
    let told = find("the finder app").await.unwrap();
    assert_eq!(told, "That would open \"Finder\". Nothing was opened yet.\n");
    let nobody = find("qqqq zzzz").await.unwrap_err();
    assert!(nobody.contains("no app here is called \"qqqq zzzz\""), "{nobody}");
}

/// Only GitHub's Mac is changed for it, whose output nobody hears.
#[tokio::test]
async fn a_call_sets_the_volume() {
    if var_os("GITHUB_ACTIONS").is_none() {
        return;
    }
    for level in [35, 62] {
        for action in [json!({ "set": { "pct": level } }), json!("get")] {
            let told = call("desktop_volume", json!({ "action": action })).await.unwrap();
            assert!(told.starts_with(&format!("The volume is at {level} percent")), "{told}");
        }
    }
}
