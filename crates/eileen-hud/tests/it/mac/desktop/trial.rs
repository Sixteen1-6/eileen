//! TRIAL, never merged: what GitHub's Macs say about the things no documentation settles.

use eileen_contracts::hud::HudJob;
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::JobStatus;
use tokio::time::sleep;

use super::*;

/// Clicks at this place with the main button. The numbers are in the script, since `osascript` takes
/// one with a minus for an option of its own.
async fn click_at(x: f64, y: f64) {
    let source = format!(
        "ObjC.import('Cocoa');
        for (const kind of [$.kCGEventLeftMouseDown, $.kCGEventLeftMouseUp]) {{
            const event = $.CGEventCreateMouseEvent($(), kind, {{ x: {x}, y: {y} }}, 0);
            $.CGEventPost($.kCGHIDEventTap, event);
        }}
        'posted'"
    );
    tried(&format!("click at {x},{y}"), jxa(&source, &[])).await;
}

/// The window that the system would give a press at this place to, and every window there, the front
/// one first.
async fn under(x: f64, y: f64) {
    let source = format!(
        "ObjC.import('Cocoa');
        $.NSApplication.sharedApplication;
        const [x, y] = [{x}, {y}];
        const high = $.NSScreen.screens.objectAtIndex(0).frame.size.height;
        const place = {{ x, y: high - y }};
        const takes = $.NSWindow.windowNumberAtPointBelowWindowWithWindowNumber(place, 0);
        const list = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0);
        const here = ObjC.deepUnwrap(ObjC.castRefToObject(list)).filter(window => {{
            const is = window.kCGWindowBounds;
            return is.X <= x && x < is.X + is.Width && is.Y <= y && y < is.Y + is.Height;
        }});
        const says = window => {{
            const is = window.kCGWindowBounds;
            return `${{window.kCGWindowNumber}} of ${{window.kCGWindowOwnerName}} ` +
                `'${{window.kCGWindowName || ''}}' at level ${{window.kCGWindowLayer}}, alpha ` +
                `${{window.kCGWindowAlpha.toFixed(2)}}, ${{is.X}},${{is.Y}},${{is.Width}},${{is.Height}}`;
        }};
        `window ${{takes}} takes it; there are: ${{here.map(says).join('; ')}}`"
    );
    tried(&format!("under {x},{y}"), jxa(&source, &[])).await;
}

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

/// A program of the trial's own, compiled here from this source, and where it is.
async fn compiled(name: &str, source: &str, line: &[&str]) -> &'static str {
    let program: &'static str = format!("{}/{name}", programs()).leak();
    let file: &'static str = format!("{program}.m").leak();
    std::fs::write(file, source).unwrap();
    let line = [&["-w", "-fobjc-arc", "-o", program, file][..], line].concat();
    tried("compile", run("/usr/bin/clang", &line)).await;
    program
}

/// Where the trial's programs and pictures go.
fn programs() -> String {
    let folder = std::env::temp_dir().join("eileen-hud-trial").join(std::process::id().to_string());
    std::fs::create_dir_all(&folder).unwrap();
    folder.to_str().unwrap().to_owned()
}

/// The program with this in its environment, which only the trial looks at.
fn changed(how: &'static str) -> ChildSpec {
    let spec = ChildSpec::new("eileen-hud", env!("CARGO_BIN_EXE_eileen-hud"));
    ChildSpec { raw_stderr: true, ..spec.envs([("EILEEN_HUD_TRIAL", how)]) }
}

/// Builds an app of this name from the source, and answers its folder and where the app is.
async fn bundled(name: &str, source: &str, frameworks: &[&str]) -> (String, String) {
    let folder = programs();
    let app = format!("{folder}/{name}.app");
    std::fs::create_dir_all(format!("{app}/Contents/MacOS")).unwrap();
    let list = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict>\
        <key>CFBundleExecutable</key><string>{name}</string>\
        <key>CFBundleIdentifier</key><string>eileen.trial.{name}</string>\
        <key>CFBundleName</key><string>{name}</string>\
        <key>CFBundlePackageType</key><string>APPL</string></dict></plist>"
    );
    std::fs::write(format!("{app}/Contents/Info.plist"), list).unwrap();
    let frameworks: Vec<_> = frameworks.iter().flat_map(|name| ["-framework", *name]).collect();
    compiled(&format!("{name}.app/Contents/MacOS/{name}"), source, &frameworks).await;
    (folder, app)
}

