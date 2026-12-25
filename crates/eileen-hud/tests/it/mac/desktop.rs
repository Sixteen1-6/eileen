//! The program on a Mac's own screen, as other programs see it: where its windows are, when they
//! make way for an app, that a screenshot leaves them out, and what a click on one sends. Each test
//! shows the HUD for a moment on the display with the menu bar, so they run in the `desktop` group,
//! one at a time.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use eileen_contracts::hud::{
    Corner, HudInput, HudInputLine, HudLayout, HudState, HudStateLine, Indicators, MicState,
    MuteMark, PROTOCOL_VERSION,
};
use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::time::timeout;

mod trial;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// The HUD's program with the test as its core.
struct Hud {
    child: Child,
    states: ChildStdin,
    clicks: Lines<BufReader<ChildStdout>>,
}

/// A window as the system lists it, in points from the upper left corner of the first display.
#[derive(Debug, Deserialize)]
struct Window {
    #[serde(rename = "kCGWindowBounds")]
    bounds: Bounds,
    #[serde(rename = "kCGWindowLayer")]
    level: i64,
    #[serde(rename = "kCGWindowAlpha")]
    alpha: f64,
    #[serde(rename = "kCGWindowSharingState")]
    sharing: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Bounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Hud {
    fn start() -> Self {
        Self::from(&ChildSpec::new("eileen-hud", env!("CARGO_BIN_EXE_eileen-hud")))
    }

    fn from(spec: &ChildSpec) -> Self {
        let mut child = spawn(spec).unwrap();
        let states = child.take_stdin().unwrap();
        let clicks = BufReader::new(child.take_stdout().unwrap()).lines();
        Self { child, states, clicks }
    }

    async fn say(&mut self, state: HudState) {
        let line = HudStateLine { v: PROTOCOL_VERSION, state };
        let line = serde_json::to_string(&line).unwrap() + "\n";
        timeout(HANG, self.states.write_all(line.as_bytes())).await.expect("a hang").unwrap();
    }

    /// The next click it sends.
    async fn click(&mut self) -> HudInputLine {
        let line = timeout(HANG, self.clicks.next_line()).await.expect("a hang").unwrap();
        serde_json::from_str(&line.expect("the HUD ended")).unwrap()
    }

    /// Its windows once it shows this many, the front one first. The point that tells it of an app in
    /// full-screen mode is not one that the user sees.
    async fn windows<const N: usize>(&self) -> [Window; N] {
        let list = "
            ObjC.import('Cocoa');
            function run([pid]) {
                const list = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0);
                const all = ObjC.deepUnwrap(ObjC.castRefToObject(list));
                const ours = all.filter(window => window.kCGWindowOwnerPID == pid);
                return JSON.stringify(ours.filter(window => window.kCGWindowAlpha > 0.1));
            }";
        let pid = self.child.id().unwrap().to_string();
        let shown = async {
            loop {
                let windows = script(list, &[&pid]).await;
                let windows: Vec<Window> = serde_json::from_str(&windows).unwrap();
                if let Ok(windows) = windows.try_into() {
                    return windows;
                }
            }
        };
        timeout(HANG, shown).await.expect("other windows than these")
    }

    /// The most windows that show at a time while it starts, as a script that looks again and again
    /// sees it: from the moment on when the system lists the first one of its own, the point.
    async fn most_as_it_starts(&self) -> u32 {
        let looks = "
            ObjC.import('Cocoa');
            function run([pid]) {
                let [most, looks] = [0, 0];
                while (looks < 200) {
                    const list = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0);
                    const all = ObjC.deepUnwrap(ObjC.castRefToObject(list));
                    const ours = all.filter(window => window.kCGWindowOwnerPID == pid);
                    if (ours.length > 0) looks += 1;
                    const shown = ours.filter(window => window.kCGWindowAlpha > 0.1).length;
                    most = Math.max(most, shown);
                }
                return most;
            }";
        script(looks, &[&self.child.id().unwrap().to_string()]).await.parse().unwrap()
    }

    /// Closes its pipe, as a core that ends does.
    async fn end(mut self) {
        drop(self.states);
        let status = timeout(HANG, self.child.wait()).await.expect("a hang").unwrap();
        assert!(status.success(), "{status:?}");
    }
}

