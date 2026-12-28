//! `eileen-desktop call` beside zenity, a small GTK 4 app. GTK 4 puts its windows on the
//! accessibility bus whether or not the person has turned accessibility on.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use eileen_desktop_linux::{Atspi, CALL_TIMEOUT, Interfaces, ObjectRef, accessibility_bus};
use eileen_platform::TreeLimits;
use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::{Instant, timeout};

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

/// Zenity with a window that `args` ask for, its title, its line in the list and the list.
async fn open(args: &[&str]) -> (Child, String, String, String) {
    static OPENED: AtomicU32 = AtomicU32::new(0);
    let opened = OPENED.fetch_add(1, Ordering::SeqCst);
    let title = format!("Eileen's window {} {opened}", std::process::id());
    let app = ChildSpec::new("zenity", "zenity").args(args).args(["--title", &title]);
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
    (app, title, line, found.unwrap())
}

/// The number that `line` of the list gives its window.
fn number(line: &str) -> &str {
    line.split(' ').nth(2).unwrap()
}

/// What the program prints of what is in the window, once `is_all` finds all of it there: a window
/// is on the bus before the app has filled it.
async fn tree(hwnd: &str, is_all: impl Fn(&str) -> bool) -> String {
    let mut told = Err(String::new());
    let read = async {
        while !told.as_deref().is_ok_and(&is_all) {
            told = call("desktop_tree", &format!(r#"{{ "hwnd": {hwnd} }}"#)).await;
        }
    };
    let is_read = timeout(HANG, read).await.is_ok();
    assert!(is_read, "not all of it is there: {told:?}");
    told.unwrap()
}

/// Whether a line of `tree` tells `element`, whatever its number.
fn has(tree: &str, element: &str) -> bool {
    let told =
        |line: &str| line.trim_start().split_once(' ').is_some_and(|(_, told)| told == element);
    tree.lines().any(told)
}

/// Whether the window is in front is the compositor's word, which this does not check.
#[tokio::test]
async fn the_program_lists_the_window_of_an_app_and_sees_it_close() {
    let (app, title, line, list) =
        open(&["--info", "--text", "A test of Eileen has opened this."]).await;
    let number = number(&line);
    let line = line.strip_suffix(", in front").unwrap_or(&line);
    assert_eq!(line, format!(" hwnd {number} zenity \"{title}\""), "no place and no screen");
    assert!(list.contains("Not known right now: monitors.\n"), "{list}");
    assert!(list.contains("Windows, in no particular order:\n"), "{list}");

    let closes = format!(r#"{{ "window_closed": {{ "hwnd": {number} }} }}"#);
    let within = |ms: u32| format!(r#"{{ "conditions": [{closes}], "timeout_ms": {ms} }}"#);
    // Each call is a process of its own, and this one knows the window by the number it was given.
    let told = call("desktop_wait_for", &within(500)).await.unwrap();
    assert!(told.starts_with("500 ms passed, and none of it happened."), "it is open: {told}");
    drop(app);
    let told = call("desktop_wait_for", &within(10_000)).await.unwrap();
    assert!(told.starts_with("conditions[0] h"), "it has closed: {told}");
}

#[tokio::test]
async fn the_program_reads_what_is_in_a_form_and_waits_for_it() {
    let form =
        ["--forms", "--text", "Sign in", "--add-entry", "Your name", "--add-password", "Pin"];
    let (_app, title, line, _) = open(&form).await;
    let hwnd = number(&line);
    let is_all = |told: &str| has(told, "Button \"OK\" click") && told.contains("\"Pin\"");
    let told = tree(hwnd, is_all).await;
    for element in [
        &*format!("Window \"{title}\""),
        "Text \"Your name\"",
        "Edit \"Your name\" set",
        "Button \"Cancel\" click",
    ] {
        assert!(has(&told, element), "{element}: {told}");
    }
    assert!(!told.contains('@'), "no element has a place: {told}");

    let wait = |query: &str, ms: u32| {
        format!(
            r#"{{ "conditions": [{{ "element": {{ "hwnd": {hwnd}, "query": "{query}" }} }}], "timeout_ms": {ms} }}"#
        )
    };
    let there = call("desktop_wait_for", &wait("your name", 10_000)).await.unwrap();
    assert!(there.starts_with("conditions[0] h"), "{there}");
    let never = call("desktop_wait_for", &wait("no such field", 500)).await.unwrap();
    assert!(never.starts_with("500 ms passed, and none of it happened."), "{never}");
}

/// The first text field in the window called `title`, with a connection to the bus it is on.
async fn field(title: &str) -> (zbus::Connection, ObjectRef) {
    let session = zbus::Connection::session().await.unwrap();
    let launcher = zbus::Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus");
    let address: String = launcher.await.unwrap().call("GetAddress", &()).await.unwrap();
    let bus = zbus::connection::Builder::address(address.as_str()).build().await.unwrap();
    let atspi: Atspi = accessibility_bus(&session, CALL_TIMEOUT).await.unwrap();
    for app in atspi.applications().await.unwrap() {
        let limits = TreeLimits { max_depth: 64, max_nodes: 500 };
        let Ok(walk) = atspi.walk(&app, limits, Instant::now() + HANG).await else { continue };
        let mut nodes = walk.nodes.into_iter().map(|node| node.element.accessible);
        if nodes.any(|object| object.name.get() == title) {
            let field = nodes.find(|object| object.interfaces.contains(Interfaces::EDITABLE_TEXT));
            return (bus, field.unwrap().object);
        }
    }
    panic!("no app has {title}");
}

/// The lane's compositor has no keyboard, so the text comes over the accessibility bus, as a screen
/// reader's would. The product itself has no way to do that. GTK 4.14 gives every program the text
/// back, and 4.22 its dots.
#[tokio::test]
async fn what_somebody_types_into_a_password_field_is_told_nowhere() {
    const TYPED: &str = "hunter2 correct";
    for kind in [&["--password"][..], &["--entry", "--hide-text", "--text", "Your pin"]] {
        let (_app, title, line, _) = open(kind).await;
        let hwnd = number(&line);
        tree(hwnd, |told| has(told, "Button \"OK\" click") && told.contains(" Edit ")).await;
        let (bus, field) = field(&title).await;
        let of = async |interface| {
            zbus::Proxy::new(&bus, field.bus.clone(), field.path.clone(), interface).await.unwrap()
        };
        let editable = of("org.a11y.atspi.EditableText").await;
        let set: bool = editable.call("SetTextContents", &(TYPED,)).await.unwrap();
        assert!(set, "{kind:?}: the field takes the text");
        let text = of("org.a11y.atspi.Text").await;
        let held: String = text.call("GetText", &(0_i32, 15_i32)).await.unwrap();
        let dots = "\u{25CF}".repeat(TYPED.len());
        assert!([TYPED, &*dots].contains(&&*held), "{kind:?}: and it is there: {held}");

        let told = tree(hwnd, |told| told.contains(" set password")).await;
        for hidden in ["hunter", "correct", "\u{25CF}\u{25CF}", "\u{2022}\u{2022}"] {
            assert!(!told.contains(hidden), "{kind:?}: {hidden}: {told}");
        }
        let wait = format!(
            r#"{{ "conditions": [{{ "element": {{ "hwnd": {hwnd}, "query": "hunter" }} }}], "timeout_ms": 500 }}"#
        );
        let told = call("desktop_wait_for", &wait).await.unwrap();
        assert!(told.starts_with("500 ms passed, and none of it happened."), "{kind:?}: {told}");
    }
}