/// Prints what the program says on standard error as it says it.
#[expect(clippy::disallowed_methods, reason = "a trial")]
fn echoes(what: &'static str, hud: &mut Hud) {
    let mut lines = BufReader::new(hud.child.take_stderr().unwrap()).lines();
    tokio::spawn(async move {
        while let Ok(Some(line)) = lines.next_line().await {
            println!("TRIAL {what} says {line}");
        }
    });
}

/// Prints what the system says as it changes, for this many seconds.
#[expect(clippy::disallowed_methods, reason = "a trial")]
async fn watch(seconds: &'static str) -> tokio::task::JoinHandle<()> {
    let frameworks = ["-framework", "AppKit", "-framework", "IOKit"];
    let watch = compiled("watch", include_str!("trial_watch.m"), &frameworks).await;
    let mut child = spawn(&run(watch, &[seconds])).unwrap();
    let mut lines = BufReader::new(child.take_stdout().unwrap()).lines();
    let watches = tokio::spawn(async move {
        while let Ok(Some(line)) = lines.next_line().await {
            println!("TRIAL {line}");
        }
        println!("TRIAL watch: {:?}", child.wait().await);
    });
    sleep(Duration::from_millis(500)).await;
    watches
}

#[tokio::test]
async fn what_the_system_says() {
    tried("version", run("/usr/bin/sw_vers", &[])).await;
    tried("awake", run("/usr/bin/pmset", &["-g", "assertions"])).await;
    println!("TRIAL work area {:?}, front {}", work_area().await, front().await);
    panic!("the trial's notes");
}

/// Whether a click on the overlay reaches the app behind it: over the HUD as it is, over one that
/// says again that the overlay ignores the mouse, and with no HUD at all. Behind it is the tests' own
/// app, and then one that is not a script.
#[tokio::test]
async fn where_a_click_lands() {
    let script = OtherApp::open("Behind").await;
    let events = script.folder.join("events");
    for how in ["", "again", "none"] {
        presses("the script", how, &events).await;
    }
    println!("TRIAL {}", std::fs::read_to_string(script.folder.join("raw")).unwrap());
    script.quit().await;
    let (folder, app) = bundled("Clicked", include_str!("trial_clicked.m"), &["AppKit"]).await;
    std::fs::write(format!("{folder}/open"), "").unwrap();
    let open = run("/usr/bin/open", &["-n", "-W", &app, "--args", &folder]);
    let mut opened = spawn(&open.class(ChildClass::Tool)).unwrap();
    sleep(Duration::from_secs(2)).await;
    for how in ["", "none"] {
        presses("the app", how, &PathBuf::from(format!("{folder}/events"))).await;
    }
    std::fs::remove_file(format!("{folder}/open")).unwrap();
    println!("TRIAL the app: {:?}", timeout(HANG, opened.wait()).await);
    panic!("the trial's notes");
}

/// Clicks on the overlay's middle and beside the HUD, and prints what the app behind it gets.
async fn presses(what: &str, how: &'static str, events: &std::path::Path) {
    let got = || std::fs::read_to_string(events).unwrap_or_default();
    let (mut hud, mut middle) = (None, (176.0, 125.0));
    if how != "none" {
        let mut shows = Hud::from(&changed(how));
        echoes("the HUD", &mut shows);
        let speaking = Some("Hello".to_owned());
        shows.say(HudState { speaking, ..listening(Corner::TopLeft) }).await;
        let [strip, overlay] = shows.windows().await;
        println!("TRIAL {what}, {how}: strip {:?}, overlay {:?}", strip.bounds, overlay.bounds);
        let Bounds { x, y, width, height } = overlay.bounds;
        middle = (x + width / 2.0, y + height / 2.0);
        hud = Some(shows);
    }
    println!("TRIAL {what}, {how}: {} in front, so far {}", front().await, got());
    for (x, y) in [middle, (512.0, 400.0), middle] {
        under(x, y).await;
        let before = got().len();
        click_at(x, y).await;
        sleep(Duration::from_millis(500)).await;
        println!("TRIAL {what}, {how}: at {x},{y} it got '{}'", got().get(before..).unwrap_or(""));
    }
    if let Some(hud) = hud {
        hud.end().await;
    }
}

