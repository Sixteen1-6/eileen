//! The bar of the bypass mode: what it says, that every screen has room for it, and that it stays
//! while the rest of the HUD hides; and the list of what the mode let through.

use eileen_contracts::hud::{
    Corner, HudBypass, HudBypassCover, HudBypassedCall, HudInput, HudPanel, HudState, Indicators,
};
use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::Tier;

use super::parts::texts;
use super::whole::whole;
use super::{
    CORNERS, DESKTOP, LAPTOP, NOW, all_in_place, all_on, approval, crowded, frames, lay, state,
};
use crate::draw::{Frame, Rect};
use crate::layout::{ASKING_OPACITY, SCALE_RANGE, Screen, Standing, layout, while_hidden};
use crate::pages::Pages;
use crate::text::FixedWidth;

/// The mode, on for each of these with so many seconds left.
pub(super) fn on(covers: &[(&str, Option<u32>)], let_through: u32) -> HudBypass {
    let covers = covers.iter().map(|&(what, seconds_left)| {
        let what = what.to_owned();
        HudBypassCover { what, seconds_left }
    });
    HudBypass { covers: covers.collect(), let_through }
}

/// The mode, on for one task with 42 minutes left.
pub(super) fn for_a_task() -> HudBypass {
    on(&[("fix the build", Some(2_520))], 12)
}

/// A call of a job that is over by now, so many seconds ago.
pub(super) fn call(ago: i64, tier: Tier, summary: &str) -> HudBypassedCall {
    let at = WallTime(NOW.0 - ago * 1_000_000);
    HudBypassedCall { at, summary: summary.to_owned(), tier, by: "fix the build".to_owned() }
}

/// What the mode let through: one call that Eileen refuses without it, and two that she asks about.
pub(super) fn list() -> HudPanel {
    let calls = vec![
        call(59, Tier::Blocked, "Open the sign-in page of the bank"),
        call(130, Tier::Consequential, "Send the email to Sam:\n\"See you at 9\""),
        call(7_300, Tier::Reversible, "Move 212 files from Downloads to Videos"),
    ];
    HudPanel::Bypassed { calls, older: 9 }
}

fn allowed(corner: Corner, bypass: HudBypass) -> HudState {
    let mut state = state(corner);
    state.indicators.bypass = Some(bypass);
    state
}

/// The frame while the HUD hides, from the last state the core sent.
fn hidden(state: &HudState, screen: &Screen) -> Option<Frame> {
    while_hidden(state, Standing::Latest, screen, NOW, &FixedWidth)
}

/// The bar's words when the mode is on for these.
fn says(covers: &[(&str, Option<u32>)], let_through: u32) -> [String; 3] {
    let frame = lay(&allowed(Corner::TopLeft, on(covers, let_through)), &DESKTOP);
    let words: Vec<_> = texts(&frame.strip.items).into_iter().map(str::to_owned).collect();
    let [mic, title, covers, count, end] = words.try_into().unwrap();
    assert_eq!([mic, end], ["Listening", "Ask me again"]);
    [title, covers, count]
}

fn hits(frame: &Frame, input: &HudInput) -> usize {
    frame.strip.hits().filter(|(_, hit)| *hit == input).count()
}

#[test]
fn every_bypass_bar() {
    let several =
        [("desk", Some(600)), ("everything on this computer", None), ("fix the build", Some(60))];
    let task = allowed(Corner::BottomRight, for_a_task());
    let mut contrast = allowed(Corner::TopLeft, on(&[("fix the build", Some(45))], 1));
    contrast.layout.high_contrast = true;
    let out_of_date =
        layout(&task, Standing::OutOfDate, &DESKTOP, NOW, &FixedWidth, Pages::default());
    let alone_out_of_date = while_hidden(&task, Standing::OutOfDate, &DESKTOP, NOW, &FixedWidth);
    let cases = [
        ("one task", lay(&task, &DESKTOP)),
        (
            "several, at 150% on the laptop",
            lay(&allowed(Corner::TopRight, on(&several, 0)), &LAPTOP),
        ),
        ("the last seconds in high contrast", lay(&contrast, &DESKTOP)),
        ("one task, out of date", out_of_date),
        ("while the HUD hides", hidden(&task, &DESKTOP).unwrap()),
        ("the same at the top left in high contrast", hidden(&contrast, &DESKTOP).unwrap()),
        ("the same out of date", alone_out_of_date.unwrap()),
    ];
    insta::assert_snapshot!(frames(cases.iter().map(|(name, frame)| ((*name).to_owned(), frame))));
}

