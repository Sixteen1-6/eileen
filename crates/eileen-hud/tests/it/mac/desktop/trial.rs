//! TRIAL, never merged: what GitHub's Mac says about the things no documentation settles.

use eileen_contracts::hud::HudJob;
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::JobStatus;

use super::*;

const CLICK: &str = "
    ObjC.import('Cocoa');
    function run([x, y, source, tap, forge, pid]) {
        const nil = $();
        const from = source == 'none' ? nil : $.CGEventSourceCreate(+source);
        for (const kind of [$.kCGEventLeftMouseDown, $.kCGEventLeftMouseUp]) {
            const event = $.CGEventCreateMouseEvent(from, kind, { x: +x, y: +y }, 0);
            if (forge == 'forge') {
                $.CGEventSetIntegerValueField(event, 41, 0);
                $.CGEventSetIntegerValueField(event, 45, 1);
            }
            if (tap == 'pid') { $.CGEventPostToPid(+pid, event); } else { $.CGEventPost(+tap, event); }
        }
        return 'posted';
    }";

const FRONT: &str = "
    ObjC.import('Cocoa');
    function run() {
        return ObjC.unwrap($.NSWorkspace.sharedWorkspace.frontmostApplication.localizedName);
    }";

/// Everything it says, whether or not it ends well.
async fn tried(what: &str, spec: ChildSpec) {
    let spec = ChildSpec { raw_stderr: true, ..spec.class(ChildClass::Tool) };
    let mut child = spawn(&spec).unwrap();
    let (mut out, mut err) = (String::new(), String::new());
    let (mut stdout, mut stderr) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    timeout(HANG, stdout.read_to_string(&mut out)).await.expect("a hang").unwrap();
    timeout(HANG, stderr.read_to_string(&mut err)).await.expect("a hang").unwrap();
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    println!("TRIAL {what}: {status:?} {} {}", out.trim(), err.trim());
}

fn run(program: &'static str, args: &[&str]) -> ChildSpec {
    ChildSpec::new("trial", program).args(args.iter().copied())
}

fn jxa(source: &str, args: &[&str]) -> ChildSpec {
    run("/usr/bin/osascript", &[&["-l", "JavaScript", "-e", source][..], args].concat())
}

fn folder() -> String {
    let folder =
        std::env::var("INSTA_PENDING_DIR").unwrap_or_else(|_| "/tmp".to_owned()) + "/trial";
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn busy() -> HudState {
    let mut state = listening(Corner::TopLeft);
    state.layout.opacity_pct = 95;
    state.mic = MicState::Hearing { level_pct: 62 };
    state.speaking = Some("I started the render. It should take about four minutes.".to_owned());
    state.jobs = vec![HudJob {
        id: "job_01K8ZQ3V2X4Y5Z6A7B8C9D0E01".parse().unwrap(),
        name: "Short version".to_owned(),
        ordinal: Some(1),
        route: "Claude".to_owned(),
        status: JobStatus::Running,
        line: Some(Untrusted::new("Rendering frame 1,204 of 3,150".to_owned())),
        pct: Some(38),
        focus: true,
        paused: false,
    }];
    state.suggestions = vec!["pause the render".to_owned(), "show me the timeline".to_owned()];
    state
}

/// The part of the first display that `busy` shows on, in points from its upper left corner.
const PART: [&str; 4] = ["0", "25", "380", "420"];

/// A program of the trial's own, compiled here from this source, and where it is.
async fn compiled(name: &str, source: &str, line: &[&str]) -> &'static str {
    let program: &'static str = format!("{}/{name}", programs()).leak();
    let kind = if source.contains("#import") { "m" } else { "c" };
    let file: &'static str = format!("{program}.{kind}").leak();
    std::fs::write(file, source).unwrap();
    let flags = if kind == "m" { "-fobjc-arc" } else { "-fblocks" };
    let line = [&["-w", flags, "-o", program, file][..], line].concat();
    tried("compile", run("/usr/bin/clang", &line)).await;
    program
}

/// Where the trial's programs go, apart from the pictures.
fn programs() -> String {
    let folder = std::env::temp_dir().join("eileen-hud-trial").join(std::process::id().to_string());
    std::fs::create_dir_all(&folder).unwrap();
    folder.to_str().unwrap().to_owned()
}

/// Prints the picture as text, a small one, since the log is what comes back from GitHub.
async fn prints(name: &str) {
    let (from, small) = (format!("{}/{name}.png", folder()), format!("{}/{name}.jpg", programs()));
    if std::fs::metadata(&from).is_err() {
        println!("TRIAL {name}: no picture");
        return;
    }
    let line = ["-s", "format", "jpeg", "-s", "formatOptions", "80", &from, "--out", &small];
    let _said = ended(run("/usr/bin/sips", &line)).await;
    let text = ended(run("/usr/bin/base64", &["-b", "3000", "-i", &small])).await;
    for (nth, line) in text.lines().enumerate() {
        println!("PICTURE {name}.jpg {nth} {line}");
    }
}

