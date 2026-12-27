//! How the rows of the strip share its room: a long question shows whole where it can, and what
//! else waits for the user is never left out without a word.

use eileen_contracts::hud::{Corner, HudInput, HudLease, HudPanel, HudState};
use eileen_contracts::ids::{ApprovalId, Untrusted};
use eileen_contracts::jobs::{JobStatus, Tier};

use super::parts::texts;
use super::whole::whole;
use super::{
    CORNERS, DESKTOP, NOW, approval, bypass, click_only, first_run, job, lay, picks, read, state,
};
use crate::draw::{Frame, Item, Rect, Weight};
use crate::layout::{ASKING_OPACITY, GAP, SMALL_LINE, Screen, Standing, layout};
use crate::pages::{Paged, Pages};
use crate::text::{Extent, FixedWidth, TextMeasure};

/// Common laptops, less the taskbar: 728, 688, 652 and 566 pixels high at 100 percent.
pub(super) const LAPTOPS: [Screen; 4] = [
    screen(1366, 728, 100),
    screen(1920, 1032, 150),
    screen(1536, 816, 125),
    screen(1366, 708, 125),
];

const fn screen(w: u32, h: u32, dpi_pct: u16) -> Screen {
    Screen { work_area: Rect { x: 0, y: 0, w, h }, dpi_pct }
}

fn takes(frame: &Frame, wanted: fn(&HudInput) -> bool) -> usize {
    frame.strip.hits().filter(|(_, input)| wanted(input)).count()
}

fn allows(frame: &Frame) -> usize {
    takes(frame, |input| matches!(input, HudInput::Approve(_)))
}

pub(super) fn denies(frame: &Frame) -> usize {
    takes(frame, |input| matches!(input, HudInput::Deny(_)))
}

/// What the strip says of all that has no room on it, or nothing.
fn left_out(frame: &Frame) -> &str {
    let said = texts(&frame.strip.items);
    let line = said.into_iter().find(|text| {
        (text.ends_with(" waiting") && text.contains("approval")) || text.starts_with("No room for")
    });
    line.unwrap_or_default()
}

/// How many approvals the strip says are waiting besides the ones it shows.
pub(super) fn counted(frame: &Frame) -> usize {
    let words: Vec<_> = left_out(frame).split(' ').collect();
    let at = words.iter().position(|word| word.starts_with("approval"));
    at.map_or(0, |at| words[..at].iter().find_map(|word| word.parse().ok()).unwrap())
}

/// Approvals whose summaries have so many lines.
pub(super) fn asks(lines: &[usize]) -> HudState {
    let mut state = state(Corner::BottomRight);
    let summary = |count: usize| vec!["rm -r build"; count].join("\n");
    state.approvals = (1..).zip(lines).map(|(n, count)| click_only(n, &summary(*count))).collect();
    state
}

/// A state in which the user also opened a panel and took over from a job.
pub(super) fn busy(lines: &[usize]) -> HudState {
    let mut state = asks(lines);
    let render = job(1, "render", JobStatus::Running);
    state.lease = Some(HudLease::TookOver { job: render.id });
    state.jobs = vec![render];
    state.panel = Some(HudPanel::Learned { lines: vec!["Resolve: go to a timecode".to_owned()] });
    state
}

#[test]
fn an_approval_that_shows_at_all_can_be_read_to_its_end_and_allowed() {
    let summary = "word ".repeat(100);
    let mut state = state(Corner::BottomRight);
    state.approvals = vec![click_only(1, &summary)];
    let (mut hidden, mut in_pages, mut at_once) = (0, 0, 0);
    for h in 100..500 {
        let screen = screen(1366, h, 100);
        let frame = lay(&state, &screen);
        let all = usize::from(whole(&frame, summary.trim()).is_some());
        assert_eq!(allows(&frame), all, "{h} pixels high");
        assert!(denies(&frame) + counted(&frame) == 1 || h < 110, "{h}: shown or counted");
        let pages = read(&state, &screen);
        assert_eq!(allows(&pages[pages.len() - 1]), denies(&frame), "{h} pixels high");
        assert_eq!(pages.len() > 1, denies(&frame) > all, "{h} pixels high");
        hidden += 1 - denies(&frame);
        in_pages += denies(&frame) - all;
        at_once += all;
    }
    assert!(hidden > 50 && in_pages > 100 && at_once > 50, "{hidden}, {in_pages}, {at_once}");
}

