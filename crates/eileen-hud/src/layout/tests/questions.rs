//! A question too long for the strip shows in pages. Put together they say all of it once and in
//! order, "Allow" comes with the last one, nothing moves when a page turns, and no more than one
//! question at a time is in pages.

use eileen_contracts::hud::{Corner, HudInput, HudLease, HudPanel, HudState};
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::JobStatus;

use super::pages::Wider;
use super::parts::texts;
use super::whole::{self, screen};
use super::{NOW, after, click_only, frames, job, lay, lay_at, read, state, turn};
use crate::draw::{Frame, Item, Keep, Rect, Text};
use crate::layout::{LINE, MARGIN, Standing, layout};
use crate::pages::{Paged, Pages, Turn};
use crate::text::{FixedWidth, TextMeasure};

const MORE: &str = "Read on to allow";

/// The approvals whose summaries these are, on a strip at the bottom.
fn asked(summaries: &[&str]) -> HudState {
    let approvals = (1..).zip(summaries).map(|(id, summary)| click_only(id, summary)).collect();
    HudState { approvals, ..state(Corner::BottomRight) }
}

/// A summary of so many lines, no two of which are the same.
fn steps(count: u32) -> String {
    (1..=count).map(|n| format!("Step {n}: copy take {n}")).collect::<Vec<_>>().join("\n")
}

/// Whether the frame has a button that allows, or denies, the question in this place.
fn answers(frame: &Frame, state: &HudState, question: usize) -> [bool; 2] {
    let id = state.approvals[question].id;
    [HudInput::Approve(id), HudInput::Deny(id)]
        .map(|input| frame.strip.hits().any(|(_, hit)| *hit == input))
}

/// The box in which `summary` or a part of it shows.
fn part<'a>(frame: &'a Frame, summary: &str) -> Option<&'a Text> {
    frame.strip.items.iter().find_map(|item| {
        let Item::Text(text) = item else { return None };
        (text.content == summary).then_some(text)
    })
}

/// The place of the button that turns to the next page, or to the one before.
fn place(frame: &Frame, next: bool) -> Option<Rect> {
    frame.strip.turns().find(|(_, turn)| turn.next == next).map(|(rect, _)| *rect)
}

/// What turns `text` to its next page.
fn next(frame: &Frame, text: Paged) -> Option<Turn> {
    frame.strip.turns().map(|(_, turn)| *turn).find(|turn| turn.next && turn.text == text)
}

/// The place of what a click on sends `wanted`.
fn hit(frame: &Frame, wanted: &HudInput) -> Option<Rect> {
    frame.strip.hits().find(|(_, input)| *input == wanted).map(|(rect, _)| *rect)
}

