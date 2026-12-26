mod answers;
mod pipes;
mod walk;

use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

use eileen_contracts::hud::{
    Corner, HudBypass, HudInput, HudLayout, HudLine, HudPanel, HudState, HudStateLine, HudTurned,
    Indicators, PROTOCOL_VERSION,
};
use eileen_contracts::ids::{TurnId, Untrusted};
use eileen_platform::PlatformError;
use eileen_platform::hud::{FakeHudSurface, HudClick, HudEvent, Point, Rect, Screen};
use eileen_stdx::clock::{Clock as _, ManualClock};
use eileen_trace::names;
use eileen_trace::test_support::{Captured, capture};

use super::{CLICKS, Hud, LOOKS, RETRY, STATES, TRIES};
use crate::draw::{Frame, Item};
use crate::protocol::{decode_input, decode_state, encode_state};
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

    /// Says it in a line that the HUD answers.
    fn asks(&self, seq: u64, state: &HudState) {
        self.states.try_send(numbered(seq, state)).unwrap();
    }

    /// The inputs that arrived, with whether each was physical, when nothing else did.
    fn hears(&self) -> Vec<(HudInput, bool)> {
        let lines = self.clicks.try_iter().map(|line| decode_input(&line).unwrap());
        lines.map(|line| (line.input, line.physical)).collect()
    }

    /// Every line that arrived, as the core reads it.
    fn reads(&self) -> Vec<HudLine> {
        self.clicks.try_iter().map(|line| serde_json::from_slice(&line).unwrap()).collect()
    }
}

/// The line of a state with a number, as the core writes it.
fn numbered(seq: u64, state: &HudState) -> Vec<u8> {
    let line = HudStateLine { v: PROTOCOL_VERSION, seq: Some(seq), state: state.clone() };
    let mut line = serde_json::to_vec(&line).unwrap();
    line.push(b'\n');
    line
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

/// The same click, made this long before the HUD hears of it.
fn late(click: HudEvent, age: Duration) -> HudEvent {
    let HudEvent::Click(click) = click else { panic!("not a click") };
    HudEvent::Click(HudClick { age, ..click })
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

/// The HUD may hear of a click only once it has done what came with it, as when slides start. It
/// then mutes, also when it was made to let the mic listen, which nobody could see any more.
#[test]
fn a_click_on_the_mic_mutes_though_the_mic_has_gone_since() {
    for (state, input) in
        [(state(), HudInput::Mute), (allowed(), HudInput::Mute), (muted(), UNMUTE)]
    {
        let clock = ManualClock::new(at(0));
        let (mut hud, core) = hud(&clock);
        core.says(&state);
        turn(&mut hud, HudEvent::Nothing);
        let mic = click_on(&hud.surface.frames[0], &input);
        clock.advance(SETTLED);
        turn(&mut hud, HudEvent::FullScreen(true));
        clock.advance(RETRY);
        turn(&mut hud, HudEvent::Nothing);
        clock.advance(RETRY);
        turn(&mut hud, late(mic, 2 * RETRY + Duration::from_millis(1)));
        assert_eq!(core.hears(), [(HudInput::Mute, true)]);
    }
}

#[test]
fn a_click_on_the_mic_mutes_though_the_mic_has_moved_since() {
    let mutes = |here: &HudState, input: &HudInput, age: u64| {
        let clock = ManualClock::new(at(0));
        let (mut hud, core) = hud(&clock);
        let layout = HudLayout { corner: Corner::BottomLeft, ..here.layout };
        let there = &HudState { layout, ..here.clone() };
        // It is there from the second second to the sixth. In the fourth the windows are put back
        // in their place, so it is new there.
        let steps = [(here, 0), (there, 2), (there, 4), (here, 6)];
        for (state, from) in steps {
            core.says(state);
            turn(&mut hud, if from == 2 { HudEvent::Moved } else { HudEvent::Nothing });
            clock.advance(SETTLED);
        }
        let mic = click_on(&hud.surface.frames[1], input);
        turn(&mut hud, late(mic, Duration::from_millis(age)));
        let heard = core.hears();
        assert!(heard.is_empty() || heard == [(HudInput::Mute, true)], "{heard:?}");
        !heard.is_empty()
    };
    for (here, input) in [(state(), HudInput::Mute), (muted(), UNMUTE)] {
        for (age, expected) in [
            (6_001, false),
            (6_000, true),
            (4_001, true),
            (4_000, true),
            (2_000, true),
            (1_999, false),
        ] {
            assert_eq!(mutes(&here, &input, age), expected, "{input:?} {age} ms ago");
        }
    }
}

/// Another button may be there by the time that the HUD hears of the click.
#[test]
fn a_click_on_the_mic_mutes_though_the_mic_has_made_room_since() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&asking(&[email()]));
    turn(&mut hud, HudEvent::Nothing);
    let mute = click_on(&hud.surface.frames[0], &HudInput::Mute);
    let allow = click_on(&hud.surface.frames[0], &HudInput::Approve(email()));
    let (HudEvent::Click(mic), HudEvent::Click(button)) = (mute, allow) else { panic!() };
    // The monitor's free area moves, and Allow with it to where the mic was.
    let (x, y) = (mic.at.x - button.at.x, mic.at.y - button.at.y);
    let work_area = Rect { x, y, ..SCREEN.work_area };
    clock.advance(RETRY);
    turn(&mut hud, HudEvent::Screen(Screen { work_area, ..SCREEN }));
    clock.advance(RETRY);
    turn(&mut hud, late(mute, RETRY));
    assert_eq!(core.hears(), [(HudInput::Mute, true)]);
    clock.advance(SETTLED);
    turn(&mut hud, mute);
    assert_eq!(core.hears(), [(HudInput::Approve(email()), true)], "it is on Allow now");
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

/// A wait does not count the time in which the computer slept.
#[test]
fn a_countdown_is_right_again_soon_after_the_computer_slept() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    let mut asks = asking(&[email()]);
    asks.approvals[0].deadline = at(7_200_000);
    core.says(&asks);
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(hud.surface.waits, [Some(LOOKS)], "its words stay for longer");
    clock.set_wall(at(7_200_000));
    turn(&mut hud, HudEvent::Nothing);
    assert!(says(&hud.surface.frames[1], "Declining now"));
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

/// A question while the bypass mode is on.
fn allowed() -> HudState {
    let bypass = Some(HudBypass { covers: Vec::new(), let_through: 12 });
    let indicators = Indicators { bypass, ..Indicators::default() };
    HudState { indicators, ..asking(&[email()]) }
}

/// Whether the frame has the question of [`allowed`], and whether it has the mode's bar.
fn question_and_bar(frame: &Frame) -> [bool; 2] {
    ["Send the email to Sam", "Everything allowed"].map(|words| says(frame, words))
}

#[test]
fn the_bar_of_the_bypass_mode_stays_while_the_rest_hides() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&allowed());
    turn(&mut hud, HudEvent::FullScreen(true));
    turn(&mut hud, HudEvent::Nothing);
    let [open, bar] = &*hud.surface.frames else { panic!("not two drawings") };
    assert_eq!([open, bar].map(question_and_bar), [[true, true], [false, true]]);
    assert!(hud.surface.shows);
    assert_eq!(hud.surface.waits[1], None, "no countdown to draw");
    let end = click_on(bar, &HudInput::EndBypass);
    turn(&mut hud, end);
    assert_eq!(core.hears(), [(HudInput::EndBypass, true)]);
    core.says(&asking(&[email()]));
    turn(&mut hud, HudEvent::Nothing);
    assert!(!hud.surface.shows, "the mode is off, so nothing is left to show");
    core.says(&allowed());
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
    for (opens, told) in [
        (vec![long()], pages(false, true)),
        (vec![state(), long()], pages(false, true)),
        (vec![state()], pages(false, false)),
    ] {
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

/// One that the windows have no way to make.
fn no_picture() -> PlatformError {
    PlatformError::Unavailable { what: "a picture" }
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
    hud.surface.refusals.push_back(no_picture());
    let waits = hud.surface.waits.len();
    assert_eq!(hud.turn(), Err(failed()));
    assert_eq!(hud.surface.waits.len(), waits, "what shows is wrong, and it cannot be hidden");
}

#[test]
fn a_frame_the_windows_cannot_draw_ends_nothing() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    hud.surface.refusals.extend((0..TRIES * 2).map(|_| no_picture()));
    for _ in 0..TRIES * 2 {
        turn(&mut hud, HudEvent::Nothing);
        clock.advance(RETRY);
        assert!(!hud.surface.shows);
    }
    turn(&mut hud, HudEvent::Nothing);
    assert!(hud.surface.shows);
}