/// What one of macOS' own scripts in JavaScript answers.
async fn script(source: &str, args: &[&str]) -> String {
    let line = [&["-l", "JavaScript", "-e", source][..], args].concat();
    ended(ChildSpec::new("osascript", "/usr/bin/osascript").args(line)).await
}

/// What a program that ends well prints.
async fn ended(spec: ChildSpec) -> String {
    let spec = ChildSpec { raw_stderr: true, ..spec.class(ChildClass::Tool) };
    let mut child = spawn(&spec).unwrap();
    let (mut out, mut err) = (String::new(), String::new());
    let (mut stdout, mut stderr) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    timeout(HANG, stdout.read_to_string(&mut out)).await.expect("a hang").unwrap();
    timeout(HANG, stderr.read_to_string(&mut err)).await.expect("a hang").unwrap();
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    assert!(status.success(), "{}: {status:?}: {out}{err}", spec.name);
    out.trim_end().to_owned()
}

/// An app of the test's own, which does with the screen what the files in its folder say, and ends
/// when there is none called `open`. Its window is green and as large as the first display. It is
/// started as a click in the Dock starts one, because macOS lets no other come to the front by
/// itself.
struct OtherApp {
    folder: PathBuf,
    opened: Child,
}

/// The app ends once its folder is gone.
impl Drop for OtherApp {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.folder);
    }
}

impl OtherApp {
    const SOURCE: &str = "
        ObjC.import('Cocoa');
        const files = $.NSFileManager.defaultManager;
        const has = name => files.fileExistsAtPath(FOLDER + name);
        const says = (name, text) =>
            $(text).writeToFileAtomicallyEncodingError(FOLDER + name, true, 4, null);

        function run() {
            const app = $.NSApplication.sharedApplication;
            app.activateIgnoringOtherApps(true);
            const frame = $.NSScreen.screens.objectAtIndex(0).frame;
            const window = $.NSWindow.alloc
                .initWithContentRectStyleMaskBackingDefer(frame, 15, 2, false);
            window.setReleasedWhenClosed(false);
            window.setBackgroundColor($.NSColor.greenColor);
            window.setCollectionBehavior(1 << 7);
            window.makeKeyAndOrderFront(null);
            const isFull = () => (window.styleMask & 1 << 14) != 0;
            let [film, slides, presses, moves] = [null, false, '', false];
            let events = '';
            while (has('open')) {
                const soon = $.NSDate.dateWithTimeIntervalSinceNow(0.05);
                const event = app.nextEventMatchingMaskUntilDateInModeDequeue(
                    0xffffffff, soon, $.NSDefaultRunLoopMode, true);
                if (!event.isNil()) {
                    events += `${event.type} `;
                    says('events', events);
                    if (event.type == 1) {
                        presses += `${Math.round(event.locationInWindow.x)} `;
                        says('presses', presses);
                    }
                    app.sendEvent(event);
                }
                if (has('slides') != slides) {
                    slides = !slides;
                    app.setPresentationOptions(slides ? 10 : 0);
                }
                if (has('full') != isFull() && !moves) {
                    window.toggleFullScreen(null);
                    moves = true;
                }
                if (has('full') == isFull()) moves = false;
                if (has('film') != (film != null)) {
                    const process = $.NSProcessInfo.processInfo;
                    if (film) process.endActivity(film);
                    film = has('film')
                        ? process.beginActivityWithOptionsReason(2 ** 40 + 0xffffff, 'a film')
                        : null;
                }
                const shows = (window.occlusionState & 1 << 1) != 0;
                says('raw', `active ${app.active}, shows ${shows}, key ${window.keyWindow}`);
                says('state', `${app.active && shows} ${isFull()} ${film != null}`);
            }
        }";

