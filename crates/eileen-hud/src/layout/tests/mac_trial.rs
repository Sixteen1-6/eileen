//! TRIAL, never merged: pictures of a few scenes, drawn on a real Mac.

use eileen_contracts::hud::{Corner, HudJob, HudPanel, HudState, MicState};
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::JobStatus;
use eileen_hud_mac::testing::Painter;

use super::{NOW, all_on, approval, bypass, click_only, job, state};
use crate::draw::{Frame, Item, Layer, Rect};
use crate::layout::{Screen, Standing, layout, while_hidden};
use crate::pages::Pages;

fn scenes() -> Vec<(&'static str, HudState)> {
    let base = || {
        let mut state = state(Corner::BottomRight);
        state.layout.opacity_pct = 95;
        state
    };
    let mut scenes: Vec<(&str, HudState)> = Vec::new();

    let mut working = base();
    working.indicators.bypass = Some(bypass::for_a_task());
    working.speaking = Some("I started the render. It should take about four minutes.".to_owned());
    working.jobs = vec![
        HudJob {
            pct: Some(38),
            line: Some(Untrusted::new("Rendering frame 1,204 of 3,150".to_owned())),
            focus: true,
            ..job(1, "Short version", JobStatus::Running)
        },
        job(3, "Rename the photos", JobStatus::Queued),
    ];
    scenes.push(("bar", working));

    let mut list = base();
    list.indicators.bypass = Some(bypass::on(&[("everything on this computer", None)], 12));
    list.panel = Some(bypass::list());
    scenes.push(("list", list));

    let mut asks = base();
    let words = (1..=40)
        .map(|nth| format!("Delete the folder old-preview-{nth}. "))
        .collect::<Vec<_>>()
        .concat();
    asks.approvals = vec![
        approval(1, words.trim_end()),
        click_only(2, "Run a script in the folder api: npm test"),
    ];
    scenes.push(("question", asks));

    let mut reads = base();
    let words = (1..=90)
        .map(|nth| format!("- the test number {nth} passed\n"))
        .collect::<Vec<_>>()
        .concat();
    reads.panel = Some(HudPanel::Markdown(Untrusted::new(words)));
    scenes.push(("reads", reads));

    let mut settings = base();
    settings.panel = Some(HudPanel::CommonSettings);
    scenes.push(("settings", settings));

    let mut muted = base();
    muted.mic = MicState::Muted;
    muted.indicators = all_on();
    scenes.push(("muted", muted));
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

fn draws(painter: &Painter, frame: &Frame, folder: &str, name: &str) {
    let mut layers = Vec::new();
    for layer in [&frame.overlay, &frame.strip] {
        if layer.items.is_empty() {
            continue;
        }
        match painter.paint(layer) {
            Ok(rows) => layers.push((layer, rows)),
            Err(error) => println!("TRIAL {name}: {error}"),
        }
        for item in &layer.items {
            if let Item::Text(text) = item {
                let words: String = text.content.chars().take(60).collect();
                println!(
                    "TRIAL {name}: {:?} size {} max {}: {words}",
                    text.rect, text.size, text.max_lines
                );
            }
        }
    }
    let file = format!("{folder}/{name}");
    std::fs::write(format!("{file}.bmp"), bitmap(&layers)).unwrap();
    prints(&file, name);
}

#[test]
fn pictures() {
    let folder = std::env::temp_dir().join("eileen-hud-pictures");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.to_str().unwrap();
    let painter = Painter::new(2.0);
    let work_area = Rect { x: 0, y: 0, w: 2 * 1512, h: 2 * 870 };
    let screen = Screen { work_area, dpi_pct: 200 };
    for (name, state) in scenes() {
        let mut pages = Pages::default();
        for page in 1.. {
            let frame = layout(&state, Standing::Latest, &screen, NOW, painter.text(), pages);
            let next = frame.strip.turns().find(|(_, turn)| turn.next).map(|(_, turn)| *turn);
            if page <= 2 || next.is_none() {
                draws(&painter, &frame, folder, &format!("{name}-{page}"));
            }
            let Some(next) = next else { break };
            pages.turn(next);
        }
        if let Some(frame) = while_hidden(&state, Standing::Latest, &screen, NOW, painter.text()) {
            draws(&painter, &frame, folder, &format!("{name}-hidden"));
        }
    }
    panic!("the trial's pictures are written");
}
