//! TRIAL, never merged: what GitHub's Macs say about the things no documentation settles.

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

#[tokio::test]
async fn what_the_system_says() {
    tried("version", run("/usr/bin/sw_vers", &[])).await;
    println!("TRIAL work area {:?}, front {}", work_area().await, front().await);
    panic!("the trial's notes");
}

/// What the system tells a program that starts while an app shows slides, and how soon, on a Mac with
/// nothing else to do and on a busy one.
#[tokio::test]
async fn what_a_program_that_starts_is_told() {
    let frameworks = ["-framework", "AppKit", "-framework", "Carbon"];
    let starts = compiled("starts", include_str!("trial_start.m"), &frameworks).await;
    let app = OtherApp::open("Started").await;
    app.set("slides", true);
    app.until("front slides").await;
    for load in ["idle", "busy"] {
        let line = "for i in 1 2 3 4; do yes > /dev/null & done; wait";
        let busy = (load == "busy").then(|| spawn(&run("/bin/sh", &["-c", line])).unwrap());
        for nth in 0..12 {
            tried(&format!("start {load} {nth}"), run(starts, &[])).await;
        }
        drop(busy);
    }
    app.quit().await;
    panic!("the trial's notes");
}

/// How many clicks of a program get lost on the strip, by how the program ends after it clicked.
#[tokio::test]
async fn clicks_that_get_lost() {
    let frameworks = ["-framework", "ApplicationServices"];
    let clicks = compiled("clicks", include_str!("trial_clicks.c"), &frameworks).await;
    let app = OtherApp::open("Below").await;
    let mut hud = Hud::start();
    hud.say(listening(Corner::TopLeft)).await;
    let [Window { bounds: Bounds { x, y, .. }, .. }] = hud.windows().await;
    let (x, y) = ((x + 24.0).to_string(), (y + 24.0).to_string());
    let Hud { child: _child, states, clicks: mut sent, mut log } = hud;
    let mut said = Vec::new();
    let story = async {
        for how in ["ends", "counted", "stays"] {
            let (mut lost, mut last) = (0, String::new());
            for number in 0..200 {
                let line = [x.as_str(), y.as_str(), how];
                last = ended(ChildSpec::new("clicks", clicks).args(line)).await;
                if timeout(Duration::from_secs(1), sent.next_line()).await.is_err() {
                    lost += 1;
                    println!("TRIAL lost click {number} of {how}: {last}");
                }
            }
            println!("TRIAL clicks: {how}: {lost} of 200 lost; the last: {last}");
        }
        drop(states);
    };
    let ((), read) = tokio::join!(story, log.read_to_end(&mut said));
    read.unwrap();
    let presses = String::from_utf8_lossy(&said).matches("device=").count();
    println!("TRIAL clicks: the HUD saw {presses} presses");
    app.quit().await;
    panic!("the trial's notes");
}

/// What else another program can do to the HUD with the user's yes to controlling the computer.
#[tokio::test]
async fn what_another_program_can_do() {
    let frameworks = ["-framework", "AppKit", "-framework", "ApplicationServices"];
    let asks = compiled("asks", include_str!("trial_asks.m"), &frameworks).await;
    let app = OtherApp::open("Asked").await;
    let mut hud = Hud::start();
    hud.say(speaking(Corner::TopLeft)).await;
    let [_, _] = in_corner(&hud, Corner::TopLeft).await;
    let pid: &'static str = hud.child.id().unwrap().to_string().leak();
    tried("asks", run(asks, &[pid])).await;
    println!("TRIAL after it all: {:?}, front {}", hud.listed().await, front().await);
    app.quit().await;
    drop(hud);
    panic!("the trial's notes");
}
