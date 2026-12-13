//! What was heard and what Eileen says, the conversation ring, the lease, the input lock, the
//! live thumbnail and the suggestions.

use eileen_contracts::hud::{Corner, HeardLine, HudInput, HudLease, MicState};
use eileen_contracts::ids::TurnId;
use eileen_contracts::jobs::JobStatus;

use super::super::{INNER, TEXT, lines_for, per_line, tail};
use super::{DESKTOP, LAPTOP, approval, frames, greyed, job, lay, state, watched};
use crate::draw::{Frame, Item, Rect, Rgba};

/// Words heard and addressed to Eileen, final or not.
fn heard(words: &str, is_final: bool, addressed: Option<bool>) -> HeardLine {
    HeardLine { is_final, addressed, ..greyed(words) }
}

#[test]
fn heard_words_and_the_reply_sit_by_the_mic() {
    let mut cases = Vec::new();
    for corner in [Corner::BottomRight, Corner::TopLeft] {
        let mut state = state(corner);
        state.mic = MicState::Hearing { level_pct: 40 };
        state.heard = Some(heard("open the file I was working on", false, None));
        cases.push((format!("{corner:?} while hearing"), lay(&state, &DESKTOP)));
        state.mic = MicState::Listening;
        state.conversation = Some(45);
        state.heard = Some(heard("open the file I was working on", true, Some(true)));
        state.speaking = Some("Opening the Resolve project you had open last night.".to_owned());
        cases.push((format!("{corner:?} answering, window open"), lay(&state, &DESKTOP)));
        state.heard = Some(greyed("want coffee?"));
        state.speaking = None;
        cases.push((format!("{corner:?} with words not for Eileen"), lay(&state, &DESKTOP)));
    }
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

#[test]
fn the_lease_the_input_lock_the_thumbnail_and_suggestions() {
    let mut cases = Vec::new();
    let mut state = state(Corner::BottomRight);
    state.jobs = vec![job(1, "fix the face", JobStatus::Running)];
    state.input_lock = Some("fix the face".to_owned());
    state.lease = Some(HudLease::Active { job: state.jobs[0].id, seconds_left: 3 });
    cases.push(("a job holds the screen".to_owned(), lay(&state, &DESKTOP)));
    state.lease = Some(HudLease::TookOver { job: state.jobs[0].id });
    state.input_lock = None;
    state.jobs[0].paused = true;
    cases.push(("the user took over".to_owned(), lay(&state, &DESKTOP)));
    state.lease = None;
    state.jobs[0].paused = false;
    state.watch = Some(watched());
    state.suggestions = vec!["make it brighter".to_owned(), "go to 3:20".to_owned()];
    cases.push(("watching a window, with suggestions".to_owned(), lay(&state, &DESKTOP)));
    state.layout.scale_pct = 150;
    cases.push(("the same at 150% on the laptop".to_owned(), lay(&state, &LAPTOP)));
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

/// The strip's inputs other than the mic button, with their rectangles.
fn controls(frame: &Frame) -> Vec<(Rect, HudInput)> {
    let hits = frame.strip.hits().filter(|(_, input)| **input != HudInput::ToggleMute);
    hits.map(|(rect, input)| (*rect, input.clone())).collect()
}

#[test]
fn only_words_not_for_eileen_take_a_click() {
    let turn = TurnId::from_parts(7, 3);
    let mut state = state(Corner::TopRight);
    for addressed in [None, Some(true)] {
        state.heard = Some(heard("turn it up", true, addressed));
        assert_eq!(controls(&lay(&state, &DESKTOP)), [], "{addressed:?}");
    }
    state.heard = Some(greyed("want coffee?"));
    let frame = lay(&state, &DESKTOP);
    let [(rect, input)] = controls(&frame).try_into().unwrap();
    assert_eq!(input, HudInput::RunHeardLine { turn });
    let tap = frame.strip.items.iter().filter(|item| matches!(item, Item::Text(_)));
    let covered = tap.filter(|item| super::within(item.rect(), &rect)).count();
    assert_eq!(covered, 2, "the hit covers the words and the hint");
}

#[test]
fn streaming_words_never_move_a_button() {
    for corner in [Corner::BottomRight, Corner::TopLeft] {
        let mut state = state(corner);
        state.approvals = vec![approval(1, "Send the email to Sam")];
        state.jobs = vec![
            job(1, "fix the face", JobStatus::Running),
            job(2, "summarise the thread", JobStatus::Queued),
        ];
        state.lease = Some(HudLease::TookOver { job: state.jobs[0].id });
        let quiet = controls(&lay(&state, &DESKTOP));
        let long = "and then we could go to the place by the river after lunch ".repeat(3);
        for heard in [heard("and then", false, None), heard(&long, false, None), greyed(&long)] {
            state.heard = Some(heard);
            let mut buttons = controls(&lay(&state, &DESKTOP));
            buttons.retain(|(_, input)| !matches!(input, HudInput::RunHeardLine { .. }));
            assert_eq!(buttons, quiet, "{corner:?}");
        }
    }
}

#[test]
fn turning_the_transcript_off_hides_what_was_heard() {
    let mut state = state(Corner::BottomLeft);
    let without = lay(&state, &DESKTOP);
    state.heard = Some(greyed("want coffee?"));
    state.layout.show_transcript = false;
    assert_eq!(lay(&state, &DESKTOP), without);
}

#[test]
fn long_live_words_keep_their_newest_part() {
    let words = "one two three four five six seven eight nine ten eleven twelve ".repeat(3);
    let mut state = state(Corner::BottomRight);
    state.heard = Some(heard(words.trim_end(), false, None));
    let frame = lay(&state, &DESKTOP);
    let shown = super::parts::texts(&frame.strip.items)
        .into_iter()
        .find(|text| text.ends_with("eleven twelve"))
        .unwrap();
    assert!(shown.starts_with('\u{2026}'), "{shown}");
    assert_eq!(shown.chars().count(), 2 * per_line(INNER, TEXT));

    state.heard = Some(greyed(words.trim_end()));
    let frame = lay(&state, &DESKTOP);
    let texts = super::parts::texts(&frame.strip.items);
    assert!(texts.contains(&words.trim_end()), "a final line keeps its start: {texts:?}");
}

#[test]
fn the_estimate_counts_characters_not_bytes() {
    assert_eq!(per_line(INNER, TEXT), 36);
    assert_eq!(lines_for("", INNER, TEXT, 3), 1);
    assert_eq!(lines_for(&"a".repeat(36), INNER, TEXT, 3), 1);
    assert_eq!(lines_for(&"a".repeat(37), INNER, TEXT, 3), 2);
    assert_eq!(lines_for(&"é".repeat(36), INNER, TEXT, 3), 1, "two bytes each, one character");
    assert_eq!(lines_for(&"a".repeat(500), INNER, TEXT, 3), 3);
    assert_eq!(lines_for("a", 0, 0, 0), 1, "a zero box still takes a line");
    assert_eq!(tail("short", INNER, TEXT, 2), "short");
    let cut = tail(&"é".repeat(100), INNER, TEXT, 1);
    assert_eq!(cut, format!("\u{2026}{}", "é".repeat(35)));
}

#[test]
fn the_ring_shows_only_while_the_conversation_window_is_open() {
    let ring = |frame: &Frame| {
        frame
            .strip
            .items
            .iter()
            .any(|item| matches!(item, Item::Stroke { rect, .. } if rect.w == rect.h))
    };
    let mut state = state(Corner::BottomRight);
    assert!(!ring(&lay(&state, &DESKTOP)));
    state.conversation = Some(0);
    assert!(ring(&lay(&state, &DESKTOP)));

    // In high contrast every button has a white border; the ring replaces it with the accent.
    state.layout.high_contrast = true;
    let frame = lay(&state, &DESKTOP);
    let edges: Vec<_> = frame
        .strip
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Stroke { rect, colour, .. } if rect.w == rect.h => Some(*colour),
            Item::Stroke { .. }
            | Item::Fill { .. }
            | Item::Text(_)
            | Item::Icon { .. }
            | Item::Thumbnail { .. }
            | Item::Image { .. }
            | Item::Hit { .. }
            | Item::ConsentToggle { .. } => None,
        })
        .collect();
    assert_eq!(edges, [Rgba([0, 255, 255, 255])]);
    state.conversation = None;
    let frame = lay(&state, &DESKTOP);
    assert!(frame.strip.items.iter().any(|item| matches!(
        item,
        Item::Stroke { rect, colour: Rgba([255, 255, 255, 255]), .. } if rect.w == rect.h
    )));
}

