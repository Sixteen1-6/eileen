use std::io::{self, BufRead as _, BufReader, Read, Write as _};
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::time::Duration;

use eileen_contracts::hud::{
    Corner, HudBypass, HudInput, HudLayout, HudPanel, HudState, HudTurned, Indicators,
};
use eileen_contracts::ids::{TurnId, Untrusted};
use eileen_platform::PlatformError;
use eileen_platform::hud::{
    FakeHudSurface, HudClick, HudEvent, HudSurface, HudWaker, Point, Rect, Screen, TextMeasure,
};
use eileen_stdx::clock::{Clock as _, ManualClock};
use eileen_stdx::thread::spawn_named;
use eileen_trace::names;
use eileen_trace::test_support::{Captured, capture};

use super::{CLICKS, Hud, RETRY, STATES, TRIES, read_lines, read_states, run, write_lines};
use crate::draw::{Frame, Item};
use crate::protocol::{LineError, MAX_LINE_BYTES, decode_input, decode_state, encode_state};
use crate::session::tests::{asking, at, email, muted, state};
use crate::text::FixedWidth;

const SCREEN: Screen = Screen { work_area: Rect { x: 0, y: 0, w: 1920, h: 1040 }, dpi_pct: 100 };

/// A click that lets the mic listen again.
const UNMUTE: HudInput = HudInput::Unmute { epoch: 1 };

/// Long enough for every control to have settled.
const SETTLED: Duration = Duration::from_secs(2);

/// The core's ends of the two pipes' queues.
struct Core {
    states: SyncSender<Vec<u8>>,
    clicks: Receiver<Vec<u8>>,
}

impl Core {
    fn says(&self, state: &HudState) {
        self.states.try_send(encode_state(state).unwrap()).unwrap();
    }

    /// The inputs that arrived, with whether each was physical.
    fn hears(&self) -> Vec<(HudInput, bool)> {
        let lines = self.clicks.try_iter().map(|line| decode_input(&line).unwrap());
        lines.map(|line| (line.input, line.physical)).collect()
    }
}

fn surface() -> FakeHudSurface {
    FakeHudSurface::new(SCREEN, Rc::new(FixedWidth))
}

fn hud(clock: &ManualClock) -> (Hud<'_, FakeHudSurface>, Core) {
    hud_on(surface(), clock)
}

fn hud_on(surface: FakeHudSurface, clock: &ManualClock) -> (Hud<'_, FakeHudSurface>, Core) {
    let (states, from_core) = sync_channel(STATES);
    let (to_core, clicks) = sync_channel(CLICKS);
    (Hud::new(surface, from_core, to_core, clock), Core { states, clicks })
}

/// A HUD whose every drawing takes this long.
fn slow_hud(takes: Duration, clock: &Arc<ManualClock>) -> (Hud<'_, FakeHudSurface>, Core) {
    let (mut surface, passes) = (surface(), Arc::clone(clock));
    surface.on_draw = Box::new(move || passes.advance(takes));
    hud_on(surface, clock)
}

/// One turn of a HUD whose core is there, in which `event` happens.
fn turn(hud: &mut Hud<'_, FakeHudSurface>, event: HudEvent) {
    hud.surface.events.push_back(event);
    assert_eq!(hud.turn(), Ok(ControlFlow::Continue(())));
}

/// A click by the user's own hand in the middle of what sends `input` on the frame drawn last.
fn click_on(frame: &Frame, input: &HudInput) -> HudEvent {
    let (rect, _) = frame.strip.hits().find(|(_, hit)| *hit == input).unwrap();
    let at = Point { x: rect.x + half(rect.w), y: rect.y + half(rect.h) };
    HudEvent::Click(HudClick { at, physical: true, age: Duration::ZERO })
}

fn half(length: u32) -> i32 {
    i32::try_from(length / 2).unwrap()
}

