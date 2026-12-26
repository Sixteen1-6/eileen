//! What the user says after a pause, through `Core::step` (BUILD.md section 2.8, rule 1): the
//! rest of a request that began with the name, and what follows the name said alone.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Earcon, Effect, Input, UserInput};
use eileen_contracts::harness::{BrainCmd, BrainSlot};
use eileen_contracts::ids::{JobId, Personal, TurnId};
use eileen_contracts::speech::VoiceEvent;

use super::{Harness, ask_brain, brain_turn, delta, end_of_turn, events, spoken, timer_set};

const MARK: &str = "[addressee: unsure]";
const REQUEST: &str = "Eileen, can you find me a good place";

/// The turn [`Harness::say`] gives what is said next.
fn next_turn(h: &mut Harness) -> TurnId {
    h.turns += 1;
    TurnId::from_parts(h.turns, u128::from(h.turns) + 77)
}

const fn started(turn: TurnId) -> Input {
    Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 })
}

fn cued(effects: &[Effect]) -> bool {
    effects.contains(&Effect::Audio(AudioCmd::Earcon(Earcon::Routed)))
}

fn interrupted(effects: &[Effect]) -> bool {
    effects
        .iter()
        .any(|e| matches!(e, Effect::Brain(BrainCmd::Interrupt { slot: BrainSlot::Primary })))
}

#[test]
fn a_request_goes_on_after_a_pause_without_the_name() {
    let mut h = Harness::new();
    ask_brain(&mut h, REQUEST);
    h.wait(1_500);
    let effects = h.say("to eat near the office");
    let (_, message) = brain_turn(&effects).expect("it is the rest of the request");
    assert!(interrupted(&effects), "the first part is not answered on its own: {effects:?}");
    assert!(message.contains(&format!("{REQUEST} to eat near the office")), "{message}");
    assert!(!message.contains(MARK), "the request had the name: {message}");
    assert_eq!(h.greyed(), None, "not shown as words for somebody else");
}

/// The speech process sends a start again after each short gap in a turn, and the turn goes on past
/// the time that its first start had to come in.
#[test]
fn a_long_rest_with_a_pause_of_its_own_still_goes_on() {
    for (said, wait) in [(REQUEST, 1_000), ("Eileen", 7_000)] {
        let mut h = Harness::new();
        h.say(said);
        h.wait(wait);
        let turn = next_turn(&mut h);
        h.step(started(turn));
        h.wait(3_000);
        h.step(Input::Voice(VoiceEvent::SpeechEnded { turn }));
        h.step(started(turn));
        h.wait(400);
        let text = "a good place to eat that is not too far from the office";
        let effects = h.step(Input::Voice(end_of_turn(turn, text)));
        assert!(brain_turn(&effects).is_some_and(|(_, m)| m.contains(text)), "{said}: {effects:?}");
    }
}

/// The ring gives a new speech process at once what was said over minutes, and a slow one sends a
/// start late: how long a pause was is in the numbers of the frames.
#[test]
fn a_pause_is_as_long_as_the_sound_that_was_heard_in_it() {
    let after = |frames: u64, replayed: bool| {
        let mut h = Harness::new();
        let first = next_turn(&mut h);
        h.step(started(first));
        let mut end = end_of_turn(first, REQUEST);
        if let VoiceEvent::EndOfTurn { frame, .. } = &mut end {
            *frame = 1_000;
        }
        h.step(Input::Voice(end));
        let turn = next_turn(&mut h);
        let frame = 1_000 + frames;
        h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed, frame }));
        brain_turn(&h.step(Input::Voice(end_of_turn(turn, "to eat")))).is_some()
    };
    assert!(after(30, false) && after(30, true), "one second, sent at once or late");
    assert!(!after(94, true) && !after(94, false), "three seconds of sound came at once");
}

#[test]
fn a_request_does_not_go_on_for_long() {
    let mut h = Harness::new();
    ask_brain(&mut h, REQUEST);
    h.wait(2_000);
    let late = h.say("want coffee?");
    assert_eq!(brain_turn(&late), None, "said two seconds after the request ended");
    assert_eq!(h.greyed().map(|(_, words)| words), Some("want coffee?"), "room talk");

    let mut h = Harness::new();
    ask_brain(&mut h, REQUEST);
    for more in ["to eat", "near the office", "for lunch"] {
        h.wait(500);
        assert!(brain_turn(&h.say(more)).is_some(), "{more}");
    }
    h.wait(500);
    assert_eq!(brain_turn(&h.say("did you see the game")), None, "three times, and no more");

    let mut h = Harness::new();
    ask_brain(&mut h, REQUEST);
    h.wait(500);
    for no_request in ["mm-hm", ""] {
        assert_eq!(brain_turn(&h.say(no_request)), None, "{no_request:?} adds nothing");
    }

    let mut h = Harness::new();
    ask_brain(&mut h, "I lean toward the left one");
    h.wait(500);
    assert_eq!(brain_turn(&h.say("want coffee?")), None, "that was only like her name");
}

