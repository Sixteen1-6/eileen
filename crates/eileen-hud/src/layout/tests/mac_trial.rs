//! TRIAL, never merged: pictures of a few scenes, drawn on a real Mac.

use eileen_contracts::hud::{
    Corner, FirstRunChoice, FirstRunView, HeardLine, HudJob, HudPanel, HudState, MicState,
    RoutePanel,
};
use eileen_contracts::ids::{CallId, Personal, SkillId, TurnId, Untrusted, WallTime};
use eileen_contracts::jobs::JobStatus;
use eileen_contracts::record::BlobRef;
use eileen_hud_mac::testing::Painter;

use super::routes::makers;
use super::{approval, click_only, job, layout, state};
use crate::draw::{Item, Layer, Rect};
use crate::layout::{Screen, Standing};

fn heard(words: &str, addressed: Option<bool>) -> HeardLine {
    HeardLine {
        text: Personal::new(words.to_owned()),
        is_final: true,
        addressed,
        turn: TurnId::from_parts(7, 3),
    }
}

#[expect(clippy::too_many_lines, reason = "a trial")]
fn scenes() -> Vec<(&'static str, HudState)> {
    let base = || {
        let mut state = state(Corner::BottomRight);
        state.layout.opacity_pct = 95;
        state
    };
    let mut scenes: Vec<(&str, HudState)> = Vec::new();

    let mut working = base();
    working.mic = MicState::Hearing { level_pct: 62 };
    working.conversation = Some(21);
    working.heard = Some(heard("render the short version and tell me when it's done", Some(true)));
    working.speaking = Some("I started the render. It should take about four minutes.".to_owned());
    working.jobs = vec![
        HudJob {
            pct: Some(38),
            line: Some(Untrusted::new("Rendering frame 1,204 of 3,150".to_owned())),
            focus: true,
            ..job(1, "Short version", JobStatus::Running)
        },
        HudJob {
            route: "Codex".to_owned(),
            pct: Some(72),
            line: Some(Untrusted::new("Running the tests".to_owned())),
            ..job(2, "Fix the login test", JobStatus::Running)
        },
        job(3, "Rename the photos", JobStatus::Queued),
    ];
    working.suggestions = ["pause the render", "show me the timeline"].map(str::to_owned).into();
    working.indicators.save_test = Some(TurnId::from_parts(7, 3));
    scenes.push(("working", working));

    let mut asks = base();
    asks.heard = Some(heard("send Sam the invoice", Some(true)));
    asks.speaking = Some("Say \"send\" and it goes out.".to_owned());
    asks.approvals = vec![
        approval(1, "Send the email \"Invoice for March\" to Sam Lee"),
        click_only(2, "Run a script in the folder api: npm test"),
    ];
    scenes.push(("asks", asks));

    let mut settings = base();
    settings.panel = Some(HudPanel::CommonSettings);
    scenes.push(("settings", settings));

    let mut voices = base();
    voices.panel = Some(HudPanel::VoicePicker {
        id: 12,
        voices: ["The default voice", "Your voice", "Ada"].map(str::to_owned).into(),
        samples: [1, 2, 3].map(|n| BlobRef::from_digest([n; 32])).into(),
    });
    scenes.push(("voices", voices));

    let mut route = base();
    let plain = |text: &str| Untrusted::new(text.to_owned());
    route.panel = Some(HudPanel::RouteProposal(RoutePanel {
        app: "Planner".to_owned(),
        server: plain("com.example/planner-mcp"),
        publisher: Some("example.com".to_owned()),
        package: Some(plain("@example/planner-mcp@1.2.0 (npm)")),
        source_url: plain("https://example.com/planner-mcp"),
        note: plain("It lists your tasks and can add new ones."),
        ..makers()
    }));
    scenes.push(("route", route));

    let mut draft = base();
    draft.panel = Some(HudPanel::DraftReview {
        skill: SkillId::new("weekly-report").unwrap(),
        text: Untrusted::new("Open the sales sheet.\nCopy last week's totals.\nWrite them into the report.\nSend the report to the team.".to_owned()),
        held_lines: vec![4],
    });
    scenes.push(("draft", draft));

    let mut first = base();
    first.first_run = Some(FirstRunView {
        choices: vec![FirstRunChoice::Tour, FirstRunChoice::Skip, FirstRunChoice::Surprise],
        consent_own_voice: true,
        progress_pct: None,
        reveal: false,
    });
    scenes.push(("first", first));

    let mut muted = base();
    muted.mic = MicState::Muted;
    muted.indicators = super::all_on();
    muted.indicators.go_back = Some(CallId::from_parts(8, 5));
    scenes.push(("muted", muted));

    let mut scripts = base();
    scripts.speaking = Some("\u{0645}\u{0631}\u{062d}\u{0628}\u{0627} Sam, \u{4f60}\u{597d}\u{ff0c}\u{3053}\u{3093}\u{306b}\u{3061}\u{306f} \u{1f44b}\u{1f3fd} caf\u{e9} \u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}".to_owned());
    scripts.jobs = vec![HudJob { line: Some(Untrusted::new("\u{05e9}\u{05dc}\u{05d5}\u{05dd} 12 files, a_very_long_name_without_any_space_that_goes_on_and_on_and_on.txt and then more words than fit".to_owned())), ..job(1, "\u{0e2a}\u{0e27}\u{0e31}\u{0e2a}\u{0e14}\u{0e35}\u{0e04}\u{0e23}\u{0e31}\u{0e1a} \u{0e19}\u{0e35}\u{0e48}\u{0e04}\u{0e37}\u{0e2d}\u{0e07}\u{0e32}\u{0e19}", JobStatus::Running) }];
    scenes.push(("scripts", scripts));
    scenes
}

