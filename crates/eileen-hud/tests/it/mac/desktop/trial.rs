//! TRIAL, never merged: what GitHub's Macs say about the things no documentation settles, and what
//! the HUD looks like there.

use eileen_contracts::bus::{HudOnlyReason, VoiceApproval};
use eileen_contracts::hud::{HudApproval, HudBypassedCall, HudJob, HudPanel};
use eileen_contracts::ids::{ApprovalId, JobId, Untrusted, WallTime};
use eileen_contracts::jobs::{JobStatus, Tier};

use super::*;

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

/// The HUD as screenshots may show it.
fn shared() -> Hud {
    let spec = ChildSpec::new("eileen-hud", env!("CARGO_BIN_EXE_eileen-hud"));
    Hud::from(spec.envs([("EILEEN_HUD_TRIAL", "shared")]))
}

/// Prints the first display as text, since the log is what comes back from GitHub.
async fn picture(folder: &Folder, name: &str) {
    let (from, small) = (folder.path(&format!("{name}.png")), folder.path(&format!("{name}.jpg")));
    tried(name, run("/usr/sbin/screencapture", &["-x", "-m", &from])).await;
    if !Path::new(&from).exists() {
        println!("TRIAL {name}: no picture");
        return;
    }
    let line = ["-s", "format", "jpeg", "-s", "formatOptions", "75", &from, "--out", &small];
    let _said = ended(run("/usr/bin/sips", &line)).await;
    let text = ended(run("/usr/bin/base64", &["-b", "3000", "-i", &small])).await;
    for (nth, line) in text.lines().enumerate() {
        println!("PICTURE {name}.jpg {nth} {line}");
    }
}

fn job(n: u8, name: &str, status: JobStatus) -> HudJob {
    HudJob {
        id: JobId::from_parts(0, n.into()),
        name: name.to_owned(),
        ordinal: Some(n),
        route: "Claude".to_owned(),
        status,
        line: None,
        pct: None,
        focus: false,
        paused: false,
    }
}

/// The bypass mode is on while a job runs and Eileen says something.
fn busy(corner: Corner) -> HudState {
    let line = Some(Untrusted::new("Clears out old files".to_owned()));
    let running = HudJob {
        line,
        pct: Some(35),
        focus: true,
        ..job(1, "Render the trailer", JobStatus::Running)
    };
    HudState {
        speaking: Some("I started the render. It should take about four minutes.".to_owned()),
        jobs: vec![running, job(2, "Rename the photos", JobStatus::Queued)],
        ..allowed(corner)
    }
}

/// A question that needs several pages, and the list of what the mode let through.
fn long(corner: Corner) -> HudState {
    let words = (1..=60)
        .map(|nth| format!("Delete the folder old-preview-{nth}. "))
        .collect::<Vec<_>>()
        .concat();
    let approval = HudApproval {
        id: ApprovalId::from_parts(0, 1),
        summary: words.trim_end().to_owned(),
        tier: Tier::Consequential,
        seconds_left_voice: None,
        deadline: WallTime(i64::MAX / 2),
        voice: VoiceApproval::HudOnly { reason: HudOnlyReason::OtherAudio },
    };
    let call = |summary: &str| HudBypassedCall {
        at: WallTime(1_765_000_000_000_000),
        summary: summary.to_owned(),
        tier: Tier::Consequential,
        by: "Render the trailer".to_owned(),
    };
    let calls =
        vec![call("Empty the folder with the old previews"), call("Delete trailer-draft.mov")];
    HudState {
        approvals: vec![approval],
        panel: Some(HudPanel::Bypassed { calls, older: 0 }),
        ..allowed(corner)
    }
}

#[tokio::test]
async fn what_the_system_says() {
    tried("version", run("/usr/bin/sw_vers", &[])).await;
    println!("TRIAL work area {:?}, front {}", work_area().await, front().await);
    panic!("the trial's notes");
}