#[test]
fn long_questions_leave_nothing_out_without_a_word() {
    let screens = [
        DESKTOP,
        screen(1920, 1008, 150),
        screen(1366, 720, 100),
        screen(1366, 708, 125),
        screen(1366, 696, 150),
        screen(3840, 2064, 200),
    ];
    let lengths = [1, 4, 8, 13, 19, 24];
    for screen in screens {
        // Room for a question of 24 lines and the least of everything else.
        let roomy = screen.work_area.h * 100 / u32::from(screen.dpi_pct) > 770;
        for first in lengths {
            for second in lengths {
                for lines in [vec![first, second, 1], vec![1, second, first], vec![first; 5]] {
                    let frame = lay(&busy(&lines), &screen);
                    let case = format!("{lines:?} lines on {screen:?}");
                    assert_eq!(denies(&frame) + counted(&frame), lines.len(), "{case}");
                    assert!(allows(&frame) > 0 || (denies(&frame) > 0 && !roomy), "{case}");
                    assert_eq!(
                        takes(&frame, |input| *input == HudInput::DismissPanel),
                        1,
                        "{case}"
                    );
                    let resumes = |input: &HudInput| *input == HudInput::ContinueDesktopJobs;
                    assert_eq!(takes(&frame, resumes), 1, "{case}");
                }
            }
        }
    }
}

#[test]
fn one_question_shows_whole_before_the_next_takes_more_than_its_start() {
    let clicks = |lines: &[usize], h: u32| {
        let state = asks(lines);
        let frame = lay(&state, &screen(1366, h, 100));
        let place =
            |id: &ApprovalId| state.approvals.iter().position(|open| open.id == *id).unwrap() + 1;
        let named = |input: &HudInput| {
            if let HudInput::Approve(id) = input {
                Some(format!("allow {}", place(id)))
            } else if let HudInput::Deny(id) = input {
                Some(format!("deny {}", place(id)))
            } else {
                None
            }
        };
        let clicks: Vec<_> = frame.strip.hits().filter_map(|(_, input)| named(input)).collect();
        (clicks.join(", "), counted(&frame))
    };
    let all = "allow 1, deny 1, allow 2, deny 2, allow 3, deny 3";
    assert_eq!(clicks(&[24, 5, 1], 800), (all.to_owned(), 0));
    // The first shows whole, and the second only its start, so that the third can be answered.
    let two = "allow 1, deny 1, deny 2, allow 3, deny 3";
    assert_eq!(clicks(&[24, 24, 1], 800), (two.to_owned(), 0));
    // So too when all of the second would fit in its place.
    assert_eq!(clicks(&[1, 20, 1], 600), (two.to_owned(), 0));
    // Three starts would fit, but then nobody could allow any of them.
    assert_eq!(clicks(&[24, 24, 24], 600), ("allow 1, deny 1".to_owned(), 2));
    let first_two = "allow 1, deny 1, allow 2, deny 2, deny 3";
    assert_eq!(clicks(&[24, 24, 24], 1160), (first_two.to_owned(), 0));
    // One that never shows whole has pages, beside the others where there is room for them.
    assert_eq!(clicks(&[25, 20, 1], 650), ("deny 1, deny 2, allow 3, deny 3".to_owned(), 0));
    assert_eq!(clicks(&[25, 20, 1], 380), ("deny 1, allow 3, deny 3".to_owned(), 1));
    assert_eq!(clicks(&[25, 20, 1], 310), ("deny 1".to_owned(), 2));
    // Its pages are as short as they may be before one after it waits for its turn.
    let second = "deny 1, allow 2, deny 2, deny 3";
    assert_eq!(clicks(&[60, 24, 24], 1_100), (second.to_owned(), 0));
    assert_eq!(clicks(&[3, 24, 24], 450), ("allow 1, deny 1, deny 2, deny 3".to_owned(), 0));
}

#[test]
fn a_question_comes_before_the_lease_and_the_panel() {
    let closes = |frame: &Frame| takes(frame, |input| *input == HudInput::DismissPanel);
    // So does one that nobody can allow, because of what it hides.
    for summary in ["rm -r build", "rm -r\u{200b} build"] {
        let [alone, beside] = [asks(&[1]), busy(&[1])].map(|mut state| {
            summary.clone_into(&mut state.approvals[0].summary);
            state
        });
        let mut question_alone = 0;
        for h in 60..400 {
            let screen = screen(1366, h, 100);
            let (alone, beside) = (lay(&alone, &screen), lay(&beside, &screen));
            assert_eq!(denies(&beside), denies(&alone), "{h} pixels high");
            question_alone += usize::from(denies(&beside) > closes(&beside));
        }
        assert!(question_alone > 0, "there is room for the question before the panel has any");
    }
}