/// The layers over a plain blue-grey, as a 24-bit bitmap file.
fn bitmap(layers: &[(&Layer, Vec<Vec<[u8; 4]>>)]) -> Vec<u8> {
    let left = layers.iter().map(|(layer, _)| layer.bounds.x).min().unwrap() - 24;
    let top = layers.iter().map(|(layer, _)| layer.bounds.y).min().unwrap() - 24;
    let right = layers
        .iter()
        .map(|(layer, _)| layer.bounds.x + i32::try_from(layer.bounds.w).unwrap())
        .max()
        .unwrap()
        + 24;
    let bottom = layers
        .iter()
        .map(|(layer, _)| layer.bounds.y + i32::try_from(layer.bounds.h).unwrap())
        .max()
        .unwrap()
        + 24;
    let (w, h) = (usize::try_from(right - left).unwrap(), usize::try_from(bottom - top).unwrap());
    let mut pixels = vec![[0x5c_u8, 0x74, 0x8c]; w * h];
    for (layer, rows) in layers {
        let (x, y) = (
            usize::try_from(layer.bounds.x - left).unwrap(),
            usize::try_from(layer.bounds.y - top).unwrap(),
        );
        for (down, row) in rows.iter().enumerate() {
            for (across, [r, g, b, a]) in row.iter().enumerate() {
                let under = &mut pixels[(y + down) * w + x + across];
                for (channel, over) in under.iter_mut().zip([r, g, b]) {
                    let strength = u32::from(layer.opacity_pct);
                    let kept = 25_500 - u32::from(*a) * strength;
                    let mixed =
                        (u32::from(*over) * strength * 255 + u32::from(*channel) * kept) / 25_500;
                    *channel = u8::try_from(mixed.min(255)).unwrap();
                }
            }
        }
    }
    let stride = (w * 3).next_multiple_of(4);
    let size = u32::try_from(54 + stride * h).unwrap();
    let mut file = Vec::new();
    file.extend(b"BM");
    file.extend(size.to_le_bytes());
    file.extend(0_u32.to_le_bytes());
    file.extend(54_u32.to_le_bytes());
    file.extend(40_u32.to_le_bytes());
    file.extend(u32::try_from(w).unwrap().to_le_bytes());
    file.extend(u32::try_from(h).unwrap().to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend(24_u16.to_le_bytes());
    file.extend([0; 24]);
    for row in pixels.chunks(w).rev() {
        let start = file.len();
        file.extend(row.iter().flat_map(|[r, g, b]| [*b, *g, *r]));
        file.resize(start + stride, 0);
    }
    file
}

/// Prints the picture as text, since the log is what comes back from GitHub.
#[expect(clippy::disallowed_methods, reason = "a trial")]
fn prints(file: &str, name: &str) {
    let script =
        "sips -s format png \"$0.bmp\" --out \"$0.png\" >&2 && base64 -b 3000 -i \"$0.png\"";
    let out = std::process::Command::new("/bin/sh").args(["-c", script, file]).output().unwrap();
    println!("TRIAL {name}: {}", String::from_utf8_lossy(&out.stderr).trim());
    for (nth, line) in String::from_utf8_lossy(&out.stdout).lines().enumerate() {
        println!("PICTURE {name}.png {nth} {line}");
    }
}

#[test]
fn pictures() {
    let folder =
        std::env::var("INSTA_PENDING_DIR").unwrap_or_else(|_| "/tmp".to_owned()) + "/trial";
    std::fs::create_dir_all(&folder).unwrap();
    for scale in [2_u16, 1] {
        let painter = Painter::new(f64::from(scale));
        let pixels = |points: u16| u32::from(points * scale);
        let screen = Screen {
            work_area: Rect { x: 0, y: 0, w: pixels(1440), h: pixels(860) },
            dpi_pct: 100 * scale,
        };
        for (name, state) in scenes() {
            let frame = layout(
                &state,
                Standing::Latest,
                &screen,
                WallTime(1_765_000_000_000_000),
                painter.text(),
            );
            let mut layers = Vec::new();
            for layer in [&frame.overlay, &frame.strip] {
                if layer.items.is_empty() {
                    continue;
                }
                match painter.paint(layer) {
                    Ok(rows) => layers.push((layer, rows)),
                    Err(error) => println!("TRIAL {name} at {scale}: {error}"),
                }
                for item in &layer.items {
                    if let Item::Text(text) = item {
                        let taken = painter.text().measure(
                            &text.content,
                            text.rect.w,
                            text.size,
                            text.weight,
                        );
                        println!(
                            "TRIAL {name} at {scale}: {:?} size {} max {} takes {taken:?}: {}",
                            text.rect, text.size, text.max_lines, text.content
                        );
                    }
                }
            }
            if !layers.is_empty() {
                let file = format!("{folder}/{name}-{scale}x");
                std::fs::write(format!("{file}.bmp"), bitmap(&layers)).unwrap();
                prints(&file, &format!("{name}-{scale}x"));
            }
        }
    }
    panic!("the trial's pictures are written");
}
