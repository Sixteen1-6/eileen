//! Turning the pages of a long text: which clicks turn one, when they start over, and that a click
//! approves a draft or allows a question in pages only after all of it has been on the screen.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;

use eileen_contracts::hud::{Corner, HudApproval, HudInput, HudPanel, HudState, HudTurned};
use eileen_contracts::ids::{TurnId, Untrusted};
use eileen_contracts::jobs::Tier;

use super::{
    DESKTOP, Session, asking, at, click, confirm, delete, draft, draws, email, find, frame, reply,
    say, server, show, state, up, with, words,
};
use crate::draw::{Frame, Item, Keep, Rect};
use crate::layout::Screen;
use crate::pages::Paged;
use crate::protocol::{decode_input, encode_state};
use crate::session::{Click, Does, MIN_SETTLE};
use crate::text::FixedWidth;

/// A text of six lines that wrap, for which the texts here need a few pages.
fn steps() -> String {
    let step = |n: usize| format!("Step {n} {}\n", "opens the page and waits ".repeat(n % 3 + 2));
    (0..6).map(step).collect()
}

/// A state with one open question, which asks this.
fn question(asks: &str) -> HudState {
    let mut state = asking(&[email()]);
    asks.clone_into(&mut state.approvals[0].summary);
    state
}

const fn screen(h: u32) -> Screen {
    Screen { work_area: Rect { x: 0, y: 0, w: 1366, h }, dpi_pct: 100 }
}

/// A session on a low screen that has shown `state` since the process started.
fn showing(state: &HudState) -> Session {
    let mut session = Session::new(screen(300), MIN_SETTLE, FixedWidth);
    show(&mut session, state, 0);
    session
}

/// The number of the page that shows, and how many there are.
fn page(session: &Session) -> (u32, u32) {
    let said = words(frame(session)).into_iter().find_map(|text| text.strip_prefix("Page "));
    let (number, count) = said.unwrap().split_once(" of ").unwrap();
    (number.parse().unwrap(), count.parse().unwrap())
}

/// The centre of "Next" or "Back" under the page that was drawn last.
fn turn(session: &Session, next: bool) -> Option<(i32, i32)> {
    let turns = |does: &Does| matches!(does, Does::Turn(turn) if turn.next == next);
    let Rect { x, y, w, h } = session.controls.iter().find(|control| turns(&control.does))?.rect;
    Some((x + i32::try_from(w / 2).unwrap(), y + i32::try_from(h / 2).unwrap()))
}

/// Clicks there at `ms`, and draws the page that it turned to at once.
fn turns(session: &mut Session, (x, y): (i32, i32), physical: bool, ms: u32) -> bool {
    match session.click(x, y, physical, up(ms), at(ms)) {
        Click::Turned => {
            draws(session, ms);
            true
        }
        Click::Held => false,
        other @ (Click::Send(_) | Click::Nothing | Click::Refused(_)) => panic!("{other:?}"),
    }
}

#[test]
fn a_double_click_turns_one_page_and_quick_clicks_read_on() {
    let mut session = showing(&reply(&steps().repeat(4)));
    let next = turn(&session, true).unwrap();
    assert!(!turns(&mut session, next, true, 499), "nobody has read the first page yet");
    assert!(turns(&mut session, next, true, 500));
    assert!(!turns(&mut session, next, true, 650), "the second click of a double click");

    let (mut turned, mut ms) = (vec![500], 650);
    while turn(&session, true).is_some() {
        ms += 150;
        if turns(&mut session, next, true, ms) {
            turned.push(ms);
        }
    }
    let last = page(&session);
    assert_eq!(last.0, last.1);
    assert!(last.1 > 4, "{last:?}");
    assert_eq!(turned, (0..last.1 - 1).map(|page| 500 + page * 600).collect::<Vec<_>>());
    let (x, y) = next;
    assert_eq!(session.click(x, y, true, up(ms + 150), at(0)), Click::Nothing, "its place stays");
    find(&session, &HudInput::DismissPanel);
}