/// Whether the frame says `words` somewhere.
fn says(frame: &Frame, words: &str) -> bool {
    let mut items = frame.overlay.items.iter().chain(&frame.strip.items);
    items.any(|item| matches!(item, Item::Text(text) if text.content == words))
}

/// The reasons in the log's events of this name, in order.
fn reasons(log: &Captured, name: &str) -> Vec<String> {
    let events = log.events_named(name);
    events.iter().map(|event| event.fields["error"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn a_state_is_drawn_and_a_click_on_it_reaches_the_core() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    turn(&mut hud, HudEvent::Nothing);
    assert!(hud.surface.frames.is_empty(), "nothing shows before the core speaks");
    assert_eq!(hud.surface.waits, [None], "and nothing is to be done until it does");

    core.says(&muted());
    turn(&mut hud, HudEvent::Nothing);
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(hud.surface.frames.len(), 1, "one state is one frame");
    let frame = hud.surface.frames[0].clone();
    assert!(says(&frame, "Muted"));

    clock.advance(SETTLED);
    turn(&mut hud, click_on(&frame, &UNMUTE));
    assert_eq!(core.hears(), [(UNMUTE, true)]);
}

#[test]
fn a_click_is_judged_by_when_it_was_made() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&muted());
    turn(&mut hud, HudEvent::Nothing);
    let unmute = click_on(&hud.surface.frames[0], &UNMUTE);
    let HudEvent::Click(press) = unmute else { panic!("not a click") };
    clock.advance(SETTLED);
    // The HUD was busy since: "Muted" had just come up when the button went down.
    let early = HudClick { age: SETTLED.saturating_sub(Duration::from_millis(1)), ..press };
    turn(&mut hud, HudEvent::Click(early));
    assert_eq!(core.hears(), [(HudInput::Mute, true)], "too early to let the mic listen");
    clock.advance(SETTLED);
    let by_a_program = HudClick { physical: false, ..press };
    turn(&mut hud, HudEvent::Click(by_a_program));
    assert_eq!(core.hears(), [(UNMUTE, false)], "sent as what it is");
}

#[test]
fn a_click_knows_what_the_core_said_before_it() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    let mut asks = asking(&[email()]);
    core.says(&asks);
    turn(&mut hud, HudEvent::Nothing);
    clock.advance(SETTLED);
    let allow = click_on(&hud.surface.frames[0], &HudInput::Approve(email()));
    let HudEvent::Click(allow) = allow else { panic!("not a click") };
    // The question changes while the HUD waits, so the click comes before that is drawn.
    asks.approvals[0].summary = "Send the email to Tom".to_owned();
    core.says(&asks);
    hud.click(allow);
    assert_eq!(core.hears(), [], "it was made on the question before");
    assert_eq!(hud.surface.frames.len(), 1);
}

#[test]
fn a_click_counts_from_when_the_user_could_see_what_it_is_on() {
    let clock = Arc::new(ManualClock::new(at(0)));
    let (mut hud, core) = slow_hud(SETTLED, &clock);
    core.says(&muted());
    turn(&mut hud, HudEvent::Nothing);
    let unmute = click_on(&hud.surface.frames[0], &UNMUTE);
    turn(&mut hud, unmute);
    let early = "it came up only now, though its drawing began long ago";
    assert_eq!(core.hears(), [(HudInput::Mute, true)], "{early}");
    clock.advance(SETTLED);
    turn(&mut hud, unmute);
    assert_eq!(core.hears(), [(UNMUTE, true)]);
}

/// What the core says in a line that the HUD has not reached can change what the click would do.
#[test]
fn a_hud_that_is_behind_takes_only_the_clicks_that_work_at_once() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&muted());
    turn(&mut hud, HudEvent::Nothing);
    clock.advance(SETTLED);
    let unmute = click_on(&hud.surface.frames[0], &UNMUTE);
    let HudEvent::Click(press) = unmute else { panic!("not a click") };
    // As many as it takes at once, so more may wait.
    (0..STATES).for_each(|_| core.says(&muted()));
    hud.click(press);
    assert_eq!(core.hears(), [(HudInput::Mute, true)], "that one works at once");
    turn(&mut hud, HudEvent::Nothing);
    clock.advance(SETTLED);
    turn(&mut hud, unmute);
    assert_eq!(core.hears(), [(UNMUTE, true)], "drawn again, it has settled");
}

