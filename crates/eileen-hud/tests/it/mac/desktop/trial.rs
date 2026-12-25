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
        let sent = timeout(Duration::from_secs(4), hud.clicks.next_line()).await;
        println!("TRIAL {what} sent {sent:?}");
        while let Ok(Ok(Some(line))) = timeout(Duration::from_millis(300), stderr.next_line()).await
        {
            println!("TRIAL {what} fields {line}");
        }
    }
    tried("idle cost", run("/bin/ps", &["-o", "pid,%cpu,cputime,rss,vsz,stat", "-p", &pid])).await;
    panic!("the trial's notes");
}

#[tokio::test]
async fn screenshots() {
    let folder = folder();
    let shoot = |name: &str| format!("{folder}/{name}.png");
    tried("before", run("/usr/sbin/screencapture", &["-x", &shoot("before")])).await;
    for (name, shared) in
        [("excluded", ""), ("sharing-off-only", "no-exclusion"), ("shared", "shared")]
    {
        let spec = ChildSpec::new("eileen-hud", env!("CARGO_BIN_EXE_eileen-hud"));
        let mut hud = Hud::from(&spec.envs([("EILEEN_HUD_TRIAL", shared)]));
        hud.say(busy()).await;
        let windows: [Window; 2] = hud.windows().await;
        println!("TRIAL {name} {windows:?}");
        tried(name, run("/usr/sbin/screencapture", &["-x", &shoot(name)])).await;
        tried(name, run("/usr/bin/cmp", &["-l", &shoot("before"), &shoot(name)])).await;
        hud.end().await;
    }
    panic!("the trial's notes");
}

#[tokio::test]
async fn an_app_that_takes_the_screen() {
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
            app.setPresentationOptions(+options);
            wait(+seconds);
            return JSON.stringify({ active: app.isActive, options: app.currentSystemPresentationOptions });
        }";
    for options in ["10", "5"] {
        let mut child = spawn(&jxa(cover, &[options, "6"])).unwrap();
        let hidden = timeout(Duration::from_secs(8), async {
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