#[test]
fn back_works_at_once_and_the_page_that_it_shows_counts_as_a_new_one() {
    let mut session = showing(&draft(&steps(), &[]));
    let next = turn(&session, true).unwrap();
    assert!(turns(&mut session, next, true, 500));
    let back = turn(&session, false).unwrap();
    assert!(turns(&mut session, back, true, 510));
    assert_eq!((page(&session).0, turn(&session, false)), (1, None));
    assert!(!turns(&mut session, next, true, 1_009));
    assert!(turns(&mut session, next, true, 1_010));
}

#[test]
fn only_the_user_s_own_click_reads_on_where_a_click_can_agree() {
    let text = steps();
    let fix = Some("Open Resolve".to_owned());
    let error = |sentence: String, fix_label| with(HudPanel::Error { id: 1, sentence, fix_label });
    let mut offer = server("com.example");
    let Some(HudPanel::RouteProposal(route)) = &mut offer.panel else { panic!("another panel") };
    route.note = Untrusted::new(text.clone());
    let asked = Untrusted::new(text.clone());
    for (state, asks) in [
        (reply(&text), false),
        (with(HudPanel::SessionQuestion { id: 1, repo: None, question: asked }), false),
        (question(&text), true),
        (draft(&text, &[]), true),
        (confirm(1, &text), true),
        (error(text.clone(), None), false),
        (error(text, fix), true),
        (offer, true),
    ] {
        let mut session = showing(&state);
        let next = turn(&session, true).unwrap();
        assert_eq!(turns(&mut session, next, false, 2_000), !asks, "a program's: {state:?}");
        if asks {
            assert!(turns(&mut session, next, true, 2_010), "it never holds back the user's");
        }
        assert_eq!(page(&session).0, 2);
        let back = turn(&session, false).unwrap();
        assert!(turns(&mut session, back, false, 2_020), "nobody agrees to anything by it");
        assert_eq!(page(&session).0, 1);
    }
}

#[test]
fn a_text_stays_on_its_page_only_while_what_was_read_of_it_holds() {
    let text = steps().repeat(3);
    let more = format!("{text}and more\n");
    let asks = |state: HudState| HudState { approvals: asking(&[email()]).approvals, ..state };
    let lines = |text: &str| text.lines().map(str::to_owned).collect();
    let preview =
        |text: &str| with(HudPanel::ScenarioPreview { files: lines(text), redactions: 3 });
    let learned = |text: &str| with(HudPanel::Learned { lines: lines(text) });
    let changed = |change: fn(&mut HudApproval)| {
        let mut state = question(&text);
        change(&mut state.approvals[0]);
        state
    };
    let cases = vec![
        (reply(&text), reply(&more), true),
        (reply(&more), reply(&text), false),
        (reply(&text), draft(&text, &[]), false),
        (draft(&text, &[]), HudState { mic: super::muted().mic, ..draft(&text, &[]) }, true),
        // Its last line, which nobody has read yet.
        (draft(&text, &[]), draft(&more, &[]), false),
        (confirm(1, &text), confirm(2, &text), false),
        (confirm(1, &text), confirm(1, &more), false),
        (question(&text), HudState { mic: super::muted().mic, ..question(&text) }, true),
        (question(&text), changed(|asked| asked.seconds_left_voice = None), true),
        (preview(&text), HudState { mic: super::muted().mic, ..preview(&text) }, true),
        // Another one, which nobody has read any of.
        (preview(&text), preview(&more), false),
        (learned(&text), learned(&more), true),
        (question(&text), question(&more), false),
        (question(&text), changed(|asked| asked.tier = Tier::Reversible), false),
        (question(&text), changed(|asked| asked.id = delete()), false),
    ];
    for (seen, now, stays) in cases {
        for drawn in [false, true] {
            let mut session = showing(&seen);
            let next = turn(&session, true).unwrap();
            assert!(turns(&mut session, next, true, 1_000));
            say(&mut session, &now, 1_900);
            if drawn {
                draws(&mut session, 1_900);
            }
            assert_eq!(page(&session).0, if stays { 2 } else { 1 }, "{seen:?} then {now:?}");
            let turned = session.click(next.0, next.1, true, up(2_000), at(0));
            assert_eq!(turned == Click::Turned, stays, "{seen:?} then {now:?}, drawn: {drawn}");
        }
    }

    // A question that takes the room of some lines leaves the user where they were.
    let mut session = Session::new(screen(420), MIN_SETTLE, FixedWidth);
    show(&mut session, &draft(&text, &[]), 0);
    let next = turn(&session, true).unwrap();
    assert!(turns(&mut session, next, true, 1_000));
    let before = frame(&session).clone();
    show(&mut session, &asks(draft(&text, &[])), 2_000);
    assert!(page(&session).0 > 1);
    show(&mut session, &draft(&text, &[]), 3_000);
    assert_eq!(frame(&session), &before);
}

