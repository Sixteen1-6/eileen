//! The bar of the bypass mode stays while the HUD hides, and its button works whatever else
//! happens.

use eileen_contracts::hud::{HudBypass, HudBypassCover, HudInput, HudJob, HudState, Indicators};
use eileen_contracts::ids::JobId;
use eileen_contracts::jobs::JobStatus;

use super::{
    DESKTOP, Session, asking, at, click, draws, email, find, frame, say, show, showing, state,
    undrawn, up, words,
};
use crate::draw::Rect;
use crate::layout::{Standing, while_hidden};
use crate::session::{Click, MIN_SETTLE, holds};
use crate::text::FixedWidth;

const END: HudInput = HudInput::EndBypass;

/// What the strip says while the HUD hides.
const BAR: [&str; 3] = ["Everything allowed: 42 min left", "12 calls let through", "Ask me again"];

/// `state` with the mode on for one task.
fn allowed(state: HudState) -> HudState {
    let covers =
        vec![HudBypassCover { what: "fix the build".to_owned(), seconds_left: Some(2_520) }];
    let bypass = Some(HudBypass { covers, let_through: 12 });
    HudState { indicators: Indicators { bypass, ..state.indicators }, ..state }
}

#[test]
fn the_bar_stays_while_the_rest_of_the_hud_hides() {
    let open = allowed(asking(&[email()]));
    let mut session = showing(&open);
    let allow = HudInput::Approve(email());
    let (button, answer) = (find(&session, &END), find(&session, &allow));

    session.hide(true, at(1_000));
    assert!(session.shows());
    let alone = while_hidden(&open, Standing::Latest, &DESKTOP, at(1_000), &FixedWidth);
    assert_eq!(undrawn(&session), alone);
    assert_eq!(click(&mut session, button, 1_010), Some(END), "where it still shows");
    assert_eq!(session.click(answer.0, answer.1, true, up(2_000), at(0)), Click::Nothing);
    draws(&mut session, 2_000);
    assert_eq!(words(frame(&session)), BAR);
    let button = find(&session, &END);
    assert_eq!(click(&mut session, button, 2_010), Some(END));

    session.hide(false, at(5_000));
    assert_eq!(click(&mut session, button, 5_010), Some(END), "where it still shows");
    draws(&mut session, 6_000);
    assert_eq!(find(&session, &allow), answer, "it is back");
    assert_eq!(click(&mut session, answer, 6_499), None, "as a new one");
    assert_eq!(click(&mut session, answer, 7_100), Some(allow));
}

#[test]
fn a_mode_that_begins_or_ends_while_the_hud_hides_brings_its_bar_or_takes_it_away() {
    let mut session = Session::new(DESKTOP, MIN_SETTLE, FixedWidth);
    assert!(!session.shows(), "nothing before the first state");
    session.hide(true, at(0));
    say(&mut session, &state(), 0);
    assert!(!session.shows());
    assert_eq!(undrawn(&session), None);

    show(&mut session, &allowed(state()), 1_000);
    assert!(session.shows());
    assert_eq!(words(frame(&session)), BAR);
    session.tick(at(1_500));
    assert_eq!(undrawn(&session), None, "it is on screen");

    say(&mut session, &state(), 2_000);
    assert!(!session.shows());
    assert_eq!(undrawn(&session), None);
    show(&mut session, &allowed(state()), 3_000);
    assert_eq!(words(frame(&session)), BAR, "drawn again when it comes back");

    say(&mut session, &state(), 4_000);
    session.hide(false, at(5_000));
    draws(&mut session, 5_000);
    assert_eq!(words(frame(&session)), ["Listening"]);
}

#[test]
fn a_click_ends_the_mode_at_once_whoever_made_it() {
    for hidden in [false, true] {
        for physical in [false, true] {
            let mut session = Session::new(DESKTOP, MIN_SETTLE, FixedWidth);
            session.hide(hidden, at(0));
            show(&mut session, &allowed(state()), 0);
            let ends = |session: &mut Session, ms: u32| {
                let (x, y) = find(session, &END);
                matches!(session.click(x, y, physical, up(ms), at(0)), Click::Send(_))
            };
            assert!(ends(&mut session, 0), "as soon as it shows");
            assert!(ends(&mut session, 10), "right after another click");
            session.state_line(b"{", up(20), at(20)).unwrap_err();
            assert!(ends(&mut session, 30), "while the display is out of date");
            assert_eq!(session.draw(|_| Err("the device is lost")), Err("the device is lost"));
            assert!(ends(&mut session, 40), "after a drawing that failed");
            draws(&mut session, 50);
            let said = words(frame(&session));
            assert!(said.contains(&"Everything may be allowed"), "{said:?}");
            assert!(said.contains(&"Display out of date"), "{said:?}");
            assert!(ends(&mut session, 60));
        }
    }
}

#[test]
fn a_double_click_on_the_count_opens_the_list_once() {
    let mut session = showing(&allowed(state()));
    let count = find(&session, &HudInput::ShowBypassed);
    assert_eq!(click(&mut session, count, 499), None, "it has to settle");
    assert_eq!(click(&mut session, count, 1_000), Some(HudInput::ShowBypassed));
    assert_eq!(click(&mut session, count, 1_200), None);
}

#[test]
fn a_double_click_on_ask_me_again_starts_nothing() {
    let queued = |n: u64| HudJob {
        id: JobId::from_parts(n, 1),
        name: "render the cut".to_owned(),
        ordinal: None,
        route: "Claude".to_owned(),
        status: JobStatus::Queued,
        line: None,
        pct: None,
        focus: false,
        paused: false,
    };
    // Once the bar is gone, the second job's "Start anyway" is where its button was.
    let jobs = HudState { jobs: vec![queued(1), queued(2)], ..state() };
    let mut session = showing(&allowed(jobs.clone()));
    let button = find(&session, &END);
    assert_eq!(click(&mut session, button, 1_000), Some(END));
    show(&mut session, &jobs, 1_050);
    let start = HudInput::StartAnyway(JobId::from_parts(2, 1));
    let there = |(rect, _): &(&Rect, &HudInput)| holds(rect, button.0, button.1);
    assert_eq!(frame(&session).strip.hits().find(there).unwrap().1, &start);
    assert_eq!(click(&mut session, button, 1_200), None);
    assert_eq!(click(&mut session, button, 1_800), Some(start));
}