#[test]
fn countdowns_go_on_while_the_core_is_silent() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    let mut asks = asking(&[email()]);
    asks.approvals[0].deadline = at(10_250);
    core.says(&asks);
    turn(&mut hud, HudEvent::Nothing);
    assert!(says(&hud.surface.frames[0], "Declines in 11 s"));
    let quarter = Duration::from_millis(250);
    assert_eq!(hud.surface.waits, [Some(quarter)], "until the countdown's next second");
    clock.advance(quarter);
    turn(&mut hud, HudEvent::Nothing);
    assert!(says(&hud.surface.frames[1], "Declines in 10 s"));
    assert_eq!(hud.surface.waits[1], Some(Duration::from_secs(1)));
    clock.advance(Duration::from_secs(10));
    turn(&mut hud, HudEvent::Nothing);
    assert!(says(&hud.surface.frames[2], "Declining now"));
    assert_eq!(hud.surface.waits[2], None, "the rest is up to the core");
}

#[test]
fn a_countdown_never_stays_on_a_step_that_passed_while_it_was_drawn() {
    let clock = Arc::new(ManualClock::new(at(0)));
    let (mut hud, core) = slow_hud(Duration::from_millis(20), &clock);
    let mut asks = asking(&[email()]);
    asks.approvals[0].deadline = at(10_010);
    core.says(&asks);
    turn(&mut hud, HudEvent::Nothing);
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(hud.surface.waits[0], Some(Duration::ZERO), "11 seconds were over 10 ms ago");
    assert!(says(&hud.surface.frames[1], "Declines in 10 s"));
    assert_eq!(hud.surface.waits[1], Some(Duration::from_millis(970)), "a second from then");
}

#[test]
fn every_state_that_waits_is_read_and_only_the_last_is_drawn() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    for _ in 1..STATES {
        core.says(&state());
    }
    core.says(&muted());
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(hud.surface.frames.len(), 1);
    assert!(says(&hud.surface.frames[0], "Muted"), "the last one");
    // As many as the queue holds were taken, so there may be more by now, and their wake is spent.
    assert_eq!(hud.surface.waits, [Some(Duration::ZERO)]);
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(hud.surface.waits[1], None);
}

#[test]
fn a_line_the_hud_cannot_read_shows_that_it_is_out_of_date() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&muted());
    turn(&mut hud, HudEvent::Nothing);
    let cut = b"{\"v\":1,\"state\":{\"what_was_heard\"\n";
    let mut refused = || {
        core.states.try_send(cut.to_vec()).unwrap();
        let ((), log) = capture(|| turn(&mut hud, HudEvent::Nothing));
        let last = hud.surface.frames.last().unwrap();
        assert!(!says(last, "Muted"), "that may no longer be true");
        reasons(&log, names::HUD_STATE_REFUSED)
    };
    let first = refused();
    assert_eq!(first, [decode_state(cut).unwrap_err().to_string()]);
    assert!(!first[0].contains("heard"), "the log quotes no state: {first:?}");
    assert_eq!(refused(), [""; 0], "ten a second would say no more");
    core.says(&muted());
    assert_eq!(refused(), first, "one was read since");
}

#[test]
fn the_hud_hides_for_a_full_screen_app_and_comes_back() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&asking(&[email()]));
    turn(&mut hud, HudEvent::FullScreen(true));
    turn(&mut hud, HudEvent::Nothing);
    assert!(!hud.surface.shows);
    assert_eq!(hud.surface.waits[1], None, "no countdown to draw");
    turn(&mut hud, HudEvent::FullScreen(false));
    assert_eq!((hud.surface.frames.len(), hud.surface.shows), (1, false));
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!((hud.surface.frames.len(), hud.surface.shows), (2, true));
}

