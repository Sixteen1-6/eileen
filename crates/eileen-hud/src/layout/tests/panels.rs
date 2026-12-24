//! The panels made mostly of text: the brain's notes, what Eileen learned and knows, a scenario
//! share's preview, a job's changes, a settings proposal, an error with its Fix button, the
//! about panel and a question from the user's own Claude session.

use eileen_contracts::config::DiffLine;
use eileen_contracts::hud::{Corner, Credit, HudInput, HudPanel, HudState, SettingsPanel};
use eileen_contracts::ids::{Personal, Untrusted};
use eileen_contracts::jobs::JobStatus;

use super::super::{Ctx, NORMAL, Scale, panel};
use super::{DESKTOP, NOW, frames, job, lay, state, within};
use crate::draw::{Frame, Item, Rect};
use crate::layout::{Screen, Standing};

/// A tall portrait monitor, where whole panels fit.
const PORTRAIT: Screen = Screen { work_area: Rect { x: 0, y: 0, w: 1440, h: 2520 }, dpi_pct: 100 };

const MARKDOWN: &str = "# The render\n\nIt finished in 4 minutes.\nThe file is in Videos.\n\n\
                        - 1080p, 24 fps\n* 312 MB\n\n```\nffprobe out.mp4\n```\n## Next\nSay \
                        \"play it\".";

fn markdown() -> HudPanel {
    HudPanel::Markdown(Untrusted::new(MARKDOWN.to_owned()))
}

fn learned() -> HudPanel {
    HudPanel::Learned {
        lines: vec![
            "Open the weekly report: opens Reports\\weekly.xlsx in Excel".to_owned(),
            "Render for YouTube: Resolve's YouTube 1080p preset".to_owned(),
        ],
    }
}

fn facts() -> HudPanel {
    HudPanel::Facts {
        lines: vec![
            Personal::new("Your sister is Ana".to_owned()),
            Personal::new("You prefer dark mode".to_owned()),
        ],
    }
}

fn scenario_preview() -> HudPanel {
    HudPanel::ScenarioPreview {
        files: vec!["scenario.toml".to_owned(), "input.jsonl".to_owned()],
        redactions: 3,
    }
}

fn settings() -> HudPanel {
    HudPanel::Settings(SettingsPanel {
        proposal: "prop_01K8ZQ3V2X4Y5Z6A7B8C9D0E01".parse().unwrap(),
        diff: vec![
            DiffLine {
                key: "hud.corner".to_owned(),
                from: Some("\"bottom_right\"".to_owned()),
                to: "\"top_left\"".to_owned(),
            },
            DiffLine { key: "hud.scale_pct".to_owned(), from: None, to: "125".to_owned() },
        ],
        confirm_sentence: "Move the HUD to the top left and make it a bit bigger?".to_owned(),
        needs_yes: true,
    })
}

fn error() -> HudPanel {
    HudPanel::Error {
        id: 7,
        sentence: "Resolve is not running, so I could not add the marker.".to_owned(),
        fix_label: Some("Open Resolve".to_owned()),
    }
}

fn about() -> HudPanel {
    let credit = |component: &str, licence: &str, attribution: &str| Credit {
        component: component.to_owned(),
        licence: licence.to_owned(),
        attribution: attribution.to_owned(),
    };
    HudPanel::About {
        version: "0.1.0".to_owned(),
        channel: "nightly".to_owned(),
        credits: vec![
            credit("Kokoro v1.0", "Apache-2.0", "hexgrad"),
            credit("Pocket TTS", "CC-BY-4.0", "Kyutai, Pocket TTS, licensed under CC BY 4.0"),
            credit("sherpa-onnx", "Apache-2.0", "k2-fsa"),
        ],
    }
}

fn session_question() -> HudPanel {
    HudPanel::SessionQuestion {
        id: 7,
        repo: Some(Personal::new("eileen".to_owned())),
        question: Untrusted::new("Should I keep the old config format as a fallback?".to_owned()),
    }
}

