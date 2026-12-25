//! The program on a Mac's own screen, as other programs see it: where its windows are, that a
//! screenshot leaves them out, and what a click on one sends. Each test shows the HUD for a moment
//! on the display with the menu bar, so they run in the `desktop` group, one at a time.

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

    /// Its windows once it shows this many, the front one first.
    async fn windows<const N: usize>(&self) -> [Window; N] {
        let list = "
            ObjC.import('Cocoa');
            function run([pid]) {
                const list = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0);
                const all = ObjC.deepUnwrap(ObjC.castRefToObject(list));
                return JSON.stringify(all.filter(window => window.kCGWindowOwnerPID == pid));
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
    let area = work_area().await;
    let mut hud = Hud::start();
    let [] = hud.windows().await;
    for (corner, x, y) in [
        (Corner::TopLeft, area.x + 16.0, area.y + 16.0),
        (Corner::BottomRight, area.x + area.width - 336.0, area.y + area.height - 64.0),
    ] {
        hud.say(listening(corner)).await;
        let expected = Bounds { x, y, width: 320.0, height: 48.0 };
        let mut strip = None;
        while strip != Some(expected) {
            let [window] = hud.windows().await;
            assert_eq!((window.level, window.sharing), (26, 0));
            assert!((window.alpha - 0.9).abs() < 0.01, "{}", window.alpha);
            strip = Some(window.bounds);
        }
    }

    hud.say(HudState { speaking: Some("Hello".to_owned()), ..listening(Corner::TopLeft) }).await;
    let [strip, overlay] = hud.windows().await;
    assert_eq!((strip.level, overlay.level), (26, 25), "the strip is above");
    assert_eq!((strip.bounds.y, overlay.sharing), (area.y + 16.0, 0));
    assert!(overlay.bounds.y >= strip.bounds.y + strip.bounds.height, "{overlay:?}");
    hud.say(listening(Corner::TopLeft)).await;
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