#[test]
fn a_hud_that_starts_while_an_app_has_the_screen_shows_once_it_has_gone() {
    let clock = ManualClock::new(at(0));
    let mut covered = surface();
    covered.full_screen = true;
    let (mut hud, core) = hud_on(covered, &clock);
    core.says(&asking(&[email()]));
    turn(&mut hud, HudEvent::Nothing);
    turn(&mut hud, HudEvent::FullScreen(false));
    assert_eq!((hud.surface.frames.len(), hud.surface.shows), (0, false));
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!((hud.surface.frames.len(), hud.surface.shows), (1, true));
}

#[test]
fn the_bar_of_the_bypass_mode_stays_while_the_rest_hides() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    let bypass = Some(HudBypass { covers: Vec::new(), let_through: 12 });
    let indicators = Indicators { bypass, ..Indicators::default() };
    let allowed = HudState { indicators, ..asking(&[email()]) };
    core.says(&allowed);
    turn(&mut hud, HudEvent::FullScreen(true));
    turn(&mut hud, HudEvent::Nothing);
    let [open, bar] = &*hud.surface.frames else { panic!("not two drawings") };
    let (question, mode) = ("Send the email to Sam", "Everything allowed");
    assert!(says(open, question) && says(open, mode));
    assert!(!says(bar, question) && says(bar, mode) && hud.surface.shows);
    assert_eq!(hud.surface.waits[1], None, "no countdown to draw");
    let end = click_on(bar, &HudInput::EndBypass);
    turn(&mut hud, end);
    assert_eq!(core.hears(), [(HudInput::EndBypass, true)]);
    core.says(&asking(&[email()]));
    turn(&mut hud, HudEvent::Nothing);
    assert!(!hud.surface.shows, "the mode is off, so nothing is left to show");
    core.says(&allowed);
    turn(&mut hud, HudEvent::Nothing);
    assert!(hud.surface.shows, "it begins while the rest hides");
}

/// A state with a reply that needs several pages.
fn long() -> HudState {
    let text = "One more line of a long reply.\n".repeat(200);
    HudState { panel: Some(HudPanel::Markdown(Untrusted::new(text))), ..state() }
}

/// What the HUD says of the ways in which the pages turn.
const fn pages(back: bool, next: bool) -> (HudInput, bool) {
    (HudInput::Pages { back, next }, false)
}

/// The number of the page that the frame shows.
fn page(frame: &Frame) -> Option<&str> {
    frame.strip.items.iter().find_map(|item| {
        let Item::Text(text) = item else { return None };
        Some(text.content.strip_prefix("Page ")?.split_once(' ')?.0)
    })
}

#[test]
fn a_click_or_words_turn_the_page_and_the_core_hears_which_ways_it_turns() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&long());
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(page(&hud.surface.frames[0]), Some("1"));
    assert_eq!(core.hears(), [pages(false, true)]);

    clock.advance(SETTLED);
    let (rect, _) = hud.surface.frames[0].strip.turns().next().unwrap();
    let at = Point { x: rect.x + half(rect.w), y: rect.y + half(rect.h) };
    turn(&mut hud, HudEvent::Click(HudClick { at, physical: true, age: Duration::ZERO }));
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(page(&hud.surface.frames[1]), Some("2"));
    assert_eq!(core.hears(), [pages(true, true)]);
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(core.hears(), [], "it knows");

    // The core takes a while to understand them, in which this page has settled.
    let mut words = long();
    let id = |nth| TurnId::from_parts(nth, 1);
    let said =
        |nth, clock: &ManualClock| HudTurned { turn: id(nth), next: true, said: clock.wall() };
    words.indicators.turned = Some(said(1, &clock));
    clock.advance(SETTLED);
    core.says(&words);
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(hud.surface.frames.len(), 2, "said before anyone could have read the page");
    words.indicators.turned = Some(said(2, &clock));
    core.says(&words);
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(page(&hud.surface.frames[2]), Some("3"));
}