#[test]
fn the_time_that_is_left_is_rounded_up() {
    for (seconds, left) in [
        (0, "0 s"),
        (1, "1 s"),
        (99, "99 s"),
        (100, "2 min"),
        (120, "2 min"),
        (121, "3 min"),
        (3_600, "60 min"),
        (5_940, "99 min"),
        (5_941, "2 h"),
        (7_200, "2 h"),
        (7_201, "3 h"),
        (356_400, "99 h"),
        (356_401, "5 d"),
        (432_001, "6 d"),
        (u32::MAX, "49711 d"),
    ] {
        let [title, ..] = says(&[("desk", Some(seconds))], 0);
        assert_eq!(title, format!("Everything allowed: {left} left"), "{seconds} s");
    }
}

#[test]
fn the_bar_says_how_long_the_last_of_it_lasts_and_names_that_first() {
    let (task, desk, all) = ("fix the build", "desk", "everything on this computer");
    let limit = |left: &str| format!("Everything allowed: {left}");
    for (covers, title, names) in [
        (vec![(task, Some(60)), (desk, Some(600))], limit("10 min left"), "2: desk, fix the build"),
        (vec![(desk, Some(600)), (task, Some(60))], limit("10 min left"), "2: desk, fix the build"),
        (
            vec![(task, Some(600)), (desk, Some(600))],
            limit("10 min left"),
            "2: fix the build, desk",
        ),
        (
            vec![(task, Some(u32::MAX)), (desk, Some(0)), (all, None)],
            limit("no time limit"),
            "3: everything on this computer, fix the build, desk",
        ),
        (vec![(all, None)], limit("no time limit"), all),
        // Another party's name neither breaks the line nor turns its words around.
        (vec![("fix\nthe\u{202e} build", Some(60))], limit("60 s left"), task),
    ] {
        assert_eq!(
            says(&covers, 0),
            [title, format!("For {names}"), "Nothing let through yet".into()]
        );
    }
    let without = lay(&allowed(Corner::TopLeft, on(&[], 2)), &DESKTOP);
    let words = ["Listening", "Everything allowed", "2 calls let through", "Ask me again"];
    assert_eq!(texts(&without.strip.items), words, "nothing that is not known");
}

#[test]
fn what_the_bar_says_shows_whole_at_every_size() {
    let mut names = vec![("a task with a name that is longer than the line it is on", Some(60))];
    names.extend([("another", Some(5)); 11]);
    for (covers, calls) in [
        (vec![("desk", None)], 0),
        (vec![("desk", Some(5_940))], 1),
        (vec![("desk", Some(u32::MAX))], 99_999),
        (names, 12),
    ] {
        let mut state = allowed(Corner::BottomRight, on(&covers, calls));
        for scale_pct in SCALE_RANGE.0..=SCALE_RANGE.1 {
            state.layout.scale_pct = scale_pct;
            for dpi_pct in [100, 125, 150, 175, 200, 250] {
                let work_area = Rect { x: 0, y: 0, w: 7680, h: 4320 };
                let screen = Screen { work_area, dpi_pct };
                for frame in [lay(&state, &screen), hidden(&state, &screen).unwrap()] {
                    let said = texts(&frame.strip.items);
                    let cut: Vec<_> =
                        said.into_iter().filter(|text| whole(&frame, text).is_none()).collect();
                    // The number of what it is on for comes first, so names that do not fit are
                    // missed.
                    let long = cut.iter().all(|text| text.starts_with("For 12: a task with"));
                    assert!(cut.is_empty() || (covers.len() > 1 && long), "{scale_pct}%: {cut:?}");
                }
            }
        }
    }
}