#[test]
fn a_question_keeps_its_page_while_another_comes_first_and_starts_over_when_it_is_asked_again() {
    let long = question(&steps());
    let mut both = long.clone();
    both.approvals.insert(0, asking(&[delete()]).approvals.remove(0));
    let mut session = showing(&long);
    let next = turn(&session, true).unwrap();
    assert!(turns(&mut session, next, true, 1_000));

    show(&mut session, &both, 2_000);
    assert!(words(frame(&session)).contains(&"Waits for its turn"));
    assert_eq!(turn(&session, true), None);
    show(&mut session, &long, 3_000);
    assert_eq!(page(&session).0, 2);
    assert!(!turns(&mut session, next, true, 3_499), "it settles like a new one");
    assert!(turns(&mut session, next, true, 3_500));

    show(&mut session, &state(), 4_000);
    show(&mut session, &long, 5_000);
    assert_eq!(page(&session).0, 1);
}

#[test]
fn a_page_turns_while_the_display_is_out_of_date_but_not_after_a_drawing_that_failed() {
    let mut session = showing(&draft(&steps(), &[]));
    let next = turn(&session, true).unwrap();
    session.state_line(b"{", up(900), at(900)).unwrap_err();
    assert!(turns(&mut session, next, true, 1_000), "the text is the one that the core sent");
    assert_eq!(page(&session).0, 2);
    let back = turn(&session, false).unwrap();

    session.move_to(screen(310), at(2_000));
    session.draw(|_| Err("the device is lost")).unwrap_err();
    for place in [next, back] {
        assert!(!turns(&mut session, place, true, 2_100), "nobody knows what is there now");
    }
    draws(&mut session, 3_000);
    let next = turn(&session, true).unwrap();
    assert!(!turns(&mut session, next, true, 3_499));
    assert!(turns(&mut session, next, true, 3_500));
}

#[test]
fn a_page_that_was_open_comes_back_after_the_hud_hid() {
    let mut session = showing(&draft(&steps(), &[]));
    let next = turn(&session, true).unwrap();
    assert!(turns(&mut session, next, true, 1_000));
    session.hide(true, at(2_000));
    assert_eq!(session.click(next.0, next.1, true, up(3_000), at(0)), Click::Nothing);
    session.hide(false, at(4_000));
    draws(&mut session, 4_000);
    assert_eq!(page(&session).0, 2);
    assert!(!turns(&mut session, next, true, 4_499), "it settles like a new one");
    assert!(turns(&mut session, next, true, 4_500));
}

/// What the strip says of each text in pages: which one shows, and of how many.
fn numbers(session: &Session) -> Vec<String> {
    let texts = words(frame(session)).into_iter().filter(|text| text.starts_with("Page "));
    texts.map(str::to_owned).collect()
}

/// The state, with "next page" or "previous page" as the `words` that the user said last, from `ms`
/// on.
fn after_words(state: &HudState, words: u32, next: bool, ms: u32) -> HudState {
    let mut state = state.clone();
    let turn = TurnId::from_parts(1, words.into());
    state.indicators.turned = Some(HudTurned { turn, next, said: at(ms) });
    state
}