/// The user goes on, and she starts to answer the first part before the end of the second.
#[test]
fn the_rest_of_a_request_stops_an_answer_to_its_first_part() {
    let mut h = Harness::new();
    let first = ask_brain(&mut h, REQUEST);
    h.wait(900);
    let more = next_turn(&mut h);
    h.step(started(more));
    let speak = spoken(&h.step(delta(first, "What kind of place? ")))[0].0;
    let mut last = Vec::new();
    for window in 1..=3 {
        h.wait(32);
        last = h.step(Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
    }
    let (timer, at) = timer_set(&last).expect("the decision timer");
    let text = Personal::new("to eat near".to_owned());
    h.step(Input::Voice(VoiceEvent::Partial { turn: more, text, stable: false }));
    h.now_ms = at.0 / 1_000_000;
    let decided = h.step(Input::Timer(timer));
    assert!(decided.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{decided:?}");
}

#[test]
fn nothing_goes_on_with_a_request_she_is_answering() {
    let mut h = Harness::new();
    let first = ask_brain(&mut h, REQUEST);
    assert!(!spoken(&h.step(delta(first, "Try the ramen place. "))).is_empty(), "she answers");
    h.wait(500);
    assert_eq!(brain_turn(&h.say("want coffee?")), None, "room talk");
}

#[test]
fn the_name_alone_calls_her_and_what_comes_next_is_for_her() {
    for call in ["Eileen", "Eileen?", "Hey, Eileen.", "Um, Aileen"] {
        let mut h = Harness::new();
        let effects = h.say(call);
        assert_eq!(brain_turn(&effects), None, "{call}: there is nothing to ask");
        assert!(cued(&effects), "{call}: she shows that she listens: {effects:?}");
        // A sound with no words in it uses nothing up.
        h.wait(1_000);
        h.say("");
        h.wait(5_000);
        let effects = h.say("what's the capital of France?");
        let (_, message) = brain_turn(&effects).expect(call);
        assert!(!message.contains(MARK), "{call}: she was called: {message}");
        let heard = events(&effects).into_iter().any(
            |e| matches!(e, BusEvent::Heard { text } if text.get() == "what's the capital of France?"),
        );
        assert!(heard, "{call}: {effects:?}");
    }
    for said in ["Okay, Eileen.", "Hi Eileen"] {
        let mut h = Harness::new();
        assert!(brain_turn(&h.say(said)).is_some(), "{said} says something to her");
    }
}

#[test]
fn a_call_by_name_runs_out_and_ends_with_a_mute() {
    let mut h = Harness::new();
    h.say("Eileen");
    h.wait(8_000);
    assert_eq!(brain_turn(&h.say("want coffee?")), None, "eight seconds later");

    let mut h = Harness::new();
    h.say("Eileen");
    h.step(Input::User(UserInput::SetMute(true)));
    h.step(Input::User(UserInput::SetMute(false)));
    assert_eq!(brain_turn(&h.say("want coffee?")), None, "muted in between");

    let mut h = Harness::new();
    h.say("Eileen");
    assert!(!spoken(&h.say("what time is it")).is_empty(), "a command answered at once");
    h.wait(500);
    assert_eq!(brain_turn(&h.say("want coffee?")), None, "she was called for one thing");
}

/// She had a question already, and its answer comes while she waits for what she was called for.
#[test]
fn talk_over_the_answer_that_came_after_a_call_is_not_for_her() {
    let mut h = Harness::new();
    let first = ask_brain(&mut h, REQUEST);
    h.wait(3_000);
    h.say("Eileen?");
    assert_eq!(h.core.hud.topic(), Some(first), "the question stays the topic");
    h.wait(1_000);
    assert!(!spoken(&h.step(delta(first, "Try the ramen place. "))).is_empty(), "she answers");
    h.wait(500);
    assert_eq!(brain_turn(&h.say("want coffee?")), None, "room talk");
}

#[test]
fn an_announcement_waits_for_what_she_was_called_for() {
    let mut h = Harness::new();
    h.say("Eileen");
    h.core.queue_test_announcement(JobId::from_parts(1, 1), "The report is done.");
    let (mut said, mut effects) = (Vec::new(), h.say(""));
    while said.is_empty() {
        let (timer, at) = timer_set(&effects).expect("a timer brings it");
        assert!(at.0 / 1_000_000 <= h.now_ms + 9_000, "and not much later");
        h.now_ms = at.0 / 1_000_000;
        effects = h.step(Input::Timer(timer));
        said = spoken(&effects);
    }
    assert_eq!(said[0].1, ["The report is done."]);
    assert!(h.now_ms >= 1_400 + 8_000, "said at {} ms", h.now_ms);
}

/// Heard while another app has the microphone, the next words need the name again.
#[test]
fn what_follows_the_name_in_a_call_needs_it_too() {
    let mut h = Harness::new();
    h.say("Eileen");
    h.step(Input::Activity(ActivityEvent::MicInUseElsewhere(true)));
    let effects = h.say("so about the budget");
    assert_eq!(brain_turn(&effects), None, "{effects:?}");
    assert_eq!(h.greyed(), None, "a call's words are not shown");
}

#[test]
fn the_name_alone_stops_her_talking_and_leaves_an_answer_that_has_not_begun() {
    let mut h = Harness::new();
    ask_brain(&mut h, REQUEST);
    h.wait(3_000);
    let effects = h.say("Eileen?");
    assert!(!interrupted(&effects) && cued(&effects), "still working on it: {effects:?}");

    let mut h = Harness::new();
    let first = ask_brain(&mut h, REQUEST);
    let speak = spoken(&h.step(delta(first, "Try the ramen place. ")))[0].0;
    h.wait(3_000);
    let turn = next_turn(&mut h);
    h.step(started(turn));
    let effects = h.step(Input::Voice(end_of_turn(turn, "Eileen!")));
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{effects:?}");
    assert!(interrupted(&effects), "the rest of the answer does not come: {effects:?}");
}
