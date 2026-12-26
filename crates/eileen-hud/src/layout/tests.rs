use std::fmt::Write as _;
use std::iter::successors;

use eileen_contracts::bus::{HudOnlyReason, VoiceApproval};
use eileen_contracts::hud::{
    Corner, HeardLine, HudApproval, HudInput, HudJob, HudLayout, HudLease, HudPanel, HudState,
    HudWatch, Indicators, MicState, MuteMark,
};
use eileen_contracts::ids::{CallId, Personal, TurnId, Untrusted, WallTime};
use eileen_contracts::jobs::{JobStatus, Tier};

use super::{BUTTON, Ctx, NORMAL, OPACITY_RANGE, SCALE_RANGE, Scale, Screen, Standing, layout};
use crate::draw::snapshot::render;
use crate::draw::{Frame, Item, Keep, Rect, Text, Weight};
use crate::pages::{Pages, Turn};
use crate::text::{FixedWidth, TextMeasure};

mod access;
mod answers;
mod bypass;
mod first_run;
mod intent;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod mac;
mod machine;
mod notices;
mod pages;
mod panels;
mod parts;
mod picks;
mod questions;
mod readable;
mod room;
mod routes;
mod settings;
mod speech;
mod strip_buttons;
mod time;
mod whole;
mod words;

/// The HUD's clock in every test.
const NOW: WallTime = WallTime(1_765_000_000_000_000);

/// Lays out a frame at [`NOW`], from the last state the core sent.
fn lay(state: &HudState, screen: &Screen) -> Frame {
    layout(state, Standing::Latest, screen, NOW, &FixedWidth, Pages::default())
}

/// Every page of a question and then of the open panel, each turned to by the "Next" under the one
/// before it, or the one frame of a strip on which everything shows whole.
fn read(state: &HudState, screen: &Screen) -> Vec<Frame> {
    turned(state, screen).collect()
}

/// The pages that [`read`] gives, one at a time, for a text that has too many to lay out all.
fn turned(state: &HudState, screen: &Screen) -> impl Iterator<Item = Frame> {
    let mut at = Pages::default();
    successors(Some(lay(state, screen)), move |page| {
        at.turn(turn(page, true)?);
        Some(lay_at(state, screen, at))
    })
}

/// Lays out the pages that `at` names.
fn lay_at(state: &HudState, screen: &Screen, at: Pages) -> Frame {
    layout(state, Standing::Latest, screen, NOW, &FixedWidth, at)
}

/// The pages after one turn from the first ones.
fn after(turn: Turn) -> Pages {
    let mut pages = Pages::default();
    pages.turn(turn);
    pages
}

/// What turns the page of the first long text on the strip that has a next one, or one before it.
fn turn(frame: &Frame, next: bool) -> Option<Turn> {
    frame.strip.turns().map(|(_, turn)| *turn).find(|turn| turn.next == next)
}

/// What the parts of a frame are built with, at 100 percent.
fn ctx(text: &dyn TextMeasure) -> Ctx<'_> {
    let scale = Scale::new(100, &DESKTOP, BUTTON);
    let pages = Pages::default();
    Ctx { scale, theme: &NORMAL, standing: Standing::Latest, now: NOW, pages, text }
}

/// Whether the box has room for every line of the text, by the engine that [`lay`] asks.
fn shows_whole(text: &Text) -> bool {
    let extent = FixedWidth.measure(&text.content, text.rect.w, text.size, text.weight).unwrap();
    extent.lines <= text.max_lines
}

/// An approval answered by its action word, 12 s left to say it, declining 40 s from [`NOW`].
fn approval(n: u8, summary: &str) -> HudApproval {
    HudApproval {
        id: format!("appr_01K8ZQ3V2X4Y5Z6A7B8C9D0E{n:02}").parse().unwrap(),
        summary: summary.to_owned(),
        tier: Tier::Consequential,
        seconds_left_voice: Some(12),
        deadline: WallTime(NOW.0 + 40_000_000),
        voice: VoiceApproval::ActionWord { word: "send".to_owned(), speaker_match_required: true },
    }
}

/// An approval only a click can answer.
fn click_only(n: u8, summary: &str) -> HudApproval {
    HudApproval {
        tier: Tier::Reversible,
        seconds_left_voice: None,
        voice: VoiceApproval::HudOnly { reason: HudOnlyReason::RunsCode },
        ..approval(n, summary)
    }
}

