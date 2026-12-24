//! Calls judged by the capture frames a turn was heard in, through `Core::step` (BUILD.md
//! section 2.8, decision D107), with the rule by arrival beside it.

use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Effect, Input};
use eileen_contracts::ids::{Personal, TurnId};
use eileen_contracts::speech::VoiceEvent;

use super::{Harness, end_of_turn, spoken};

const fn microphone(taken: bool) -> Input {
    Input::Activity(ActivityEvent::MicInUseElsewhere(taken))
}

const fn stamp(held: bool, frame: u64) -> Input {
    Input::Voice(VoiceEvent::MicElsewhereAt { held, frame })
}

const fn start(turn: TurnId, frame: u64) -> Input {
    Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame })
}

fn end(turn: TurnId, text: &str, at: u64) -> Input {
    let mut event = end_of_turn(turn, text);
    if let VoiceEvent::EndOfTurn { frame, .. } = &mut event {
        *frame = at;
    }
    Input::Voice(event)
}

/// A call from frame 1,000 to 2,000: the desktop's notice, then the audio component's stamp.
fn call(h: &mut Harness) {
    h.step(microphone(true));
    h.step(stamp(true, 1_000));
    h.step(microphone(false));
    h.step(stamp(false, 2_000));
}

#[test]
fn each_change_of_the_microphone_is_sent_to_be_stamped_once() {
    let mut h = Harness::new();
    let stamped = |effects: &[Effect]| {
        effects
            .iter()
            .filter_map(|e| {
                if let Effect::Audio(AudioCmd::MicElsewhere(held)) = e { Some(*held) } else { None }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(stamped(&h.step(microphone(true))), [true]);
    assert_eq!(stamped(&h.step(microphone(true))), Vec::<bool>::new(), "a repeated notice");
    assert_eq!(stamped(&h.step(microphone(false))), [false]);
    assert_eq!(stamped(&h.step(microphone(false))), Vec::<bool>::new(), "a repeated release");
}

#[test]
fn speech_said_in_a_call_whose_events_all_come_after_it_stays_private() {
    // Its start was held behind an earlier turn's late words until the call was over: by
    // arrival it would be live, by its frames it was said inside the call.
    let mut h = Harness::new();
    call(&mut h);
    let turn = TurnId::from_parts(1, 1);
    h.step(start(turn, 1_400));
    h.wait(400);
    let effects = h.step(end(turn, "what time is it", 1_450));
    assert!(effects.is_empty(), "call speech needs the name: {effects:?}");
    let effects = h.step(start(TurnId::from_parts(2, 2), 1_500));
    assert!(effects.is_empty(), "a start routes nothing: {effects:?}");
    let named = h.step(end(TurnId::from_parts(2, 2), "Eileen, what time is it?", 1_600));
    assert!(spoken(&named).is_empty(), "a named one is answered on the HUD only: {named:?}");
}

#[test]
fn a_command_said_after_the_call_is_routed_though_a_call_turn_ends_late() {
    let mut h = Harness::new();
    h.step(microphone(true));
    h.step(stamp(true, 1_000));
    let inside = TurnId::from_parts(1, 1);
    h.step(start(inside, 1_400));
    h.step(microphone(false));
    h.step(stamp(false, 2_000));
    // The call turn's words come late, after the release and after the next command's audio.
    let late = h.step(end(inside, "what time is it", 1_450));
    assert!(late.is_empty(), "{late:?}");
    let after = TurnId::from_parts(2, 2);
    h.step(start(after, 2_100));
    h.wait(400);
    let effects = h.step(end(after, "what time is it", 2_150));
    assert_eq!(spoken(&effects).len(), 1, "routed and answered: {effects:?}");
}

#[test]
fn a_turn_whose_pre_roll_or_end_meets_the_call_is_private() {
    for (from, until) in [(2_000 + 9, 2_100), (900, 1_000)] {
        let mut h = Harness::new();
        call(&mut h);
        let turn = TurnId::from_parts(1, 1);
        h.step(start(turn, from));
        let effects = h.step(end(turn, "what time is it", until));
        assert!(effects.is_empty(), "{from}..{until}: {effects:?}");
    }
    let mut h = Harness::new();
    call(&mut h);
    let turn = TurnId::from_parts(1, 1);
    h.step(start(turn, 2_000 + 10));
    assert_eq!(spoken(&h.step(end(turn, "what time is it", 2_100))).len(), 1, "after the pre-roll");
}

#[test]
fn a_start_lost_during_a_call_stays_call_speech_whatever_its_end_frame() {
    let mut h = Harness::new();
    h.step(microphone(true));
    h.step(stamp(true, 1_000));
    let turn = TurnId::from_parts(1, 1);
    let partial =
        VoiceEvent::Partial { turn, text: Personal::new("what".to_owned()), stable: false };
    h.step(Input::Voice(partial));
    h.step(microphone(false));
    h.step(stamp(false, 2_000));
    // Its frames alone would say live: the end's frame is long after the call.
    let effects = h.step(end(turn, "what time is it", 9_000));
    assert!(effects.is_empty(), "the rule by arrival keeps it private: {effects:?}");
}

#[test]
fn a_turn_heard_while_the_stamp_is_still_owed_is_private_by_arrival() {
    // The desktop's notice came, its stamp has not: the frames know no call yet.
    let mut h = Harness::new();
    h.step(microphone(true));
    let turn = TurnId::from_parts(1, 1);
    h.step(start(turn, 100));
    let effects = h.step(end(turn, "what time is it", 150));
    assert!(effects.is_empty(), "{effects:?}");
}

#[test]
fn a_call_turn_whose_start_comes_after_the_call_keeps_no_partial_words() {
    // Its words could steer a barge-in decided while the turn is still open, so the start's frame
    // alone marks it, before its end comes.
    let mut h = Harness::new();
    call(&mut h);
    let turn = TurnId::from_parts(1, 1);
    h.step(start(turn, 1_400));
    let partial =
        VoiceEvent::Partial { turn, text: Personal::new("what time".to_owned()), stable: false };
    h.step(Input::Voice(partial));
    assert!(h.core.partial.is_none(), "call words are not kept");
    assert!(h.core.turns().heard_during_call(turn), "marked at its start");
}
