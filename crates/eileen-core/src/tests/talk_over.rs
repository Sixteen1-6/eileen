//! What the user says once Eileen has begun to answer, through `Core::step` (BUILD.md section 2.8,
//! rule 1): a request that a pause cut goes on over her answer, and she finishes an answer that
//! was cut by talk that was not for her.

use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::ids::{Personal, SpeakId, TurnId};
use eileen_contracts::speech::VoiceEvent;

use super::jobs::dispatch;
use super::{Harness, ask_brain, brain_turn, delta, done, end_of_turn, spoken, timer_set, typed};

const MARK: &str = "[addressee: unsure]";
const REQUEST: &str = "Eileen, can you tell me";
const ANSWER: &str = "Tell you what exactly? I know the time and the weather. ";

/// She answers `REQUEST`, whose rest the user has yet to say, and is 500 ms into it: the turn, the
/// utterance.
fn answering(h: &mut Harness) -> (TurnId, SpeakId) {
    let turn = ask_brain(h, REQUEST);
    let effects = h.step(delta(turn, ANSWER));
    let speak = spoken(&effects).first().expect("she answers").0;
    h.step(done(turn));
    for clause in 0..2 {
        h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause, chars: 22, samples: 1_000 }));
    }
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 500 }));
    h.wait(500);
    (turn, speak)
}

/// The user starts to speak, and she stops for it when the pause is decided from `partial`.
fn talks_over(h: &mut Harness, speak: SpeakId, partial: &str) -> (TurnId, Vec<Effect>) {
    h.turns += 1;
    let turn = TurnId::from_parts(h.turns, u128::from(h.turns) + 77);
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    let mut last = Vec::new();
    for window in 1..=3 {
        h.wait(32);
        last = h.step(Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
    }
    let (timer, at) = timer_set(&last).expect("the decision timer");
    let text = Personal::new(partial.to_owned());
    h.step(Input::Voice(VoiceEvent::Partial { turn, text, stable: false }));
    h.now_ms = at.0 / 1_000_000;
    (turn, h.step(Input::Timer(timer)))
}

fn stopped(speak: SpeakId) -> Input {
    Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 1_000 })
}

/// All that she says in `effects`, with one space between the clauses.
fn said(effects: &[Effect]) -> String {
    spoken(effects).into_iter().flat_map(|(_, clauses)| clauses).collect::<Vec<_>>().join(" ")
}

#[test]
fn a_request_goes_on_over_the_answer_to_its_first_part() {
    let mut h = Harness::new();
    let (_, speak) = answering(&mut h);
    let mut effects = h.say("what the weather is like tomorrow");
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{effects:?}");
    effects.extend(h.step(stopped(speak)));
    let (_, message) = brain_turn(&effects).expect("the brain gets the rest");
    assert!(message.contains("what the weather is like tomorrow"), "{message}");
    assert!(message.contains(MARK), "talk in the room can come right after a request: {message}");
    assert!(message.contains("they heard: \"Tell you what exactly?\""), "{message}");
    assert_eq!(h.greyed(), None, "not shown as words for somebody else");
}

/// Decided while the user still talks, as it mostly is.
#[test]
fn she_stops_for_the_rest_of_a_request_before_it_is_over() {
    let mut h = Harness::new();
    let (_, speak) = answering(&mut h);
    let (turn, decided) = talks_over(&mut h, speak, "what the weather is");
    assert!(decided.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{decided:?}");
    h.step(stopped(speak));
    let text = "what the weather is like tomorrow";
    let effects = h.step(Input::Voice(end_of_turn(turn, text)));
    assert!(brain_turn(&effects).is_some_and(|(_, m)| m.contains(text)), "{effects:?}");
}

#[test]
fn nothing_goes_on_with_a_request_two_seconds_after_it() {
    let mut h = Harness::new();
    let (_, speak) = answering(&mut h);
    h.wait(1_500);
    let effects = h.say("want coffee?");
    assert_eq!(brain_turn(&effects), None, "room talk");
    assert!(!effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "she talks on");
}

/// Without echo cancellation, or before it knows the room, the microphone hears her too.
#[test]
fn her_own_answer_does_not_go_on_with_the_request() {
    for heard in ["Tell you what exactly?", "tell you watt exactly", "Tell you"] {
        let mut h = Harness::new();
        let (_, speak) = answering(&mut h);
        let effects = h.say(heard);
        assert_eq!(brain_turn(&effects), None, "{heard}");
        assert!(
            !effects.contains(&Effect::Audio(AudioCmd::Stop { speak })),
            "{heard}: she talks on"
        );
        let (_, decided) = talks_over(&mut h, speak, heard);
        assert!(
            decided.contains(&Effect::Audio(AudioCmd::Resume { speak })),
            "{heard}: {decided:?}"
        );
    }
    // The recognizer is done with them after she is.
    let mut h = Harness::new();
    let (_, speak) = answering(&mut h);
    h.turns += 1;
    let turn = TurnId::from_parts(h.turns, u128::from(h.turns) + 77);
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    h.step(Input::Playback(PlaybackEvent::Drained { speak }));
    h.wait(400);
    let text = "I know the time and the weather.";
    assert_eq!(brain_turn(&h.step(Input::Voice(end_of_turn(turn, text)))), None, "hers");

    // A noise opened the turn before she spoke.
    let mut h = Harness::new();
    let first = ask_brain(&mut h, REQUEST);
    h.wait(300);
    h.turns += 1;
    let turn = TurnId::from_parts(h.turns, u128::from(h.turns) + 77);
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    let speak = spoken(&h.step(delta(first, ANSWER))).first().expect("she answers").0;
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 22, samples: 1_000 }));
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 900 }));
    let effects = h.step(Input::Voice(end_of_turn(turn, "Tell you what exactly?")));
    assert_eq!(brain_turn(&effects), None, "hers too");
}