#[test]
fn words_turn_a_page_once_and_by_the_rules_of_the_user_s_own_click() {
    let draft = draft(&steps(), &[]);
    let mut session = showing(&draft);
    let mut says = |words, next, ms| {
        show(&mut session, &after_words(&draft, words, next, ms), ms);
        page(&session).0
    };
    assert_eq!(says(1, true, 499), 1, "nobody has read the first page yet");
    assert_eq!(says(1, true, 600), 1, "every state carries the words until others come");
    assert_eq!(says(2, true, 610), 2);
    assert_eq!(says(2, true, 2_000), 2);
    assert_eq!(says(3, false, 2_010), 1);
    assert_eq!(says(4, true, 2_509), 1);
    assert_eq!(says(5, true, 2_510), 2);
    assert_eq!(says(6, false, 2_520), 1, "back works at once");
    assert_eq!(says(7, true, 3_020), 2);

    // The core forgot them for a while, or the HUD started again.
    show(&mut session, &draft, 4_000);
    show(&mut session, &after_words(&draft, 7, true, 5_000), 5_000);
    assert_eq!(page(&session).0, 2);
    let mut again = showing(&after_words(&draft, 5, true, 0));
    show(&mut again, &after_words(&draft, 5, true, 1_000), 1_000);
    assert_eq!(page(&again).0, 1);
    show(&mut again, &after_words(&draft, 6, true, 2_000), 2_000);
    assert_eq!(page(&again).0, 2);
}

#[test]
fn words_turn_only_a_page_that_is_still_on_the_screen() {
    let (text, next) = (steps(), |state: &HudState| after_words(state, 1, true, 1_000));
    let first = draft(&text, &[]);
    for (now, turned) in [
        (next(&first), 2),
        (next(&draft(&format!("{text}and more"), &[])), 1),
        (next(&confirm(1, &text)), 1),
    ] {
        let mut session = showing(&first);
        show(&mut session, &now, 1_000);
        assert_eq!(page(&session).0, turned, "{now:?}");
    }

    let mut session = showing(&first);
    session.move_to(screen(310), at(800));
    session.draw(|_| Err("the device is lost")).unwrap_err();
    show(&mut session, &next(&first), 1_000);
    assert_eq!(page(&session).0, 1, "nobody knows what was there");

    // Another question has taken the place of the one that they were for.
    let long = text.repeat(4);
    let mut both = HudState { panel: draft(&long, &[]).panel, ..question(&long) };
    let mut session = Session::new(screen(1_040), MIN_SETTLE, FixedWidth);
    show(&mut session, &both, 0);
    both.approvals[0].id = delete();
    show(&mut session, &next(&both), 1_000);
    assert_eq!(numbers(&session), ["Page 1 of 3", "Page 1 of 4"]);
}

#[test]
fn words_for_one_text_never_turn_another_that_came_since() {
    let first = question(&steps());
    let mut second = first.clone();
    second.approvals[0].id = delete();
    // The second shows from 2,000 on, and the core has understood the words at 3,000.
    for (began, turned) in [(1_900, 1), (2_499, 1), (2_500, 2), (3_100, 2)] {
        let mut session = showing(&first);
        show(&mut session, &second, 2_000);
        show(&mut session, &after_words(&second, 1, true, began), 3_000);
        assert_eq!(page(&session).0, turned, "said from {began} on");
    }
    // Going back passes over nothing, so words in a row all count.
    let mut session = showing(&first);
    for (words, next, ms) in [(1, true, 1_000), (2, true, 2_000), (3, false, 3_000)] {
        show(&mut session, &after_words(&first, words, next, ms), ms);
    }
    assert_eq!(page(&session).0, 2);
    show(&mut session, &after_words(&first, 4, false, 2_900), 3_400);
    assert_eq!(page(&session).0, 1);
}

/// Turns the page of `text` with a click at `ms`.
fn clicks_on(session: &mut Session, text: Paged, next: bool, ms: u32) {
    let it =
        |does: &Does| matches!(does, Does::Turn(turn) if turn.text == text && turn.next == next);
    let Rect { x, y, .. } = session.controls.iter().find(|one| it(&one.does)).unwrap().rect;
    assert!(turns(session, (x, y), true, ms));
}