/// The mode goes on whatever else there is to show.
#[test]
fn the_bar_of_the_bypass_mode_shows_while_the_rest_cannot_be_drawn() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&allowed());
    for _ in 0..TRIES * 2 {
        hud.surface.refusals.push_back(no_picture());
        turn(&mut hud, HudEvent::Nothing);
        clock.advance(RETRY);
        assert_eq!(question_and_bar(hud.surface.frames.last().unwrap()), [false, true]);
        assert!(hud.surface.shows);
        assert_eq!(hud.surface.waits.last(), Some(&Some(RETRY)));
    }
    let end = click_on(hud.surface.frames.last().unwrap(), &HudInput::EndBypass);
    hud.surface.refusals.push_back(no_picture());
    turn(&mut hud, end);
    assert_eq!(core.hears(), [(HudInput::EndBypass, true)]);
    turn(&mut hud, HudEvent::Moved);
    assert_eq!(question_and_bar(hud.surface.frames.last().unwrap()), [true, true], "all is back");
    hud.surface.refusals.push_back(no_picture());
    turn(&mut hud, HudEvent::FullScreen(true));
    assert!(hud.surface.shows);
    core.says(&asking(&[email()]));
    turn(&mut hud, HudEvent::Nothing);
    assert!(!hud.surface.shows, "it goes with the mode");
}

/// Another process may draw what fails here. That also goes for a bar that the surface says it has
/// no way to draw, since every surface has one.
#[test]
fn windows_that_keep_failing_end_the_process_in_the_bypass_mode_too() {
    for (refusals, bar) in [(vec![failed()], true), (vec![no_picture(), no_picture()], false)] {
        let clock = ManualClock::new(at(0));
        let (mut hud, core) = hud(&clock);
        core.says(&allowed());
        turn(&mut hud, HudEvent::Moved);
        for _ in 1..TRIES {
            hud.surface.refusals.extend(refusals.clone());
            turn(&mut hud, HudEvent::Nothing);
            assert_eq!(hud.surface.shows, bar);
            clock.advance(RETRY);
        }
        hud.surface.refusals.extend(refusals.clone());
        assert_eq!(hud.turn(), Err(refusals[0].clone()));
    }
}

#[test]
fn a_drawing_that_keeps_failing_is_logged_once_for_each_reason() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    hud.surface.refusals.extend([failed(), failed(), no_picture(), failed()]);
    let ((), log) = capture(|| (0..5).for_each(|_| turn(&mut hud, HudEvent::Nothing)));
    assert!(hud.surface.shows);
    let expected = [failed(), no_picture(), failed()].map(|error| error.to_string());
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
