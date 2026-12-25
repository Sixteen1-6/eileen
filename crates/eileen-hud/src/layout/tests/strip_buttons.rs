//! Back, while a window that was brought forward is in front, and "Save a test", for the last
//! request that can be saved: one row of the strip, each button on its own half.

use eileen_contracts::hud::{Corner, HudInput, HudLease, HudPanel, HudState};
use eileen_contracts::ids::{CallId, TurnId};
use eileen_contracts::jobs::JobStatus;

use super::super::Screen;
use super::{CORNERS, DESKTOP, LAPTOP, approval, frames, greyed, job, lay, state, within};
use crate::draw::{Frame, Item, Rect};

/// The `Show` that the strip offers to go back from, and the request it offers to save.
const SHOWN: CallId = CallId::from_parts(8, 5);
const REQUEST: TurnId = TurnId::from_parts(9, 4);

/// What a click on each sends.
const BACK: HudInput = HudInput::Back { show: SHOWN };
const SAVE: HudInput = HudInput::SaveScenario { turn: REQUEST };

fn offered(corner: Corner, back: bool, save: bool) -> HudState {
    offering(state(corner), back, save)
}

fn offering(mut state: HudState, back: bool, save: bool) -> HudState {
    state.indicators.go_back = back.then_some(SHOWN);
    state.indicators.save_test = save.then_some(REQUEST);
    state
}

/// A strip with one of each of the other rows that take a click, and a question open.
fn asking(corner: Corner) -> HudState {
    let mut state = state(corner);
    state.approvals = (1..=4).map(|n| approval(n, "Send the email to Sam")).collect();
    state.jobs = vec![
        job(1, "render the cut", JobStatus::Running),
        job(2, "tidy the folder", JobStatus::Queued),
    ];
    state.lease = Some(HudLease::TookOver { job: state.jobs[0].id });
    state.panel = Some(HudPanel::Confirm {
        image: None,
        question: "Which file?".to_owned(),
        options: ["The report", "The invoice", "Neither"].map(str::to_owned).into(),
        id: 3,
    });
    state.heard = Some(greyed("want coffee before the meeting"));
    state
}

/// Where the strip's click for `input` sits, if it has one.
fn hit(frame: &Frame, input: &HudInput) -> Option<Rect> {
    frame.strip.hits().find(|(_, sent)| *sent == input).map(|(rect, _)| *rect)
}

#[test]
fn every_strip_button_view() {
    let cases = [
        ("Back alone", lay(&offered(Corner::BottomRight, true, false), &DESKTOP)),
        ("Save a test alone", lay(&offered(Corner::BottomRight, false, true), &DESKTOP)),
        ("both, top left", lay(&offered(Corner::TopLeft, true, true), &DESKTOP)),
        ("both at 150% on the laptop", lay(&offered(Corner::BottomLeft, true, true), &LAPTOP)),
    ];
    insta::assert_snapshot!(frames(cases.iter().map(|(name, frame)| ((*name).to_owned(), frame))));
}

#[test]
fn each_button_shows_only_when_offered_and_keeps_its_half() {
    let inputs = |frame: &Frame| -> Vec<HudInput> {
        frame.strip.hits().map(|(_, input)| input.clone()).collect()
    };
    let none = lay(&offered(Corner::BottomRight, false, false), &DESKTOP);
    assert_eq!(inputs(&none), [HudInput::Mute]);

    let both = lay(&offered(Corner::BottomRight, true, true), &DESKTOP);
    let back_alone = lay(&offered(Corner::BottomRight, true, false), &DESKTOP);
    let save_alone = lay(&offered(Corner::BottomRight, false, true), &DESKTOP);
    assert_eq!(inputs(&back_alone), [HudInput::Mute, BACK]);
    assert_eq!(inputs(&save_alone), [HudInput::Mute, SAVE]);

    let back = hit(&both, &BACK).unwrap();
    let save = hit(&both, &SAVE).unwrap();
    assert_eq!(hit(&back_alone, &BACK), Some(back), "Back stays put without Save");
    assert_eq!(hit(&save_alone, &SAVE), Some(save), "and Save without Back");
    assert_eq!(back.y, save.y, "one row");
    let end = |rect: Rect| rect.x + i32::try_from(rect.w).unwrap();
    assert!(end(back) < save.x, "Back on the left, a gap between");
    assert!(back.w.abs_diff(save.w) <= 1, "two halves: {back:?} and {save:?}");
    let strip = both.strip.bounds;
    let mic = hit(&both, &HudInput::Mute).unwrap();
    assert_eq!(back.x, mic.x, "Back starts at the strip's padding, under the mic button");
    assert_eq!(end(strip) - end(save), mic.x - strip.x, "Save ends at the other padding");
    for rect in [back, save] {
        assert!(within(&rect, &strip), "{rect:?} in {strip:?}");
    }
}

#[test]
fn the_row_comes_after_every_other_control_but_the_heard_line() {
    let room = Screen { work_area: Rect { h: 4000, ..DESKTOP.work_area }, ..DESKTOP };
    for corner in CORNERS {
        let state = offering(asking(corner), true, true);
        let frame = lay(&state, &room);
        let items = &frame.strip.items;
        let at = |input: &HudInput| {
            items
                .iter()
                .position(|item| matches!(item, Item::Hit { input: sent, .. } if sent == input))
                .unwrap_or_else(|| panic!("{corner:?}: no click for {input:?}"))
        };
        let more = items
            .iter()
            .position(|item| matches!(item, Item::Text(text) if text.content.ends_with("waiting")))
            .unwrap();
        let order = [
            at(&HudInput::Approve(state.approvals[2].id)),
            more,
            at(&HudInput::ContinueDesktopJobs),
            at(&HudInput::StartAnyway(state.jobs[1].id)),
            at(&HudInput::Answer { id: 3, option: 2 }),
            at(&BACK),
            at(&SAVE),
            at(&HudInput::RunHeardLine { turn: state.heard.as_ref().unwrap().turn }),
        ];
        assert!(
            order.is_sorted(),
            "{corner:?}: approvals, their count, Continue, start it anyway, the panel, \
            Back, Save, then what was heard: {order:?}"
        );
    }
}

#[test]
fn back_and_save_neither_move_nor_crowd_out_a_control_but_the_heard_line() {
    let [mut without, mut with] = [0, 0];
    for corner in CORNERS {
        let plain = HudState { heard: None, ..asking(corner) };
        let offers = offering(plain.clone(), true, true);
        for h in 40..1_000 {
            let screen = Screen { work_area: Rect { h, ..DESKTOP.work_area }, ..DESKTOP };
            let frame = lay(&offers, &screen);
            let (own, others): (Vec<_>, Vec<_>) =
                frame.strip.hits().partition(|(_, input)| [&BACK, &SAVE].contains(input));
            let before = lay(&plain, &screen);
            assert_eq!(others, before.strip.hits().collect::<Vec<_>>(), "{corner:?}, {h} px");
            match own.len() {
                0 => without += 1,
                _ => with += 1,
            }
        }
    }
    assert!(without > 100 && with > 100, "{without} heights without the row, {with} with it");
}
