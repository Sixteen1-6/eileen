//! The panels made mostly of text: the brain's notes, what Eileen learned and knows, a scenario
//! share's preview, a job's changes, a settings proposal, an error with its Fix button, the
//! about panel, a question from the user's own Claude session and what the bypass mode let through.

use std::collections::BTreeSet;

use eileen_contracts::config::DiffLine;
use eileen_contracts::hud::{Corner, Credit, HudInput, HudPanel, HudState, SettingsPanel};
use eileen_contracts::ids::{Personal, Untrusted};
use eileen_contracts::jobs::JobStatus;

use super::super::panel;
use super::whole::whole;
use super::{DESKTOP, all_in_place, ctx, frames, job, lay, read, state, turned, within};
use crate::draw::{Frame, Item, Rect, Weight};
use crate::layout::Screen;
use crate::text::FixedWidth;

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
        ("bypassed", super::bypass::list()),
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
    assert_eq!(said_in(&frame, *rect), ["Open Resolve"], "the fix's label");
    // A label from elsewhere is shown whole, on the lines it needs.
    let long = format!("Open\nResolve{}", " again".repeat(15));
    let fix_label = Some(long.clone());
    state.panel = Some(HudPanel::Error { id: 9, sentence: "No.".to_owned(), fix_label });
    let frame = lay(&state, &DESKTOP);
    let (rect, input) =
        frame.strip.hits().find(|(_, i)| matches!(i, HudInput::Fix { .. })).unwrap();
    assert_eq!(input, &HudInput::Fix { error: 9 });
    assert_eq!(said_in(&frame, *rect), [long]);
    // A label with nothing to show still names the button.
    let blank = Some("\u{200b}\u{2800} ".to_owned());
    state.panel = Some(HudPanel::Error { id: 9, sentence: "No.".to_owned(), fix_label: blank });
    let frame = lay(&state, &DESKTOP);
    let (rect, _) = frame.strip.hits().find(|(_, i)| matches!(i, HudInput::Fix { .. })).unwrap();
    assert_eq!(said_in(&frame, *rect), ["Fix"]);
}

#[test]
fn a_fix_s_button_is_on_the_page_of_the_phrase_that_runs_it() {
    let sentence = "Resolve is not running, so I could not add the marker. ".repeat(12);
    let panel = HudPanel::Error { id: 7, sentence, fix_label: Some("Open Resolve".to_owned()) };
    let state = HudState { panel: Some(panel), ..state(Corner::TopLeft) };
    let mut counts = BTreeSet::new();
    for h in 260..640 {
        let screen = Screen { work_area: Rect { x: 0, y: 0, w: 1920, h }, dpi_pct: 100 };
        let pages = read(&state, &screen);
        let last = pages.last().unwrap();
        assert!(texts(last).contains(&"Say \"fix it\" to run the fix."), "{h}");
        assert!(last.strip.hits().any(|(_, input)| matches!(input, HudInput::Fix { .. })), "{h}");
        counts.insert(pages.len());
    }
    assert!(counts.contains(&1) && counts.last() > Some(&3), "{counts:?}");
}

/// The texts drawn inside `button` on the strip, in the order they are drawn.
pub(super) fn said_in(frame: &Frame, button: Rect) -> Vec<&str> {
    let items = frame.strip.items.iter().filter(|item| within(item.rect(), &button));
    items
        .filter_map(
            |item| if let Item::Text(text) = item { Some(text.content.as_str()) } else { None },
        )
        .collect()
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
    let tall = Screen { work_area: Rect { x: 0, y: 0, w: 1440, h: 30_000 }, dpi_pct: 100 };
    let said = |source: String| {
        let panel = Some(HudPanel::Markdown(Untrusted::new(source)));
        let frame = lay(&HudState { panel, ..state(Corner::TopLeft) }, &tall);
        texts(&frame).into_iter().map(str::to_owned).collect::<Vec<_>>()
    };
    let points = |said: &[String]| said.iter().filter(|text| *text == "\u{2022} a point").count();
    let texts = said("- a point\n".repeat(6_000));
    assert_eq!(points(&texts), 1_000, "the bound");
    assert_eq!(texts.last().unwrap(), "The rest was cut.");

    // A paragraph ending at the bound and a heading after it still keep to the bound.
    let texts = said(format!("{}a paragraph\n# A heading\n", "- a point\n".repeat(999)));
    assert_eq!(texts.len(), 3 + 1_000 + 1, "Listening, title, Close, the blocks and the cut line");

    // Only blank lines and a closing fence after the bound: nothing was cut.
    let texts = said(format!("{}\n\n```\n\n", "- a point\n".repeat(1_000)));
    assert_eq!(points(&texts), 1_000);
    assert!(!texts.iter().any(|text| text == "The rest was cut."));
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
fn a_heading_with_more_lines_than_one_has_is_a_text_and_loses_nothing() {
    // Four lines of 42 characters, and one more.
    for (title, is_heading) in [("x".repeat(168), true), ("x".repeat(169), false)] {
        for source in [format!("{title}\n---\nand more"), format!("# {title}\nand more")] {
            let mut state = state(Corner::TopLeft);
            state.panel = Some(HudPanel::Markdown(Untrusted::new(source.clone())));
            let frame = lay(&state, &DESKTOP);
            let shows = whole(&frame, &title).unwrap();
            let expected = if is_heading { Weight::Bold } else { Weight::Regular };
            assert_eq!(shows.weight, expected, "{source}");
        }
    }
}

#[test]
fn a_panel_debug_leaves_its_text_out() {
    let machine = HudPanel::Machine(super::machine::owners_shape());
    let state = state(Corner::TopLeft);
    for open in [facts(), machine, session_question(), super::bypass::list()] {
        let ctx = ctx(&FixedWidth);
        let built = panel::build(&open, &state, ctx).fit(10_000, ctx);
        let debug = format!("{built:?}");
        for personal in ["Ana", "Sam", "eileen", "config format", "fix the build"] {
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

/// The most pages that [`stays_on_the_strip`] looks at.
const PAGES: usize = 12;

/// Lays out the base state with `set` applied on four work areas, in every corner, at three
/// scales and in both themes, and checks that everything on its first pages is where it belongs.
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
                for (at, page) in turned(&state, &screen).take(PAGES).enumerate() {
                    let case = format!("{corner:?} {scale_pct}% on {screen:?}, page {at}");
                    all_in_place(&page, &screen, &case);
                }
            }
        }
    }
}
