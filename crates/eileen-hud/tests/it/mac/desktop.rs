//! The program on a Mac's own screen, as other programs see it: where its windows are, when they
//! make way for an app, which of them take a click and what that sends, and that a screenshot leaves
//! them out. Each test shows the HUD for a moment on the display with the menu bar.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_contracts::hud::{
    Corner, HudBypass, HudBypassCover, HudInput, HudInputLine, HudLayout, HudPanel, HudState,
    HudStateLine, Indicators, MicState, MuteMark, PROTOCOL_VERSION,
};
use eileen_contracts::record::BlobRef;
use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::time::timeout;

use other_app::OtherApp;

mod other_app;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// Whether this is one of GitHub's Macs. Each lets a program click, look at the screen and change it,
/// and nobody works on it.
fn on_github() -> bool {
    std::env::var_os("GITHUB_ACTIONS").is_some()
}

/// The HUD's program with the test as its core.
struct Hud {
    child: Child,
    states: ChildStdin,
    clicks: Lines<BufReader<ChildStdout>>,
    log: BufReader<ChildStderr>,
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
        Self::from(ChildSpec::new("eileen-hud", env!("CARGO_BIN_EXE_eileen-hud")))
    }

    fn from(spec: ChildSpec) -> Self {
        let mut child = spawn(&ChildSpec { raw_stderr: true, ..spec }).unwrap();
        let states = child.take_stdin().unwrap();
        let clicks = BufReader::new(child.take_stdout().unwrap()).lines();
        let log = BufReader::new(child.take_stderr().unwrap());
        Self { child, states, clicks, log }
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

    /// Its windows on the screen, the front one first.
    async fn listed(&self) -> Vec<Window> {
        let list = "
            ObjC.import('Cocoa');
            function run([pid]) {
                const list = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0);
                const all = ObjC.deepUnwrap(ObjC.castRefToObject(list));
                return JSON.stringify(all.filter(window => window.kCGWindowOwnerPID == pid));
            }";
        let pid = self.child.id().unwrap().to_string();
        serde_json::from_str(&script(list, &[&pid]).await).unwrap()
    }

    /// Those that a user can see, once there are this many. The point that tells the HUD of an app in
    /// full-screen mode is not one of them.
    async fn windows<const N: usize>(&self) -> [Window; N] {
        let shown = async {
            loop {
                let mut windows = self.listed().await;
                windows.retain(|window| window.alpha > 0.1);
                if let Ok(windows) = windows.try_into() {
                    return windows;
                }
            }
        };
        timeout(HANG, shown).await.expect("other windows than these")
    }

    /// Where its one window is, once that is so high.
    async fn high(&self, height: f64) -> Bounds {
        let there = async {
            loop {
                let [Window { bounds, .. }] = self.windows().await;
                if (bounds.height - height).abs() < 1.0 {
                    return bounds;
                }
            }
        };
        timeout(HANG, there).await.unwrap_or_else(|_| panic!("no window is {height} points high"))
    }

    /// Closes its pipe, as a core that ends does. By then it has sent no click that the test did
    /// not take, and has given so many warnings.
    async fn end_after(mut self, warnings: usize) {
        drop(self.states);
        let mut log = String::new();
        timeout(HANG, self.log.read_to_string(&mut log)).await.expect("a hang").unwrap();
        assert_eq!(log.matches(" WARN ").count(), warnings, "{log}");
        let more = timeout(HANG, self.clicks.next_line()).await.expect("a hang").unwrap();
        let status = timeout(HANG, self.child.wait()).await.expect("a hang").unwrap();
        assert!(status.success() && more.is_none(), "{status:?}, {more:?}");
    }

    async fn end(self) {
        self.end_after(0).await;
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

/// A folder of a test's own, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = format!("eileen-hud-{name}-{}", std::process::id());
        let folder = Self(std::env::temp_dir().join(folder));
        std::fs::create_dir_all(&folder.0).unwrap();
        folder
    }

    /// The path of what has this name in it.
    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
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