/// Long summaries of each kind: lines that a command has, words that wrap, and one word.
fn long() -> [(&'static str, String); 4] {
    [
        ("25 lines", steps(25)),
        ("90 lines", steps(90)),
        ("words", "copy the take and the one after it ".repeat(60).trim_end().to_owned()),
        ("one word", "W".repeat(1_500)),
    ]
}

#[test]
fn the_pages_of_a_question_say_all_of_it_once_and_in_order_and_the_last_one_allows_it() {
    for (name, summary) in long() {
        let state = asked(&[&summary]);
        for h in [190, 300, 520, 1_040] {
            let (case, screen) = (format!("{name} on {h}"), screen(h));
            let pages = read(&state, &screen);
            let last = pages.len() - 1;
            assert!(last > 0, "{case}");
            let mut lines = 0;
            for (page, at) in pages.iter().zip(0..) {
                let part = part(page, &summary).unwrap();
                assert_eq!(part.keep, Keep::From(lines), "{case}: no line left out or shown twice");
                assert_eq!(part.rect.h, part.max_lines * LINE, "{case}: as high as its lines");
                lines += part.max_lines;
                let says = texts(&page.strip.items);
                assert!(says.contains(&format!("Page {} of {}", at + 1, last + 1).as_str()));
                assert_eq!(answers(page, &state, 0), [at == last, true], "{case}, page {at}");
                assert_eq!(says.contains(&MORE), at < last, "{case}, page {at}");
                assert_eq!(says.contains(&"Runs code: click only"), at == last, "{case}");
            }
            let all = part(&pages[0], &summary).unwrap();
            let needs = FixedWidth.measure(&summary, all.rect.w, all.size, all.weight).unwrap();
            assert_eq!(lines, needs.lines, "{case}");
        }
    }
}

#[test]
fn nothing_moves_when_the_page_of_a_question_turns() {
    for (name, summary) in long() {
        let state = asked(&[&summary, "Send it", "Post it"]);
        let id = state.approvals[0].id;
        for h in [230, 300, 520, 1_040] {
            let (case, screen) = (format!("{name} on {h}"), screen(h));
            let pages = read(&state, &screen);
            let last = pages.len() - 1;
            let deny = hit(&pages[0], &HudInput::Deny(id)).unwrap();
            for (page, at) in pages.iter().zip(0..) {
                let bounds = [&pages[0], page].map(|page| (page.strip.bounds, &page.overlay));
                assert_eq!(bounds[0], bounds[1], "{case}");
                for open in &state.approvals {
                    let denies = HudInput::Deny(open.id);
                    assert_eq!(hit(page, &denies), hit(&pages[0], &denies), "{case}");
                }
                let next = place(&pages[0], true).filter(|_| at < last);
                assert_eq!(place(page, true), next, "{case}, page {at}");
                let back = place(&pages[last], false).filter(|_| at > 0);
                assert_eq!(place(page, false), back, "{case}, page {at}");
                let allow = hit(page, &HudInput::Approve(id));
                assert!(allow.is_none_or(|allow| allow.y == deny.y && allow.x < deny.x), "{case}");
                if let Some(back) = turn(page, false) {
                    assert_eq!(lay_at(&state, &screen, after(back)), pages[at - 1], "{case}");
                }
            }
        }
    }
}

#[test]
fn one_question_at_a_time_shows_in_pages_and_a_short_one_beside_it_can_be_denied_and_allowed() {
    let (long, longer) = (steps(60), steps(70));
    let state = asked(&[&long, &longer, "Send it"]);
    let screen = screen(1_040);
    for page in read(&state, &screen) {
        let turned: Vec<_> = page.strip.turns().map(|(_, turn)| turn.text).collect();
        let first = Paged::Question(state.approvals[0].id);
        assert!(!turned.is_empty() && turned.iter().all(|text| *text == first), "{turned:?}");
        assert_eq!([1, 2].map(|at| answers(&page, &state, at)), [[false, true], [true, true]]);
        assert!(texts(&page.strip.items).contains(&"Waits for its turn"));
        assert_eq!(part(&page, &longer).unwrap().max_lines, 4, "its start");
    }

    // A short one before it can be answered first or last.
    let state = asked(&["Send it", &long, &longer]);
    for page in read(&state, &screen) {
        let turned: Vec<_> = page.strip.turns().map(|(_, turn)| turn.text).collect();
        let first = Paged::Question(state.approvals[1].id);
        assert!(!turned.is_empty() && turned.iter().all(|text| *text == first), "{turned:?}");
        assert_eq!(answers(&page, &state, 0), [true, true]);
        assert_eq!(answers(&page, &state, 2), [false, true]);
    }

    // One that nobody can read to its end leaves the pages to the next.
    let hidden = format!("{long}\u{7}");
    let state = asked(&[&hidden, &longer, "Send it"]);
    let pages = read(&state, &screen);
    let text = turn(&pages[0], true).unwrap().text;
    assert_eq!(text, Paged::Question(state.approvals[1].id));
    let last = &pages[pages.len() - 1];
    let open = [[false, true], [true, true], [true, true]];
    assert_eq!([0, 1, 2].map(|at| answers(last, &state, at)), open);
}

#[test]
fn a_question_shows_whole_wherever_it_fits_and_can_be_allowed_wherever_its_start_does() {
    let mut seen = [0; 3];
    for lines in (1..=6).chain([9, 15, 24, 25, 40]) {
        let summary = steps(lines);
        let alone = asked(&[&summary]);
        let render = job(1, "render", JobStatus::Running);
        let beside = HudState {
            lease: Some(HudLease::TookOver { job: render.id }),
            jobs: vec![render],
            panel: Some(HudPanel::Learned { lines: vec!["Resolve: go to a timecode".to_owned()] }),
            ..alone.clone()
        };
        let tall = lay(&alone, &screen(2_000));
        let (whole, needs) = (answers(&tall, &alone, 0)[0], tall.strip.bounds.h);
        assert_eq!(whole, lines <= 24, "{lines} lines");
        for h in (100..700).step_by(3) {
            let screen = screen(h);
            let case = format!("{lines} lines on {h}");
            let pages = read(&alone, &screen);
            let last = &pages[pages.len() - 1];
            let [allows, shows] = answers(last, &alone, 0);
            assert_eq!(allows, shows, "{case}: read to its end, it can be allowed");
            let fits = whole && needs + 2 * MARGIN <= h;
            assert_eq!(answers(&pages[0], &alone, 0)[0], fits, "{case}: whole where it fits");
            assert_eq!(pages.len() > 1, shows && !fits, "{case}");
            seen[usize::from(shows) + usize::from(fits)] += 1;

            // What else is open never keeps the user from an answer that was possible without it.
            let question = Paged::Question(beside.approvals[0].id);
            let (mut at, mut page) = (Pages::default(), lay(&beside, &screen));
            if lines <= 4 {
                let [whole, _] = answers(&page, &beside, 0);
                assert_eq!(whole, fits, "{case}: a short one takes the panel's room, not pages");
            }
            while let Some(turn) = next(&page, question) {
                at.turn(turn);
                page = lay_at(&beside, &screen, at);
            }
            assert_eq!(answers(&page, &beside, 0), [shows, shows], "{case}, with a panel");
        }
    }
    assert!(seen.iter().all(|count| *count > 100), "{seen:?}");
}

#[test]
fn a_question_that_nobody_can_allow_leaves_the_room_to_the_next() {
    let hidden = format!("{}\nSend\u{200b} it", steps(10));
    let state = asked(&[&hidden, &steps(24)]);
    let frame = lay(&state, &screen(700));
    assert_eq!([0, 1].map(|at| answers(&frame, &state, at)), [[false, true], [true, true]]);

    let (alone, beside) = (asked(&["Send it"]), asked(&["Send\u{200b} it", "Send it"]));
    for h in 100..300 {
        let allowed = answers(&lay(&beside, &screen(h)), &beside, 1);
        assert_eq!(allowed, answers(&lay(&alone, &screen(h)), &alone, 0), "{h} pixels high");
    }
}

#[test]
fn the_pages_of_a_question_and_of_the_open_panel_turn_apart() {
    let mut state = asked(&[&steps(60)]);
    state.panel = Some(HudPanel::Markdown(Untrusted::new("word ".repeat(900))));
    let screen = screen(1_040);
    let question = Paged::Question(state.approvals[0].id);
    let mut at = Pages::default();
    at.turn(next(&lay(&state, &screen), Paged::Panel).unwrap());
    let panel = lay_at(&state, &screen, at);
    at.turn(next(&panel, question).unwrap());
    let both = lay_at(&state, &screen, at);
    let pages = |page: &Frame| {
        let said = texts(&page.strip.items).into_iter().filter(|text| text.starts_with("Page "));
        said.map(|text| text.split(' ').nth(1).unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(pages(&lay(&state, &screen)), ["1", "1"], "the question, then the panel");
    assert_eq!(pages(&panel), ["1", "2"]);
    assert_eq!(pages(&both), ["2", "2"]);

    // The next question starts at its first page, and the panel stays where it was.
    state.approvals = asked(&["Send it", &steps(60)]).approvals.split_off(1);
    assert_eq!(pages(&lay_at(&state, &screen, at)), ["1", "2"]);
}

#[test]
fn a_question_starts_over_at_another_size_and_when_the_engine_breaks_its_lines_elsewhere() {
    let state = asked(&[&steps(60)]);
    let screen = screen(400);
    let pages = read(&state, &screen);
    let [.., before, last] = &pages[..] else { panic!("one page") };
    let at = after(turn(before, true).unwrap());
    let first = |frame: &Frame| turn(frame, false).is_none();
    assert_eq!(lay_at(&state, &screen, at), *last);
    for scale_pct in [99, 110] {
        let mut other = state.clone();
        other.layout.scale_pct = scale_pct;
        assert!(first(&lay_at(&other, &screen, at)), "its lines may break elsewhere");
    }
    let other = layout(&state, Standing::Latest, &screen, NOW, &Wider, at);
    assert!(first(&other), "nobody has read these lines");

    // With less room for a page the place stays, and all before it has been read.
    let less = lay_at(&state, &whole::screen(330), at);
    let from = |frame: &Frame| match part(frame, &steps(60)).unwrap().keep {
        Keep::From(line) => line,
        keep @ (Keep::First | Keep::Last) => panic!("{keep:?}"),
    };
    let read = from(&less)..=from(last);
    assert!(!first(&less) && read.contains(&from(&less)), "{read:?}");
}

#[test]
fn every_page_of_a_question_while_another_waits() {
    let state = asked(&[&steps(27), "Send it"]);
    let pages = read(&state, &screen(420));
    let cases = pages.iter().zip(1..).map(|(page, at)| (format!("page {at}"), page));
    insta::assert_snapshot!(frames(cases));
}
