//! What holds of the loop whatever the core says, the user clicks and the windows fail at, in any
//! order. What shows is what the core said last, or only the bypass mode's bar while the rest hides
//! or cannot be drawn. The core knows which ways the pages turn, and last of all which state shows.
//! No click on the mic or on the bar is lost, and one that agrees to something counts only on what
//! had shown long enough.

use std::mem;
use std::time::Duration;

use eileen_contracts::hud::{
    Corner, HudInput, HudLine, HudState, HudTookLine, MicState, PROTOCOL_VERSION,
};
use eileen_contracts::ids::WallTime;
use eileen_platform::PlatformError;
use eileen_platform::hud::{FakeHudSurface, HudClick, HudEvent, Point, Rect, Screen};
use eileen_stdx::clock::{Clock as _, ManualClock};
use proptest::prelude::*;

use super::{Core, SCREEN, allowed, failed, half, hud, long, no_picture};
use crate::draw::Frame;
use crate::layout::{Standing, layout, while_hidden};
use crate::pages::Pages;
use crate::process::{Hud, RETRY, since_start};
use crate::session::tests::{at, state};
use crate::session::{MIN_SETTLE, UNMUTE_SETTLE};
use crate::text::FixedWidth;

/// What can happen.
#[derive(Debug, Clone)]
enum Event {
    /// The core mutes the mic, or lets it listen again.
    Mic,
    /// It asks a question that is due in so many milliseconds, or takes it back.
    Question(u32),
    /// It has a reply in pages, or closes it.
    Reply,
    /// The bypass mode begins or ends.
    Bypass,
    /// The HUD moves to the other corner.
    Corner,
    /// The core says something that the HUD cannot read.
    Unreadable,
    /// An app takes the screen, or gives it back.
    FullScreen,
    /// Something else moves the windows, and the next drawings may fail.
    Moved(Vec<PlatformError>),
    /// The monitor becomes smaller, or as large as it was.
    Screen,
    /// The user clicked on one of the controls that showed so many turns ago.
    Click { ago: usize, control: usize, physical: bool },
}

fn event() -> impl Strategy<Value = Event> {
    let fails = prop_oneof![Just(failed()), Just(no_picture())];
    let click = (0..3_usize, 0..12_usize, any::<bool>());
    prop_oneof![
        3 => Just(Event::Mic),
        3 => (0..200_000_u32).prop_map(Event::Question),
        2 => Just(Event::Reply),
        2 => Just(Event::Bypass),
        2 => Just(Event::Corner),
        1 => Just(Event::Unreadable),
        2 => Just(Event::FullScreen),
        3 => prop::collection::vec(fails, 0..4).prop_map(Event::Moved),
        1 => Just(Event::Screen),
        12 => click.prop_map(|(ago, control, physical)| Event::Click { ago, control, physical }),
    ]
}

/// What showed from a time on, or nothing that is sure.
struct Shown {
    from: Duration,
    frame: Option<Frame>,
}

/// A click that the user made, and what the control there sends unless it turns a page.
struct Made {
    when: Duration,
    rect: Rect,
    input: Option<HudInput>,
}

struct World<'a> {
    clock: &'a ManualClock,
    hud: Hud<'a, FakeHudSurface>,
    core: Core,
    /// The last that the core said and the HUD can read, and whether it was the last of all.
    said: HudState,
    standing: Standing,
    /// The number of the last state, and whether the HUD has yet to answer it.
    asked: (u64, bool),
    full: bool,
    screen: Screen,
    shown: Vec<Shown>,
    /// Whether a page turns back, and whether one turns on, by all that the core has heard.
    told: [bool; 2],
}