#[test]
fn words_for_a_question_never_turn_the_panel_when_the_question_no_longer_turns() {
    let long = steps().repeat(4);
    let asked = Paged::Question(email());
    let short = "Send it\n".repeat(21);
    let mut checked = [0; 5];
    let corners = [Corner::TopRight, Corner::BottomRight];
    for (h, corner) in (300..=1_300).step_by(20).flat_map(|h| corners.map(|corner| (h, corner))) {
        let mut alone = draft(&long, &[]);
        alone.layout.corner = corner;
        let beside = |text: &str| HudState { approvals: question(text).approvals, ..alone.clone() };
        let held = HudState { lease: super::took_over(1).lease, ..beside(&short) };
        // What happens to the question at 40,000, or a click turns its last page but one, or its
        // second page back.
        for (nth, first, then, next) in [
            (0, beside(&long), Some(alone.clone()), true),
            (1, beside(&long), Some(alone.clone()), false),
            (2, beside(&long), None, true),
            (3, beside(&long), None, false),
            (4, held, Some(beside(&short)), true),
        ] {
            let mut session = Session::new(screen(h), MIN_SETTLE, FixedWidth);
            show(&mut session, &first, 0);
            let shows = numbers(&session);
            let [question, _] = shows.as_slice() else { continue };
            let pages: u32 = question.rsplit(' ').next().unwrap().parse().unwrap();
            let read_on = if next { pages - 2 } else { 1 };
            for page in 0..read_on {
                clicks_on(&mut session, asked, true, 1_000 + 600 * page);
            }
            if !next {
                clicks_on(&mut session, Paged::Panel, true, 39_000);
            }
            match &then {
                Some(then) => show(&mut session, then, 40_000),
                None => clicks_on(&mut session, asked, next, 40_000),
            }
            let then = then.unwrap_or(first);
            let before = numbers(&session);
            if nth == 4 && before.len() == 2 {
                continue;
            }
            // The core has understood the words at 40,900.
            let case = format!("{nth}: {h} pixels high, {corner:?}");
            show(&mut session, &after_words(&then, 1, next, 39_900), 40_900);
            assert_eq!(numbers(&session), before, "{case}");
            show(&mut session, &after_words(&then, 2, next, 40_500), 41_400);
            let panel = numbers(&session).pop().unwrap();
            let expected = if next { "Page 2 " } else { "Page 1 " };
            assert!(panel.starts_with(expected), "{case}: {panel}");
            checked[nth] += 1;
        }
    }
    assert!(checked.iter().all(|count| *count > 3), "{checked:?}");
}

#[test]
fn words_count_though_the_page_that_they_turn_has_moved_since() {
    let asked = question(&steps().repeat(4));
    let mut session = Session::new(DESKTOP, MIN_SETTLE, FixedWidth);
    show(&mut session, &asked, 0);
    let place = turn(&session, true);
    // The first run's row comes above it while the user speaks.
    let asked = HudState { first_run: super::first_run(false).first_run, ..asked };
    show(&mut session, &asked, 1_200);
    assert_ne!(turn(&session, true), place);
    show(&mut session, &after_words(&asked, 1, true, 1_000), 1_900);
    assert_eq!(page(&session).0, 2);
}

#[test]
fn words_turn_the_question_before_the_panel() {
    let long = steps().repeat(4);
    let state = HudState { panel: draft(&long, &[]).panel, ..question(&long) };
    let mut session = Session::new(screen(1_040), MIN_SETTLE, FixedWidth);
    show(&mut session, &state, 0);
    let mut says = |nth, next| {
        show(&mut session, &after_words(&state, nth, next, nth * 1_000), nth * 1_000);
        numbers(&session)
    };
    assert_eq!(says(1, true), ["Page 2 of 3", "Page 1 of 4"]);
    assert_eq!(says(2, true), ["Page 3 of 3", "Page 1 of 4"]);
    assert_eq!(says(3, true), ["Page 3 of 3", "Page 2 of 4"], "the question has no more");
    assert_eq!(says(4, false), ["Page 2 of 3", "Page 2 of 4"]);
}