/// Every text panel, under a heading.
pub(super) fn all() -> Vec<(&'static str, HudPanel)> {
    vec![
        ("markdown", markdown()),
        ("learned", learned()),
        ("facts", facts()),
        ("scenario preview", scenario_preview()),
        (
            "diff",
            HudPanel::Diff {
                job: job(1, "fix the build", JobStatus::Completed).id,
                stat: "3 files changed, 41 insertions, 9 deletions".to_owned(),
                tests: "212 passed, 0 failed".to_owned(),
            },
        ),
        ("settings", settings()),
        ("error", error()),
        ("about", about()),
        ("session question", session_question()),
    ]
}

fn texts(frame: &Frame) -> Vec<&str> {
    super::parts::texts(&frame.strip.items)
}

#[test]
fn every_text_panel() {
    let cases: Vec<_> = all()
        .into_iter()
        .map(|(name, panel)| {
            let mut state = state(Corner::TopRight);
            state.jobs = vec![job(1, "fix the build", JobStatus::Completed)];
            state.panel = Some(panel);
            (name.to_owned(), lay(&state, &DESKTOP))
        })
        .collect();
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

#[test]
fn a_text_panel_takes_only_close_and_an_error_its_fix() {
    for (name, panel) in all() {
        for corner in [Corner::TopLeft, Corner::BottomRight] {
            let mut state = state(corner);
            state.panel = Some(panel.clone());
            let frame = lay(&state, &DESKTOP);
            let inputs: Vec<_> = frame.strip.hits().map(|(_, input)| input.clone()).collect();
            let mut expected = vec![HudInput::Mute, HudInput::DismissPanel];
            if name == "error" {
                expected.push(HudInput::Fix { error: 7 });
            }
            assert_eq!(inputs, expected, "{name}");
        }
    }
}

#[test]
fn an_error_s_fix_button_sends_its_id_under_a_plain_label() {
    let mut state = state(Corner::BottomRight);
    state.panel = Some(error());
    let frame = lay(&state, &DESKTOP);
    let fix = frame.strip.hits().find(|(_, input)| matches!(input, HudInput::Fix { .. }));
    let (rect, input) = fix.expect("an error with a fix has a Fix button");
    assert_eq!(input, &HudInput::Fix { error: 7 });
    assert_eq!(label_in(&frame, *rect).as_deref(), Some("Open Resolve"), "the fix's label");
    // A label from elsewhere is shown on one line, without hidden characters, at most 60 of them.
    let long = format!("Open\nRes\u{202e}olve {}", "again ".repeat(20));
    state.panel =
        Some(HudPanel::Error { id: 9, sentence: "No.".to_owned(), fix_label: Some(long) });
    let frame = lay(&state, &DESKTOP);
    let (rect, input) =
        frame.strip.hits().find(|(_, i)| matches!(i, HudInput::Fix { .. })).unwrap();
    assert_eq!(input, &HudInput::Fix { error: 9 });
    let label = label_in(&frame, *rect).unwrap();
    assert!(label.starts_with("Open Resolve again"), "{label}");
    assert!(label.chars().count() <= 60 && !label.contains('\n') && !label.contains('\u{202e}'));
    // A label with nothing to show still names the button.
    let blank = Some("\u{202e}\u{200b}\u{2800} ".to_owned());
    state.panel = Some(HudPanel::Error { id: 9, sentence: "No.".to_owned(), fix_label: blank });
    let frame = lay(&state, &DESKTOP);
    let (rect, _) = frame.strip.hits().find(|(_, i)| matches!(i, HudInput::Fix { .. })).unwrap();
    assert_eq!(label_in(&frame, *rect).as_deref(), Some("Fix"));
}

#[test]
fn a_short_work_area_keeps_the_fix_phrase_longer_than_the_button() {
    let mut state = state(Corner::TopLeft);
    state.panel = Some(error());
    let mut phrase_alone = false;
    for h in (80..400).step_by(2) {
        let screen = Screen { work_area: Rect { x: 0, y: 0, w: 1920, h }, dpi_pct: 100 };
        let frame = lay(&state, &screen);
        let phrase = texts(&frame).contains(&"Say \"fix it\" to run the fix.");
        let button = frame.strip.hits().any(|(_, input)| matches!(input, HudInput::Fix { .. }));
        assert!(phrase || !button, "{h}: the button never shows without the phrase");
        phrase_alone |= phrase && !button;
    }
    assert!(phrase_alone, "some work area shows the phrase and cuts the button");
}

/// The text drawn inside `button` on the strip.
fn label_in(frame: &Frame, button: Rect) -> Option<String> {
    frame.strip.items.iter().find_map(|item| {
        let Item::Text(text) = item else { return None };
        within(&text.rect, &button).then(|| text.content.clone())
    })
}

#[test]
fn markdown_keeps_headings_bullets_and_paragraphs() {
    let mut state = state(Corner::TopLeft);
    state.panel = Some(markdown());
    let frame = lay(&state, &DESKTOP);
    assert_eq!(
        texts(&frame)[2..],
        [
            "Close",
            "The render",
            "It finished in 4 minutes. The file is in Videos.",
            "\u{2022} 1080p, 24 fps",
            "\u{2022} 312 MB",
            "ffprobe out.mp4",
            "Next",
            "Say \"play it\".",
        ]
    );
}

#[test]
fn markdown_reads_fences_lists_underlines_and_rules() {
    let source = "Setup\n=====\n1. Open Resolve\n2) Add a marker\n+ plus item\n\n***\n\
                  ```\n# not a heading\n- not a bullet\n```\nDone\n---";
    let mut state = state(Corner::TopLeft);
    state.panel = Some(HudPanel::Markdown(Untrusted::new(source.to_owned())));
    let frame = lay(&state, &DESKTOP);
    assert_eq!(
        texts(&frame)[3..],
        [
            "Setup",
            "1. Open Resolve",
            "2) Add a marker",
            "\u{2022} plus item",
            "# not a heading",
            "- not a bullet",
            "Done",
        ]
    );
}

#[test]
fn a_long_markdown_part_is_cut_to_a_bound() {
    let source = "- a point\n".repeat(6_000);
    let mut state = state(Corner::TopLeft);
    state.panel = Some(HudPanel::Markdown(Untrusted::new(source)));
    let frame = lay(&state, &PORTRAIT);
    let texts = texts(&frame);
    let points = texts.iter().filter(|text| **text == "\u{2022} a point").count();
    assert_eq!(points, 64, "the bound");
    assert_eq!(texts.last(), Some(&"The rest was cut."), "{texts:?}");

    // A paragraph ending at the bound and a heading after it still keep to the bound.
    let source = format!("{}a paragraph\n# A heading\n", "- a point\n".repeat(63));
    state.panel = Some(HudPanel::Markdown(Untrusted::new(source)));
    let texts = self::texts(&lay(&state, &PORTRAIT)).len();
    assert_eq!(texts, 3 + 64 + 1, "Listening, title, Close, 64 blocks and the cut line");

    // Only blank lines and a closing fence after the bound: nothing was cut.
    let source = format!("{}\n\n```\n\n", "- a point\n".repeat(64));
    state.panel = Some(HudPanel::Markdown(Untrusted::new(source)));
    let frame = lay(&state, &PORTRAIT);
    assert!(!self::texts(&frame).contains(&"The rest was cut."));

    // On a smaller screen the panel's own fitting cuts it further and counts the rows.
    let frame = lay(&state, &DESKTOP);
    let texts = self::texts(&frame);
    assert!(texts.last().is_some_and(|text| text.ends_with("more rows did not fit")), "{texts:?}");
}

#[test]
fn a_diff_names_its_job_or_says_a_job() {
    let mut state = state(Corner::TopRight);
    let id = job(1, "fix the build", JobStatus::Completed).id;
    let diff = HudPanel::Diff { job: id, stat: String::new(), tests: String::new() };
    state.panel = Some(diff);
    assert!(texts(&lay(&state, &DESKTOP)).contains(&"Changes: a job"));
    state.jobs = vec![job(1, "fix the build", JobStatus::Completed)];
    assert!(texts(&lay(&state, &DESKTOP)).contains(&"Changes: fix the build"));
}

#[test]
fn errors_and_questions_say_how_to_answer_by_voice() {
    let mut state = state(Corner::BottomLeft);
    state.panel = Some(error());
    assert!(texts(&lay(&state, &DESKTOP)).contains(&"Say \"fix it\" to run the fix."));
    let no_fix = HudPanel::Error { id: 8, sentence: "No fix.".to_owned(), fix_label: None };
    state.panel = Some(no_fix);
    let frame = lay(&state, &DESKTOP);
    assert!(!texts(&frame).iter().any(|text| text.contains("fix it")));
    assert!(!frame.strip.hits().any(|(_, input)| matches!(input, HudInput::Fix { .. })));
    state.panel = Some(session_question());
    let frame = lay(&state, &DESKTOP);
    assert!(texts(&frame).contains(&"Your Claude session asks"));
    assert!(texts(&frame).contains(&"In eileen"));
    assert!(texts(&frame).contains(&"Answer by voice."));
    state.panel = Some(settings());
    assert!(texts(&lay(&state, &DESKTOP)).contains(&"Say yes to apply it."));
}

#[test]
fn a_panel_debug_leaves_its_text_out() {
    let ctx = Ctx { scale: Scale(10_000), theme: &NORMAL, standing: Standing::Latest, now: NOW };
    for open in [facts(), HudPanel::Machine(super::machine::owners_shape()), session_question()] {
        let built = panel::build(&open, &[], 10_000, ctx).unwrap();
        let debug = format!("{built:?}");
        for personal in ["Ana", "Sam's headphones", "eileen", "config format"] {
            assert!(!debug.contains(personal), "{debug}");
        }
        assert!(debug.contains("chars: "), "{debug}");
    }
}

#[test]
fn text_panels_stay_on_the_strip() {
    let long = "word ".repeat(13_000);
    let mut panels: Vec<_> = all().into_iter().map(|(_, panel)| panel).collect();
    panels.push(HudPanel::Markdown(Untrusted::new(long.clone())));
    panels.push(HudPanel::SessionQuestion {
        id: 1,
        repo: Some(Personal::new(long.clone())),
        question: Untrusted::new(long),
    });
    stay_on_the_strip(&panels);
}

/// Lays out each panel on four work areas, in every corner, at three scales and in both themes,
/// and checks what [`stays_on_the_strip`] checks.
pub(super) fn stay_on_the_strip(panels: &[HudPanel]) {
    for panel in panels {
        stays_on_the_strip(|state| state.panel = Some(panel.clone()));
    }
}

/// Lays out the base state with `set` applied on four work areas, in every corner, at three
/// scales and in both themes, and checks that every item stays on the strip, the strip stays in
/// the work area, and no two hit areas overlap.
pub(super) fn stays_on_the_strip(set: impl Fn(&mut HudState)) {
    let screens = [
        DESKTOP,
        Screen { work_area: Rect { x: -1366, y: 0, w: 1366, h: 728 }, dpi_pct: 175 },
        Screen { work_area: Rect { x: 0, y: 0, w: 200, h: 600 }, dpi_pct: 100 },
        Screen { work_area: Rect { x: 0, y: 0, w: 640, h: 90 }, dpi_pct: 200 },
    ];
    let corners = [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight];
    for screen in screens {
        for corner in corners {
            for (scale_pct, high_contrast) in [(50, false), (100, true), (300, false)] {
                let mut state = state(corner);
                state.layout.scale_pct = scale_pct;
                state.layout.high_contrast = high_contrast;
                set(&mut state);
                let frame = lay(&state, &screen);
                let case = format!("{corner:?} {scale_pct}% on {screen:?}");
                let strip = &frame.strip;
                assert!(within(&strip.bounds, &screen.work_area), "{case}");
                for item in &strip.items {
                    assert!(within(item.rect(), &strip.bounds), "{case}: {item:?}");
                }
                let hits: Vec<_> = strip.hits().map(|(rect, _)| rect).collect();
                for (i, a) in hits.iter().enumerate() {
                    for b in &hits[i + 1..] {
                        assert!(!super::overlaps(a, b), "{case}: one click, two inputs");
                    }
                }
            }
        }
    }
}