/// The program with this in its environment, which only the trial looks at.
fn changed(how: &'static str) -> ChildSpec {
    ChildSpec::new("eileen-hud", env!("CARGO_BIN_EXE_eileen-hud")).envs([("EILEEN_HUD_TRIAL", how)])
}

#[tokio::test]
async fn what_the_system_says() {
    tried("version", run("/usr/bin/sw_vers", &[])).await;
    tried("integrity", run("/usr/bin/csrutil", &["status"])).await;
    tried("boot", run("/usr/sbin/nvram", &["boot-args"])).await;
    tried(
        "rights",
        jxa(
            "
        ObjC.import('Cocoa');
        ObjC.bindFunction('CGPreflightPostEventAccess', ['bool', []]);
        ObjC.bindFunction('CGPreflightScreenCaptureAccess', ['bool', []]);
        function run() {
            const screen = $.NSScreen.screens.objectAtIndex(0);
            const front = $.NSWorkspace.sharedWorkspace.frontmostApplication;
            return JSON.stringify({
                post: $.CGPreflightPostEventAccess(), see: $.CGPreflightScreenCaptureAccess(),
                screens: $.NSScreen.screens.count, scale: screen.backingScaleFactor,
                width: screen.frame.size.width, height: screen.frame.size.height,
                front: ObjC.unwrap(front.localizedName),
            });
        }",
            &[],
        ),
    )
    .await;
    println!("TRIAL work area {:?}", work_area().await);
    panic!("the trial's notes");
}

#[tokio::test]
async fn clicks_and_their_fields() {
    let mut hud = Hud::from(&ChildSpec {
        raw_stderr: true,
        ..ChildSpec::new("eileen-hud", env!("CARGO_BIN_EXE_eileen-hud"))
    });
    let mut stderr = BufReader::new(hud.child.take_stderr().unwrap()).lines();
    hud.say(listening(Corner::TopLeft)).await;
    let [strip] = hud.windows().await;
    let (x, y) = ((strip.bounds.x + 24.0).to_string(), (strip.bounds.y + 24.0).to_string());
    let pid = hud.child.id().unwrap().to_string();
    tried("front before", jxa(FRONT, &[])).await;
    for (source, tap, forge) in [
        ("none", "0", "no"),
        ("1", "0", "no"),
        ("1", "0", "forge"),
        ("0", "1", "no"),
        ("-1", "1", "forge"),
        ("1", "2", "no"),
        ("1", "pid", "forge"),
    ] {
        let what = format!("click source {source} tap {tap} {forge}");
        tried(&what, jxa(CLICK, &[&x, &y, source, tap, forge, &pid])).await;
        let sent = timeout(Duration::from_secs(2), hud.clicks.next_line()).await;
        println!("TRIAL {what} sent {sent:?}");
        while let Ok(Ok(Some(line))) = timeout(Duration::from_millis(300), stderr.next_line()).await
        {
            println!("TRIAL {what} fields {line}");
        }
    }
    tried("front after", jxa(FRONT, &[])).await;
    panic!("the trial's notes");
}

#[tokio::test]
async fn what_it_costs() {
    let mut hud = Hud::start();
    let pid = hud.child.id().unwrap().to_string();
    let cost = || run("/bin/ps", &["-o", "pid,%cpu,cputime,rss,vsz,stat", "-p", &pid]);
    tried("cost at the start", cost()).await;
    for busy_now in [false, true, false] {
        hud.say(if busy_now { busy() } else { listening(Corner::TopLeft) }).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        tried(&format!("cost, busy {busy_now}"), cost()).await;
        tokio::time::sleep(Duration::from_secs(8)).await;
        tried("8 s on", cost()).await;
    }
    // As the core does at most: ten states a second, each another level of the microphone.
    for level_pct in 0..50 {
        hud.say(HudState { mic: MicState::Hearing { level_pct }, ..busy() }).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tried("cost after 50 states in 5 s", cost()).await;
    panic!("the trial's notes");
}

/// Compiles what takes a picture through `ScreenCaptureKit`.
async fn camera() -> &'static str {
    let frameworks = ["-framework", "AppKit", "-framework", "ScreenCaptureKit"];
    compiled("shot", include_str!("trial_shot.m"), &frameworks).await
}

/// Takes a picture of a part of the first display through `ScreenCaptureKit`, and prints it.
async fn shoots(camera: &'static str, name: &str, hud: Option<&Hud>, part: [&str; 4]) {
    let file = format!("{}/{name}.png", folder());
    let pid = hud.map_or(0, |hud| hud.child.id().unwrap()).to_string();
    tried(name, run(camera, &[&[&*file, &*pid][..], &part].concat())).await;
    prints(name).await;
}

