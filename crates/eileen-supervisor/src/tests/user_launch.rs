//! Tests of what Eileen opens for the user. This test binary, run again as a helper, stands for the
//! program that asks the system. On a Mac the last tests ask the real one, for an app of their own
//! that shows nothing. Every wait has a bound, and nothing sleeps.

use std::fs;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use eileen_trace::{names, test_support};
use rustix::process::{Pid, test_kill_process};
use tokio::time::timeout;

use super::{EXITS_WITHIN, TempDir, current_thread, helper, hold_block};
use crate::ChildSpec;
use crate::user_launch::{UserLaunchError, asked, is_app};

/// The helpers only these tests use.
pub(super) fn helper_entry(mode: &str, dir: &Path) {
    match mode {
        // Fails and says why, and leaves a child behind that holds its stderr open.
        "fails-behind" => {
            let mut left = crate::child::base_command(&helper("block", dir));
            let mut left = left.stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap();
            let _waits = eileen_stdx::thread::spawn_named("test.waits", move || left.wait());
            eprintln!("it cannot be opened");
            panic!("the helper fails on purpose");
        }
        #[cfg(target_os = "macos")]
        "opens-app" => mac::opens_app(dir),
        other => panic!("unknown helper {other}"),
    }
}

/// Waits until `done` gives something, which nothing announces to this process.
async fn until<T>(what: &str, done: impl Fn() -> Option<T>) -> T {
    let polled = async {
        loop {
            if let Some(found) = done() {
                return found;
            }
            tokio::task::yield_now().await;
        }
    };
    timeout(EXITS_WITHIN, polled).await.unwrap_or_else(|_| panic!("it never came: {what}"))
}

/// Why nothing was opened, in the system's words.
fn said(answer: Result<(), UserLaunchError>) -> String {
    match answer {
        Err(UserLaunchError::NotOpened { said }) => said,
        other => panic!("{other:?}"),
    }
}

#[test]
fn only_a_bundle_that_is_there_is_an_app() {
    let dir = TempDir::new("user-launch-bundles");
    for name in ["One.app", "Two.APP", "Folder"] {
        fs::create_dir_all(dir.0.join(name)).unwrap();
    }
    fs::write(dir.0.join("Script.app"), "#!/bin/sh\n").unwrap();
    let names = ["One.app", "Two.APP", "Folder", "Script.app", "None.app", "."];
    let apps = names.into_iter().filter(|name| is_app(&dir.0.join(name)));
    assert_eq!(apps.collect::<Vec<_>>(), ["One.app", "Two.APP"]);
    // The way to it from here, by which `open` would look for an app that is called that.
    let above = std::env::current_dir().unwrap().components().count() - 1;
    let way = Path::new(&"../".repeat(above)).join(dir.0.strip_prefix("/").unwrap());
    assert!(way.join("One.app").is_dir() && !is_app(&way.join("One.app")));
}

#[test]
fn what_was_asked_well_is_open() {
    let spec = ChildSpec::new("test.true", "/usr/bin/true");
    let (answer, captured) = test_support::capture(|| asked(&spec, EXITS_WITHIN));
    assert!(answer.is_ok(), "{answer:?}");
    assert_eq!(captured.events_named(names::CHILD_SPAWNED).len(), 1, "it is on record");
    assert_eq!(captured.events_named(names::CHILD_EXITED).len(), 1, "and its end");
}

#[test]
fn what_was_not_opened_says_why() {
    let dir = TempDir::new("user-launch-why");
    let why = said(asked(&helper("stderr", &dir.0), EXITS_WITHIN));
    assert!(why.starts_with("eileen helper says hello"), "in its own words: {why}");
    assert_eq!(why, why.trim(), "and as a part of a sentence");
    let silent = ChildSpec::new("test.false", "/usr/bin/false");
    let why = said(asked(&silent, EXITS_WITHIN));
    assert_eq!(why, "exit status: 1", "one that says nothing has still ended badly");
    let none = ChildSpec::new("test.none", dir.0.join("none"));
    let answer = asked(&none, EXITS_WITHIN);
    assert!(matches!(answer, Err(UserLaunchError::NotAsked(_))), "nothing was asked: {answer:?}");
}