#[test]
fn a_waiting_job_never_takes_the_panel_off_the_strip() {
    let mut state = busy(&[1]);
    state.jobs.extend((2..=40).map(|n| job(n, "render", JobStatus::Queued)));
    state.approvals.push(approval(2, "Send it"));
    for h in (330..1500).step_by(7) {
        let frame = lay(&state, &screen(1366, h, 100));
        assert_eq!(takes(&frame, |input| *input == HudInput::DismissPanel), 1, "{h}");
        let starts = takes(&frame, |input| matches!(input, HudInput::StartAnyway(_)));
        assert!(starts > 0 || h < 400, "{h}");
    }
}

#[test]
fn a_question_in_pages_leaves_the_next_the_room_to_show_whole() {
    let most = |first: usize| {
        LAPTOPS.map(|screen| {
            let allows = |second: &usize| allows(&lay(&asks(&[first, *second]), &screen)) > 0;
            (1..=24).rfind(allows).unwrap()
        })
    };
    assert_eq!(most(25), [21, 18, 16, 11], "beside eight lines of the first");
    assert_eq!(most(60), most(25));
}

/// What a click on the open panel can send, on any of its pages.
pub(super) fn answers(state: &HudState, screen: &Screen) -> Vec<HudInput> {
    let mut answers = Vec::new();
    for page in read(state, screen) {
        for (_, input) in picks::picks(&page) {
            let question = matches!(input, HudInput::Approve(_) | HudInput::Deny(_));
            if !question && !answers.contains(&input) {
                answers.push(input);
            }
        }
    }
    answers
}

#[test]
fn a_question_takes_no_answer_off_the_open_panel() {
    let sentence = "Resolve is not running.".to_owned();
    let fix = HudPanel::Error { id: 9, sentence, fix_label: Some("Open Resolve".to_owned()) };
    let panels = picks::all().into_iter().chain([("an error with a fix", fix)]);
    for (name, panel) in panels {
        let open = HudState { panel: Some(panel), ..state(Corner::BottomRight) };
        let alone = answers(&open, &DESKTOP);
        assert!(!alone.is_empty(), "{name}");
        for (screen, lines) in LAPTOPS.into_iter().flat_map(|at| [15, 24, 25, 60].map(|n| (at, n)))
        {
            let beside = HudState { approvals: asks(&[lines]).approvals, ..open.clone() };
            assert_eq!(answers(&beside, &screen), alone, "{name}, {lines} lines, {screen:?}");
        }
    }
}

#[test]
fn a_reply_shows_beside_any_question() {
    let reply = HudPanel::Markdown(Untrusted::new("What it does.\n".repeat(40)));
    for (screen, lines) in LAPTOPS.into_iter().flat_map(|at| [15, 24, 25, 60].map(|n| (at, n))) {
        let state = HudState { panel: Some(reply.clone()), ..asks(&[lines, 1]) };
        let said: Vec<_> = read(&state, &screen).iter().flat_map(said).collect();
        assert!(said.iter().any(|text| text.starts_with("What it does.")), "{lines}, {screen:?}");
    }
}

fn said(frame: &Frame) -> Vec<String> {
    texts(&frame.strip.items).into_iter().map(str::to_owned).collect()
}

#[test]
fn what_waits_shows_or_is_named_at_every_size_of_the_hud() {
    let screens = LAPTOPS.into_iter().chain([DESKTOP, screen(1366, 696, 150)]);
    for (screen, scale_pct) in screens.flat_map(|at| [75, 100, 125, 150, 200].map(|n| (at, n))) {
        for lines in [&[1][..], &[4, 4], &[24], &[60], &[60, 20, 1], &[1, 60, 60, 60]] {
            let mut state = busy(lines);
            state.layout.scale_pct = scale_pct;
            let frame = lay(&state, &screen);
            let (left_out, case) =
                (left_out(&frame), format!("{lines:?} at {scale_pct}, {screen:?}"));
            assert!(denies(&frame) > 0, "{case}");
            assert_eq!(denies(&frame) + counted(&frame), lines.len(), "{case}: {left_out}");
            let resumes = takes(&frame, |input| *input == HudInput::ContinueDesktopJobs);
            assert_eq!(resumes == 0, left_out.contains("a job"), "{case}: {left_out}");
            let closes = takes(&frame, |input| *input == HudInput::DismissPanel);
            assert_eq!(closes == 0, left_out.contains("a panel"), "{case}: {left_out}");
        }
    }
}