/// The name of the app in front. There is none for a moment when one ends.
async fn front() -> String {
    let front = "
        ObjC.import('Cocoa');
        function run() {
            const app = $.NSWorkspace.sharedWorkspace.frontmostApplication;
            return app.isNil() ? '' : app.localizedName.js;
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
        v: 3,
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

/// Eileen listening and saying something, which the overlay shows.
fn speaking(corner: Corner) -> HudState {
    HudState { speaking: Some("Hello".to_owned()), ..listening(corner) }
}

/// Eileen listening while it may do everything on this computer for another hour.
fn allowed(corner: Corner) -> HudState {
    let what = "everything on this computer".to_owned();
    let covers = vec![HudBypassCover { what, seconds_left: Some(3_600) }];
    let bypass = Some(HudBypass { covers, let_through: 2 });
    HudState { indicators: Indicators { bypass, ..Indicators::default() }, ..listening(corner) }
}

/// The HUD's windows once the strip is in this corner of what the menu bar and the Dock leave. The
/// Dock leaves another part of the display as apps come and go.
async fn in_corner<const N: usize>(hud: &Hud, corner: Corner) -> [Window; N] {
    let there = async {
        loop {
            let windows = hud.windows().await;
            let area = work_area().await;
            let x = match corner {
                Corner::TopLeft | Corner::BottomLeft => area.x + 16.0,
                Corner::TopRight | Corner::BottomRight => area.x + area.width - 336.0,
            };
            let y = match corner {
                Corner::TopLeft | Corner::TopRight => area.y + 16.0,
                Corner::BottomLeft | Corner::BottomRight => area.y + area.height - 64.0,
            };
            if windows[0].bounds == (Bounds { x, y, width: 320.0, height: 48.0 }) {
                return windows;
            }
        }
    };
    timeout(HANG, there).await.unwrap_or_else(|_| panic!("the strip is not at {corner:?}"))
}

/// The strip is in the corner the state names and the overlay beside it, both above the windows of
/// every app, as strong as the state says, and shared with nobody.
#[tokio::test]
async fn the_windows_are_where_the_state_has_them() {
    let mut hud = Hud::start();
    for corner in [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight] {
        hud.say(listening(corner)).await;
        let [strip] = in_corner(&hud, corner).await;
        assert_eq!((strip.level, strip.sharing), (26, 0));
        assert!((strip.alpha - 0.9).abs() < 0.01, "{}", strip.alpha);
    }
    hud.say(speaking(Corner::TopLeft)).await;
    let [strip, overlay] = in_corner(&hud, Corner::TopLeft).await;
    assert_eq!((strip.level, overlay.level, overlay.sharing), (26, 25, 0));
    assert!(overlay.bounds.y >= strip.bounds.y + strip.bounds.height, "{overlay:?}");
    hud.say(listening(Corner::TopLeft)).await;
    let [_] = hud.windows().await;
    hud.end().await;
}

/// The HUD goes while an app shows slides or plays a film in full-screen mode, the system's or one
/// of its own, and comes back. It stays over an app that is only in such a mode, where many people
/// work all day.
#[tokio::test]
async fn it_hides_while_an_app_has_the_screen_for_itself() {
    let mut hud = Hud::start();
    hud.say(listening(Corner::TopLeft)).await;
    let [_] = hud.windows().await;
    let app = OtherApp::open("Slides").await;
    app.set("slides", true);
    let [] = hud.windows().await;
    app.set("slides", false);
    let [_] = hud.windows().await;
    for (mode, says) in [("full", "front full"), ("own", "front own")] {
        app.set(mode, true);
        app.until(says).await;
        app.set("film", true);
        let [] = hud.windows().await;
        app.set("film", false);
        let [_] = hud.windows().await;
        app.set(mode, false);
        app.until("front").await;
    }
    app.quit().await;
    let [_] = hud.windows().await;
    hud.end().await;
}

/// The bar of the bypass mode stays by itself over slides and over a film, also when the app has
/// put its window above all others or captured the display, and its button works there.
#[tokio::test]
async fn the_bar_of_the_bypass_mode_stays_over_slides_and_a_film() {
    let app = OtherApp::open("Allowed").await;
    let mut hud = Hud::start();
    hud.say(allowed(Corner::TopLeft)).await;
    let shows = [
        (&["slides"][..], "front slides"),
        (&["slides", "captured"], "front slides captured"),
        (&["full", "film"], "front full film"),
    ];
    for (has, says) in shows {
        // The microphone is below the bar.
        hud.high(132.0).await;
        for what in has {
            app.set(what, true);
        }
        app.until(says).await;
        let Bounds { x, y, .. } = hud.high(78.0).await;
        // The middle of the button that ends the mode.
        let (x, y) = (x + 254.0, y + 50.0);
        assert_eq!(taker(x, y).await, "eileen-hud", "{says}");
        if click(x, y).await {
            let sent = hud.click().await;
            assert_eq!((sent.input, sent.physical), (HudInput::EndBypass, false), "{says}");
        } else {
            assert!(!on_github(), "GitHub's Mac lets a program click");
        }
        for what in has {
            app.set(what, false);
        }
        app.until("front").await;
    }
    hud.high(132.0).await;
    app.quit().await;
    hud.end().await;
}

/// The bar is there also while something else cannot be drawn, as a picture cannot be yet, and the
/// rest comes back with the next state.
#[tokio::test]
async fn the_bar_of_the_bypass_mode_shows_while_the_rest_cannot_be_drawn() {
    let mut hud = Hud::start();
    let state = allowed(Corner::TopLeft);
    let panel = HudPanel::Confirm {
        image: Some(BlobRef::from_digest([7; 32])),
        question: "Use this picture?".to_owned(),
        options: vec!["Yes".to_owned()],
        id: 1,
    };
    hud.say(HudState { panel: Some(panel), ..state.clone() }).await;
    hud.high(78.0).await;
    hud.say(state).await;
    hud.high(132.0).await;
    hud.end_after(1).await;
}

/// A HUD that has not shown up as it started, not even for a moment. A script that begins before it
/// looks for its windows again and again, and once it has found all three of them fifty times, it says
/// how many a user could see at a time.
async fn started_unseen() -> Hud {
    let looks = "
        ObjC.import('Cocoa');
        function run() {
            const out = $.NSFileHandle.fileHandleWithStandardOutput;
            const end = Date.now() + 15000;
            let [most, found, looks] = [0, 0, 0];
            while (found < 50 && Date.now() < end) {
                const list = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionAll, 0);
                const all = ObjC.deepUnwrap(ObjC.castRefToObject(list));
                const huds = all.filter(window => window.kCGWindowOwnerName == 'eileen-hud');
                if (huds.length > 2) found += 1;
                const shown = huds.filter(window =>
                    window.kCGWindowIsOnscreen && window.kCGWindowAlpha > 0.1).length;
                most = Math.max(most, shown);
                looks += 1;
                if (looks == 1) out.writeData($('It looks.\\n').dataUsingEncoding(4));
            }
            return found < 50 ? 'It found too few.' : most;
        }";
    let spec = ChildSpec::new("osascript", "/usr/bin/osascript").class(ChildClass::Tool);
    let mut script = spawn(&spec.args(["-l", "JavaScript", "-e", looks])).unwrap();
    let mut says = BufReader::new(script.take_stdout().unwrap()).lines();
    let begins = timeout(HANG, says.next_line()).await.expect("a hang").unwrap();
    assert_eq!(begins.as_deref(), Some("It looks."));
    let mut hud = Hud::start();
    hud.say(listening(Corner::TopLeft)).await;
    let most = timeout(HANG, says.next_line()).await.expect("a hang").unwrap();
    assert_eq!(most.as_deref(), Some("0"));
    hud
}

/// A HUD that starts while an app shows slides or a film shows up once the app is done. Over an app
/// that is only in full-screen mode one shows as it starts.
#[tokio::test]
async fn one_that_starts_meanwhile_waits_for_the_app() {
    let app = OtherApp::open("Meanwhile").await;
    app.set("slides", true);
    app.until("front slides").await;
    let hud = started_unseen().await;
    app.set("slides", false);
    let [_] = hud.windows().await;
    hud.end().await;

    app.set("full", true);
    app.set("film", true);
    app.until("front full film").await;
    let hud = started_unseen().await;
    app.set("film", false);
    let [_] = hud.windows().await;
    hud.end().await;

    let mut hud = Hud::start();
    hud.say(listening(Corner::TopLeft)).await;
    let [_] = hud.windows().await;
    hud.end().await;
    app.set("full", false);
    app.until("front").await;
    app.quit().await;
}

/// A small program from this source in C, for what no script can do. A Mac on which these tests are
/// built has the compiler.
async fn built(folder: &Folder, source: &str) -> ChildSpec {
    let (file, program) = (folder.path("program.c"), folder.path("program"));
    std::fs::write(&file, source).unwrap();
    let frameworks = ["-framework", "CoreFoundation", "-framework", "ApplicationServices"];
    let line = [&frameworks[..], &["-o", &program, &file]].concat();
    ended(ChildSpec::new("cc", "/usr/bin/cc").args(line)).await;
    ChildSpec::new("program", program).class(ChildClass::Tool)
}

/// The windows go back to their place when something else moves them. A program that the user lets
/// control the computer can do that to every app, though nobody can drag these. Only a terminal with
/// that yes can, and GitHub's Mac has it.
#[tokio::test]
async fn it_goes_back_when_a_program_moves_it() {
    const MOVES_ALL: &str = "
        #include <ApplicationServices/ApplicationServices.h>
        #include <stdio.h>
        #include <stdlib.h>
        int main(int count, char **args) {
            if (!AXIsProcessTrusted()) return puts(\"It may not.\") == EOF;
            AXUIElementRef app = AXUIElementCreateApplication(atoi(args[1]));
            CFTypeRef windows = NULL;
            if (AXUIElementCopyAttributeValue(app, kAXWindowsAttribute, &windows)) return 1;
            if (CFArrayGetCount(windows) < 2) {
                fprintf(stderr, \"It finds %ld of two windows.\", CFArrayGetCount(windows));
                return 1;
            }
            CGPoint beside = {-2000, 300};
            AXValueRef place = AXValueCreate(kAXValueTypeCGPoint, &beside);
            for (CFIndex at = 0; at < CFArrayGetCount(windows); at++) {
                AXUIElementRef window = CFArrayGetValueAtIndex(windows, at);
                if (AXUIElementSetAttributeValue(window, kAXPositionAttribute, place)) return 1;
            }
            return 0;
        }";
    let folder = Folder::new("moves");
    let moves = built(&folder, MOVES_ALL).await;
    let mut hud = Hud::start();
    hud.say(speaking(Corner::TopLeft)).await;
    let [_, _] = in_corner(&hud, Corner::TopLeft).await;
    let places = async || {
        let windows = hud.listed().await;
        windows.iter().map(|window| format!("{:?}", window.bounds)).collect::<BTreeSet<_>>()
    };
    let before = places().await;
    let says = ended(moves.args([hud.child.id().unwrap().to_string()])).await;
    assert!(says.is_empty() || !on_github(), "GitHub's Mac lets it: {says}");
    let back = async { while places().await != before {} };
    timeout(HANG, back).await.expect("a window stays where it was moved");
    hud.end().await;
}

/// The strip keeps to its corner when the display gets another size and when it gets the old one
/// back. The size lasts as long as the program that sets it. On a user's Mac every app's windows
/// would move, so only GitHub's does this.
#[tokio::test]
async fn it_follows_the_display() {
    const ANOTHER_SIZE: &str = "
        #include <CoreGraphics/CoreGraphics.h>
        #include <stdio.h>
        int main(void) {
            CGDirectDisplayID display = CGMainDisplayID();
            CFArrayRef modes = CGDisplayCopyAllDisplayModes(display, NULL);
            for (CFIndex at = 0; at < CFArrayGetCount(modes); at++) {
                CGDisplayModeRef mode = (CGDisplayModeRef)CFArrayGetValueAtIndex(modes, at);
                size_t wide = CGDisplayModeGetWidth(mode);
                if (wide < 1000 || wide == CGDisplayPixelsWide(display)) continue;
                if (CGDisplaySetDisplayMode(display, mode, NULL)) return 1;
                return getchar() == EOF ? 0 : 1;
            }
            return 1;
        }";
    if !on_github() {
        return;
    }
    let folder = Folder::new("size");
    let size = built(&folder, ANOTHER_SIZE).await;
    let mut hud = Hud::start();
    hud.say(listening(Corner::BottomRight)).await;
    let [_] = in_corner(&hud, Corner::BottomRight).await;
    let before = work_area().await.width;
    let mut size = spawn(&size).unwrap();
    let another = async { while (work_area().await.width - before).abs() < 1.0 {} };
    timeout(HANG, another).await.expect("the display keeps its size");
    let [_] = in_corner(&hud, Corner::BottomRight).await;
    drop(size.take_stdin());
    let status = timeout(HANG, size.wait()).await.expect("a hang").unwrap();
    assert!(status.success(), "{status:?}");
    let back = async { while (work_area().await.width - before).abs() >= 1.0 {} };
    timeout(HANG, back).await.expect("the display does not get its size back");
    let [_] = in_corner(&hud, Corner::BottomRight).await;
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
/// button is 32 points wide and high, 8 points from the strip's upper left corner. The app in front
/// stays there. Only a terminal with the user's yes to controlling the computer may click, and
/// GitHub's Mac has it.
#[tokio::test]
async fn a_program_s_click_is_not_the_user_s() {
    // A click that missed the strip would be one on this app and not on one of the user's.
    let app = OtherApp::open("Below").await;
    let mut hud = Hud::start();
    hud.say(listening(Corner::TopLeft)).await;
    for (right, down) in [(9.0, 9.0), (39.0, 39.0)] {
        let [Window { bounds: Bounds { x, y, .. }, .. }] = hud.windows().await;
        // The label beside the button takes no click, so what comes back is from the button.
        if !click(x + 200.0, y + 24.0).await {
            assert!(!on_github(), "GitHub's Mac lets a program click");
            break;
        }
        assert!(click(x + right, y + down).await);
        let sent = hud.click().await;
        assert_eq!((sent.input, sent.physical), (HudInput::Mute, false));
    }
    assert_eq!(front().await, "Below");
    app.quit().await;
    hud.end().await;
}

/// The name of the app that the window server would give a click at this place to.
async fn taker(x: f64, y: f64) -> String {
    let taker = "
        ObjC.import('Cocoa');
        function run([x, y]) {
            $.NSApplication.sharedApplication;
            const high = $.NSScreen.screens.objectAtIndex(0).frame.size.height;
            const at = { x: +x, y: high - y };
            const takes = $.NSWindow.windowNumberAtPointBelowWindowWithWindowNumber(at, 0);
            const list = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0);
            const all = ObjC.deepUnwrap(ObjC.castRefToObject(list));
            return all.find(window => window.kCGWindowNumber == takes).kCGWindowOwnerName;
        }";
    script(taker, &[&x.to_string(), &y.to_string()]).await
}

/// A click on the overlay is one on the app behind it, and a click on the strip is not.
#[tokio::test]
async fn a_click_goes_through_the_overlay_and_not_through_the_strip() {
    let app = OtherApp::open("Behind").await;
    let mut hud = Hud::start();
    hud.say(speaking(Corner::TopLeft)).await;
    let [strip, overlay] = hud.windows().await;
    for (window, takes) in [(strip, "eileen-hud"), (overlay, "Behind")] {
        let Bounds { x, y, width, height } = window.bounds;
        assert_eq!(taker(x + width / 2.0, y + height / 2.0).await, takes);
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
    let next = async {
        loop {
            let name = front().await;
            if !name.is_empty() {
                return name;
            }
        }
    };
    assert_ne!(timeout(HANG, next).await.expect("no app is in front"), "eileen-hud");
    hud.end().await;
}

/// Whether a screenshot may be taken. Only a terminal with the user's yes to recording the screen
/// may take one, as on GitHub's Mac. Elsewhere a try would open a question on the user's screen.
async fn may_look() -> bool {
    let allowed = "
        ObjC.import('CoreGraphics');
        ObjC.bindFunction('CGPreflightScreenCaptureAccess', ['bool', []]);
        function run() {
            return $.CGPreflightScreenCaptureAccess();
        }";
    on_github() || script(allowed, &[]).await == "true"
}

/// A screenshot has what is behind the HUD in its place, in every pixel.
#[tokio::test]
async fn a_screenshot_shows_what_is_behind_it() {
    if !may_look().await {
        return;
    }
    let app = OtherApp::open("Green").await;
    let mut hud = Hud::start();
    hud.say(speaking(Corner::BottomRight)).await;
    let windows: [Window; 2] = hud.windows().await;
    let green = |[blue, green, red]: &[u8; 3]| *green > 200 && *blue.max(red) < 150;
    for window in windows {
        let seen = app.screenshot(window.bounds).await;
        assert!(!seen.is_empty() && seen.iter().all(green), "{window:?} shows in {seen:?}");
    }
    // The same look at the menu bar, which the app does not cover, finds other colours.
    let bar = Bounds { x: 0.0, y: 0.0, width: 320.0, height: 24.0 };
    assert!(!app.screenshot(bar).await.iter().all(green));
    app.quit().await;
    hud.end().await;
}

/// The colours of the right half of the overlay in the lower right corner, those above its middle
/// and those below. The Dock can get another size a moment after an app has opened or quit, and the
/// overlay then moves, so the pictures count only when it was in one place all the time.
async fn right_half(app: &OtherApp, hud: &Hud) -> [BTreeSet<[u8; 3]>; 2] {
    let looks = async {
        loop {
            let [_, overlay] = in_corner(hud, Corner::BottomRight).await;
            let Bounds { x, y, width, height } = overlay.bounds;
            let (x, width, height) = (x + width / 2.0, width / 2.0, height / 2.0);
            let above = app.screenshot(Bounds { x, y, width, height }).await;
            let below = app.screenshot(Bounds { x, y: y + height, width, height }).await;
            let [_, after] = in_corner(hud, Corner::BottomRight).await;
            if after.bounds == overlay.bounds {
                return [above, below];
            }
        }
    };
    timeout(HANG, looks).await.expect("the overlay never stays in one place")
}

/// The demo runs the program's own loop, layout and windows, and with the word `shared` a screenshot
/// shows them. Its first words fill one line and begin another, as those do that it says once the
/// microphone is off, so where the overlay is light says that it is neither upside down nor mirrored.
/// The log has where a click came from. It ends with the pipe to it, as when a test that started it
/// is killed.
#[tokio::test]
async fn the_demo_shows_its_words_and_takes_a_click() {
    let demo = Path::new(env!("CARGO_BIN_EXE_eileen-hud")).with_file_name("examples").join("demo");
    assert!(demo.exists(), "cargo builds the demo for a command that names no target");
    let app = OtherApp::open("Demo").await;
    let mut hud = Hud::from(ChildSpec::new("demo", demo).args(["shared"]));
    let [strip, _] = in_corner(&hud, Corner::BottomRight).await;
    // The story waits while the microphone is off, so the words stay.
    if click(strip.bounds.x + 24.0, strip.bounds.y + 24.0).await {
        let sent = hud.click().await;
        assert_eq!((sent.input, sent.physical), (HudInput::Mute, false));
        let mut log = String::new();
        while !log.contains("device=") {
            let more = timeout(HANG, hud.log.read_line(&mut log)).await.expect("a hang").unwrap();
            assert_ne!(more, 0, "{log}");
        }
        assert!(log.contains("device=false") && !log.contains("pid=0 "), "{log}");
    } else {
        assert!(!on_github(), "GitHub's Mac lets a program click");
    }
    if may_look().await {
        let light = |[blue, green, red]: &[u8; 3]| *blue.min(green).min(red) > 150;
        let [above, below] = right_half(&app, &hud).await;
        assert!(above.iter().any(light), "the first line ends on the left: {above:?}");
        assert!(!below.iter().any(light), "the second line goes on to the right: {below:?}");
    }
    app.quit().await;
    hud.end().await;
}