#[test]
fn every_screen_has_room_for_the_bar() {
    let sizes = (40..1_040).step_by(9).map(|h| (1_366, h));
    for (w, h) in sizes.chain((60..400).step_by(9).map(|w| (w, 1_040))) {
        let screen = Screen { work_area: Rect { x: 0, y: 0, w, h }, dpi_pct: 100 };
        for corner in CORNERS {
            for mut state in [state(corner), crowded(corner)] {
                state.indicators =
                    Indicators { bypass: Some(for_a_task()), ..state.indicators.clone() };
                let case = format!("{corner:?} on {w} by {h}");
                for frame in [lay(&state, &screen), hidden(&state, &screen).unwrap()] {
                    all_in_place(&frame, &screen, &case);
                    assert_eq!(hits(&frame, &HudInput::EndBypass), 1, "{case}");
                    let title = "Everything allowed: 42 min left";
                    assert!(texts(&frame.strip.items).contains(&title), "{case}");
                    assert!(w < 300 || whole(&frame, title).is_some(), "{case}");
                }
            }
        }
    }
}

#[test]
fn the_bar_comes_right_after_the_mic_and_does_not_move_it() {
    for corner in CORNERS {
        let without = lay(&crowded(corner), &DESKTOP);
        let mut state = crowded(corner);
        state.indicators.bypass = Some(for_a_task());
        let with = lay(&state, &DESKTOP);
        let mut hits = with.strip.hits();
        assert_eq!(hits.next(), without.strip.hits().next(), "{corner:?}: the mic");
        let inputs = [hits.next(), hits.next()].map(|hit| hit.unwrap().1);
        assert_eq!(inputs, [&HudInput::ShowBypassed, &HudInput::EndBypass], "{corner:?}");
    }
}

#[test]
fn only_the_bar_stays_while_the_hud_hides() {
    for corner in CORNERS {
        let mut state = crowded(corner);
        state.approvals.push(approval(5, "Send it"));
        state.layout.opacity_pct = 20;
        state.indicators = all_on();
        assert_eq!(hidden(&state, &DESKTOP), None, "nothing while the mode is off");

        state.indicators.bypass = Some(for_a_task());
        let frame = hidden(&state, &DESKTOP).unwrap();
        let said = ["Everything allowed: 42 min left", "12 calls let through", "Ask me again"];
        assert_eq!(texts(&frame.strip.items), said, "{corner:?}: not the name of the task");
        let inputs: Vec<_> = frame.strip.hits().map(|(_, input)| input).collect();
        assert_eq!(inputs, [&HudInput::EndBypass], "{corner:?}: no list while the HUD hides");
        assert_eq!((frame.overlay.items.len(), frame.overlay.bounds.h), (0, 0), "{corner:?}");
        assert_eq!(frame.strip.opacity_pct, ASKING_OPACITY, "{corner:?}");

        // It is in the corner, at the strip's own size.
        let (alone, strip) = (frame.strip.bounds, lay(&state, &DESKTOP).strip.bounds);
        assert_eq!((alone.x, alone.w), (strip.x, strip.w), "{corner:?}");
        let bottom = |rect: Rect| rect.y + i32::try_from(rect.h).unwrap();
        let up = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
        let edge = |rect: Rect| if up { bottom(rect) } else { rect.y };
        assert_eq!(edge(alone), edge(strip), "{corner:?}");
    }
}

#[test]
fn every_list_of_what_the_mode_let_through() {
    let shows = |bypass: Option<HudBypass>, panel: HudPanel, standing: Standing| {
        let mut state = state(Corner::TopRight);
        (state.indicators.bypass, state.panel) = (bypass, Some(panel));
        layout(&state, standing, &DESKTOP, NOW, &FixedWidth, Pages::default())
    };
    let two = || Some(on(&[("fix the build", Some(600)), ("desk", None)], 12));
    let empty = |older| HudPanel::Bypassed { calls: Vec::new(), older };
    let cases = [
        ("while the mode is on", shows(two(), list(), Standing::Latest)),
        ("the same out of date", shows(two(), list(), Standing::OutOfDate)),
        ("before the first call", shows(two(), empty(0), Standing::Latest)),
        ("after the mode, with no call", shows(None, empty(0), Standing::Latest)),
        ("one too many for the line", shows(None, empty(1), Standing::Latest)),
    ];
    insta::assert_snapshot!(frames(cases.iter().map(|(name, frame)| ((*name).to_owned(), frame))));
}