#[tokio::test]
async fn screenshots() {
    let camera = camera().await;
    let [x, y, w, h] = PART;
    let part = format!("{x},{y},{w},{h}");
    let shell = async |name: &str| {
        let file = format!("{}/{name}-shell.png", folder());
        tried(name, run("/usr/sbin/screencapture", &["-x", "-R", &part, &file])).await;
        prints(&format!("{name}-shell")).await;
    };
    shell("before").await;
    shoots(camera, "before", None, PART).await;
    for name in ["excluded", "no-exclusion", "shared"] {
        let mut hud = Hud::from(&changed(if name == "excluded" { "" } else { name }));
        hud.say(busy()).await;
        let windows: [Window; 2] = hud.windows().await;
        println!("TRIAL {name} {windows:?}");
        shell(name).await;
        shoots(camera, name, Some(&hud), PART).await;
        if name == "shared" {
            shoots(camera, "whole-screen", Some(&hud), ["0", "0", "1024", "768"]).await;
        }
        hud.end().await;
    }
    panic!("the trial's notes");
}

#[tokio::test]
async fn an_app_that_plays_a_video() {
    an_app_takes_the_screen("video").await;
}

#[tokio::test]
async fn an_app_that_shows_slides() {
    an_app_takes_the_screen("slides").await;
}

#[tokio::test]
async fn an_app_that_covers_everything() {
    an_app_takes_the_screen("game").await;
}

#[tokio::test]
async fn an_app_in_full_screen_mode() {
    an_app_takes_the_screen("full").await;
}

/// An app of the trial's own.
async fn cover() -> String {
    let cover = compiled("cover", include_str!("trial_cover.m"), &["-framework", "AppKit"]).await;
    let app = format!("{}/Cover.app", programs());
    std::fs::create_dir_all(format!("{app}/Contents/MacOS")).unwrap();
    std::fs::copy(cover, format!("{app}/Contents/MacOS/cover")).unwrap();
    std::fs::write(format!("{app}/Contents/Info.plist"), COVER).unwrap();
    app
}

#[tokio::test]
async fn clicks_go_through_the_overlay_and_stop_at_the_strip() {
    let app = cover().await;
    let mut hud = Hud::start();
    hud.say(busy()).await;
    let [strip, overlay] = hud.windows().await;
    let said = format!("{}/cover.txt", programs());
    let line = ["-n", "-W", &app, "--args", "counts", "9", &said];
    let mut opened = spawn(&run("/usr/bin/open", &line)).unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    tried("in front before", jxa(FRONT, &[])).await;
    let middle = (overlay.bounds.x + 160.0, overlay.bounds.y + overlay.bounds.height / 2.0);
    println!("TRIAL overlay {overlay:?} clicked {}", click(middle.0, middle.1).await);
    let button = (strip.bounds.x + 24.0, strip.bounds.y + 24.0);
    println!("TRIAL strip {strip:?} clicked {}", click(button.0, button.1).await);
    for _ in 0..2 {
        let sent = timeout(Duration::from_secs(1), hud.clicks.next_line()).await;
        println!("TRIAL sent {sent:?}");
    }
    tried("in front after", jxa(FRONT, &[])).await;
    println!("TRIAL counts: {:?}", timeout(HANG, opened.wait()).await);
    println!("TRIAL counts: {}", std::fs::read_to_string(&said).unwrap_or_default());
    panic!("the trial's notes");
}

/// The app is started as a click on it in the Dock starts one, so that it comes to the front.
async fn an_app_takes_the_screen(how: &str) {
    let (camera, app) = (camera().await, cover().await);
    for way in ["", "stays"] {
        let mut hud = Hud::from(&changed(way));
        hud.say(busy()).await;
        let [_, _] = hud.windows().await;
        let said = format!("{}/cover.txt", programs());
        let line = ["-n", "-W", &app, "--args", how, "8", &said];
        let mut opened = spawn(&run("/usr/bin/open", &line)).unwrap();
        for _ in 0..4 {
            tokio::time::sleep(Duration::from_millis(1_500)).await;
            tried(how, jxa(SHOWN, &[&hud.child.id().unwrap().to_string()])).await;
        }
        tried("in front", jxa(FRONT, &[])).await;
        if way == "stays" {
            shoots(camera, &format!("over-{how}"), Some(&hud), ["0", "0", "1024", "768"]).await;
        }
        println!("TRIAL {how} {way}: {:?}", timeout(HANG, opened.wait()).await);
        println!("TRIAL {how} {way}: {}", std::fs::read_to_string(&said).unwrap_or_default());
        let back = timeout(Duration::from_secs(5), hud.windows::<2>()).await;
        println!("TRIAL {how} {way}: back {}", back.is_ok());
        hud.end().await;
    }
    panic!("the trial's notes");
}