#[test]
fn a_core_that_was_busy_hears_the_last_of_which_ways_the_pages_turn() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    turn(&mut hud, HudEvent::Nothing);
    let mute = click_on(&hud.surface.frames[0], &HudInput::Mute);
    for (opens, told) in
        [(vec![long()], pages(false, true)), (vec![state(), long(), state()], pages(false, false))]
    {
        (0..CLICKS).for_each(|_| turn(&mut hud, mute));
        for state in opens {
            core.says(&state);
            turn(&mut hud, HudEvent::Nothing);
            assert_eq!(hud.surface.waits.last(), Some(&Some(RETRY)), "there is no room yet");
        }
        assert_eq!(core.hears(), vec![(HudInput::Mute, true); CLICKS]);
        turn(&mut hud, HudEvent::Nothing);
        assert_eq!(hud.surface.waits.last(), Some(&None));
        assert_eq!(core.hears(), [told]);
    }
}

#[test]
fn the_hud_follows_its_monitor() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    let area = Rect { x: -1280, y: 40, w: 1280, h: 700 };
    turn(&mut hud, HudEvent::Screen(Screen { work_area: area, dpi_pct: 200 }));
    turn(&mut hud, HudEvent::Nothing);
    let strip = hud.surface.frames[1].strip.bounds;
    assert!(strip.x < 0 && strip.w > hud.surface.frames[0].strip.bounds.w, "{strip:?}");
}

/// As when the taskbar grows at the other end of the monitor: the windows may have moved with it.
#[test]
fn a_monitor_that_changed_gets_the_same_frame_again_and_a_click_on_it_counts() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    let corner = HudLayout { corner: Corner::TopLeft, ..muted().layout };
    core.says(&HudState { layout: corner, ..muted() });
    turn(&mut hud, HudEvent::Nothing);
    clock.advance(SETTLED);
    let area = Rect { h: SCREEN.work_area.h - 12, ..SCREEN.work_area };
    turn(&mut hud, HudEvent::Screen(Screen { work_area: area, ..SCREEN }));
    let unmute = click_on(&hud.surface.frames[0], &UNMUTE);
    turn(&mut hud, unmute);
    let [before, after] = &*hud.surface.frames else { panic!("not two drawings") };
    assert_eq!(before, after);
    assert_eq!(core.hears(), [(UNMUTE, true)], "it had settled");
}

/// As by a program that arranges the windows of every app. A click finds its button by the place that
/// the strip has in the frame, so while the strip is elsewhere it can hit another than the one that
/// the user saw.
#[test]
fn a_window_that_something_else_moved_is_drawn_again_and_all_on_it_is_new() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&HudState { approvals: asking(&[email()]).approvals, ..muted() });
    turn(&mut hud, HudEvent::Nothing);
    clock.advance(SETTLED);
    turn(&mut hud, HudEvent::Moved);
    let last = hud.surface.frames.last().unwrap().clone();
    let allow = click_on(&last, &HudInput::Approve(email()));
    turn(&mut hud, allow);
    assert!(hud.surface.frames.ends_with(&[last.clone(), last.clone()]), "in its place again");
    turn(&mut hud, click_on(&last, &UNMUTE));
    assert_eq!(core.hears(), [(HudInput::Mute, true)], "neither had settled there");
    clock.advance(SETTLED);
    turn(&mut hud, allow);
    assert_eq!(core.hears(), [(HudInput::Approve(email()), true)]);
}

/// A drawing that failed.
fn failed() -> PlatformError {
    PlatformError::Os { call: "draw", code: 5 }
}