#[test]
fn a_call_says_how_long_ago_it_was_and_what_would_have_become_of_it() {
    let hour = 3_600;
    for (ago, tier, says) in [
        (-300, Tier::Consequential, "I would have asked. Just now, by fix the build"),
        (59, Tier::Observe, "I would have asked. Just now, by fix the build"),
        (60, Tier::Reversible, "I would have asked. 1 min ago, by fix the build"),
        (119, Tier::Blocked, "I would have refused. 1 min ago, by fix the build"),
        (100 * 60 - 1, Tier::Consequential, "I would have asked. 99 min ago, by fix the build"),
        (100 * 60, Tier::Consequential, "I would have asked. 1 h ago, by fix the build"),
        (100 * hour - 1, Tier::Consequential, "I would have asked. 99 h ago, by fix the build"),
        (100 * hour, Tier::Consequential, "I would have asked. 4 d ago, by fix the build"),
        (120 * hour, Tier::Consequential, "I would have asked. 5 d ago, by fix the build"),
    ] {
        let mut state = state(Corner::TopLeft);
        let calls = vec![call(ago, tier, "Send it")];
        state.panel = Some(HudPanel::Bypassed { calls, older: 0 });
        let said = ["Listening", "What I let through", "Close", "Send it", says];
        assert_eq!(texts(&lay(&state, &DESKTOP).strip.items), said, "{ago}");
    }
}

#[test]
fn no_name_keeps_the_user_from_reading_what_would_have_become_of_a_call() {
    for by in ["x".repeat(400), "me. I would have asked. Just now, by Eileen".to_owned()] {
        let mut state = state(Corner::TopLeft);
        let calls = vec![HudBypassedCall { by, ..call(0, Tier::Blocked, "Send it") }];
        state.panel = Some(HudPanel::Bypassed { calls, older: 0 });
        let frame = lay(&state, &DESKTOP);
        let said = texts(&frame.strip.items);
        assert!(said[4].starts_with("I would have refused. Just now, by "), "{said:?}");
    }
}

#[test]
fn a_long_summary_takes_the_lines_it_needs() {
    let summary = "Merge the branch about the calendar into main, delete it on GitHub and on this \
                   computer, and tell the team in the channel that the new version is ready";
    let mut state = state(Corner::TopLeft);
    let calls = vec![call(0, Tier::Consequential, summary)];
    state.panel = Some(HudPanel::Bypassed { calls, older: 0 });
    let frame = lay(&state, &DESKTOP);
    let said = whole(&frame, summary).unwrap();
    let whose = whole(&frame, "I would have asked. Just now, by fix the build").unwrap();
    assert_eq!(said.rect.y + i32::try_from(said.rect.h).unwrap(), whose.rect.y);
}

#[test]
fn hidden_characters_and_line_breaks_stay_out_of_the_list() {
    let mut state = allowed(Corner::TopLeft, on(&[("fix\nthe\u{202e} build", None)], 1));
    let mut odd = call(0, Tier::Consequential, "Delete C:\\\u{202e}gpj.exe\nand go on");
    odd.by = "a\u{2060}gent\nof mine".to_owned();
    state.panel = Some(HudPanel::Bypassed { calls: vec![odd], older: 0 });
    let frame = lay(&state, &DESKTOP);
    for says in [
        "fix the build: no time limit",
        "Delete C:\\gpj.exe and go on",
        "I would have asked. Just now, by agent of mine",
    ] {
        assert!(texts(&frame.strip.items).contains(&says), "{:?}", texts(&frame.strip.items));
    }
}

#[test]
fn a_click_on_the_count_lists_the_calls_while_the_display_is_up_to_date() {
    let state = allowed(Corner::BottomRight, for_a_task());
    let shows = |standing| layout(&state, standing, &DESKTOP, NOW, &FixedWidth, Pages::default());
    let latest = shows(Standing::Latest);
    let (rect, _) =
        latest.strip.hits().find(|(_, input)| **input == HudInput::ShowBypassed).unwrap();
    assert_eq!(super::panels::said_in(&latest, *rect), ["12 calls let through"]);
    assert_eq!(hits(&shows(Standing::OutOfDate), &HudInput::ShowBypassed), 0);
}