#[test]
fn the_core_hears_which_ways_the_pages_on_the_screen_turn_when_that_changes() {
    let mut session = Session::new(screen(300), MIN_SETTLE, FixedWidth);
    let hears = |session: &mut Session| {
        let line = decode_input(&session.pages_line()?).unwrap();
        assert!(!line.physical, "no click sends it");
        let HudInput::Pages { back, next } = line.input else { panic!("{line:?}") };
        Some([back, next])
    };
    let draft = draft(&steps(), &[]);
    say(&mut session, &draft, 0);
    assert_eq!(hears(&mut session), None, "nothing is on the screen yet");
    draws(&mut session, 0);
    assert_eq!(hears(&mut session), Some([false, true]));
    assert_eq!(hears(&mut session), None, "it has heard that");

    let mut reports = Vec::new();
    let mut ms = 0;
    while let Some(next) = turn(&session, true) {
        ms += 1_000;
        assert!(turns(&mut session, next, true, ms));
        reports.extend(hears(&mut session));
    }
    assert!(page(&session).1 > 2, "{:?}", page(&session));
    assert_eq!(reports, [[true, true], [true, false]]);

    session.hide(true, at(ms));
    assert_eq!(hears(&mut session), Some([false, false]));
    session.hide(false, at(ms));
    assert_eq!(hears(&mut session), None, "it is not on the screen again yet");
    draws(&mut session, ms);
    assert_eq!(hears(&mut session), Some([true, false]));

    session.move_to(screen(310), at(ms));
    session.draw(|_| Err("the device is lost")).unwrap_err();
    assert_eq!(hears(&mut session), Some([false, false]), "nobody knows what is there now");
    draws(&mut session, ms);
    assert_eq!(hears(&mut session), Some([true, false]), "the user is still on the last page");
    show(&mut session, &state(), ms);
    assert_eq!(hears(&mut session), Some([false, false]));
}

/// What can happen while a long text shows that a click can agree to.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// The user clicks "Next", "Back" or the button that agrees, where the page has it.
    Next,
    Back,
    Agree,
    /// The user says "next page", which the core can send along with something else that changed.
    Say(Option<Change>),
    /// Something else changes, or is as it was before.
    Changes(Change, Drawn),
}

/// What changes beside the text.
#[derive(Debug, Clone, Copy)]
enum Change {
    /// The screen gets lower.
    Room,
    /// The HUD gets larger.
    Size,
    /// Another question comes before it.
    Other,
}

/// Whether what changed was drawn.
#[derive(Debug, Clone, Copy)]
enum Drawn {
    Yes,
    NotYet,
    Failed,
}

/// One line of the text as it was drawn: the HUD's size, the step that its box begins with, and
/// its number there.
type Line = (u16, u32, u32);

/// What the user has had before their eyes, by its time in milliseconds.
#[derive(Debug, Clone, Default)]
struct Seen {
    /// The size that was drawn last.
    size: u16,
    /// The lines on the screen, and since when each has been there.
    there: BTreeMap<Line, u32>,
    /// Those that were there for as long as a control has to settle.
    read: BTreeSet<Line>,
}

/// The lines of [`steps`] in a frame, by the step that their box begins with and the number in it.
fn lines(frame: &Frame) -> impl Iterator<Item = (u32, u32)> {
    let texts = frame.strip.items.iter().filter_map(|item| {
        let Item::Text(text) = item else { return None };
        let step = text.content.strip_prefix("Step ")?.split(' ').next()?.parse().ok()?;
        let from = if let Keep::From(from) = text.keep { from } else { 0 };
        Some((from..from + text.max_lines).map(move |line| (step, line)))
    });
    texts.flatten()
}

/// What the core and the system said last: whether the screen is the lower one, whether the HUD is
/// the larger one, whether another question is open, and how often the user said "next page".
#[derive(Debug, Clone, Copy, Default)]
struct Said {
    lower: bool,
    larger: bool,
    other: bool,
    words: u32,
}

impl Said {
    /// This changes, or is as it was before.
    const fn changes(&mut self, change: Change) {
        let changed = match change {
            Change::Room => &mut self.lower,
            Change::Size => &mut self.larger,
            Change::Other => &mut self.other,
        };
        *changed = !*changed;
    }
}

