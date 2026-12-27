//! Presses that come around drawings and snapshots: a drawing names the mute it showed, a press
//! is numbered above every answered one, and a core that starts again is not trusted with what
//! the tray showed before.

use eileen_contracts::hud::MuteMark;
use eileen_contracts::ids::PressId;

use super::super::*;
use super::{Bench, Core, Queue, Seen, controls, desk, mark, mute_press, said, tell};

#[test]
fn a_press_is_numbered_above_every_press_the_core_answered() {
    let core = Core::with_room(9);
    let desk = desk(&core, MicState::Muted);
    desk.take(said(MicState::Muted, MuteMark { epoch: 0, answers: Some(PressId(41)) }));
    desk.ask(&UserInput::ToggleMute);
    assert_eq!(core.heard(), [mute_press(42, Some(0))], "a shell started again reuses none");
    assert_eq!(desk.lock().pause(), KEEP_EVERY, "an answer alone is no news to draw");
}

#[test]
fn a_core_that_starts_again_forgets_what_the_tray_showed() {
    for (epoch, answers) in [(1, Some(PressId(0))), (5, None)] {
        let core = Core::with_room(9);
        let desk = Desk::new(Box::new(Queue(Arc::clone(&core))));
        desk.take(said(MicState::Muted, MuteMark { epoch: 5, answers: Some(PressId(3)) }));
        desk.drew(mark(&desk));
        desk.lapse(&mut desk.lock());
        // Its number or its answer went back: it may give an old number to another mute.
        desk.take(said(MicState::Muted, MuteMark { epoch, answers }));
        desk.ask(&UserInput::ToggleMute);
        assert_eq!(core.heard(), [mute_press(4, None)], "at {epoch}, {answers:?}");
        desk.drew(mark(&desk));
        desk.lapse(&mut desk.lock());
        desk.ask(&UserInput::ToggleMute);
        assert_eq!(core.heard().last(), Some(&mute_press(5, Some(epoch))), "once shown again");
    }
}

#[test]
fn a_core_that_starts_again_with_the_same_mute_costs_a_reaction_and_no_drawing() {
    let mut bench = Bench::new(controls(), Seen::default());
    bench.desk.take(said(MicState::Muted, MuteMark { epoch: 5, answers: Some(PressId(3)) }));
    bench.turn();
    bench.desk.lapse(&mut bench.desk.lock());
    assert_eq!(bench.draws().len(), 1, "the mute is drawn, and known after the reaction");
    bench.desk.take(said(MicState::Muted, MuteMark { epoch: 5, answers: None }));
    bench.turn();
    assert_eq!(bench.draws(), [], "the tray already shows this very mute");
    bench.desk.ask(&UserInput::ToggleMute);
    bench.desk.lapse(&mut bench.desk.lock());
    bench.desk.ask(&UserInput::ToggleMute);
    let presses = [mute_press(4, None), mute_press(5, Some(5))];
    assert_eq!(
        bench.core.heard(),
        presses,
        "the new life's mute is known once shown for long enough"
    );
}

#[test]
fn a_press_that_waits_while_the_core_starts_again_names_no_mute_of_the_old_life() {
    for (epoch, before, answers) in [(5, Some(PressId(3)), None), (1, None, None)] {
        let core = Core::with_room(9);
        let desk = Desk::new(Box::new(Queue(Arc::clone(&core))));
        desk.take(said(MicState::Muted, MuteMark { epoch: 5, answers: before }));
        desk.drew(mark(&desk));
        desk.lapse(&mut desk.lock());
        core.make_room(0);
        desk.ask(&UserInput::ToggleMute);
        // The new life may reach mute 5 again, a mute the user never saw, before the press is read.
        desk.take(said(MicState::Muted, MuteMark { epoch, answers }));
        core.make_room(9);
        desk.lapse(&mut desk.lock());
        assert_eq!(core.heard(), [UserInput::SetMute(true)], "at {epoch}, {before:?}");
    }
}

#[test]
fn a_drawing_that_answers_after_an_unmute_shows_no_later_mute() {
    let core = Core::with_room(9);
    let desk = desk(&core, MicState::Listening);
    tell(&desk, MicState::Muted);
    let drawn = mark(&desk);
    tell(&desk, MicState::Listening);
    desk.drew(drawn);
    // Neither the unmute nor this mute is drawn: the taskbar refuses, or Explorer hangs.
    tell(&desk, MicState::Muted);
    assert_eq!(desk.lock().pause(), KEEP_EVERY, "the tray drew the mute before the unmute");
    desk.lapse(&mut desk.lock());
    desk.ask(&UserInput::ToggleMute);
    assert_eq!(core.heard(), [mute_press(0, None)], "so this mute was never shown");
}

#[test]
fn a_drawing_that_answers_after_an_unmute_and_a_mute_shows_neither_mute() {
    let core = Core::with_room(9);
    let desk = desk(&core, MicState::Listening);
    tell(&desk, MicState::Muted);
    let first = mark(&desk);
    tell(&desk, MicState::Listening);
    tell(&desk, MicState::Muted);
    desk.drew(first);
    assert_eq!(desk.lock().pause(), KEEP_EVERY, "the icon was red, but for the first");
    desk.lapse(&mut desk.lock());
    desk.ask(&UserInput::ToggleMute);
    assert_eq!(core.heard(), [mute_press(0, None)], "that mute waits for its own drawing");
}

#[test]
fn a_press_whose_mute_never_showed_tells_nothing_of_a_later_one() {
    let core = Core::with_room(9);
    let desk = desk(&core, MicState::Listening);
    desk.ask(&UserInput::ToggleMute);
    // Undone within the driver's hold, or lost to a core that started again.
    tell(&desk, MicState::Listening);
    tell(&desk, MicState::Muted);
    desk.ask(&UserInput::ToggleMute);
    let mutes = [mute_press(0, None), mute_press(1, None)];
    assert_eq!(core.heard(), mutes, "the spoken mute after it is news to them");
}