/// What the HUD does for a film on the first display while a second one shows a desktop, before and
/// after a click on that.
#[tokio::test]
async fn a_film_beside_another_display() {
    let screen =
        compiled("screen", include_str!("trial_screen.m"), &["-framework", "AppKit"]).await;
    let watches = watch("42").await;
    let mut child = spawn(&run(screen, &["beside", "36"])).unwrap();
    sleep(Duration::from_secs(3)).await;
    let mut hud = Hud::from(&changed(""));
    echoes("the HUD", &mut hud);
    hud.say(busy()).await;
    let app = opened("Signs").await;
    let raw = || std::fs::read_to_string(app.folder.join("raw")).unwrap_or_default();
    for (what, on) in [("full", true), ("film", true)] {
        println!("TRIAL now {what} {on}; {}", raw());
        app.set(what, on);
        sleep(Duration::from_secs(4)).await;
        println!("TRIAL after {what} {on}: {} show; {}", shown(&hud).await, raw());
    }
    click_at(-700.0, 500.0).await;
    sleep(Duration::from_secs(4)).await;
    println!("TRIAL after the click: {} show; {}; {}", shown(&hud).await, front().await, raw());
    println!("TRIAL now the film ends");
    app.set("film", false);
    sleep(Duration::from_secs(4)).await;
    println!("TRIAL after it: {} show; {}; {}", shown(&hud).await, front().await, raw());
    app.set("full", false);
    sleep(Duration::from_secs(3)).await;
    println!("TRIAL at the end: {} show; {}; {}", shown(&hud).await, front().await, raw());
    app.set("open", false);
    hud.end().await;
    let mut out = String::new();
    child.take_stdout().unwrap().read_to_string(&mut out).await.unwrap();
    println!("TRIAL {out} {:?}", child.wait().await);
    watches.await.unwrap();
    panic!("the trial's notes");
}