/// A job with an ordinal, running, no progress, not in focus.
fn job(n: u8, name: &str, status: JobStatus) -> HudJob {
    HudJob {
        id: format!("job_01K8ZQ3V2X4Y5Z6A7B8C9D0E{n:02}").parse().unwrap(),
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

/// Words heard but not for Eileen, which a tap runs.
fn greyed(words: &str) -> HeardLine {
    HeardLine {
        text: Personal::new(words.to_owned()),
        is_final: true,
        addressed: Some(false),
        turn: TurnId::from_parts(7, 3),
    }
}

/// A watched window.
fn watched() -> HudWatch {
    HudWatch { hwnd: 0x0004_0A2C, label: "DaVinci Resolve".to_owned() }
}

/// Everything at once: eight jobs, two of them queued, four approvals (more than the strip
/// shows), a greyed heard line, an open conversation window, a long reply, the user's takeover,
/// the input lock, a watched window, a short note, three suggestions, the machine panel and the
/// chip.
fn crowded(corner: Corner) -> HudState {
    let mut state = state(corner);
    state.conversation = Some(30);
    state.heard = Some(greyed(&"want coffee before the meeting ".repeat(4)));
    state.speaking = Some("I started the render. ".repeat(8));
    state.input_lock = Some("a job".to_owned());
    state.watch = Some(watched());
    state.hint = Some("Also looked up lunch prices.".to_owned());
    state.suggestions = ["pause", "go to 3:20", "what can you do here"].map(str::to_owned).into();
    state.approvals = (1..=4).map(|n| approval(n, "Send the email to Sam")).collect();
    state.jobs = (1..=8)
        .map(|n| {
            let status = if n % 4 == 0 { JobStatus::Queued } else { JobStatus::Running };
            HudJob {
                pct: Some(n * 10),
                line: Some(Untrusted::new("a line".to_owned())),
                ..job(n, "a job", status)
            }
        })
        .collect();
    state.lease = Some(HudLease::TookOver { job: state.jobs[0].id });
    state.panel = Some(HudPanel::Machine(machine::owners_shape()));
    state.indicators.machine = Some(machine::chip());
    state
}

/// A 1080p monitor at 100 percent with the taskbar at the bottom.
const DESKTOP: Screen = Screen { work_area: Rect { x: 0, y: 0, w: 1920, h: 1040 }, dpi_pct: 100 };

/// A second monitor to the right, at 150 percent.
const LAPTOP: Screen = Screen { work_area: Rect { x: 1920, y: 0, w: 2880, h: 1560 }, dpi_pct: 150 };

fn state(corner: Corner) -> HudState {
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
        hint: None,
        suggestions: Vec::new(),
        first_run: None,
        indicators: Indicators::default(),
    }
}

fn all_on() -> Indicators {
    Indicators {
        learning: true,
        recording: true,
        off_the_record: true,
        plan_usage_pct: Some(95),
        brain_warming: true,
        rendering_voice: true,
        desktop_jobs_paused: true,
        machine: None,
        go_back: None,
        save_test: None,
        name_needed: None,
        bypass: None,
        turned: None,
    }
}

const CORNERS: [Corner; 4] =
    [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight];

fn mic_states() -> [MicState; 6] {
    [
        MicState::LoadingSpeech,
        MicState::Listening,
        MicState::Hearing { level_pct: 62 },
        MicState::Muted,
        MicState::Dictating { target: "Notepad".to_owned() },
        MicState::SpeechRestarting,
    ]
}

/// Several frames in one snapshot, each under a heading.
fn frames<'a>(cases: impl IntoIterator<Item = (String, &'a Frame)>) -> String {
    let mut out = String::new();
    for (heading, frame) in cases {
        writeln!(out, "# {heading}\n{}", render(frame)).unwrap();
    }
    out
}

