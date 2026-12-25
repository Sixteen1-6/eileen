//! Turning the pages of a long text: which clicks turn one, when they start over, and that a click
//! approves a draft or allows a question in pages only after all of it has been on the screen.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;

use eileen_contracts::hud::{HudApproval, HudInput, HudPanel, HudState};
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::Tier;

use super::{
    Session, asking, at, click, confirm, delete, draft, draws, email, find, frame, reply, say,
    server, show, state, up, with, words,
};
use crate::draw::{Frame, Item, Keep, Rect};
use crate::layout::Screen;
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
    session.state_line(b"{", at(900)).unwrap_err();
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

/// What can happen while a long text shows that a click can agree to.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// The user clicks "Next", "Back" or the button that agrees, where the page has it.
    Next,
    Back,
    Agree,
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
/// the larger one, and whether another question is open.
#[derive(Debug, Clone, Copy, Default)]
struct Said {
    lower: bool,
    larger: bool,
    other: bool,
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
        let mut state = self.state.clone();
        state.layout.scale_pct = Self::size(said);
        if said.other {
            state.approvals.splice(..0, asking(&[delete()]).approvals);
        }
        state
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
                Step::Changes(change, drawn) => {
                    let changed = match change {
                        Change::Room => &mut said.lower,
                        Change::Size => &mut said.larger,
                        Change::Other => &mut said.other,
                    };
                    *changed = !*changed;
                    if matches!(change, Change::Room) {
                        session.move_to(Self::screen(said), at(0));
                    } else {
                        say(&mut session, &self.says(said), 0);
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
        say(&mut session, &self.says(said), 0);
        let mut seen = Seen::default();
        self.draw(&mut session, &mut seen, Self::size(said), 0);
        assert!(page(&session).1 > 1, "one page");
        self.on(steps, (&session, &seen, said), 0, depth);
        [self.agreed, self.held]
    }
}

/// Four steps of everything that can happen, and six of what counts at once.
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
    let steps = [Step::Next, Step::Agree, room, size];
    let walk = Walk::new(state.clone(), agree.clone());
    let [agreed, _] = walk.every_order(&steps.map(|step| (500, step)), 6);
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