/// Whether the strip has room for one more line than it shows.
fn has_room_for_a_line(frame: &Frame, screen: &Screen) -> bool {
    // The indicators keep 22 pixels of the 32 that the margins leave.
    frame.strip.bounds.h + 22 + GAP + SMALL_LINE <= screen.work_area.h - 32
}

#[test]
fn the_first_run_takes_only_what_the_rest_leaves_and_is_named_where_that_is_too_little() {
    let choices = |frame: &Frame| takes(frame, |input| matches!(input, HudInput::FirstRun { .. }));
    let view = first_run::view(&first_run::ALL, false);
    for lines in [&[][..], &[1], &[3], &[1, 1], &[4, 60, 1], &[60, 1]] {
        let alone = if lines.len() % 2 == 1 { busy(lines) } else { asks(lines) };
        let beside = HudState { first_run: Some(view.clone()), ..alone.clone() };
        let (mut choice_shows, mut named) = (0, 0);
        for h in 100..900 {
            let screen = screen(1366, h, 100);
            let case = format!("{lines:?}, {h} pixels high");
            let pages = [&alone, &beside].map(|state| read(state, &screen));
            let [first, second] = pages.each_ref().map(|pages| &pages[0]);
            // What else can be answered is there all the same, the long question after the first
            // only while the row leaves it room.
            let answers = |pages: &[Frame], place: usize| {
                let id = alone.approvals[place].id;
                let allows = |frame: &Frame| {
                    frame.strip.hits().any(|(_, input)| *input == HudInput::Approve(id))
                };
                pages.iter().any(allows)
            };
            for (place, count) in lines.iter().enumerate() {
                let [alone, beside] = pages.each_ref().map(|pages| answers(pages, place));
                assert!(beside || !alone || (place > 0 && *count > 4), "{place}: {case}");
            }
            for input in [HudInput::ContinueDesktopJobs, HudInput::DismissPanel] {
                let [alone, beside] = [first, second]
                    .map(|frame| frame.strip.hits().filter(|(_, other)| **other == input).count());
                assert_eq!(alone, beside, "{input:?}: {case}");
            }
            let all = |frame: &Frame| denies(frame) + counted(frame) == lines.len();
            assert!(all(second) || !all(first), "{case}");

            let says = left_out(second).contains("the intro");
            match choices(second) {
                0 => assert!(says || !has_room_for_a_line(second, &screen), "{case}"),
                all => assert_eq!((all, says), (3, false), "{case}"),
            }
            choice_shows += usize::from(choices(second) > 0);
            named += usize::from(says);
        }
        assert!(choice_shows > 100 && named > 100, "{lines:?}: {choice_shows}, {named}");
    }
}

/// The buttons of all that waits beside the open panel, and where each is.
fn beside_the_panel(frame: &Frame) -> (Vec<(Rect, HudInput)>, Vec<Rect>) {
    let hits = frame.strip.hits().filter(|(_, input)| **input != HudInput::DismissPanel);
    let turns = frame.strip.turns().filter(|(_, turn)| turn.text != Paged::Panel);
    (hits.map(|(at, input)| (*at, input.clone())).collect(), turns.map(|(at, _)| *at).collect())
}

