//! A video or music that plays beside the user, through `Core::step` (BUILD.md section 2.8, rules 3
//! and 4): what passes the gate without the name then.

use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Effect, Input};
use eileen_contracts::hud::MicState;
use eileen_contracts::ids::{Personal, SpeakId, TurnId};
use eileen_contracts::speech::VoiceEvent;

use super::ignored::talking;
use super::{Harness, ask_brain, brain_turn, delta, end_of_turn, events, spoken, timer_set, typed};

const fn plays(playing: bool) -> Input {
    Input::Activity(ActivityEvent::OtherAudio { playing })
}

/// Whether the words went to nobody but the HUD, greyed.
fn greyed(h: &Harness, effects: &[Effect], words: &str) -> bool {
    events(effects).is_empty() && h.greyed().is_some_and(|(_, shown)| shown == words)
}

/// Whether the words were taken as said to her.
fn taken(h: &Harness, effects: &[Effect]) -> bool {
    !events(effects).is_empty() && h.greyed().is_none()
}

/// The same words inside the same window: a follow-up while it is quiet, and the video's while one
/// plays.
#[test]
fn a_follow_up_needs_the_name_while_other_audio_plays() {
    let mut h = talking();
    h.step(plays(true));
    let effects = h.say("and streams");
    assert!(greyed(&h, &effects, "and streams"), "{effects:?}");
    let effects = h.say("Eileen, and streams");
    assert!(brain_turn(&effects).is_some(), "by name: {effects:?}");

    let mut h = talking();
    h.step(plays(true));
    assert!(brain_turn(&h.step(typed("and streams"))).is_some(), "typed words are no video's");

    let mut h = talking();
    h.step(plays(true));
    h.step(plays(false));
    assert!(brain_turn(&h.say("and streams")).is_some(), "the window was open all along");
}

#[test]
fn commands_that_a_video_can_do_no_harm_with_need_no_name() {
    for command in ["what time is it", "how's it going", "forget that", "go on"] {
        for mut h in [Harness::new(), talking()] {
            h.step(plays(true));
            let effects = h.say(command);
            assert!(greyed(&h, &effects, command), "{command}: {effects:?}");
        }
        let mut h = Harness::new();
        h.step(plays(true));
        let effects = h.say(&format!("Eileen, {command}"));
        assert!(taken(&h, &effects), "{command}, by name: {effects:?}");
    }
    for command in ["stop", "cancel", "cancel the render"] {
        for mut h in [Harness::new(), talking()] {
            h.step(plays(true));
            let effects = h.say(command);
            assert!(taken(&h, &effects), "{command}: {effects:?}");
        }
    }
    let mut h = Harness::new();
    h.step(plays(true));
    h.say("mute");
    assert!(matches!(h.mic(), Some(MicState::Muted)), "{:?}", h.mic());
}

/// The words of a video that has just ended come with the end of the turn, after the news.
#[test]
fn a_turn_counts_when_other_audio_played_for_a_part_of_it() {
    let mut turns = 900;
    let mut turn = |h: &mut Harness, before: &[bool], within: &[bool]| {
        turns += 1;
        let turn = TurnId::from_parts(turns, 9);
        for playing in before {
            h.step(plays(*playing));
        }
        let start = VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 };
        h.step(Input::Voice(start));
        for playing in within {
            h.step(plays(*playing));
        }
        brain_turn(&h.step(Input::Voice(end_of_turn(turn, "and streams")))).is_some()
    };
    assert!(!turn(&mut talking(), &[true], &[false]), "it ended with the turn still open");
    assert!(!turn(&mut talking(), &[], &[true, false]), "it came and went");
    assert!(!turn(&mut talking(), &[], &[true]), "it began");
    let mut h = talking();
    assert!(!turn(&mut h, &[true], &[false]));
    assert!(turn(&mut h, &[], &[]), "and the next turn is heard in quiet");
}

/// What the speech process missed comes from the ring, maybe after the video that is in it.
#[test]
fn words_from_the_ring_may_be_a_videos_until_a_turn_is_heard_in_quiet() {
    let late = |h: &mut Harness| {
        h.turns += 1;
        let turn = TurnId::from_parts(h.turns, 9);
        let start = VoiceEvent::SpeechStarted { turn, source: 0, replayed: true, frame: 0 };
        h.step(Input::Voice(start));
        brain_turn(&h.step(Input::Voice(end_of_turn(turn, "and streams")))).is_some()
    };
    let mut h = talking();
    h.step(plays(true));
    h.step(plays(false));
    assert!(!late(&mut h) && !late(&mut h), "it may be the video's");
    h.say("so anyway");
    assert!(late(&mut h), "whatever is replayed now came after the video");
}

/// She was called for them, so they are for her whatever plays.
#[test]
fn what_follows_the_name_or_a_named_request_is_still_for_her() {
    let mut h = Harness::new();
    h.step(plays(true));
    h.say("Eileen.");
    let effects = h.say("what's the capital of France?");
    assert!(brain_turn(&effects).is_some(), "after the name said alone: {effects:?}");

    let mut h = Harness::new();
    h.step(plays(true));
    ask_brain(&mut h, "Eileen, find the folder with");
    let effects = h.say("the beach photos");
    let (_, message) = brain_turn(&effects).expect("the rest of the request");
    assert!(message.contains("the beach photos"), "{message}");
}

/// She speaks, a pause for the words `said` begins, and their time runs out: what she does then.
fn over_her(said: &str, playing: bool) -> (SpeakId, Vec<Effect>) {
    let mut h = talking();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    h.wait(3_000);
    let speak = spoken(&h.step(delta(turn, "Rivers carry water to the sea. They "))).remove(0).0;
    h.step(plays(playing));
    let turn = TurnId::from_parts(950, 9);
    let start = VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 500 };
    h.step(Input::Voice(start));
    let mut last = Vec::new();
    for window in 1..=3 {
        h.wait(32);
        last = h.step(Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
    }
    let (timer, at) = timer_set(&last).expect("the decision timer");
    let text = Personal::new(said.to_owned());
    h.step(Input::Voice(VoiceEvent::Partial { turn, text, stable: false }));
    h.now_ms = at.0 / 1_000_000;
    (speak, h.step(Input::Timer(timer)))
}

#[test]
fn a_video_does_not_cut_her_answer() {
    for (said, playing, stops) in [
        ("and streams", false, true),
        ("and streams", true, false),
        ("what time is it", false, true),
        ("what time is it", true, false),
        ("stop", true, true),
        ("Eileen, and streams", true, true),
    ] {
        let (speak, effects) = over_her(said, playing);
        let does = if stops { AudioCmd::Stop { speak } } else { AudioCmd::Resume { speak } };
        assert!(effects.contains(&Effect::Audio(does)), "{said:?}, {playing}: {effects:?}");
    }
}