#[test]
fn the_strip_sits_in_each_corner_and_scales_with_dpi() {
    let mut cases = Vec::new();
    for corner in CORNERS {
        cases.push((format!("{corner:?} on the desktop"), lay(&state(corner), &DESKTOP)));
    }
    let mut big = state(Corner::BottomRight);
    big.layout.scale_pct = 150;
    cases.push(("BottomRight at 150% on the laptop at 150% DPI".to_owned(), lay(&big, &LAPTOP)));
    big.layout.corner = Corner::TopLeft;
    big.layout.scale_pct = 75;
    cases.push(("TopLeft at 75% on the laptop".to_owned(), lay(&big, &LAPTOP)));
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

#[test]
fn every_mic_state_has_its_icon_label_and_colour() {
    let cases: Vec<_> = mic_states()
        .into_iter()
        .map(|mic| {
            let mut state = state(Corner::BottomRight);
            state.mic = mic.clone();
            state.mute.epoch = 7;
            (format!("{mic:?}"), lay(&state, &DESKTOP))
        })
        .collect();
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

#[test]
fn an_out_of_date_display_says_so_and_claims_nothing_about_the_mic() {
    let mut frames = Vec::new();
    for mic in mic_states() {
        let state = HudState { mic, conversation: Some(20), ..state(Corner::BottomRight) };
        frames.push(layout(
            &state,
            Standing::OutOfDate,
            &DESKTOP,
            NOW,
            &FixedWidth,
            Pages::default(),
        ));
        assert_ne!(frames.last(), Some(&lay(&state, &DESKTOP)), "{:?}", state.mic);
    }
    assert!(frames.iter().all(|frame| *frame == frames[0]), "the same whatever the mic was doing");
    insta::assert_snapshot!(render(&frames[0]));
}

#[test]
fn indicators_stack_away_from_the_strip() {
    let mut cases = Vec::new();
    for corner in [Corner::TopLeft, Corner::BottomRight] {
        let mut state = state(corner);
        state.indicators = all_on();
        cases.push((format!("{corner:?} with every indicator"), lay(&state, &DESKTOP)));
        state.indicators = Indicators { plan_usage_pct: Some(31), ..Indicators::default() };
        cases.push((format!("{corner:?} with plan usage only"), lay(&state, &DESKTOP)));
    }
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

#[test]
fn high_contrast_draws_borders_and_pure_colours() {
    let mut state = state(Corner::BottomLeft);
    state.layout.high_contrast = true;
    state.mic = MicState::Hearing { level_pct: 100 };
    state.indicators = all_on();
    insta::assert_snapshot!(render(&lay(&state, &DESKTOP)));
}

#[test]
fn everything_stays_on_its_window_and_the_screen() {
    let screens = [
        DESKTOP,
        LAPTOP,
        Screen { work_area: Rect { x: -3840, y: -200, w: 3840, h: 2100 }, dpi_pct: 250 },
        Screen { work_area: Rect { x: 0, y: 0, w: 1366, h: 728 }, dpi_pct: 100 },
        Screen { work_area: Rect { x: 0, y: 0, w: 200, h: 600 }, dpi_pct: 100 },
        Screen { work_area: Rect { x: 0, y: 0, w: 640, h: 90 }, dpi_pct: 200 },
    ];
    for screen in screens {
        for (corner, high_contrast) in CORNERS.into_iter().flat_map(|c| [(c, false), (c, true)]) {
            for scale_pct in [SCALE_RANGE.0, 100, 175, SCALE_RANGE.1] {
                for (mic, busy) in
                    mic_states().into_iter().flat_map(|m| [(m.clone(), false), (m, true)])
                {
                    let mut state = if busy { crowded(corner) } else { state(corner) };
                    state.layout.scale_pct = scale_pct;
                    state.layout.high_contrast = high_contrast;
                    state.mic = mic;
                    state.indicators = Indicators {
                        machine: state.indicators.machine.take(),
                        go_back: busy.then(|| CallId::from_parts(8, 5)),
                        save_test: busy.then(|| TurnId::from_parts(9, 4)),
                        bypass: busy.then(bypass::for_a_task),
                        ..all_on()
                    };
                    let frame = lay(&state, &screen);
                    let case = format!("{corner:?} {scale_pct}% {high_contrast} on {screen:?}");
                    all_in_place(&frame, &screen, &case);
                }
            }
        }
    }
}

/// Everything is on its window and the windows on the screen, side by side, and no point has two
/// things to click.
fn all_in_place(frame: &Frame, screen: &Screen, case: &str) {
    for layer in [&frame.overlay, &frame.strip] {
        assert!(within(&layer.bounds, &screen.work_area), "{case}: {layer:?}");
        for item in &layer.items {
            assert!(within(item.rect(), &layer.bounds), "{case}: {item:?}");
        }
    }
    assert!(!overlaps(&frame.overlay.bounds, &frame.strip.bounds), "{case}");
    assert_eq!(frame.overlay.hits().count(), 0, "{case}: click-through");
    let (hits, turns) = (frame.strip.hits(), frame.strip.turns());
    let clicks: Vec<_> = hits.map(|(rect, _)| rect).chain(turns.map(|(rect, _)| rect)).collect();
    for (i, a) in clicks.iter().enumerate() {
        for b in &clicks[i + 1..] {
            assert!(!overlaps(a, b), "{case}: one click, two answers");
        }
    }
}

#[test]
fn with_nothing_to_answer_only_the_mic_button_takes_a_click() {
    for mic in mic_states() {
        let mut state = state(Corner::TopRight);
        state.mic = mic;
        state.mute.epoch = 7;
        state.indicators = all_on();
        let frame = lay(&state, &DESKTOP);
        assert_eq!(frame.overlay.hits().count(), 0, "the overlay is click-through");
        let hits: Vec<_> = frame.strip.hits().collect();
        assert_eq!(hits.len(), 1);
        let (rect, input) = hits[0];
        let muted = state.mic == MicState::Muted;
        let asks = if muted { HudInput::Unmute { epoch: 7 } } else { HudInput::Mute };
        assert_eq!(input, &asks, "{:?}", state.mic);
        let button = frame.strip.items.iter().find_map(|item| match item {
            Item::Fill { rect, radius, .. } if *radius == rect.w / 2 => Some(*rect),
            Item::Fill { .. }
            | Item::Stroke { .. }
            | Item::Text(_)
            | Item::Icon { .. }
            | Item::Thumbnail { .. }
            | Item::Image { .. }
            | Item::Hit { .. }
            | Item::Turn { .. } => None,
        });
        assert_eq!(Some(*rect), button, "the hit covers the round button");
    }
}

#[test]
fn scale_and_opacity_outside_their_ranges_are_held_to_them() {
    let mut low = state(Corner::BottomRight);
    low.layout.scale_pct = 0;
    low.layout.opacity_pct = 0;
    let mut floor = low.clone();
    floor.layout.scale_pct = SCALE_RANGE.0;
    floor.layout.opacity_pct = OPACITY_RANGE.0;
    assert_eq!(lay(&low, &DESKTOP), lay(&floor, &DESKTOP));
    assert_eq!(lay(&low, &DESKTOP).strip.opacity_pct, OPACITY_RANGE.0);

    let mut high = state(Corner::BottomRight);
    high.layout.scale_pct = u16::MAX;
    high.layout.opacity_pct = u8::MAX;
    let mut ceiling = high.clone();
    ceiling.layout.scale_pct = SCALE_RANGE.1;
    ceiling.layout.opacity_pct = OPACITY_RANGE.1;
    assert_eq!(lay(&high, &DESKTOP), lay(&ceiling, &DESKTOP));
}

#[test]
fn nothing_stacks_when_no_indicator_is_on() {
    let frame = lay(&state(Corner::BottomRight), &DESKTOP);
    assert_eq!(frame.overlay.items, []);
    assert_eq!(frame.overlay.bounds.h, 0);
}

#[test]
fn text_debug_leaves_the_text_out() {
    let text = Text {
        rect: Rect::default(),
        content: "call my sister".to_owned(),
        size: 14,
        weight: Weight::Regular,
        colour: crate::draw::Rgba([0, 0, 0, 255]),
        max_lines: 1,
        keep: Keep::First,
        align: crate::draw::Align::Start,
    };
    let debug = format!("{text:?}");
    assert!(!debug.contains("sister"), "{debug}");
    assert!(debug.contains("chars: 14"), "{debug}");
}

fn within(inner: &Rect, outer: &Rect) -> bool {
    let (ix, iy, ox, oy) =
        (i64::from(inner.x), i64::from(inner.y), i64::from(outer.x), i64::from(outer.y));
    ix >= ox
        && iy >= oy
        && ix + i64::from(inner.w) <= ox + i64::from(outer.w)
        && iy + i64::from(inner.h) <= oy + i64::from(outer.h)
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    let (ax, ay, bx, by) = (i64::from(a.x), i64::from(a.y), i64::from(b.x), i64::from(b.y));
    ax < bx + i64::from(b.w)
        && bx < ax + i64::from(a.w)
        && ay < by + i64::from(b.h)
        && by < ay + i64::from(a.h)
}

#[test]
fn a_narrow_work_area_gets_a_smaller_hud_with_everything_on_it() {
    let narrow = Screen { work_area: Rect { x: 0, y: 0, w: 200, h: 600 }, dpi_pct: 100 };
    let mut state = state(Corner::TopRight);
    state.indicators = all_on();
    let frame = lay(&state, &narrow);
    let strip = frame.strip.bounds;
    assert!(strip.w < 320, "scaled down: {strip:?}");
    assert_eq!(strip.x, 200 - i32::try_from(strip.w).unwrap() - strip.y, "equal margins");
    let icons = frame.overlay.items.iter().filter(|item| matches!(item, Item::Icon { .. })).count();
    assert_eq!(icons, 7, "every indicator still fits");
    assert!(frame.overlay.items.iter().any(|item| matches!(item, Item::Text(_))), "plan usage");
}

#[test]
fn dips_are_the_most_that_fit_in_the_pixels() {
    for product in [5_000, 10_000, 12_500, 15_000, 26_250, 150_000] {
        let scale = Scale { product, fitted: false };
        for px in 0..400 {
            let dips = scale.dips(px);
            assert!(scale.px(dips) <= px, "{scale:?} {px}");
            assert!(scale.px(dips + 1) > px, "{scale:?} {px}");
        }
    }
}
