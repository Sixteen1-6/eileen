//! TRIAL, never merged: what GitHub's Macs say about the things no documentation settles.

use eileen_contracts::hud::HudJob;
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::JobStatus;
use tokio::time::sleep;

use super::*;

const CLICK: &str = "
    ObjC.import('Cocoa');
    function run([x, y, source, tap, forge]) {
        const from = source == 'none' ? $() : $.CGEventSourceCreate(+source);
        for (const kind of [$.kCGEventLeftMouseDown, $.kCGEventLeftMouseUp]) {
            const event = $.CGEventCreateMouseEvent(from, kind, { x: +x, y: +y }, 0);
            if (forge == 'forge') {
                $.CGEventSetIntegerValueField(event, 41, 0);
                $.CGEventSetIntegerValueField(event, 45, 1);
            }
            $.CGEventPost(+tap, event);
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

/// Prints the picture as text, a small one, since the log is what comes back from GitHub.
async fn prints(name: &str) {
    let (from, small) =
        (format!("{}/{name}.png", programs()), format!("{}/{name}.jpg", programs()));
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
    let spec = ChildSpec::new("eileen-hud", env!("CARGO_BIN_EXE_eileen-hud"));
    ChildSpec { raw_stderr: true, ..spec.envs([("EILEEN_HUD_TRIAL", how)]) }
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

#[tokio::test]
async fn clicks_and_their_fields() {
    let mut hud = Hud::from(&changed(""));
    let mut stderr = BufReader::new(hud.child.take_stderr().unwrap()).lines();
    hud.say(listening(Corner::TopLeft)).await;
    let [strip] = hud.windows().await;
    let (x, y) = ((strip.bounds.x + 24.0).to_string(), (strip.bounds.y + 24.0).to_string());
    for (source, tap, forge) in [("none", "0", "no"), ("1", "0", "forge"), ("-1", "1", "forge")] {
        let what = format!("click source {source} tap {tap} {forge}");
        tried(&what, jxa(CLICK, &[&x, &y, source, tap, forge])).await;
        let sent = timeout(Duration::from_secs(2), hud.clicks.next_line()).await;
        println!("TRIAL {what} sent {sent:?}");
        while let Ok(Ok(Some(line))) = timeout(Duration::from_millis(300), stderr.next_line()).await
        {
            println!("TRIAL {what} fields {line}");
        }
    }
    panic!("the trial's notes");
}

/// Compiles what takes a picture through `ScreenCaptureKit`.
async fn camera() -> &'static str {
    let frameworks = ["AppKit", "ScreenCaptureKit", "CoreImage", "CoreMedia", "CoreVideo"];
    let frameworks = frameworks.map(|name| ["-framework", name]).concat();
    compiled("shot", include_str!("trial_shot.m"), &frameworks).await
}

/// Takes a picture of a part of the first display through `ScreenCaptureKit`, and prints it.
async fn shoots(camera: &'static str, how: &str, name: &str, hud: &Hud, part: [&str; 4]) {
    let file = format!("{}/{name}.png", programs());
    let pid = hud.child.id().unwrap().to_string();
    tried(name, run(camera, &[&[how, &*file, &*pid][..], &part].concat())).await;
    prints(name).await;
}

#[tokio::test]
async fn captures() {
    let camera = camera().await;
    let part = PART.join(",");
    for name in ["hidden", "shared"] {
        let mut hud = Hud::from(&changed(name));
        hud.say(busy()).await;
        let windows: [Window; 2] = hud.windows().await;
        println!("TRIAL {name} {windows:?}");
        let shell = format!("{name}-shell");
        let file = format!("{}/{shell}.png", programs());
        tried(&shell, run("/usr/sbin/screencapture", &["-x", "-R", &part, &file])).await;
        prints(&shell).await;
        shoots(camera, "shot", &format!("{name}-shot"), &hud, PART).await;
        shoots(camera, "stream", &format!("{name}-stream"), &hud, PART).await;
        if name == "shared" {
            shoots(camera, "shot", "whole-screen", &hud, ["0", "0", "1024", "768"]).await;
        }
        hud.end().await;
    }
    panic!("the trial's notes");
}

/// What tells an app in full-screen mode, a film in it, slides and a hidden menu bar apart.
#[tokio::test]
async fn signs_of_an_app_that_has_the_screen() {
    let watches = watch("30").await;
    let app = OtherApp::open("Signs").await;
    for (what, on) in [("full", true), ("film", true), ("film", false), ("full", false)] {
        println!("TRIAL now {what} {on}");
        app.set(what, on);
        sleep(Duration::from_secs(2)).await;
    }
    for (what, on) in [("slides", true), ("slides", false)] {
        println!("TRIAL now {what} {on}");
        app.set(what, on);
        sleep(Duration::from_secs(1)).await;
    }
    for (what, hides) in [
        ("autohide menu bar", true),
        ("autohide", true),
        ("autohide menu bar", false),
        ("autohide", false),
    ] {
        let set = format!(
            "tell application \"System Events\" to tell dock preferences to set {what} to {hides}"
        );
        tried(&set, run("/usr/bin/osascript", &["-e", &set])).await;
        sleep(Duration::from_secs(2)).await;
    }
    app.quit().await;
    watches.await.unwrap();
    panic!("the trial's notes");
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

/// Who keeps the display awake while a real player shows a film, and what the HUD does then.
#[tokio::test]
async fn a_film_in_a_player() {
    let frameworks = ["AVFoundation", "CoreMedia", "CoreVideo", "Foundation"];
    let frameworks = frameworks.map(|name| ["-framework", name]).concat();
    let makes = compiled("makes-a-film", include_str!("trial_film.m"), &frameworks).await;
    let film = format!("{}/Film.mov", programs());
    tried("a film", run(makes, &[&film])).await;
    let watches = watch("60").await;
    let mut hud = Hud::start();
    hud.say(busy()).await;
    tried("open", run("/usr/bin/open", &["-a", "QuickTime Player", &film])).await;
    sleep(Duration::from_secs(4)).await;
    let player = "tell application \"QuickTime Player\" to";
    let keys = "tell application \"System Events\" to keystroke";
    for line in [
        format!("{player} play front document"),
        format!("{player} present front document"),
        format!("{player} pause front document"),
        format!("{player} play front document"),
        format!("{keys} \"f\" using {{control down, command down}}"),
        format!("{keys} space"),
        format!("{keys} space"),
        format!("{player} quit"),
    ] {
        let tries = tried(&line, run("/usr/bin/osascript", &["-e", &line]));
        if timeout(Duration::from_secs(8), tries).await.is_err() {
            println!("TRIAL {line}: no answer");
        }
        sleep(Duration::from_secs(3)).await;
        println!("TRIAL after {line}: {} show, {} in front", shown(&hud).await, front().await);
    }
    hud.end().await;
    watches.await.unwrap();
    panic!("the trial's notes");
}

#[tokio::test]
async fn the_front_as_it_is() {
    who_is_in_front("").await;
}

#[tokio::test]
async fn the_front_when_prohibited() {
    who_is_in_front("prohibited").await;
}

#[tokio::test]
async fn the_front_when_it_deactivates() {
    who_is_in_front("deactivates").await;
}

#[tokio::test]
async fn the_front_when_it_hides() {
    who_is_in_front("hides").await;
}

/// Who comes to the front as apps open and quit under the HUD's windows, and whether the windows
/// still show and take clicks then.
async fn who_is_in_front(how: &'static str) {
    let watches = watch("25").await;
    let mut hud = Hud::from(&changed(how));
    let mut stderr = BufReader::new(hud.child.take_stderr().unwrap()).lines();
    sleep(Duration::from_secs(1)).await;
    println!("TRIAL now it shows");
    hud.say(busy()).await;
    println!("TRIAL {how} {:?}", timeout(HANG, hud.windows::<2>()).await);
    sleep(Duration::from_secs(1)).await;
    println!("TRIAL now First opens");
    let first = OtherApp::open("First").await;
    println!("TRIAL now Second opens");
    let second = OtherApp::open("Second").await;
    sleep(Duration::from_millis(500)).await;
    println!("TRIAL now Second quits");
    second.quit().await;
    sleep(Duration::from_secs(2)).await;
    println!("TRIAL now a click, with {} in front", front().await);
    let [strip, _]: [Window; 2] = hud.windows().await;
    println!("TRIAL clicked {}", click(strip.bounds.x + 24.0, strip.bounds.y + 24.0).await);
    let sent = timeout(Duration::from_secs(2), hud.clicks.next_line()).await;
    println!("TRIAL sent {sent:?}, with {} in front", front().await);
    println!("TRIAL now First quits");
    first.quit().await;
    sleep(Duration::from_secs(2)).await;
    println!("TRIAL {how} {:?}", timeout(HANG, hud.windows::<2>()).await);
    println!("TRIAL now it ends, with {} in front", front().await);
    hud.end().await;
    while let Ok(Ok(Some(line))) = timeout(Duration::from_millis(300), stderr.next_line()).await {
        println!("TRIAL it said {line}");
    }
    watches.await.unwrap();
    panic!("the trial's notes");
}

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
        let [strip, overlay]: [Window; 2] = hud.windows().await;
        let area = work_area().await;
        println!("TRIAL {how} {when} {:?} {:?} {area:?}", strip.bounds, overlay.bounds);
    };
    list("before").await;
    let mut child = spawn(&run(screen, &[how, "6"])).unwrap();
    for _ in 0..5 {
        sleep(Duration::from_secs(1)).await;
        list("during").await;
    }
    let area = work_area().await;
    let corner = [area.x + area.width - 380.0, area.y + area.height - 420.0, 380.0, 420.0];
    let corner = corner.map(|length| length.to_string());
    shoots(camera, "shot", how, &hud, corner.each_ref().map(String::as_str)).await;
    let mut out = String::new();
    child.take_stdout().unwrap().read_to_string(&mut out).await.unwrap();
    println!("TRIAL {how} {out} {:?}", child.wait().await);
    list("after").await;
    hud.end().await;
    panic!("the trial's notes");
}