#[test]
fn after_a_takeover_continue_resumes_the_desktop_jobs() {
    let mut state = state(Corner::BottomLeft);
    state.jobs = vec![job(1, "fix the face", JobStatus::Running)];
    state.lease = Some(HudLease::Active { job: state.jobs[0].id, seconds_left: 3 });
    assert_eq!(controls(&lay(&state, &DESKTOP)), [], "a countdown takes no click");
    state.lease = Some(HudLease::TookOver { job: state.jobs[0].id });
    let inputs: Vec<_> = controls(&lay(&state, &DESKTOP)).into_iter().map(|(_, i)| i).collect();
    assert_eq!(inputs, [HudInput::ContinueDesktopJobs]);
    let frame = lay(&state, &DESKTOP);
    assert!(super::parts::texts(&frame.strip.items).contains(&"fix the face is paused"));

    state.jobs.clear();
    let frame = lay(&state, &DESKTOP);
    assert!(super::parts::texts(&frame.strip.items).contains(&"A job is paused"), "unknown job");
}

#[test]
fn the_thumbnail_fills_the_strip_at_sixteen_by_nine() {
    let mut state = state(Corner::TopLeft);
    state.watch = Some(watched());
    for (screen, scale_pct) in [(DESKTOP, 100), (LAPTOP, 175)] {
        state.layout.scale_pct = scale_pct;
        let frame = lay(&state, &screen);
        let pad = (8 * u32::from(scale_pct) * u32::from(screen.dpi_pct) + 5_000) / 10_000;
        let [thumbnail] = frame
            .strip
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Thumbnail { rect, hwnd } => Some((*rect, *hwnd)),
                Item::Image { .. }
                | Item::Fill { .. }
                | Item::Stroke { .. }
                | Item::Text(_)
                | Item::Icon { .. }
                | Item::Hit { .. }
                | Item::ConsentToggle { .. } => None,
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let (rect, hwnd) = thumbnail;
        assert_eq!(hwnd, 0x0004_0A2C);
        let bounds = frame.strip.bounds;
        assert_eq!(rect.x - bounds.x, i32::try_from(pad).unwrap(), "{rect:?} in {bounds:?}");
        assert_eq!(rect.w, bounds.w - 2 * pad, "across the strip's inner width");
        let wanted = rect.w * 9 / 16;
        assert!(rect.h.abs_diff(wanted) <= 2, "{rect:?} at {scale_pct}%");
        assert!(frame.overlay.items.iter().all(|item| !matches!(item, Item::Thumbnail { .. })));
    }
}