impl World<'_> {
    /// Has this happen in the loop's next turn. It answers whether the process goes on.
    fn happen(&mut self, event: Event) -> bool {
        let HudState { layout, mic, mute, approvals, panel, indicators, .. } = &mut self.said;
        match event {
            Event::Mic => {
                *mic = if *mic == MicState::Muted { MicState::Listening } else { MicState::Muted };
                mute.epoch += 1;
            }
            Event::Question(due) => {
                *approvals = if approvals.is_empty() { allowed().approvals } else { Vec::new() };
                let deadline = WallTime(self.clock.wall().0 + i64::from(due) * 1_000);
                for open in approvals {
                    open.deadline = deadline;
                }
            }
            Event::Reply => *panel = panel.take().xor(long().panel),
            Event::Bypass => {
                indicators.bypass = indicators.bypass.take().xor(allowed().indicators.bypass);
            }
            Event::Corner => {
                let top = layout.corner == Corner::TopRight;
                layout.corner = if top { Corner::BottomLeft } else { Corner::TopRight };
            }
            Event::Unreadable => {
                self.standing = Standing::OutOfDate;
                self.core.states.try_send(b"{\n".to_vec()).unwrap();
                return self.turn(HudEvent::Nothing, None);
            }
            Event::FullScreen => return self.turn(HudEvent::FullScreen(!self.full), None),
            Event::Moved(refusals) => {
                self.hud.surface.refusals.extend(refusals);
                return self.turn(HudEvent::Moved, None);
            }
            Event::Screen => {
                let small = Rect { w: 1280, h: 560, ..SCREEN.work_area };
                let work_area = if self.screen == SCREEN { small } else { SCREEN.work_area };
                return self.turn(HudEvent::Screen(Screen { work_area, ..SCREEN }), None);
            }
            Event::Click { ago, control, physical } => {
                let Some(made) = self.made(ago, control) else { return true };
                let Rect { x, y, w, h } = made.rect;
                let at = Point { x: x + half(w), y: y + half(h) };
                let age = since_start(self.clock).saturating_sub(made.when);
                return self.turn(HudEvent::Click(HudClick { at, physical, age }), Some(&made));
            }
        }
        self.says()
    }

    /// Has the core say how things are now.
    fn says(&mut self) -> bool {
        self.standing = Standing::Latest;
        self.asked = (self.asked.0 + 1, true);
        self.core.asks(self.asked.0, &self.said);
        self.turn(HudEvent::Nothing, None)
    }

    /// A click on a control that showed so many turns ago, made halfway to the turn after that.
    fn made(&self, ago: usize, control: usize) -> Option<Made> {
        let nth = self.shown.len().checked_sub(ago + 1)?;
        let Shown { from, frame } = &self.shown[nth];
        let strip = &frame.as_ref()?.strip;
        let sends = strip.hits().map(|(rect, input)| (*rect, Some(input.clone())));
        let turns = strip.turns().map(|(rect, _)| (*rect, None));
        let mut controls: Vec<_> = sends.chain(turns).collect();
        let (rect, input) = controls.swap_remove(control % controls.len());
        let next = self.shown.get(nth + 1);
        let until = next.map_or_else(|| since_start(self.clock), |next| next.from);
        Some(Made { when: (*from + until) / 2, rect, input })
    }

    /// One turn of the loop, in which this happens, and which the user's `click` is the reason of.
    fn turn(&mut self, event: HudEvent, click: Option<&Made>) -> bool {
        let refusals = self.hud.surface.refusals.len();
        self.hud.surface.events.push_back(event);
        let ended = self.hud.turn().is_err();
        let surface = &self.hud.surface;
        let refused = refusals - surface.refusals.len();
        assert!(!ended || refused > 0, "the windows worked");
        if ended {
            return false;
        }
        let from = since_start(self.clock);
        let frame = surface.frames.last().filter(|_| surface.shows).cloned();
        self.shown.push(Shown { from, frame });
        let mut heard = self.core.reads();
        if mem::replace(&mut self.asked.1, false) {
            let answer = HudTookLine { v: PROTOCOL_VERSION, took: self.asked.0 };
            assert_eq!(heard.pop(), Some(HudLine::Took(answer)), "it shows the last state");
        }
        let mut sent = Vec::new();
        for line in heard {
            let HudLine::Input(line) = line else { panic!("nobody asked for {line:?}") };
            if let HudInput::Pages { back, next } = line.input {
                self.told = [back, next];
            } else {
                sent.push(line.input);
            }
        }
        self.look(refused);
        self.judge(click, &sent);
        match event {
            HudEvent::FullScreen(full) => self.full = full,
            HudEvent::Screen(screen) => self.screen = screen,
            HudEvent::Moved => self.shown.push(Shown { from, frame: None }),
            HudEvent::Click(_) | HudEvent::Nothing => {}
        }
        true
    }

    /// What shows while the HUD waits, after so many drawings were refused.
    fn look(&self, refused: usize) {
        let frame = self.shown.last().unwrap().frame.as_ref();
        let turns =
            |next| frame.is_some_and(|it| it.strip.turns().any(|(_, turn)| turn.next == next));
        assert_eq!(self.told, [false, true].map(turns), "which ways the pages turn");
        let bar = |now| while_hidden(&self.said, self.standing, &self.screen, now, &FixedWidth);
        let (now, wait) = (self.clock.wall(), *self.hud.surface.waits.last().unwrap());
        if refused > 0 {
            let bar = if refused == 1 { bar(now) } else { None };
            assert_eq!(frame, bar.as_ref(), "a drawing failed");
            assert!(wait.is_some_and(|wait| wait <= RETRY));
            return;
        }
        let all = |now| {
            let pages = Pages::default();
            layout(&self.said, self.standing, &self.screen, now, &FixedWidth, pages)
        };
        // It is right for as long as the HUD waits, or for a day.
        let wait = wait.unwrap_or(Duration::from_hours(24)).as_micros();
        for later in [0, wait.saturating_sub(1)] {
            let then = WallTime(now.0 + i64::try_from(later).unwrap());
            if self.full {
                assert_eq!(frame, bar(then).as_ref());
            } else if self.told == [false; 2] {
                assert_eq!(frame, Some(&all(then)));
            }
        }
        let ends =
            frame.is_some_and(|it| it.strip.hits().any(|(_, hit)| *hit == HudInput::EndBypass));
        assert_eq!(ends, self.said.indicators.bypass.is_some(), "the bar is there");
    }

    /// What the HUD made of a click, or sent while nobody clicked.
    fn judge(&self, click: Option<&Made>, sent: &[HudInput]) {
        use HudInput::{EndBypass, Mute, Unmute};
        let on = click.and_then(|click| click.input.as_ref());
        assert!(sent.len() <= usize::from(click.is_some()), "{sent:?}");
        match on {
            Some(Mute | Unmute { .. }) => assert!(matches!(sent, [Mute | Unmute { .. }])),
            Some(EndBypass) => assert_eq!(sent, [EndBypass]),
            _ => {}
        }
        let wait = match sent {
            // They work at once, so a click counts wherever they have come to be.
            [] | [Mute | EndBypass] => return,
            [Unmute { .. }] => UNMUTE_SETTLE,
            _ => MIN_SETTLE,
        };
        assert_eq!(sent.first(), on, "the click was on something else");
        let Some(Made { when, rect, .. }) = click else { return };
        let since = when.checked_sub(wait).unwrap();
        // "Close" may move with the text above it.
        let moves = on == Some(&HudInput::DismissPanel);
        let before = self.shown.iter().rev().skip_while(|shown| shown.from > *when);
        for Shown { from, frame } in before {
            let mut hits = frame.iter().flat_map(|frame| frame.strip.hits());
            let there = hits.any(|(place, input)| Some(input) == on && (moves || place == rect));
            assert!(there, "{on:?} had not shown for {wait:?}");
            if *from <= since {
                return;
            }
        }
        panic!("{on:?} counted {when:?} after the start");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn the_bar_stays_and_no_click_is_lost_or_counts_too_soon(
        events in prop::collection::vec((0..1_500_u64, event()), 1..50)
    ) {
        let clock = ManualClock::new(at(0));
        let (hud, core) = hud(&clock);
        let mut world = World {
            clock: &clock,
            hud,
            core,
            said: state(),
            standing: Standing::Latest,
            asked: (0, false),
            full: false,
            screen: SCREEN,
            shown: Vec::new(),
            told: [false; 2],
        };
        let mut goes_on = world.says();
        for (after, event) in events {
            if goes_on {
                clock.advance(Duration::from_millis(after));
                goes_on = world.happen(event);
            }
        }
    }
}
