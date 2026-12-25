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

/// Where the trial's programs and films go.
fn programs() -> String {
    let folder = std::env::temp_dir().join("eileen-hud-trial").join(std::process::id().to_string());
    std::fs::create_dir_all(&folder).unwrap();
    folder.to_str().unwrap().to_owned()
}

/// A picture of the first display for the job's log.
async fn look(name: &str) {
    let folder = std::env::var("RUNNER_TEMP").unwrap_or_else(|_| programs()) + "/look";
    std::fs::create_dir_all(&folder).unwrap();
    let picture = format!("{folder}/{name}.png");
    tried("a look", run("/usr/sbin/screencapture", &["-x", "-D", "1", &picture])).await;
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

/// What the frameworks leave on each thread for as long as the program runs, because no pool is there
/// to take it, while texts and windows come and go.
#[tokio::test]
async fn what_stays_without_a_pool() {
    let spec = ChildSpec::new("eileen-hud", env!("CARGO_BIN_EXE_eileen-hud"));
    let mut hud = Hud::from(spec.envs([("OBJC_DEBUG_MISSING_POOLS", "YES")]));
    let mut log = String::new();
    let story = async {
        for corner in [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft] {
            for words in ["One", "Two of them, and more", "Three \u{1f600} \u{5d0}\u{5d1}"] {
                let speaking = Some(format!("{corner:?}: {words}"));
                let mut state = HudState { speaking, ..busy() };
                state.layout.corner = corner;
                let line = HudStateLine { v: PROTOCOL_VERSION, state };
                let line = serde_json::to_string(&line).unwrap() + "\n";
                hud.states.write_all(line.as_bytes()).await.unwrap();
                sleep(Duration::from_millis(400)).await;
            }
        }
        drop(hud.states);
    };
    // The log is read all the while, because the system's own threads can write more than a pipe
    // holds.
    let ((), read) = tokio::join!(story, hud.log.read_to_string(&mut log));
    read.unwrap();
    let mut threads = std::collections::BTreeMap::<&str, Vec<&str>>::new();
    for line in log.lines() {
        if let Some((_, rest)) = line.split_once("MISSING POOLS: (") {
            let thread = rest.split(')').next().unwrap();
            let class = rest.split("of class ").nth(1).unwrap_or_default();
            threads.entry(thread).or_default().push(class.split(' ').next().unwrap());
        }
    }
    for (thread, classes) in threads {
        println!("TRIAL pools: {thread} {} {:?}", classes.len(), &classes[..classes.len().min(12)]);
    }
    println!("TRIAL pools: {} lines, {:?}", log.lines().count(), hud.child.wait().await);
    panic!("the trial's notes");
}

/// Whether another program with the user's yes to controlling the computer can move the HUD's windows,
/// as it can move most apps', and what it finds in them. An app's own window shows that the way works.
#[tokio::test]
async fn another_program_moves_the_windows() {
    let frameworks = ["-framework", "AppKit", "-framework", "ApplicationServices"];
    let moves = compiled("moves", include_str!("trial_moves.m"), &frameworks).await;
    let app = OtherApp::open("Movable").await;
    let mut hud = Hud::start();
    hud.say(speaking(Corner::TopLeft)).await;
    let [_, _] = in_corner(&hud, Corner::TopLeft).await;
    for name in ["Movable", "eileen-hud"] {
        tried("moves", run(moves, &[name])).await;
    }
    let windows: [Window; 2] = hud.windows().await;
    println!("TRIAL after it all: {windows:?}");
    app.quit().await;
    hud.end().await;
    panic!("the trial's notes");
}

/// Where the windows are while the HUD's process is stopped and the display gets another size, and
/// where they are once it goes on: when the display has its old size back by then, and when not.
#[tokio::test]
async fn the_display_changes_while_the_hud_is_stopped() {
    let screen =
        compiled("screen", include_str!("trial_screen.m"), &["-framework", "AppKit"]).await;
    let mut hud = Hud::start();
    hud.say(speaking(Corner::BottomRight)).await;
    let [_, _] = in_corner(&hud, Corner::BottomRight).await;
    let pid: &'static str = hud.child.id().unwrap().to_string().leak();
    let is = async |when: &str| {
        let windows: [Window; 2] = hud.windows().await;
        let bounds = windows.map(|window| window.bounds);
        println!("TRIAL {when}: {bounds:?}, free {:?}", work_area().await);
    };
    is("at first").await;
    for goes_on_meanwhile in [false, true] {
        tried("stop", run("/bin/kill", &["-STOP", pid])).await;
        let mut other = spawn(&run(screen, &["mode", "6"])).unwrap();
        sleep(Duration::from_secs(3)).await;
        is("stopped, another size").await;
        if goes_on_meanwhile {
            tried("go on", run("/bin/kill", &["-CONT", pid])).await;
            sleep(Duration::from_secs(1)).await;
            is("goes on, another size").await;
        }
        let mut out = String::new();
        other.take_stdout().unwrap().read_to_string(&mut out).await.unwrap();
        println!("TRIAL {out} {:?}", other.wait().await);
        sleep(Duration::from_secs(1)).await;
        is("the old size").await;
        if !goes_on_meanwhile {
            tried("go on", run("/bin/kill", &["-CONT", pid])).await;
            sleep(Duration::from_secs(1)).await;
            is("goes on, the old size").await;
        }
    }
    hud.end().await;
    panic!("the trial's notes");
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
    let mut hud = Hud::start();
    hud.say(busy()).await;
    let app = OtherApp::open("Signs").await;
    let says = || std::fs::read_to_string(app.folder.path("state")).unwrap_or_default();
    for (what, on) in [("full", true), ("film", true)] {
        app.set(what, on);
        sleep(Duration::from_secs(4)).await;
        println!("TRIAL after {what} {on}: {} show; {}", shown(&hud).await, says());
    }
    click_at(-700.0, 500.0).await;
    sleep(Duration::from_secs(4)).await;
    println!("TRIAL after the click: {} show; {}; {}", shown(&hud).await, front().await, says());
    app.set("film", false);
    sleep(Duration::from_secs(4)).await;
    println!("TRIAL after the film: {} show; {}; {}", shown(&hud).await, front().await, says());
    app.set("full", false);
    sleep(Duration::from_secs(3)).await;
    println!("TRIAL at the end: {} show; {}; {}", shown(&hud).await, front().await, says());
    app.set("open", false);
    hud.end().await;
    let mut out = String::new();
    child.take_stdout().unwrap().read_to_string(&mut out).await.unwrap();
    println!("TRIAL {out} {:?}", child.wait().await);
    watches.await.unwrap();
    panic!("the trial's notes");
}

/// How many windows the user can see of the HUD now.
async fn shown(hud: &Hud) -> String {
    let list = "
        ObjC.import('Cocoa');
        function run([pid]) {
            const list = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0);
            const all = ObjC.deepUnwrap(ObjC.castRefToObject(list));
            const ours = all.filter(window => window.kCGWindowOwnerPID == pid);
            return `${ours.filter(window => window.kCGWindowAlpha > 0.1).length} windows`;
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
    let watches = watch("32").await;
    let mut hud = Hud::start();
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
    a_film_on_a_page("chrome", run(program, &line), user.trim_start_matches('-')).await;
}

/// The same in Safari.
#[tokio::test]
async fn a_film_in_safari() {
    a_film_on_a_page("safari", run("/usr/bin/open", &["-n", "-a", "Safari"]), "Safari.app/").await;
}

/// The user opens a page with a film, clicks on it, which plays it in full-screen mode, and leaves
/// that mode with Escape.
async fn a_film_on_a_page(name: &str, browser: ChildSpec, ends: &str) {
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
    let mut hud = Hud::start();
    hud.say(busy()).await;
    let watches = watch("30").await;
    let mut browser = spawn(&browser.args([page.as_str()]).class(ChildClass::Tool)).unwrap();
    sleep(Duration::from_secs(9)).await;
    let area = work_area().await;
    let (x, y) = (area.x + area.width / 2.0, area.y + area.height / 2.0);
    println!("TRIAL the page: {} show; {}", shown(&hud).await, front().await);
    look(&format!("{name}-1-page")).await;
    click_at(x, y).await;
    for second in 1..=4 {
        sleep(Duration::from_secs(2)).await;
        println!("TRIAL film {}: {} show; {}", second * 2, shown(&hud).await, front().await);
    }
    look(&format!("{name}-2-film")).await;
    tried("awake", run("/usr/bin/pmset", &["-g", "assertions"])).await;
    let escape = "ObjC.import('Cocoa');
        for (const down of [true, false]) {
            $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateKeyboardEvent($(), 53, down));
        }";
    tried("Escape", jxa(escape, &[])).await;
    sleep(Duration::from_secs(4)).await;
    println!("TRIAL after Escape: {} show; {}", shown(&hud).await, front().await);
    look(&format!("{name}-3-after")).await;
    tried("it ends", run("/usr/bin/pkill", &["-f", ends])).await;
    sleep(Duration::from_secs(2)).await;
    println!("TRIAL without it: {} show; {}", shown(&hud).await, front().await);
    let _ended = timeout(HANG, browser.wait()).await;
    hud.end().await;
    watches.await.unwrap();
    panic!("the trial's notes");
}