#[test]
fn a_drawing_that_fails_hides_the_windows_and_is_tried_again() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    turn(&mut hud, HudEvent::Nothing);
    hud.surface.refusals.push_back(failed());
    core.says(&muted());
    turn(&mut hud, HudEvent::Nothing);
    assert!(!hud.surface.shows, "it said that the mic listens");
    assert_eq!(hud.surface.waits, [None, Some(RETRY)]);
    turn(&mut hud, HudEvent::Nothing);
    assert!(hud.surface.shows && says(&hud.surface.frames[1], "Muted"));
    assert_eq!(hud.surface.waits[2], None);
}

#[test]
fn windows_that_keep_failing_end_the_process() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    // One less than it takes, and then one that works, which starts the count again.
    for drawing in 1..=TRIES {
        hud.surface.refusals.extend((drawing < TRIES).then(failed));
        turn(&mut hud, HudEvent::Nothing);
        clock.advance(RETRY);
    }
    assert!(hud.surface.shows);
    core.says(&muted());
    for _ in 1..TRIES {
        // The core says much, or the monitor changes: no reason to give up sooner.
        for _ in 0..10 {
            hud.surface.refusals.push_back(failed());
            turn(&mut hud, HudEvent::Nothing);
            clock.advance(RETRY / 10);
        }
    }
    hud.surface.refusals.push_back(failed());
    assert_eq!(hud.turn(), Err(failed()));
}

#[test]
fn windows_that_are_lost_end_the_process() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    turn(&mut hud, HudEvent::Nothing);
    hud.surface.lost = Some(failed());
    assert_eq!(hud.turn(), Err(failed()), "it would never hear of a click");
    core.says(&muted());
    hud.surface.refusals.push_back(PlatformError::Unavailable { what: "a picture" });
    let waits = hud.surface.waits.len();
    assert_eq!(hud.turn(), Err(failed()));
    assert_eq!(hud.surface.waits.len(), waits, "what shows is wrong, and it cannot be hidden");
}

#[test]
fn a_frame_the_windows_cannot_draw_ends_nothing() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    let picture = PlatformError::Unavailable { what: "a picture" };
    hud.surface.refusals.extend((0..TRIES * 2).map(|_| picture.clone()));
    for _ in 0..TRIES * 2 {
        turn(&mut hud, HudEvent::Nothing);
        clock.advance(RETRY);
        assert!(!hud.surface.shows);
    }
    turn(&mut hud, HudEvent::Nothing);
    assert!(hud.surface.shows);
}

#[test]
fn a_drawing_that_keeps_failing_is_logged_once_for_each_reason() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    let picture = PlatformError::Unavailable { what: "a picture" };
    hud.surface.refusals.extend([failed(), failed(), picture.clone(), failed()]);
    let ((), log) = capture(|| (0..5).for_each(|_| turn(&mut hud, HudEvent::Nothing)));
    assert!(hud.surface.shows);
    let expected = [failed(), picture, failed()].map(|error| error.to_string());
    assert_eq!(reasons(&log, names::HUD_UNDRAWN), expected);
    hud.surface.refusals.push_back(failed());
    core.says(&muted());
    let ((), log) = capture(|| turn(&mut hud, HudEvent::Nothing));
    let again = reasons(&log, names::HUD_UNDRAWN);
    assert_eq!(again, [failed().to_string()], "it was drawn since the last time");
}

#[test]
fn a_click_the_core_does_not_read_is_lost_and_the_hud_goes_on() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    turn(&mut hud, HudEvent::Nothing);
    let mute = click_on(&hud.surface.frames[0], &HudInput::Mute);
    let ((), log) = capture(|| (0..=CLICKS).for_each(|_| turn(&mut hud, mute)));
    assert_eq!(core.hears().len(), CLICKS);
    assert_eq!(reasons(&log, names::HUD_CLICK_LOST), ["the core reads none"]);
    turn(&mut hud, mute);
    assert_eq!(core.hears().len(), 1, "it reads again");
}

