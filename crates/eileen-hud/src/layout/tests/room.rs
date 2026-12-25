//! How the rows of the strip share its room: a long question shows whole where it can, and what
//! else waits for the user is never left out without a word.

use eileen_contracts::hud::{Corner, HudInput, HudLease, HudPanel, HudState};
use eileen_contracts::ids::ApprovalId;
use eileen_contracts::jobs::JobStatus;

use super::parts::texts;
use super::whole::whole;
use super::{DESKTOP, approval, click_only, job, lay, read, state};
use crate::draw::{Frame, Rect};
use crate::layout::Screen;

const fn screen(w: u32, h: u32, dpi_pct: u16) -> Screen {
    Screen { work_area: Rect { x: 0, y: 0, w, h }, dpi_pct }
}

fn takes(frame: &Frame, wanted: fn(&HudInput) -> bool) -> usize {
    frame.strip.hits().filter(|(_, input)| wanted(input)).count()
}

fn allows(frame: &Frame) -> usize {
    takes(frame, |input| matches!(input, HudInput::Approve(_)))
}

fn denies(frame: &Frame) -> usize {
    takes(frame, |input| matches!(input, HudInput::Deny(_)))
}

/// How many approvals the strip says are waiting besides the ones it shows.
fn counted(frame: &Frame) -> usize {
    let said = texts(&frame.strip.items);
    let count = said.iter().find(|text| text.ends_with(" waiting") && text.contains("approval"));
    count.map_or(0, |text| text.split(' ').next().unwrap().parse().unwrap())
}

/// Approvals whose summaries have so many lines.
fn asks(lines: &[usize]) -> HudState {
    let mut state = state(Corner::BottomRight);
    let summary = |count: usize| vec!["rm -r build"; count].join("\n");
    state.approvals = (1..).zip(lines).map(|(n, count)| click_only(n, &summary(*count))).collect();
    state
}

/// A state in which the user also opened a panel and took over from a job.
fn busy(lines: &[usize]) -> HudState {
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
    assert_eq!(clicks(&[25, 20, 1], 430), ("deny 1".to_owned(), 2));
    assert_eq!(clicks(&[3, 24, 24], 450), ("allow 1, deny 1, deny 2, deny 3".to_owned(), 0));
}

#[test]
fn a_question_comes_before_the_lease_and_the_panel() {
    let closes = |frame: &Frame| takes(frame, |input| *input == HudInput::DismissPanel);
    let mut question_alone = 0;
    for h in 60..400 {
        let screen = screen(1366, h, 100);
        let (alone, beside) = (lay(&asks(&[1]), &screen), lay(&busy(&[1]), &screen));
        assert_eq!(denies(&beside), denies(&alone), "{h} pixels high");
        question_alone += usize::from(denies(&beside) > closes(&beside));
    }
    assert!(question_alone > 0, "some heights have room for the question and not for the panel");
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