#[test]
fn a_panel_that_grows_moves_no_button_beside_it() {
    let reply =
        |lines: usize| HudPanel::Markdown(Untrusted::new("What it does.\n\n".repeat(lines)));
    let calls = |count: usize| {
        let calls = vec![bypass::call(5, Tier::Reversible, "Move 212 files"); count];
        HudPanel::Bypassed { calls, older: 0 }
    };
    let grows: [&dyn Fn(usize) -> HudPanel; 2] = [&reply, &calls];
    let screens = LAPTOPS.into_iter().chain([screen(1366, 696, 150)]);
    let mut in_pages = 0;
    for (screen, scale_pct) in screens.flat_map(|at| [100, 150].map(|scale_pct| (at, scale_pct))) {
        for (nth, lines) in
            [&[24][..], &[20], &[60], &[60, 1], &[4, 12], &[]].into_iter().enumerate()
        {
            for (corner, busy) in CORNERS.into_iter().zip([true, false, false, true]) {
                let mut state = asks(lines);
                (state.layout.corner, state.layout.scale_pct) = (corner, scale_pct);
                if busy {
                    let [render, export] = [(1, JobStatus::Running), (2, JobStatus::Queued)]
                        .map(|(n, at)| job(n, "render", at));
                    state.lease = Some(HudLease::TookOver { job: render.id });
                    state.jobs = vec![render, export];
                    state.first_run = Some(first_run::view(&first_run::ALL, false));
                }
                let mut buttons = |lines: usize| {
                    state.panel = Some(grows[nth % 2](lines));
                    beside_the_panel(&lay(&state, &screen))
                };
                let first = buttons(1);
                in_pages += usize::from(!first.1.is_empty());
                for count in [2, 3, 4, 5, 6, 7, 8, 10, 14, 40] {
                    assert_eq!(
                        buttons(count),
                        first,
                        "{count} beside {lines:?} at {scale_pct}, {corner:?} on {screen:?}"
                    );
                }
            }
        }
    }
    assert!(in_pages > 100, "{in_pages}");
}

#[test]
fn one_that_can_be_allowed_has_a_place_before_the_last_that_nobody_can() {
    let mut state = asks(&[1, 1, 1, 1, 1, 1]);
    for hides in &mut state.approvals[..4] {
        "rm -r\u{200b} build".clone_into(&mut hides.summary);
    }
    let frame = lay(&state, &DESKTOP);
    let shows: Vec<_> = (0..6)
        .filter(|place| {
            let deny = HudInput::Deny(state.approvals[*place].id);
            frame.strip.hits().any(|(_, input)| *input == deny)
        })
        .collect();
    assert_eq!((shows, allows(&frame), counted(&frame)), (vec![0, 1, 4], 1, 3));
}

#[test]
fn the_line_that_names_the_rest_can_be_read_however_faint_the_hud_is() {
    let mut state = asks(&[1]);
    state.layout.opacity_pct = 20;
    let mut only_named = 0;
    for h in 100..200 {
        let frame = lay(&state, &screen(1366, h, 100));
        let named = !left_out(&frame).is_empty();
        only_named += usize::from(named && denies(&frame) == 0);
        let readable = frame.strip.opacity_pct >= ASKING_OPACITY;
        assert_eq!(readable, named || denies(&frame) > 0, "{h} pixels high");
    }
    assert!(only_named > 20, "{only_named}");
}

/// An engine that cannot lay out any text of more than so many characters.
#[derive(Debug)]
struct Fails(usize);

impl TextMeasure for Fails {
    fn measure(&self, content: &str, width: u32, size: u32, weight: Weight) -> Option<Extent> {
        let can = content.chars().count() <= self.0;
        can.then(|| FixedWidth.measure(content, width, size, weight)).flatten()
    }
}

#[test]
fn a_panel_shows_or_is_named_when_the_engine_cannot_lay_out_its_text() {
    let mut state = busy(&[1]);
    state.panel = Some(HudPanel::Learned { lines: vec!["Go to a timecode. ".repeat(9); 60] });
    let (mut shows, mut named) = (0, 0);
    for (engine, h) in
        [Fails(0), Fails(40)].iter().flat_map(|with| (300..1_300).map(move |h| (with, h)))
    {
        let screen = screen(1366, h, 100);
        let frame = layout(&state, Standing::Latest, &screen, NOW, engine, Pages::default());
        let closes = takes(&frame, |input| *input == HudInput::DismissPanel);
        let says = left_out(&frame).contains("a panel");
        assert_eq!(closes == 0, says, "{engine:?}, {h} pixels high");
        shows += closes;
        named += usize::from(says);
    }
    assert!(shows > 500 && named > 100, "{shows} and {named}");
}

/// How many lines show of the approval in this place.
fn lines_of(frame: &Frame, state: &HudState, place: usize) -> u32 {
    let summary = &state.approvals[place].summary;
    let lines = frame.strip.items.iter().find_map(|item| {
        let Item::Text(text) = item else { return None };
        (text.content == *summary).then_some(text.max_lines)
    });
    lines.unwrap_or(0)
}

/// The strip on work areas from 100 to 1,300 pixels high.
fn at_every_height(state: &HudState) -> Vec<(u32, Frame)> {
    (100..1_300).map(|h| (h, lay(state, &screen(1366, h, 100)))).collect()
}

