//! What the core hears of the states that it gave a number.

use std::rc::Rc;
use std::sync::mpsc::sync_channel;

use eileen_contracts::hud::{HudInput, HudLine, HudTookLine, PROTOCOL_VERSION};
use eileen_platform::hud::HudEvent;
use eileen_stdx::clock::ManualClock;

use super::{click_on, hud, long, no_picture, numbered, pages, surface, turn};
use crate::process::{CLICKS, Hud, RETRY, STATES};
use crate::session::tests::{at, state};

fn took(seq: u64) -> HudLine {
    HudLine::Took(HudTookLine { v: PROTOCOL_VERSION, took: seq })
}

#[test]
fn a_state_is_answered_once_it_shows_and_as_often_as_it_comes() {
    let clock = ManualClock::new(at(0));
    let (states, from_core) = sync_channel(STATES);
    let (to_core, answers) = sync_channel(CLICKS);
    let (mut surface, answers) = (surface(), Rc::new(answers));
    let early = Rc::clone(&answers);
    surface.on_draw =
        Box::new(move || assert!(early.try_recv().is_err(), "answered before it showed"));
    let mut hud = Hud::new(surface, from_core, to_core, &clock);
    let heard = || -> Vec<HudLine> {
        answers.try_iter().map(|line| serde_json::from_slice(&line).unwrap()).collect()
    };
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(heard(), [], "it has shown nothing yet");
    for seq in [7, 7, u64::MAX] {
        states.try_send(numbered(seq, &state())).unwrap();
        turn(&mut hud, HudEvent::Nothing);
        assert_eq!(heard(), [took(seq)]);
        turn(&mut hud, HudEvent::Nothing);
        assert_eq!(heard(), [], "once is enough");
    }
    assert_eq!(hud.surface.frames.len(), 1, "it stayed the same");
}

#[test]
fn of_the_states_that_came_at_once_only_the_last_is_answered() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.asks(1, &long());
    core.asks(2, &state());
    core.asks(3, &long());
    turn(&mut hud, HudEvent::Nothing);
    let [HudLine::Input(line), answer] = &core.reads()[..] else { panic!("something else") };
    assert_eq!((line.input.clone(), line.physical), pages(false, true));
    assert_eq!(*answer, took(3), "the last that the core hears about a state");
}

#[test]
fn a_state_without_a_number_or_that_the_hud_cannot_read_gets_no_answer() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(core.reads(), []);
    core.states.try_send(br#"{"v":1,"seq":4,"state":{}}"#.to_vec()).unwrap();
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!(core.reads(), []);
}

/// The core would start another HUD for a missing answer, which could show no more than this one.
#[test]
fn a_hud_that_hides_or_cannot_draw_a_state_answers_it() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    turn(&mut hud, HudEvent::FullScreen(true));
    core.asks(1, &state());
    turn(&mut hud, HudEvent::FullScreen(false));
    assert_eq!((core.reads(), hud.surface.shows), (vec![took(1)], false));
    hud.surface.refusals.extend([no_picture()]);
    core.asks(2, &state());
    turn(&mut hud, HudEvent::Nothing);
    assert_eq!((core.reads(), hud.surface.shows), (vec![took(2)], false));
}

#[test]
fn a_core_that_was_busy_gets_the_last_answer_later() {
    let clock = ManualClock::new(at(0));
    let (mut hud, core) = hud(&clock);
    core.says(&state());
    turn(&mut hud, HudEvent::Nothing);
    let mute = click_on(&hud.surface.frames[0], &HudInput::Mute);
    // With nothing else to tell, and with which ways the pages turn.
    for (state, told) in [(state(), None), (long(), Some(pages(false, true)))] {
        (0..CLICKS).for_each(|_| turn(&mut hud, mute));
        for seq in [1, 2] {
            core.asks(seq, &state);
            turn(&mut hud, HudEvent::Nothing);
            assert_eq!(hud.surface.waits.last(), Some(&Some(RETRY)), "there is no room yet");
        }
        assert_eq!(core.hears(), vec![(HudInput::Mute, true); CLICKS]);
        turn(&mut hud, HudEvent::Nothing);
        assert_eq!(hud.surface.waits.last(), Some(&None));
        let mut lines = core.reads();
        assert_eq!(lines.pop(), Some(took(2)));
        let inputs = lines.into_iter().map(|line| match line {
            HudLine::Input(line) => (line.input, line.physical),
            HudLine::Took(_) => panic!("an answer to an older state"),
        });
        assert_eq!(inputs.collect::<Vec<_>>(), Vec::from_iter(told));
    }
}
