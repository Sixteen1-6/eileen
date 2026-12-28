//! Eileen's short note and who holds the mouse and keyboard find room beside whatever fills the
//! strip, once the user can answer what waits for them. Nothing else tells of either.

use eileen_contracts::hud::{Corner, HudInput, HudState};
use eileen_contracts::ids::CallId;
use eileen_contracts::jobs::JobStatus;

use super::pages::{LOW, Shown, every_panel, shown, with};
use super::room::{LAPTOPS, answers, asks, busy, counted, denies};
use super::whole::{screen, takes};
use super::{
    CORNERS, DESKTOP, LAPTOP, crowded, first_run, greyed, job, lay, lay_at, shows_whole, state,
    turn, watched,
};
use crate::draw::{Frame, Item};
use crate::pages::Pages;

/// Three lines of it.
const NOTE: &str = "I can't tell that this click was yours, so my microphone stays off. The mute \
                    key turns it on.";

const LOCK: &str = "a job is using the mouse and keyboard";

/// The room that the two take at 100 percent.
const ROOM: u32 = 70 + 38;

fn with_both(state: &HudState) -> HudState {
    let holder = Some("a job".to_owned());
    HudState { hint: Some(NOTE.to_owned()), input_lock: holder, ..state.clone() }
}

/// Whether all of `content` is on the overlay.
fn says(frame: &Frame, content: &str) -> bool {
    let all = |item: &Item| matches!(item, Item::Text(text) if text.content == content && shows_whole(text));
    frame.overlay.items.iter().any(all)
}

fn tells(frame: &Frame) -> bool {
    says(frame, NOTE) && says(frame, LOCK)
}

/// Whether the page has what stands first on another one, or the first line of that.
fn has(page: &[Shown], first: &Shown) -> bool {
    let Shown::Text { said, from: line, .. } = first else { return page.contains(first) };
    page.iter().any(|item| {
        matches!(item, Shown::Text { said: other, from, lines, .. }
            if other == said && (*from..from + lines).contains(line))
    })
}

#[test]
fn a_long_panel_leaves_the_notices_room_and_shows_what_the_user_was_reading() {
    let mut turned = 0;
    for (name, panel) in every_panel() {
        for h in (LOW + ROOM..1_000).step_by(11) {
            let corner = if h % 2 == 0 { Corner::TopRight } else { Corner::BottomLeft };
            let (quiet, screen) = (with(panel.clone(), corner), screen(h));
            let mut at = Pages::default();
            loop {
                let page = lay_at(&quiet, &screen, at);
                let beside = lay_at(&with_both(&quiet), &screen, at);
                assert!(tells(&beside), "{name} on {h}");
                assert!(has(&shown(&beside), &shown(&page)[0]), "{name} on {h}");
                let Some(next) = turn(&page, true) else { break };
                at.turn(next);
                turned += 1;
            }
        }
    }
    assert!(turned > 300, "{turned} pages were turned");
}

#[test]
fn whatever_else_fills_the_strip_leaves_the_notices_room() {
    for corner in CORNERS {
        for screen in LAPTOPS.into_iter().chain([DESKTOP, LAPTOP]) {
            // All of the first question, which on the smaller laptops leaves less.
            let roomy = screen.work_area.h * 100 / u32::from(screen.dpi_pct) > 700;
            let whole = roomy.then_some(&[24, 24, 24][..]);
            for lines in [&[60, 60, 60][..], &[1, 24, 24, 24]].into_iter().chain(whole) {
                let mut state = asks(lines);
                state.layout.corner = corner;
                let frame = lay(&with_both(&state), &screen);
                let case = format!("{lines:?} lines, {corner:?} of {screen:?}");
                assert!(tells(&frame), "{case}");
                assert_eq!(denies(&frame) + counted(&frame), lines.len(), "{case}");
            }
            let mut waiting = state(corner);
            waiting.jobs = (1..=40).map(|n| job(n, "render", JobStatus::Queued)).collect();
            assert!(tells(&lay(&with_both(&waiting), &screen)), "jobs, {corner:?} of {screen:?}");
        }
        for screen in [DESKTOP, LAPTOP] {
            assert!(tells(&lay(&with_both(&crowded(corner)), &screen)), "{corner:?} of {screen:?}");
        }
    }
}

/// Back, the words that a click runs and the window that a job works in come after them.
#[test]
fn on_a_short_screen_the_notices_come_before_what_nobody_waits_for() {
    let mut all = state(Corner::BottomRight);
    all.indicators.go_back = Some(CallId::from_parts(8, 5));
    (all.heard, all.watch) = (Some(greyed("want coffee?")), Some(watched()));
    let (mut thumbnails, mut words, mut back) = (0, 0, 0);
    for h in ROOM + 80..500 {
        let frame = lay(&with_both(&all), &screen(h));
        assert!(tells(&frame), "{h} pixels high");
        let thumbnail = |item: &Item| matches!(item, Item::Thumbnail { .. });
        thumbnails += usize::from(frame.strip.items.iter().any(thumbnail));
        words += usize::from(takes(&frame, |input| matches!(input, HudInput::RunHeardLine { .. })));
        back += usize::from(takes(&frame, |input| matches!(input, HudInput::Back { .. })));
    }
    let counts = [thumbnails, words, back, 312];
    assert!(thumbnails > 20 && counts.is_sorted_by(|less, more| less < more), "{counts:?}");
}

#[test]
fn the_answers_of_an_open_panel_go_before_the_notices() {
    let mut without = 0;
    for (name, panel) in every_panel() {
        let quiet = with(panel, Corner::BottomRight);
        for screen in (LOW..LOW + ROOM).step_by(9).map(screen) {
            let beside = with_both(&quiet);
            assert_eq!(answers(&beside, &screen), answers(&quiet, &screen), "{name} on {screen:?}");
            without += u32::from(!tells(&lay(&beside, &screen)));
        }
    }
    assert!(without > 20, "{without} screens had no room for both");
}

#[test]
fn the_question_to_answer_first_goes_before_the_notices() {
    let question = asks(&[24]);
    let mut without = 0;
    for h in 100..900 {
        let [alone, beside] =
            [&question, &with_both(&question)].map(|state| lay(state, &screen(h)));
        if takes(&alone, |input| matches!(input, HudInput::Approve(_))) {
            assert_eq!(beside.strip, alone.strip, "{h} pixels high");
            without += u32::from(!says(&beside, NOTE));
        }
    }
    assert_eq!(without, ROOM, "it takes nothing from the question");
}

/// The other questions that are short, the row about a job, an open panel and the first run's row.
#[test]
fn what_can_be_answered_beside_that_question_goes_before_the_notices() {
    let mut state = busy(&[24, 1, 2]);
    state.first_run = Some(first_run::view(&first_run::ALL, true));
    let clicks = |state: &HudState, h: u32| {
        let frame = lay(state, &screen(h));
        let answers =
            frame.strip.hits().filter(|(_, input)| !matches!(input, HudInput::Pages { .. }));
        let answers: Vec<_> = answers.map(|(_, input)| input.clone()).collect();
        (answers, tells(&frame))
    };
    let mut without = [0; 2];
    for h in LOW..1_000 {
        let ((alone, _), (beside, told)) = (clicks(&state, h), clicks(&with_both(&state), h));
        assert_eq!(beside, alone, "{h} pixels high");
        without[usize::from(told)] += 1;
    }
    assert!(without.iter().all(|heights| *heights > 100), "{without:?}");
}