/// A state with a long text, and how the clicks on the button that agrees to it fared.
struct Walk {
    state: HudState,
    agree: HudInput,
    /// All of its lines at each size.
    whole: BTreeSet<Line>,
    agreed: u32,
    held: u32,
}

impl Walk {
    fn new(state: HudState, agree: HudInput) -> Self {
        let mut walk = Self { state, agree, whole: BTreeSet::new(), agreed: 0, held: 0 };
        for larger in [false, true] {
            let said = Said { larger, ..Said::default() };
            let mut session = Session::new(screen(9_000), MIN_SETTLE, FixedWidth);
            show(&mut session, &walk.says(said), 0);
            let all = lines(frame(&session)).map(|(step, line)| (Self::size(said), step, line));
            walk.whole.extend(all);
        }
        walk
    }

    const fn size(said: Said) -> u16 {
        if said.larger { 110 } else { 100 }
    }

    const fn screen(said: Said) -> Screen {
        screen(if said.lower { 300 } else { 400 })
    }

    fn says(&self, said: Said) -> HudState {
        let mut state = after_words(&self.state, said.words, true, 0);
        state.layout.scale_pct = Self::size(said);
        if said.other {
            state.approvals.splice(..0, asking(&[delete()]).approvals);
        }
        state
    }

    /// The core sends what it says at `ms`. The wall clock stands, so that no countdown moves.
    fn tell(&self, session: &mut Session, said: Said, ms: u32) {
        session.state_line(&encode_state(&self.says(said)).unwrap(), up(ms), at(0)).unwrap();
    }

    /// Shows what there is to draw at `ms`. Every line before the page has to have been read.
    fn draw(&self, session: &mut Session, seen: &mut Seen, size: u16, ms: u32) {
        let before = std::mem::take(&mut seen.there);
        let mut drawn = None;
        let Ok(()) = session.draw(|frame| {
            drawn = Some(lines(frame).map(|(step, line)| (size, step, line)).collect::<Vec<_>>());
            Ok::<_, Infallible>(up(ms))
        });
        let Some(page) = drawn else {
            seen.there = before;
            return;
        };
        let since = |line: Line| (line, before.get(&line).copied().unwrap_or(ms));
        (seen.size, seen.there) = (size, page.into_iter().map(since).collect());
        if let Some(first) = seen.there.keys().next() {
            let mut left_out = self.whole.range((size, 0, 0)..*first);
            assert_eq!(left_out.find(|line| !seen.read.contains(line)), None, "{seen:?}");
        }
    }

    /// Tries every step after `session` at `ms`, then every step after each, `left` steps deep.
    fn on(
        &mut self,
        steps: &[(u32, Step)],
        (session, seen, said): (&Session, &Seen, Said),
        ms: u32,
        left: u32,
    ) {
        if left == 0 {
            return;
        }
        for (gap, step) in steps {
            let (mut session, mut seen, mut said) = (session.clone(), seen.clone(), said);
            let ms = ms + gap;
            let there = seen.there.iter().filter(|(_, since)| **since + 500 <= ms);
            let read: Vec<_> = there.map(|(line, _)| *line).collect();
            seen.read.extend(read);
            match step {
                Step::Next | Step::Back => {
                    let next = matches!(step, Step::Next);
                    let Some((x, y)) = turn(&session, next) else { continue };
                    let page = seen.there.keys().all(|line| seen.read.contains(line));
                    let turned = session.click(x, y, true, up(ms), at(0)) == Click::Turned;
                    assert!(!(turned && next) || page, "a page nobody could read: {seen:?}");
                    self.draw(&mut session, &mut seen, Self::size(said), ms);
                }
                Step::Say(change) => {
                    said.words += 1;
                    if let Some(change) = change {
                        said.changes(*change);
                    }
                    let page = seen.there.keys().all(|line| seen.read.contains(line));
                    let before = session.pages;
                    self.tell(&mut session, said, ms);
                    assert!(session.pages == before || page, "a page nobody could read: {seen:?}");
                    self.draw(&mut session, &mut seen, Self::size(said), ms);
                }
                Step::Agree => {
                    let sends = Does::Send(self.agree.clone());
                    let Some(button) = session.controls.iter().find(|button| button.does == sends)
                    else {
                        continue;
                    };
                    let place = (button.rect.x, button.rect.y);
                    if click(&mut session, place, ms).as_ref() == Some(&self.agree) {
                        let mut all = self.whole.iter().filter(|(size, ..)| *size == seen.size);
                        assert_eq!(all.find(|line| !seen.read.contains(line)), None, "{seen:?}");
                        self.agreed += 1;
                    } else {
                        self.held += 1;
                    }
                }
                // As the last step it would show nothing and do nothing.
                Step::Changes(_, Drawn::NotYet | Drawn::Failed) if left == 1 => continue,
                Step::Changes(change, drawn) => {
                    said.changes(*change);
                    if matches!(change, Change::Room) {
                        session.move_to(Self::screen(said), at(0));
                    } else {
                        self.tell(&mut session, said, ms);
                    }
                    match drawn {
                        Drawn::Yes => self.draw(&mut session, &mut seen, Self::size(said), ms),
                        Drawn::NotYet => {}
                        // Nobody knows what is on the screen now.
                        Drawn::Failed => {
                            if session.draw(|_| Err(())).is_err() {
                                seen.there.clear();
                            }
                        }
                    }
                }
            }
            self.on(steps, (&session, &seen, said), ms, left - 1);
        }
    }