#[test]
fn a_long_answer_is_cut() {
    let dir = TempDir::new("user-launch-long");
    // A line for each of 200 names is more than is kept, and less than a pipe holds.
    let names: Vec<String> = (0..200).map(|n| format!("none-{n}")).collect();
    let list = ChildSpec { cwd: Some(dir.0.clone()), ..ChildSpec::new("test.ls", "/bin/ls") };
    let why = said(asked(&list.args(names), EXITS_WITHIN));
    assert!(why.contains("none-0") && !why.contains("none-199"), "the start of it: {why}");
    assert!(why.len() <= 1024, "{} bytes", why.len());
}

#[test]
fn what_still_holds_its_errors_does_not_hold_the_answer_up() {
    let dir = TempDir::new("user-launch-behind");
    let block = hold_block(&dir.0);
    let why = said(asked(&helper("fails-behind", &dir.0), EXITS_WITHIN));
    assert!(why.starts_with("it cannot be opened"), "what it had said by its end: {why}");
    drop(block);
}

#[test]
fn whoever_has_not_answered_in_time_is_ended() {
    let dir = TempDir::new("user-launch-late");
    let block = hold_block(&dir.0);
    let asks = || asked(&helper("block", &dir.0), Duration::ZERO);
    let (answer, captured) = test_support::capture(asks);
    assert!(matches!(answer, Err(UserLaunchError::NoAnswer)), "nobody knows: {answer:?}");
    let spawned = &captured.events_named(names::CHILD_SPAWNED)[0];
    let id = i32::try_from(spawned.fields["pid"].as_u64().unwrap()).unwrap();
    let id = Pid::from_raw(id).unwrap();
    let is_gone = || test_kill_process(id).is_err().then_some(());
    current_thread().block_on(until("its end, reaped", is_gone));
    drop(block);
}

#[cfg(target_os = "macos")]
mod mac {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    use super::{
        ChildSpec, EXITS_WITHIN, Pid, TempDir, current_thread, helper, said, test_kill_process,
        until,
    };
    use crate::ipc::{Jobs, Moment, Peer, adopt_orphans_in};
    use crate::tests::{read_ready, say_ready};
    use crate::user_launch::open_app;

    /// The app's program. It writes its id, its parent's and its variables to the file `app` beside
    /// its bundle, and runs while the file `open` is there, for a minute at most.
    const PROGRAM: &str = r#"
#import <AppKit/AppKit.h>
#include <unistd.h>
extern char **environ;
int main(void) {
  @autoreleasepool {
    NSApplication *app = NSApplication.sharedApplication;
    NSString *folder = NSBundle.mainBundle.bundlePath.stringByDeletingLastPathComponent;
    NSMutableString *says = [NSMutableString stringWithFormat:@"%d %d\n", getpid(), getppid()];
    for (char **one = environ; *one; one++) [says appendFormat:@"%s\n", *one];
    [says writeToFile:[folder stringByAppendingPathComponent:@"app"] atomically:YES
             encoding:NSUTF8StringEncoding error:nil];
    NSString *open = [folder stringByAppendingPathComponent:@"open"];
    __block int looks = 0;
    [NSTimer scheduledTimerWithTimeInterval:0.1 repeats:YES block:^(NSTimer *timer) {
      if (++looks > 600 || ![NSFileManager.defaultManager fileExistsAtPath:open]) exit(0);
    }];
    [app run];
  }
}
"#;

    /// `LSUIElement`: it has no place in the Dock, and does not take the front.
    const INFORMATION: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>theirs</string>
<key>CFBundleIdentifier</key><string>dev.eileen.tests.theirs</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSUIElement</key><true/>
</dict></plist>"#;

