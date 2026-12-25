use std::io::{self, Read, Write as _};
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

use eileen_contracts::hud::{HudInput, HudState};
use eileen_platform::PlatformError;
use eileen_platform::hud::{FakeHudSurface, HudClick, HudEvent, Point, Rect, Screen};
use eileen_stdx::clock::ManualClock;
use eileen_stdx::thread::spawn_named;

use super::{CLICKS, Hud, RETRY, STATES, TRIES, read_lines, run, write_lines};
use crate::draw::{Frame, Item};
use crate::protocol::{MAX_LINE_BYTES, decode_input, encode_state};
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

fn hud(clock: &ManualClock) -> (Hud<'_, FakeHudSurface>, Core) {
    let (states, from_core) = sync_channel(STATES);
    let (to_core, clicks) = sync_channel(CLICKS);
    let surface = FakeHudSurface::new(SCREEN, Rc::new(FixedWidth));
    (Hud::new(surface, from_core, to_core, clock), Core { states, clicks })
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
    core.states.try_send(b"{\"v\":1}\n".to_vec()).unwrap();
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(hud.surface.frames.len(), 2);
    assert!(!says(&hud.surface.frames[1], "Muted"), "that may no longer be true");
}

#[test]
fn the_hud_hides_for_a_full_screen_app_and_comes_back() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&asking(&[email()]));
    turn(&mut hud, HudEvent::FullScreen(true));
    assert!(!hud.surface.shows);
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(hud.surface.waits[1], None, "no countdown to draw");
    turn(&mut hud, HudEvent::FullScreen(false));
    assert_eq!((hud.surface.frames.len(), hud.surface.shows), (1, false));
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!((hud.surface.frames.len(), hud.surface.shows), (2, true));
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
    let tries = usize::try_from(TRIES).unwrap();
    // One less than it takes, and then one that works, which starts the count again.
    hud.surface.refusals.extend((1..tries).map(|_| failed()));
    for _ in 1..tries {
        turn(&mut hud, HudEvent::Nothing);
    }
    turn(&mut hud, HudEvent::Nothing);
    assert!(hud.surface.shows);
    hud.surface.refusals.extend((0..tries).map(|_| failed()));
    core.says(&muted());
    for _ in 1..tries {
        turn(&mut hud, HudEvent::Nothing);
    }
    assert_eq!(hud.turn(), Err(failed()));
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
        assert!(!hud.surface.shows);
    }
    turn(&mut hud, HudEvent::Nothing);
    assert!(hud.surface.shows);
}

#[test]
fn a_click_the_core_does_not_read_is_lost_and_the_hud_goes_on() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    turn(&mut hud, HudEvent::Nothing);
    let mute = click_on(&hud.surface.frames[0], &HudInput::Mute);
    for _ in 0..=CLICKS {
        turn(&mut hud, mute);
    }
    assert_eq!(core.hears().len(), CLICKS);
    turn(&mut hud, mute);
    assert_eq!(core.hears().len(), 1, "it reads again");
}

#[test]
fn the_hud_runs_on_two_pipes_until_the_core_closes_its_own() {
    let (from_core, mut core_says) = io::pipe().unwrap();
    let (mut core_hears, to_core) = io::pipe().unwrap();
    let core = spawn_named("test-core", move || {
        core_says.write_all(&encode_state(&state()).unwrap()).unwrap();
        core_says.write_all(&encode_state(&muted()).unwrap()).unwrap();
        drop(core_says);
        let mut heard = Vec::new();
        core_hears.read_to_end(&mut heard).unwrap();
        heard
    });
    let surface = FakeHudSurface::new(SCREEN, Rc::new(FixedWidth));
    let clock = ManualClock::new(at(0));
    run(surface, from_core, to_core, &clock).unwrap();
    assert_eq!(core.unwrap().join().unwrap(), b"", "the HUD closed its end, and nobody clicked");
}

/// The lines that reach the HUD from a core that writes `bytes`, and how often it is woken.
fn lines_of(bytes: Vec<u8>) -> (Vec<Vec<u8>>, usize) {
    let (states, lines) = sync_channel(STATES);
    let (woken, wakes) = sync_channel(STATES);
    read_lines(io::Cursor::new(bytes), &states, &|| woken.try_send(()).unwrap()).unwrap();
    drop(states);
    (lines.iter().collect(), wakes.try_iter().count())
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
    assert!(lines[1].len() > MAX_LINE_BYTES && lines[1].len() < MAX_LINE_BYTES + 4);
    assert_eq!(lines[2], b"next\n");
    let unended = lines_of(b"c".repeat(MAX_LINE_BYTES + 3)).0;
    assert_eq!(unended.len(), 1, "nothing comes after a line that the pipe's end cut");
}

/// A pipe whose reader closed it.
struct Closed;

impl io::Write for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_pipe_that_the_core_closed_takes_no_more_clicks() {
    let (click, clicks) = sync_channel(2);
    click.try_send(b"one\n".to_vec()).unwrap();
    click.try_send(b"two\n".to_vec()).unwrap();
    write_lines(Closed, &clicks);
    assert_eq!(clicks.try_iter().count(), 1, "the writer ended with the first");
    drop(click);
    let mut written = Vec::new();
    write_lines(&mut written, &clicks);
    assert_eq!(written, b"");
}