/// The HUD on the whole screen: over the desktop, and its bar alone over slides and over a film in
/// the system's full-screen mode.
#[tokio::test]
async fn what_it_looks_like() {
    let folder = Folder::new("looks");
    let mut hud = shared();
    for (name, state) in [("busy", busy(Corner::TopLeft)), ("long", long(Corner::BottomRight))] {
        hud.say(state).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        picture(&folder, name).await;
        println!("TRIAL {name}: {:?}", hud.listed().await);
    }
    let app = OtherApp::open("Looks").await;
    hud.say(busy(Corner::TopLeft)).await;
    for (has, says) in [(&["slides"][..], "front slides"), (&["full", "film"], "front full film")] {
        for what in has {
            app.set(what, true);
        }
        app.until(says).await;
        let bar = timeout(Duration::from_secs(8), hud.high(78.0)).await;
        println!("TRIAL {says}: {bar:?}, {:?}", hud.listed().await);
        picture(&folder, &says.replace(' ', "-")).await;
        for what in has {
            app.set(what, false);
        }
        app.until("front").await;
    }
    app.quit().await;
    drop(hud);
    panic!("the trial's notes");
}

/// Whether the bar shows and takes a click over a window at the shield's level.
#[tokio::test]
async fn a_window_at_the_shield_s_level() {
    takes_the_display("plain").await;
}

/// The same while the app has captured the display, as games built on SDL 2 did when they set a
/// display mode of their own.
#[tokio::test]
async fn a_display_that_an_app_has_captured() {
    takes_the_display("captures").await;
}

async fn takes_the_display(how: &'static str) {
    let folder = Folder::new(how);
    let inside = folder.path("Captures.app/Contents/MacOS");
    std::fs::create_dir_all(&inside).unwrap();
    let info = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Captures</string>
<key>CFBundleIdentifier</key><string>org.example.captures</string>
<key>CFBundleName</key><string>Captures</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>"#;
    std::fs::write(folder.path("Captures.app/Contents/Info.plist"), info).unwrap();
    let source = folder.path("captures.m");
    std::fs::write(&source, include_str!("trial_capture.m")).unwrap();
    let program = format!("{inside}/Captures");
    let line = ["-w", "-fobjc-arc", "-framework", "AppKit", "-o", &program, &source];
    tried("compile", run("/usr/bin/clang", &line)).await;

    let mut hud = shared();
    hud.say(allowed(Corner::TopLeft)).await;
    hud.high(132.0).await;
    let says = folder.path(how);
    let line = ["-n", "-W", &folder.path("Captures.app"), "--args", how, &says];
    let spec = ChildSpec::new("open", "/usr/bin/open").args(line);
    let mut opened = spawn(&spec.class(ChildClass::Tool)).unwrap();
    let there = async {
        while !Path::new(&says).exists() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    println!("TRIAL {how}: it runs: {:?}", timeout(HANG, there).await.is_ok());
    tokio::time::sleep(Duration::from_secs(2)).await;
    let bar = timeout(Duration::from_secs(4), hud.high(78.0)).await;
    println!("TRIAL {how}: {bar:?}, {:?}", hud.listed().await);
    if let Ok(Bounds { x, y, .. }) = bar {
        let (x, y) = (x + 254.0, y + 50.0);
        println!("TRIAL {how}: a click goes to {}", taker(x, y).await);
        picture(&folder, &format!("captured-{how}")).await;
        click(x, y).await;
        let sent = timeout(Duration::from_secs(3), hud.clicks.next_line()).await;
        println!("TRIAL {how}: the click sends {sent:?}");
    } else {
        picture(&folder, &format!("captured-{how}")).await;
    }
    let end = timeout(Duration::from_secs(40), opened.wait()).await;
    println!("TRIAL {how}: it ended {end:?}: {:?}", std::fs::read_to_string(&says));
    println!("TRIAL {how}: afterwards {:?}", timeout(HANG, hud.high(132.0)).await);
    drop(hud);
    panic!("the trial's notes");
}