#[test]
fn a_drawing_that_failed_is_tried_again_in_a_second_or_when_the_frame_changes() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    // Countdowns whose words change in a quarter of a second, and in 20 of them.
    for (deadline, wait) in [(10_250, 250), (200_000, 1_000)] {
        let mut asks = asking(&[email()]);
        asks.approvals[0].deadline = at(deadline);
        core.says(&asks);
        hud.surface.refusals.push_back(failed());
        turn(&mut hud, HudEvent::Nothing);
        assert_eq!(hud.surface.waits.last(), Some(&Some(Duration::from_millis(wait))));
    }
}

#[test]
fn a_state_that_comes_with_the_end_of_the_pipe_is_not_drawn() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&muted());
    drop(core);
    assert_eq!(hud.turn(), Ok(ControlFlow::Break(())));
    assert_eq!(hud.surface.frames, [], "the windows are about to go");
}

/// A surface that another thread looks at: it hands over every frame so far before each wait, and
/// what that thread has happen comes in the next one.
struct Watched {
    fake: FakeHudSurface,
    waits: SyncSender<Vec<Frame>>,
    happens: Receiver<HudEvent>,
}

impl HudSurface for Watched {
    fn text(&self) -> Rc<dyn TextMeasure> {
        self.fake.text()
    }

    fn screen(&self) -> Screen {
        self.fake.screen()
    }

    fn full_screen(&self) -> bool {
        self.fake.full_screen()
    }

    fn double_click(&self) -> Duration {
        self.fake.double_click()
    }

    fn draw(&mut self, frame: &Frame) -> Result<(), PlatformError> {
        self.fake.draw(frame)
    }

    fn hide(&mut self) -> Result<(), PlatformError> {
        self.fake.hide()
    }

    fn wait(&mut self, timeout: Option<Duration>) -> Result<HudEvent, PlatformError> {
        self.fake.events.extend(self.happens.try_iter());
        self.waits.try_send(self.fake.frames.clone()).unwrap();
        self.fake.wait(timeout)
    }

    fn waker(&self) -> HudWaker {
        self.fake.waker()
    }
}

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

#[test]
fn the_hud_runs_on_two_pipes_until_the_core_closes_its_own() {
    let (from_core, mut core_says) = io::pipe().unwrap();
    let (core_hears, to_core) = io::pipe().unwrap();
    let (waits, waited) = sync_channel(16);
    let (user, happens) = sync_channel(1);
    let surface = Watched { fake: surface(), waits, happens };
    let wake = surface.waker();
    let core = spawn_named("test-core", move || {
        // What it has drawn once it waits with this many frames.
        let drawn = |count: usize| loop {
            let frames: Vec<Frame> = waited.recv_timeout(HANG).unwrap();
            if frames.len() == count {
                return frames;
            }
        };
        let _nothing = drawn(0);
        core_says.write_all(&encode_state(&state()).unwrap()).unwrap();
        let mute = click_on(&drawn(1)[0], &HudInput::Mute);
        user.try_send(mute).unwrap();
        wake();
        let mut core_hears = BufReader::new(core_hears);
        let mut heard = Vec::new();
        core_hears.read_until(b'\n', &mut heard).unwrap();
        let line = decode_input(&heard).unwrap();
        assert_eq!((line.input, line.physical), (HudInput::Mute, true));
        core_says.write_all(&encode_state(&muted()).unwrap()).unwrap();
        assert!(says(&drawn(2)[1], "Muted"));
        drop(core_says);
        heard.clear();
        core_hears.read_to_end(&mut heard).unwrap();
        assert_eq!(heard, b"", "the HUD closed its end, and nobody clicked again");
    });
    // Each click arrives as it is made, even when what writes them keeps some back.
    let to_core = io::BufWriter::new(to_core);
    run(surface, from_core, to_core, &ManualClock::new(at(0))).unwrap();
    core.unwrap().join().unwrap();
}