/// The HUD's windows that show, and what the system says of the app in front.
const SHOWN: &str = "
    ObjC.import('Cocoa');
    function run([pid]) {
        const list = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0);
        const all = ObjC.deepUnwrap(ObjC.castRefToObject(list));
        const ours = all.filter(window => window.kCGWindowOwnerPID == pid);
        const options = $.NSApplication.sharedApplication.currentSystemPresentationOptions;
        return JSON.stringify({ shows: ours.map(window => window.kCGWindowLayer), options });
    }";

const COVER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>cover</string>
<key>CFBundleIdentifier</key><string>dev.eileen.trial.cover</string>
<key>CFBundleName</key><string>Cover</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
"#;

#[tokio::test]
async fn another_display_mode() {
    the_displays_change("mode").await;
}

#[tokio::test]
async fn another_display() {
    the_displays_change("second").await;
}

async fn the_displays_change(how: &str) {
    let camera = camera().await;
    let screen =
        compiled("screen", include_str!("trial_screen.m"), &["-framework", "AppKit"]).await;
    let mut hud = Hud::from(&changed("shared"));
    let mut state = busy();
    state.layout.corner = Corner::BottomRight;
    hud.say(state).await;
    let list = async |when: &str| {
        let [strip, overlay] = hud.windows().await;
        println!(
            "TRIAL {how} {when} {:?} {:?} {:?}",
            strip.bounds,
            overlay.bounds,
            work_area().await
        );
    };
    list("before").await;
    let mut child = spawn(&run(screen, &[how, "9"])).unwrap();
    for _ in 0..5 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        list("during").await;
    }
    let area = work_area().await;
    let corner = [area.x + area.width - 380.0, area.y + area.height - 420.0, 380.0, 420.0];
    let corner = corner.map(|length| length.to_string());
    shoots(camera, how, Some(&hud), corner.each_ref().map(String::as_str)).await;
    let mut out = String::new();
    child.take_stdout().unwrap().read_to_string(&mut out).await.unwrap();
    println!("TRIAL {how} {out} {:?}", child.wait().await);
    for _ in 0..3 {
        list("after").await;
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    hud.end().await;
    panic!("the trial's notes");
}

const MOUSE: &str = include_str!("trial_mouse.c");

const ENTITLED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>com.apple.developer.hid.virtual.device</key><true/>
<key>com.apple.hid.manager.user-access-device</key><true/>
</dict></plist>
"#;

#[tokio::test]
async fn presses_the_system_makes() {
    presses("mouse", None, &["twice", "kernel", "keys"]).await;
}

#[tokio::test]
async fn presses_of_a_driver() {
    presses("driver", Some(ENTITLED), &["hand"]).await;
}

#[tokio::test]
async fn presses_of_a_driver_played_again() {
    presses("replay", Some(ENTITLED), &["replay"]).await;
}

/// What the HUD sees when a program of this name and with these rights presses in these ways, as
/// the user and as root.
async fn presses(name: &str, rights: Option<&str>, ways: &[&str]) {
    let frameworks = ["-framework", "ApplicationServices", "-framework", "IOKit"];
    let program = compiled(name, MOUSE, &frameworks).await;
    if let Some(rights) = rights {
        let list: &'static str = format!("{program}.plist").leak();
        std::fs::write(list, rights).unwrap();
        let line = ["-s", "-", "-f", "--entitlements", list, program];
        tried("sign", run("/usr/bin/codesign", &line)).await;
    }

    let mut hud = Hud::from(&ChildSpec {
        raw_stderr: true,
        ..ChildSpec::new("eileen-hud", env!("CARGO_BIN_EXE_eileen-hud"))
    });
    let mut stderr = BufReader::new(hud.child.take_stderr().unwrap()).lines();
    hud.say(listening(Corner::TopLeft)).await;
    let [strip] = hud.windows().await;
    let (x, y) = ((strip.bounds.x + 24.0).to_string(), (strip.bounds.y + 24.0).to_string());
    let pid = hud.child.id().unwrap().to_string();
    for how in ways {
        for root in [false, true] {
            let what = format!("{how}{}", if root { " as root" } else { "" });
            let spec = if root {
                run("/usr/bin/sudo", &["-n", program, how, &x, &y, &pid])
            } else {
                run(program, &[how, &x, &y, &pid])
            };
            tried(&what, spec).await;
            while let Ok(Ok(Some(line))) =
                timeout(Duration::from_millis(500), stderr.next_line()).await
            {
                println!("TRIAL {what} saw {line}");
            }
            while let Ok(Ok(Some(line))) =
                timeout(Duration::from_millis(300), hud.clicks.next_line()).await
            {
                println!("TRIAL {what} sent {line}");
            }
        }
    }
    panic!("the trial's notes");
}