    /// Opens it, and waits until its window shows in front.
    async fn open(name: &'static str) -> Self {
        let folder = std::env::temp_dir().join(format!("eileen-hud-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("open"), "").unwrap();
        let path = folder.to_str().unwrap();
        let source = format!("const FOLDER = '{path}/';{}", Self::SOURCE);
        let app = format!("{path}/{name}.app");
        let line = ["-l", "JavaScript", "-o", &app, "-e", &source];
        ended(ChildSpec::new("osacompile", "/usr/bin/osacompile").args(line)).await;
        let open = ChildSpec::new("open", "/usr/bin/open").args(["-n", "-W", &app]);
        let app = Self { folder, opened: spawn(&open.class(ChildClass::Tool)).unwrap() };
        app.until("true false false").await;
        app
    }

    /// Has it begin or end one of `full`, `film` and `slides`.
    fn set(&self, what: &str, on: bool) {
        let file = self.folder.join(what);
        if on { std::fs::write(file, "") } else { std::fs::remove_file(file) }.unwrap();
    }

    /// Waits until it says whether its window shows in front, is in full-screen mode, and plays a
    /// film.
    async fn until(&self, state: &str) {
        self.says("state", |now| now == state).await;
    }

    /// Waits until what it says of this is what the test waits for.
    async fn says(&self, what: &str, done: impl Fn(&str) -> bool) -> String {
        let now = || std::fs::read_to_string(self.folder.join(what)).unwrap_or_default();
        let said = async {
            loop {
                let now = now();
                if done(&now) {
                    return now;
                }
                tokio::task::yield_now().await;
            }
        };
        timeout(HANG, said).await.unwrap_or_else(|_| panic!("{what}: {}", now()))
    }

    /// The colours of this part of the first display in a screenshot, each as blue, green and red.
    async fn screenshot(&self, part: Bounds) -> BTreeSet<[u8; 3]> {
        let Bounds { x, y, width, height } = part;
        let path = |name| self.folder.join(name).to_str().unwrap().to_owned();
        let (picture, plain) = (path("part.png"), path("part.bmp"));
        let part = format!("{x},{y},{width},{height}");
        let line = ["-x", "-R", &part, &picture];
        ended(ChildSpec::new("screencapture", "/usr/sbin/screencapture").args(line)).await;
        let line = ["-s", "format", "bmp", &picture, "--out", &plain];
        ended(ChildSpec::new("sips", "/usr/bin/sips").args(line)).await;
        colours(&std::fs::read(plain).unwrap())
    }

    /// Closes it, and waits until it has ended.
    async fn quit(mut self) {
        self.set("open", false);
        let status = timeout(HANG, self.opened.wait()).await.expect("a hang").unwrap();
        assert!(status.success(), "{status:?}");
    }
}

/// The colours in a picture in the BMP format, which holds them as they are, row by row.
fn colours(bmp: &[u8]) -> BTreeSet<[u8; 3]> {
    let number = |at: usize, bytes: usize| {
        let bytes = bmp[at..at + bytes].iter().rev();
        bytes.fold(0, |sum, byte| (sum << 8) | usize::from(*byte))
    };
    let (start, width, depth) = (number(10, 4), number(18, 4), number(28, 2) / 8);
    let rows = bmp[start..].chunks_exact((width * depth).next_multiple_of(4));
    rows.flat_map(|row| row[..width * depth].chunks_exact(depth))
        .map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect()
}

/// The name of the app in front.
async fn front() -> String {
    let front = "
        ObjC.import('Cocoa');
        function run() {
            return $.NSWorkspace.sharedWorkspace.frontmostApplication.localizedName.js;
        }";
    script(front, &[]).await
}

/// What the menu bar and the Dock leave of the first display.
async fn work_area() -> Bounds {
    let area = "
        ObjC.import('Cocoa');
        function run() {
            const screen = $.NSScreen.screens.objectAtIndex(0);
            const [whole, free] = [screen.frame, screen.visibleFrame];
            const above = whole.size.height - free.origin.y - free.size.height;
            const [Width, Height] = [free.size.width, free.size.height];
            return JSON.stringify({ X: free.origin.x, Y: above, Width, Height });
        }";
    serde_json::from_str(&script(area, &[]).await).unwrap()
}

/// Eileen listening, with nothing else to show.
fn listening(corner: Corner) -> HudState {
    HudState {
        v: 1,
        layout: HudLayout {
            corner,
            scale_pct: 100,
            opacity_pct: 90,
            show_transcript: true,
            high_contrast: false,
        },
        mic: MicState::Listening,
        mute: MuteMark::default(),
        conversation: None,
        heard: None,
        speaking: None,
        jobs: Vec::new(),
        approvals: Vec::new(),
        intent: None,
        input_lock: None,
        lease: None,
        watch: None,
        panel: None,
        suggestions: Vec::new(),
        first_run: None,
        indicators: Indicators::default(),
    }
}

/// The strip is in the corner the state names and the overlay beside it, both above the windows of
/// every app, as strong as the state says, and shared with nobody.
#[tokio::test]
async fn the_windows_are_where_the_state_has_them() {
    let mut hud = Hud::start();
    let [] = hud.windows().await;
    for (corner, right, below) in
        [(Corner::TopLeft, false, false), (Corner::BottomRight, true, true)]
    {
        hud.say(listening(corner)).await;
        let there = async {
            loop {
                let [window] = hud.windows().await;
                assert_eq!((window.level, window.sharing), (26, 0));
                assert!((window.alpha - 0.9).abs() < 0.01, "{}", window.alpha);
                // The Dock takes another part of the display as apps come and go.
                let area = work_area().await;
                let x = area.x + if right { area.width - 336.0 } else { 16.0 };
                let y = area.y + if below { area.height - 64.0 } else { 16.0 };
                if window.bounds == (Bounds { x, y, width: 320.0, height: 48.0 }) {
                    return;
                }
            }
        };
        timeout(HANG, there).await.unwrap_or_else(|_| panic!("the strip is not at {corner:?}"));
    }

    hud.say(HudState { speaking: Some("Hello".to_owned()), ..listening(Corner::TopLeft) }).await;
    let [strip, overlay] = hud.windows().await;
    assert_eq!((strip.level, overlay.level), (26, 25), "the strip is above");
    assert_eq!((strip.bounds.x, overlay.sharing), (16.0, 0));
    assert!(overlay.bounds.y >= strip.bounds.y + strip.bounds.height, "{overlay:?}");
    hud.say(listening(Corner::TopLeft)).await;
    let [_] = hud.windows().await;
    hud.end().await;
}

/// The HUD goes while an app shows slides or plays a film in full-screen mode, and comes back. It
/// stays over an app that is only in full-screen mode, where many people work all day.
#[tokio::test]
async fn it_hides_while_an_app_has_the_screen_for_itself() {
    let mut hud = Hud::start();
    hud.say(listening(Corner::TopLeft)).await;
    let [_] = hud.windows().await;
    let app = OtherApp::open("Slides").await;
    app.set("slides", true);
    let [] = hud.windows().await;
    let mut late = Hud::start();
    late.say(listening(Corner::BottomRight)).await;
    assert_eq!(late.most_as_it_starts().await, 0, "one that starts meanwhile never shows up");
    app.set("slides", false);
    let [_] = hud.windows().await;
    let [_] = late.windows().await;
    late.end().await;

    app.set("full", true);
    app.until("true true false").await;
    let [_] = hud.windows().await;
    app.set("film", true);
    let [] = hud.windows().await;
    app.set("film", false);
    let [_] = hud.windows().await;
    app.set("full", false);
    app.until("true false false").await;
    app.quit().await;
    let [_] = hud.windows().await;
    hud.end().await;
}

/// Clicks once at this place with the main button, as a program does, and answers whether macOS
/// lets it.
async fn click(x: f64, y: f64) -> bool {
    let click = "
        ObjC.import('Cocoa');
        ObjC.bindFunction('CGPreflightPostEventAccess', ['bool', []]);
        function run([x, y]) {
            if (!$.CGPreflightPostEventAccess()) return false;
            for (const kind of [$.kCGEventLeftMouseDown, $.kCGEventLeftMouseUp]) {
                const event = $.CGEventCreateMouseEvent($(), kind, { x: +x, y: +y }, 0);
                $.CGEventPost($.kCGHIDEventTap, event);
            }
            return true;
        }";
    script(click, &[&x.to_string(), &y.to_string()]).await == "true"
}

/// A click by a program reaches the core as what it is, and as one on what it hit: the microphone's
/// button is 32 points wide and high, 8 points from the strip's upper left corner. Only a terminal
/// with the user's yes to controlling the computer may click, and GitHub's Mac has it.
#[tokio::test]
async fn a_program_s_click_is_not_the_user_s() {
    let mut hud = Hud::start();
    hud.say(listening(Corner::TopLeft)).await;
    let [strip] = hud.windows().await;
    let (x, y) = (strip.bounds.x, strip.bounds.y);
    for (right, down) in [(9.0, 9.0), (39.0, 39.0)] {
        // The label beside the button takes no click, so what comes back is from the button.
        if !click(x + 200.0, y + 24.0).await {
            assert!(std::env::var_os("CI").is_none(), "GitHub's Mac lets a program click");
            break;
        }
        assert!(click(x + right, y + down).await);
        let sent = hud.click().await;
        assert_eq!((sent.input, sent.physical), (HudInput::Mute, false));
    }
    hud.end().await;
}

/// A click on the overlay is one on the app behind it, and a click on the strip is not. The app
/// stays in front either way.
#[tokio::test]
async fn a_click_goes_through_the_overlay_and_not_through_the_strip() {
    let mut hud = Hud::start();
    hud.say(HudState { speaking: Some("Hello".to_owned()), ..listening(Corner::TopLeft) }).await;
    let [strip, overlay] = hud.windows().await;
    let app = OtherApp::open("Behind").await;
    let middle = (overlay.bounds.x + 160.0, overlay.bounds.y + overlay.bounds.height / 2.0);
    if click(middle.0, middle.1).await {
        assert!(click(strip.bounds.x + 24.0, strip.bounds.y + 24.0).await);
        assert_eq!(hud.click().await.input, HudInput::Mute);
        assert!(click(middle.0, middle.1).await);
        let presses = app.says("presses", |presses| presses.split_whitespace().count() > 1).await;
        assert_eq!((presses.as_str(), front().await.as_str()), ("176 176 ", "Behind"));
    } else {
        assert!(std::env::var_os("CI").is_none(), "GitHub's Mac lets a program click");
    }
    app.quit().await;
    hud.end().await;
}

/// The app in front stays there as the HUD starts and shows its first window. When that app quits,
/// macOS brings another to the front, and never the HUD, though its window is above all others.
#[tokio::test]
async fn it_never_comes_to_the_front() {
    let app = OtherApp::open("Front").await;
    let mut hud = Hud::start();
    hud.say(listening(Corner::TopLeft)).await;
    let [_] = hud.windows().await;
    let policy = "
        ObjC.import('Cocoa');
        function run([pid]) {
            return $.NSRunningApplication.runningApplicationWithProcessIdentifier(+pid)
                .activationPolicy;
        }";
    let pid = hud.child.id().unwrap().to_string();
    assert_eq!(script(policy, &[&pid]).await, "2", "macOS brings no such app to the front");
    assert_eq!(front().await, "Front");
    app.quit().await;
    assert_ne!(front().await, "eileen-hud");
    hud.end().await;
}

/// A screenshot has what is behind the HUD in its place, so neither the user nor a program sends
/// off what Eileen shows. Only a terminal with the user's yes to recording the screen may take one,
/// and asking for a screenshot without it would open a question on the user's screen.
#[tokio::test]
async fn a_screenshot_shows_what_is_behind_it() {
    let allowed = "
        ObjC.import('CoreGraphics');
        ObjC.bindFunction('CGPreflightScreenCaptureAccess', ['bool', []]);
        function run() {
            return $.CGPreflightScreenCaptureAccess();
        }";
    if std::env::var_os("CI").is_none() && script(allowed, &[]).await != "true" {
        return;
    }
    let app = OtherApp::open("Green").await;
    let mut hud = Hud::start();
    let speaking = Some("Hello".to_owned());
    hud.say(HudState { speaking, ..listening(Corner::BottomRight) }).await;
    let windows: [Window; 2] = hud.windows().await;
    for window in windows {
        let seen = app.screenshot(window.bounds).await;
        let green = |[blue, green, red]: &[u8; 3]| *green > 200 && *blue.max(red) < 150;
        assert!(seen.len() == 1 && seen.iter().all(green), "{window:?} shows in {seen:?}");
    }
    // The same look at the menu bar, which has more than one colour, finds them.
    let bar = Bounds { x: 0.0, y: 0.0, width: 320.0, height: 24.0 };
    assert!(app.screenshot(bar).await.len() > 1);
    app.quit().await;
    hud.end().await;
}