/// What she has yet to say cannot come back through the microphone.
#[test]
fn words_that_she_has_not_said_yet_are_the_users() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, REQUEST);
    let effects = h.step(delta(turn, "Do you want the weather or the news? "));
    let speak = spoken(&effects).first().expect("she answers").0;
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 36, samples: 1_000 }));
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 100 }));
    let mut effects = h.say("the weather tomorrow");
    effects.extend(h.step(stopped(speak)));
    assert!(brain_turn(&effects).is_some_and(|(_, m)| m.contains("tomorrow")), "{effects:?}");
}

/// The brain says that the words were for somebody else, so the user still gets the answer.
#[test]
fn she_finishes_an_answer_that_was_cut_by_talk_that_was_not_for_her() {
    for decided_early in [false, true] {
        let mut h = Harness::new();
        let (_, speak) = answering(&mut h);
        let words = "want some coffee";
        let mut effects = if decided_early {
            let (turn, _) = talks_over(&mut h, speak, words);
            h.step(stopped(speak));
            h.step(Input::Voice(end_of_turn(turn, words)))
        } else {
            h.say(words)
        };
        if !decided_early {
            effects.extend(h.step(stopped(speak)));
        }
        let (turn, _) = brain_turn(&effects).expect("the brain decides");
        let rest = h.step(delta(turn, "---ignore---"));
        assert_eq!(said(&rest), "I know the time and the weather.", "early: {decided_early}");
        assert_eq!(h.greyed().map(|(_, words)| words), Some(words), "shown as room talk");
        assert_eq!(said(&h.step(done(turn))), "", "once");
    }
}

/// She stopped for the first words, and all of them together were for nobody.
#[test]
fn she_finishes_an_answer_that_she_stopped_for_nothing() {
    // The device may report where she stopped before the words end, or after.
    for reported in [true, false] {
        let mut h = Harness::new();
        let (_, speak) = answering(&mut h);
        let (turn, _) = talks_over(&mut h, speak, "want");
        let mut steps = [stopped(speak), Input::Voice(end_of_turn(turn, ""))];
        if !reported {
            steps.reverse();
        }
        let effects: Vec<Effect> = steps.into_iter().flat_map(|step| h.step(step)).collect();
        assert_eq!(said(&effects), "I know the time and the weather.", "{reported}");
    }
}

/// The user talks over her, and what they said is still open or waits for the brain.
fn cut_by_talk(ended: bool) -> (Harness, TurnId) {
    let mut h = Harness::new();
    let (_, speak) = answering(&mut h);
    let (turn, _) = talks_over(&mut h, speak, "want some");
    h.step(stopped(speak));
    if ended {
        let asked = h.step(Input::Voice(end_of_turn(turn, "want some coffee")));
        assert!(brain_turn(&asked).is_some(), "the brain decides: {asked:?}");
    }
    (h, turn)
}

/// What comes of the talk when it was not for her.
fn for_nobody(h: &mut Harness, turn: TurnId, ended: bool) -> Vec<Effect> {
    if ended {
        h.step(delta(turn, "---ignore---"))
    } else {
        h.step(Input::Voice(end_of_turn(turn, "")))
    }
}