    /// Every order of `depth` of the `steps`, each so long after the one before: how many clicks on
    /// the button that agrees counted, and how many did not.
    fn every_order(mut self, steps: &[(u32, Step)], depth: u32) -> [u32; 2] {
        let said = Said::default();
        let mut session = Session::new(Self::screen(said), MIN_SETTLE, FixedWidth);
        self.tell(&mut session, said, 0);
        let mut seen = Seen::default();
        self.draw(&mut session, &mut seen, Self::size(said), 0);
        assert!(page(&session).1 > 1, "one page");
        self.on(steps, (&session, &seen, said), 0, depth);
        [self.agreed, self.held]
    }
}

/// Four steps of everything that can happen on the screen, and five of what counts at once, with
/// what the user says.
fn agrees_only_to_what_was_there_to_read(state: &HudState, agree: &HudInput) {
    let changes = [Change::Room, Change::Size, Change::Other].into_iter().flat_map(|change| {
        [Drawn::Yes, Drawn::NotYet, Drawn::Failed].map(|drawn| Step::Changes(change, drawn))
    });
    let clicks = [Step::Next, Step::Agree].into_iter().flat_map(|step| [(250, step), (500, step)]);
    let steps: Vec<_> =
        clicks.chain([(250, Step::Back)]).chain(changes.map(|step| (250, step))).collect();
    let walk = Walk::new(state.clone(), agree.clone());
    let [agreed, held] = walk.every_order(&steps, 4);
    assert!(agreed > 20 && held > 20, "{agreed} and {held}");

    let [room, size] = [Change::Room, Change::Size].map(|change| Step::Changes(change, Drawn::Yes));
    let words = [None, Some(Change::Size), Some(Change::Other)].map(Step::Say);
    let steps: Vec<_> = [Step::Next, Step::Agree, room, size].into_iter().chain(words).collect();
    let walk = Walk::new(state.clone(), agree.clone());
    let [agreed, _] =
        walk.every_order(&steps.iter().map(|step| (500, *step)).collect::<Vec<_>>(), 5);
    assert!(agreed > 100, "{agreed}");
}

#[test]
fn every_order_of_turns_and_changes_approves_a_draft_only_once_all_of_it_was_there_to_read() {
    let approve = HudInput::ApproveDraft { skill: "open-report".parse().unwrap() };
    agrees_only_to_what_was_there_to_read(&draft(&steps(), &[]), &approve);
}

#[test]
fn every_order_of_turns_and_changes_allows_a_question_only_once_all_of_it_was_there_to_read() {
    agrees_only_to_what_was_there_to_read(&question(&steps()), &HudInput::Approve(email()));
}