/// The tests' own app, however it shows after 4 seconds.
async fn opened(name: &'static str) -> OtherApp {
    let folder = std::env::temp_dir().join(format!("eileen-hud-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("open"), "").unwrap();
    let path = folder.to_str().unwrap();
    let source = format!("const FOLDER = '{path}/';{}", OtherApp::SOURCE);
    let app = format!("{path}/{name}.app");
    let line = ["-l", "JavaScript", "-o", &app, "-e", &source];
    ended(ChildSpec::new("osacompile", "/usr/bin/osacompile").args(line)).await;
    let open = ChildSpec::new("open", "/usr/bin/open").args(["-n", "-W", &app]);
    let app = OtherApp { folder, opened: spawn(&open.class(ChildClass::Tool)).unwrap() };
    sleep(Duration::from_secs(4)).await;
    app
}

/// How many windows the HUD shows now.
async fn shown(hud: &Hud) -> String {
    let list = "
        ObjC.import('Cocoa');
        function run([pid]) {
            const list = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0);
            const all = ObjC.deepUnwrap(ObjC.castRefToObject(list));
            return `${all.filter(window => window.kCGWindowOwnerPID == pid).length} windows`;
        }";
    script(list, &[&hud.child.id().unwrap().to_string()]).await
}

/// Makes a film of a minute.
async fn film() -> String {
    let frameworks = ["AVFoundation", "CoreMedia", "CoreVideo", "Foundation"];
    let frameworks = frameworks.map(|name| ["-framework", name]).concat();
    let makes = compiled("makes-a-film", include_str!("trial_film.m"), &frameworks).await;
    let film = format!("{}/Film.mp4", programs());
    let _none = std::fs::remove_file(&film);
    tried("a film", run(makes, &[&film])).await;
    film
}

/// Who keeps the display awake while the system's own player shows a film, and what the HUD does.
#[tokio::test]
async fn a_film_in_the_systems_player() {
    let frameworks = ["AppKit", "AVFoundation", "AVKit"];
    let (folder, app) = bundled("Player", include_str!("trial_player.m"), &frameworks).await;
    let film = film().await;
    let watches = watch("40").await;
    let mut hud = Hud::from(&changed(""));
    echoes("the HUD", &mut hud);
    hud.say(busy()).await;
    let set = |what: &str, on: bool| {
        let flag = format!("{folder}/{what}");
        if on { std::fs::write(flag, "") } else { std::fs::remove_file(flag) }.unwrap();
    };
    set("open", true);
    let open = run("/usr/bin/open", &["-n", "-W", &app, "--args", &folder, &film]);
    let mut opened = spawn(&open.class(ChildClass::Tool)).unwrap();
    sleep(Duration::from_secs(3)).await;
    for (what, on) in [
        ("play", true),
        ("full", true),
        ("play", false),
        ("play", true),
        ("full", false),
        ("open", false),
    ] {
        println!("TRIAL now {what} {on}");
        set(what, on);
        sleep(Duration::from_secs(4)).await;
        let state = std::fs::read_to_string(format!("{folder}/state")).unwrap_or_default();
        println!("TRIAL after {what} {on}: {} show; {state}; {}", shown(&hud).await, front().await);
    }
    println!("TRIAL the player: {:?}", timeout(HANG, opened.wait()).await);
    hud.end().await;
    watches.await.unwrap();
    panic!("the trial's notes");
}

/// The same for a film on a page in Chrome, started as browser tests start it.
#[tokio::test]
async fn a_film_in_chrome() {
    let user: &str = format!("--user-data-dir={}/chrome", programs()).leak();
    let line = [user, "--no-first-run", "--no-default-browser-check", "--use-mock-keychain"];
    let program = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
    a_film_on_a_page(run(program, &line), user).await;
}

/// The same in Safari.
#[tokio::test]
async fn a_film_in_safari() {
    a_film_on_a_page(run("/usr/bin/open", &["-n", "-a", "Safari"]), "Safari.app/").await;
}

/// The user opens a page with a film, clicks on it, which plays it in full-screen mode, and leaves
/// that mode with Escape.
async fn a_film_on_a_page(browser: ChildSpec, ends: &str) {
    let film = film().await;
    let film = ended(ChildSpec::new("base64", "/usr/bin/base64").args(["-i", &film])).await;
    let page = format!("{}/film.html", programs());
    let source = format!(
        "<!doctype html><title>Film</title><body style=\"margin:0;background:black\" \
        onclick=\"const film = document.querySelector('video'); film.play(); \
        (film.requestFullscreen || film.webkitRequestFullscreen).call(film)\">\
        <video src=\"data:video/mp4;base64,{}\" style=\"width:100vw;height:100vh\"></video>",
        film.replace('\n', "")
    );
    println!("TRIAL a page of {} KB", source.len() / 1024);
    std::fs::write(&page, source).unwrap();
    let mut hud = Hud::from(&changed(""));
    echoes("the HUD", &mut hud);
    hud.say(busy()).await;
    let watches = watch("30").await;
    let mut browser = spawn(&browser.args([page.as_str()]).class(ChildClass::Tool)).unwrap();
    sleep(Duration::from_secs(9)).await;
    let area = work_area().await;
    let (x, y) = (area.x + area.width / 2.0, area.y + area.height / 2.0);
    println!("TRIAL the page: {} show; {}", shown(&hud).await, front().await);
    under(x, y).await;
    click_at(x, y).await;
    for second in 1..=4 {
        sleep(Duration::from_secs(2)).await;
        println!("TRIAL film {}: {} show; {}", second * 2, shown(&hud).await, front().await);
    }
    tried("awake", run("/usr/bin/pmset", &["-g", "assertions"])).await;
    under(x, y).await;
    let escape = "ObjC.import('Cocoa');
        for (const down of [true, false]) {
            $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateKeyboardEvent($(), 53, down));
        }";
    tried("Escape", jxa(escape, &[])).await;
    sleep(Duration::from_secs(4)).await;
    println!("TRIAL after Escape: {} show; {}", shown(&hud).await, front().await);
    tried("it ends", run("/usr/bin/pkill", &["-f", ends])).await;
    sleep(Duration::from_secs(2)).await;
    println!("TRIAL without it: {} show; {}", shown(&hud).await, front().await);
    let _ended = timeout(HANG, browser.wait()).await;
    hud.end().await;
    watches.await.unwrap();
    panic!("the trial's notes");
}
