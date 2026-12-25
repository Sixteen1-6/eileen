//! TRIAL, never merged: what GitHub's Mac says about the things no documentation settles.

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
    state.mic = MicState::Hearing { level_pct: 62 };
    state.speaking = Some("I started the render. It should take about four minutes.".to_owned());
    state.suggestions = vec!["pause the render".to_owned(), "show me the timeline".to_owned()];
    state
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
        tokio::time::sleep(Duration::from_secs(3)).await;
        tried(&format!("cost, busy {busy_now}"), cost()).await;
        tokio::time::sleep(Duration::from_secs(10)).await;
        tried("10 s on", cost()).await;
    }
    // As the core does at most: ten states a second, each another level of the microphone.
    for level_pct in 0..50 {
        hud.say(HudState { mic: MicState::Hearing { level_pct }, ..busy() }).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tried("cost after 50 states in 5 s", cost()).await;
    panic!("the trial's notes");
}

#[tokio::test]
async fn screenshots() {
    let folder = folder();
    let shoot = |name: &str| format!("{folder}/{name}.png");
    let file = |name: &str| -> &'static str { format!("{folder}/{name}").leak() };
    let (source, kit) = (file("shot.m"), file("shot"));
    std::fs::write(source, include_str!("trial_shot.m")).unwrap();
    let line = ["-w", "-fobjc-arc", "-o", kit, source, "-framework", "AppKit"];
    let line = [&line[..], &["-framework", "ScreenCaptureKit"]].concat();
    tried("compile", run("/usr/bin/clang", &line)).await;
    tried("before", run("/usr/sbin/screencapture", &["-x", &shoot("before")])).await;
    tried("before", run(kit, &[&shoot("before-kit"), "0"])).await;
    for (name, shared) in
        [("excluded", ""), ("sharing-off-only", "no-exclusion"), ("shared", "shared")]
    {
        let spec = ChildSpec::new("eileen-hud", env!("CARGO_BIN_EXE_eileen-hud"));
        let mut hud = Hud::from(&spec.envs([("EILEEN_HUD_TRIAL", shared)]));
        hud.say(busy()).await;
        let windows: [Window; 2] = hud.windows().await;
        println!("TRIAL {name} {windows:?}");
        tried(name, run("/usr/sbin/screencapture", &["-x", &shoot(name)])).await;
        let pid = hud.child.id().unwrap().to_string();
        tried(name, run(kit, &[&shoot(&format!("{name}-kit")), &pid])).await;
        hud.end().await;
    }
    std::fs::remove_file(kit).unwrap();
    panic!("the trial's notes");
}

#[tokio::test]
async fn an_app_that_takes_the_screen() {
    an_app_takes_the_screen(&["10", "5"]).await;
}

#[tokio::test]
async fn an_app_in_full_screen_mode() {
    an_app_takes_the_screen(&["full"]).await;
}

async fn an_app_takes_the_screen(ways: &[&str]) {
    let mut hud = Hud::start();
    hud.say(busy()).await;
    let [_, _] = hud.windows().await;
    let cover = "
        ObjC.import('Cocoa');
        function run([options, seconds]) {
            const app = $.NSApplication.sharedApplication;
            app.setActivationPolicy(0);
            app.finishLaunching;
            app.activateIgnoringOtherApps(true);
            const wait = seconds => $.NSRunLoop.currentRunLoop.runUntilDate($.NSDate.dateWithTimeIntervalSinceNow(seconds));
            wait(0.5);
            if (options == 'full') {
                const all = { origin: { x: 100, y: 100 }, size: { width: 600, height: 400 } };
                const window = $.NSWindow.alloc.initWithContentRectStyleMaskBackingDefer(all, 15, 2, false);
                window.setCollectionBehavior(1 << 7);
                window.makeKeyAndOrderFront($());
                wait(1);
                window.toggleFullScreen($());
            } else {
                app.setPresentationOptions(+options);
            }
            wait(+seconds);
            return JSON.stringify({ active: app.isActive, options: app.currentSystemPresentationOptions });
        }";
    for options in ways {
        let mut child = spawn(&jxa(cover, &[options, "7"])).unwrap();
        let hidden = timeout(Duration::from_secs(9), async {
            let [] = hud.windows::<0>().await;
        })
        .await;
        println!("TRIAL options {options}: hidden {hidden:?}");
        let mut out = String::new();
        child.take_stdout().unwrap().read_to_string(&mut out).await.unwrap();
        println!("TRIAL options {options}: {out} {:?}", child.wait().await);
        let back = timeout(Duration::from_secs(8), hud.windows::<2>()).await;
        println!("TRIAL options {options}: back {}", back.is_ok());
    }
    panic!("the trial's notes");
}

#[tokio::test]
async fn another_display_mode() {
    let mut hud = Hud::start();
    hud.say(listening(Corner::BottomRight)).await;
    let [strip] = hud.windows().await;
    println!("TRIAL mode before {:?}", strip.bounds);
    let change = "
        ObjC.import('Cocoa');
        function run() {
            const display = $.CGMainDisplayID();
            const modes = ObjC.castRefToObject($.CGDisplayCopyAllDisplayModes(display, $()));
            const list = [];
            for (let i = 0; i < modes.count; i++) {
                const mode = ObjC.castObjectToRef(modes.objectAtIndex(i));
                list.push([$.CGDisplayModeGetWidth(mode), $.CGDisplayModeGetHeight(mode), $.CGDisplayModeGetPixelWidth(mode)]);
            }
            const other = list.findIndex(([w]) => w == 1280 || w == 1600);
            const set = other < 0 ? 'none' : $.CGDisplaySetDisplayMode(display, ObjC.castObjectToRef(modes.objectAtIndex(other)), $());
            $.NSRunLoop.currentRunLoop.runUntilDate($.NSDate.dateWithTimeIntervalSinceNow(4));
            return JSON.stringify({ list, other, set });
        }";
    let mut child = spawn(&jxa(change, &[])).unwrap();
    for _ in 0..6 {
        let [strip] = hud.windows().await;
        println!("TRIAL mode during {:?} {:?}", strip.bounds, work_area().await);
    }
    let mut out = String::new();
    child.take_stdout().unwrap().read_to_string(&mut out).await.unwrap();
    println!("TRIAL mode {out} {:?}", child.wait().await);
    for _ in 0..3 {
        let [strip] = hud.windows().await;
        println!("TRIAL mode after {:?} {:?}", strip.bounds, work_area().await);
    }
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
    let folder = folder();
    let file = |end: &str| -> &'static str { format!("{folder}/{name}{end}").leak() };
    let (source, program) = (file(".c"), file(""));
    std::fs::write(source, MOUSE).unwrap();
    let line = ["-w", "-fblocks", "-o", program, source, "-framework", "ApplicationServices"];
    let line = [&line[..], &["-framework", "IOKit"]].concat();
    tried("compile", run("/usr/bin/clang", &line)).await;
    if let Some(rights) = rights {
        std::fs::write(file(".plist"), rights).unwrap();
        let line = ["-s", "-", "-f", "--entitlements", file(".plist"), program];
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
    let _gone = std::fs::remove_file(program);
    panic!("the trial's notes");
}