/// The lines that reach the HUD from a core that writes `bytes`, and how often it is woken.
fn lines_of(bytes: Vec<u8>) -> (Vec<Vec<u8>>, usize) {
    let (states, lines) = sync_channel(STATES);
    let (woken, wakes) = sync_channel(STATES);
    let from = Interrupted { from: io::Cursor::new(bytes), next: true };
    read_lines(from, &states, &|| woken.try_send(()).unwrap()).unwrap();
    drop(states);
    (lines.iter().collect(), wakes.try_iter().count())
}

/// A pipe on which a signal interrupts every second read, which then has to be made again.
struct Interrupted<R> {
    from: R,
    next: bool,
}

impl<R: Read> Read for Interrupted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.next = !self.next;
        if self.next { self.from.read(buf) } else { Err(io::ErrorKind::Interrupted.into()) }
    }
}

#[test]
fn each_line_wakes_the_hud_whatever_ends_it() {
    let (lines, wakes) = lines_of(b"one\ntwo\r\n\nlast".to_vec());
    assert_eq!(lines, [&b"one\n"[..], b"two\r\n", b"\n", b"last"]);
    assert_eq!(wakes, 4);
    assert_eq!(lines_of(Vec::new()), (Vec::new(), 0));
}

#[test]
fn a_line_too_long_is_cut_and_the_next_one_is_whole() {
    let longest = [b"a".repeat(MAX_LINE_BYTES), b"\r\n".to_vec()].concat();
    let over = [b"b".repeat(3 * MAX_LINE_BYTES), b"\n".to_vec()].concat();
    let (lines, wakes) = lines_of([longest.clone(), over, b"next\n".to_vec()].concat());
    assert_eq!(wakes, 3);
    assert_eq!(lines[0], longest);
    assert_eq!(decode_state(&lines[1]), Err(LineError::TooLong { len: MAX_LINE_BYTES + 2 }));
    assert_eq!(lines[2], b"next\n");
    let unended = lines_of(b"c".repeat(MAX_LINE_BYTES + 3)).0;
    assert_eq!(unended.len(), 1, "nothing comes after a line that the pipe's end cut");
}

#[test]
fn nobody_is_woken_for_a_hud_that_is_gone() {
    let (states, lines) = sync_channel(1);
    drop(lines);
    read_lines(&b"one\ntwo\n"[..], &states, &|| panic!("the first line ends it")).unwrap();
}

/// A pipe that its other end broke.
struct Broken;

impl Read for Broken {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
}

impl io::Write for Broken {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_pipe_that_breaks_ends_the_states_and_is_logged() {
    let (states, lines) = sync_channel(STATES);
    let (woken, wakes) = sync_channel(STATES);
    let from = b"one\n".chain(Broken);
    // What the HUD finds when it wakes, which it is not again.
    let wake = || woken.try_send(lines.try_recv()).unwrap();
    let ((), log) = capture(|| read_states(from, states, &wake));
    let found: Vec<_> = wakes.try_iter().collect();
    assert_eq!(found, [Ok(b"one\n".to_vec()), Err(TryRecvError::Disconnected)]);
    assert_eq!(reasons(&log, names::HUD_PIPE_BROKEN), ["broken pipe"]);
}

#[test]
fn a_pipe_that_the_core_closed_takes_no_more_clicks() {
    let (click, clicks) = sync_channel(2);
    click.try_send(b"one\n".to_vec()).unwrap();
    click.try_send(b"two\n".to_vec()).unwrap();
    let ((), log) = capture(|| write_lines(Broken, &clicks));
    assert_eq!(clicks.try_iter().count(), 1, "the writer ended with the first");
    assert_eq!(reasons(&log, names::HUD_CLICK_LOST), ["broken pipe"]);
    drop(click);
    let mut written = Vec::new();
    write_lines(&mut written, &clicks);
    assert_eq!(written, b"");
}