    /// Makes the app `Theirs.app` in `dir`.
    fn make(dir: &Path) {
        let programs = dir.join("Theirs.app/Contents/MacOS");
        fs::create_dir_all(&programs).unwrap();
        fs::write(dir.join("Theirs.app/Contents/Info.plist"), INFORMATION).unwrap();
        fs::write(dir.join("open"), "").unwrap();
        fs::write(dir.join("theirs.m"), PROGRAM).unwrap();
        let line = ["-fobjc-arc", "-framework", "AppKit", "-o"].map(Into::into);
        let files = [programs.join("theirs"), dir.join("theirs.m")].map(Into::into);
        let cc = ChildSpec::new("cc", "/usr/bin/cc").args::<_, std::ffi::OsString>(line);
        let made = crate::child::base_command(&cc.args::<_, std::ffi::OsString>(files)).status();
        assert!(made.unwrap().success(), "its program is made");
    }

    /// What the app in `dir` wrote once it ran.
    async fn wrote(dir: &Path) -> String {
        until("the app", || fs::read_to_string(dir.join("app")).ok()).await
    }

    /// A run of Eileen that opens the app, and says whether that belongs to it.
    pub(super) fn opens_app(dir: &Path) {
        adopt_orphans_in(dir).unwrap();
        open_app(&dir.join("Theirs.app"), EXITS_WITHIN).unwrap();
        let says = current_thread().block_on(wrote(dir));
        let app: u32 = says.split_whitespace().next().unwrap().parse().unwrap();
        let app = Peer::open(app, Moment::now()).unwrap();
        let facts = app.facts_in(dir, &Jobs::new()).unwrap();
        say_ready(if facts.in_any_job { "hers" } else { "theirs" });
    }

    #[test]
    fn an_app_that_is_opened_is_the_users_own() {
        let dir = TempDir::new("user-launch-app");
        make(&dir.0);
        current_thread().block_on(async {
            let asks = helper("opens-app", &dir.0).envs([("EILEEN_SECRET", "hers")]);
            let mut eileen = crate::spawn(&asks).unwrap();
            let (whose, _stdout) = read_ready(&mut eileen).await;
            assert_eq!(whose, "theirs", "it is in no job of hers");
            assert!(eileen.wait().await.unwrap().success(), "the run is over");
            let says = wrote(&dir.0).await;
            let (ids, variables) = says.split_once('\n').unwrap();
            let [app, parent] = ids.split(' ').collect::<Vec<_>>()[..] else { panic!("{ids}") };
            assert_eq!(parent, "1", "the system started it");
            let app = Pid::from_raw(app.parse().unwrap()).unwrap();
            assert!(test_kill_process(app).is_ok(), "and it outlives her");
            let has = |name: &str| variables.lines().any(|line| line.starts_with(name));
            assert!(!has("EILEEN_"), "it knows nothing of hers: {variables}");
            for name in ["HOME=", "PATH=", "TMPDIR=", "USER="] {
                assert!(has(name), "it has what every app of the user's has, {name}: {variables}");
            }
            fs::remove_file(dir.0.join("open")).unwrap();
            until("its end", || test_kill_process(app).is_err().then_some(())).await;
        });
    }

    #[test]
    fn what_is_no_app_is_not_opened() {
        let dir = TempDir::new("user-launch-none");
        let script = dir.0.join("Script.command");
        let ran = dir.0.join("ran");
        fs::write(&script, format!("#!/bin/sh\ntouch '{}'\n", ran.display())).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        for no_app in [&script, Path::new("Calculator.app")] {
            let why = said(open_app(no_app, EXITS_WITHIN));
            assert_eq!(why, "that is not the path of an app", "{no_app:?}");
        }
        assert!(!ran.exists(), "and the script has not run");
        fs::create_dir_all(dir.0.join("Empty.app")).unwrap();
        let why = said(open_app(&dir.0.join("Empty.app"), EXITS_WITHIN));
        assert!(why.contains("Empty.app"), "the system says why itself: {why}");
    }
}