#[test]
fn an_answer_that_was_cut_does_not_come_back_after_anything_newer() {
    let muted = |muted| Input::User(UserInput::SetMute(muted));
    let called = |on| Input::Activity(ActivityEvent::MicInUseElsewhere(on));
    let newer: [(&str, Vec<Input>); 6] = [
        ("told to stop", vec![typed("stop")]),
        ("told the time", vec![typed("what time is it")]),
        ("told the time, and to stop", vec![typed("what time is it"), typed("stop")]),
        ("asked something else", vec![typed("tell me about lakes")]),
        ("muted for a moment", vec![muted(true), muted(false)]),
        ("a call came and went", vec![called(true), called(false)]),
    ];
    for (what, inputs) in newer {
        for ended in [false, true] {
            let (mut h, turn) = cut_by_talk(ended);
            for input in inputs.clone() {
                h.step(input);
            }
            let effects = for_nobody(&mut h, turn, ended);
            assert_eq!(said(&effects), "", "{what}, ended: {ended}");
            assert_ne!(h.hud_line(), Some("I know the time and the weather."), "{what}");
        }
    }
}

/// Their words end as nothing, but the first of them were clear.
#[test]
fn an_answer_that_a_command_or_her_name_stopped_is_over() {
    for partial in ["stop", "Eileen"] {
        let mut h = Harness::new();
        let (_, speak) = answering(&mut h);
        let (turn, decided) = talks_over(&mut h, speak, partial);
        assert!(decided.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{partial}");
        h.step(stopped(speak));
        assert_eq!(said(&for_nobody(&mut h, turn, false)), "", "{partial}");
    }
}

#[test]
fn a_call_by_name_is_not_lost_to_the_rest_of_an_answer() {
    let (mut h, turn) = cut_by_talk(true);
    h.wait(300);
    h.say("Eileen");
    assert_eq!(said(&for_nobody(&mut h, turn, true)), "", "she listens");
    h.wait(300);
    let effects = h.say("what's the capital of France?");
    let (_, message) = brain_turn(&effects).expect("she was called for it");
    assert!(!message.contains(MARK), "{message}");
}

/// Others in the room answer each other. She lets them finish, and none of it is for her.
#[test]
fn she_lets_people_finish_before_she_says_the_rest() {
    let (mut h, turn) = cut_by_talk(true);
    h.wait(300);
    h.turns += 1;
    let next = TurnId::from_parts(h.turns, u128::from(h.turns) + 77);
    let start = VoiceEvent::SpeechStarted { turn: next, source: 0, replayed: false, frame: 0 };
    h.step(Input::Voice(start));
    assert_eq!(said(&for_nobody(&mut h, turn, true)), "", "somebody still talks");
    h.step(done(turn));
    h.wait(900);
    let effects = h.step(Input::Voice(end_of_turn(next, "mm-hm")));
    assert_eq!(said(&effects), "I know the time and the weather.", "{effects:?}");
    h.wait(500);
    assert_eq!(brain_turn(&h.say("with milk please")), None, "they talk to each other");
}

#[test]
fn she_says_the_rest_when_the_brain_has_nothing_to_say_to_the_talk() {
    let (mut h, turn) = cut_by_talk(true);
    assert_eq!(said(&h.step(done(turn))), "I know the time and the weather.");

    let (mut h, turn) = cut_by_talk(true);
    let effects = h.step(delta(turn, "Coffee is out. Do you want tea? "));
    assert_eq!(said(&effects), "Coffee is out. Do you want tea?", "it was for her");
    assert_eq!(said(&h.step(done(turn))), "", "and the old answer is over");
}

/// An answer that is only on the screen is one too.
#[test]
fn the_rest_of_an_answer_does_not_follow_one_that_is_shown() {
    for words in ["want some coffee", "Eileen, show me the menu"] {
        let mut h = Harness::new();
        let (_, speak) = answering(&mut h);
        let mut effects = h.say(words);
        effects.extend(h.step(stopped(speak)));
        let (turn, _) = brain_turn(&effects).expect(words);
        let mut effects = h.step(delta(turn, "---hud---\n- coffee\n- tea\n"));
        effects.extend(h.step(done(turn)));
        assert_eq!(said(&effects), "", "{words}");
    }
}

/// The question that cut her was for her, and talk that nobody meant for her came after it.
#[test]
fn the_rest_of_an_answer_that_a_question_cut_does_not_come_back_later() {
    let mut h = Harness::new();
    let (_, speak) = answering(&mut h);
    let mut effects = h.say("Eileen, look for flights");
    effects.extend(h.step(stopped(speak)));
    let (turn, _) = brain_turn(&effects).expect("a question");
    // The brain acts on it, so what goes on with it is a turn of its own.
    h.step(dispatch(turn));
    h.wait(300);
    let effects = h.say("want some coffee");
    let (turn, message) = brain_turn(&effects).expect("the brain decides");
    assert!(message.contains(MARK), "{message}");
    assert_eq!(said(&h.step(delta(turn, "---ignore---"))), "", "the question cut her");
}