/// The height of the lowest one from which on `wanted` holds.
fn from(frames: &[(u32, Frame)], wanted: impl Fn(&Frame) -> bool) -> u32 {
    frames.iter().rfind(|(_, frame)| !wanted(frame)).unwrap().0 + 1
}

#[test]
fn the_room_goes_to_what_waits_in_one_order() {
    let resumes = |frame: &Frame| takes(frame, |input| *input == HudInput::ContinueDesktopJobs) > 0;
    let closes = |frame: &Frame| takes(frame, |input| *input == HudInput::DismissPanel) > 0;
    let picks = |frame: &Frame| takes(frame, |input| matches!(input, HudInput::Answer { .. })) == 5;
    let options = ["Yes", "No", "The other one", "Both", "None"].map(str::to_owned).to_vec();
    let question = "Sharpen this face?".to_owned();
    let panel = HudPanel::Confirm { image: None, question, options, id: 41 };

    // The mic and the margins take 80 pixels. A row takes 6 more than its height: a line of a
    // question 18, its answers 38, "Next" 38, the line that names what has no room 16, Continue
    // 32, the panel's title 54, a page of it 172 and all of it 246.
    let state = HudState { panel: Some(panel.clone()), ..busy(&[60, 1, 20]) };
    let frames = at_every_height(&state);
    let lines =
        |place: usize, least: u32| from(&frames, |frame| lines_of(frame, &state, place) >= least);
    assert_eq!(lines(0, 1), 180, "one line of the first");
    assert_eq!(lines(0, 4), 256, "four of them, beside the line that names the rest");
    assert_eq!(from(&frames, resumes), 294);
    assert_eq!(from(&frames, closes), 354);
    let page = |frame: &Frame| texts(&frame.strip.items).contains(&"Sharpen this face?");
    assert_eq!(from(&frames, page), 472);
    assert_eq!(from(&frames, picks), 546);
    assert_eq!(lines(1, 1), 608, "the short one");
    assert_eq!(lines(0, 8), 680, "eight lines of the first");
    assert_eq!(lines(2, 4), 774, "the start of the last");
    assert_eq!(lines(2, 20), 1_062, "all of it");
    assert_eq!(lines(0, 13), 1_152, "the pages take the rest");

    // A first question that can show whole does before the start of a long one after it.
    let state = HudState { panel: Some(panel), ..busy(&[20, 1, 21]) };
    let frames = at_every_height(&state);
    let whole = |place: usize| {
        let id = state.approvals[place].id;
        from(&frames, |frame| frame.strip.hits().any(|(_, input)| *input == HudInput::Approve(id)))
    };
    let start = from(&frames, |frame| lines_of(frame, &state, 2) >= 4);
    assert_eq!([whole(1), whole(0), start, whole(2)], [608, 858, 952, 1_258]);

    // The next one takes the place of a first one that nobody can allow.
    let mut state = busy(&[1, 60]);
    "rm -r\u{200b} build".clone_into(&mut state.approvals[0].summary);
    let frames = at_every_height(&state);
    let lines = |least: u32| from(&frames, |frame| lines_of(frame, &state, 1) >= least);
    let both = from(&frames, |frame| denies(frame) == 2);
    assert_eq!([lines(4), from(&frames, resumes), lines(8), both], [256, 294, 426, 466]);
    assert_eq!(lines(12), 538, "the panel shows whole, and takes no more");
}

#[test]
fn a_question_shows_whole_where_the_open_panel_keeps_a_page_with_its_answers() {
    let learned = |lines: usize| HudPanel::Learned { lines: vec!["A step.".to_owned(); lines] };
    let options = (1..=6).map(|n| format!("Take {n}")).collect();
    let question = "Which?\n".repeat(10);
    let least = |panel: Option<HudPanel>| {
        let state = HudState { panel, ..asks(&[12]) };
        from(&at_every_height(&state), |frame| allows(frame) == 1)
    };
    for (name, panel, height) in [
        ("a low panel shows whole", learned(1), 54),
        ("a page of a high one", learned(60), 172),
        ("a page with the sizes", HudPanel::CommonSettings, 172),
        (
            "a page with six answers",
            HudPanel::Confirm { image: None, question, options, id: 41 },
            298,
        ),
    ] {
        assert_eq!(least(Some(panel)) - least(None), GAP + height, "{name}");
    }
}
