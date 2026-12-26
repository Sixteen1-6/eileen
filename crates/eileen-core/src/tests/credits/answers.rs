//! What counts as an answer to her question about paid usage credits, whose it is and until when.

use eileen_contracts::bus::{ApprovalSource, HudOnlyReason, VoiceApproval};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::ids::{ApprovalId, Personal, TurnId};
use eileen_contracts::speech::VoiceEvent;

use super::super::calls::microphone;
use super::super::no_speaker::{clause_ready, lose};
use super::super::screen::hint;
use super::super::service::{muted, said};
use super::super::{Harness, brain_turn, cli, delta, done, end_of_turn, spoken, timer_set, typed};
use super::{
    AGAIN, ANSWERS, RESET, answered, asked, asking, at_the_pause, click, heard, open, paid,
    resolved, row, say_for,
};
use crate::credits::yes_or_no;

#[test]
fn a_click_and_the_key_count_and_what_a_program_sends_does_not() {
    for (source, by) in [(None, ApprovalSource::Hotkey), (Some(()), ApprovalSource::HudClick)] {
        let mut h = asked();
        let effects = h.say("Eileen, how deep is it?");
        h.hear(&effects);
        let id = open(&h);
        for wrong in [
            click(id, true, false),
            click(ApprovalId::from_parts(1, 1), true, true),
            Input::User(UserInput::Approve(ApprovalId::from_parts(1, 1))),
            typed("yes"),
            cli("Eileen, yes"),
        ] {
            let effects = h.step(wrong);
            assert_eq!((resolved(&effects), brain_turn(&effects)), (None, None), "{effects:?}");
            h.hear(&effects);
        }
        let answer = source.map_or(Input::User(UserInput::Approve(id)), |()| click(id, true, true));
        let effects = h.step(answer);
        assert_eq!(resolved(&effects), Some((true, &by)));
        let (_, message) = brain_turn(&effects).expect("sent");
        assert!(message.contains("[heard] Eileen, how deep is it?"), "{message}");
        assert_eq!(row(&h), None);
    }
}

/// The note once a click on her question was refused, after the reason.
pub(super) fn instead(h: &Harness) -> &str {
    let why = "I can't tell that this click was yours, so it answers nothing. ";
    hint(h).and_then(|note| note.strip_prefix(why)).unwrap_or_default()
}

/// On a Mac no click passes for the user's own yet, and the question's own words offer one.
#[test]
fn a_click_that_may_be_a_programs_says_what_answers_for_as_long_as_she_asks() {
    for yes in [true, false] {
        let mut h = asked();
        h.step(click(ApprovalId::from_parts(1, 1), yes, false));
        assert_eq!(hint(&h), None, "she asks something else");
        let id = open(&h);
        let effects = h.step(click(id, yes, false));
        assert_eq!((resolved(&effects), instead(&h)), (None, "Say yes or no."));
        h.step(click(id, yes, true));
        assert_eq!((row(&h), hint(&h)), (None, None), "the note ends with the question");
    }
}

/// A click on her question that may be a program's.
fn refused(h: &mut Harness, yes: bool) {
    let id = open(h);
    h.step(click(id, yes, false));
}

fn allowed(effects: &[Effect]) -> Option<bool> {
    resolved(effects).map(|(allowed, _)| allowed)
}

/// The user does what the note says while she listens.
fn answers(h: &mut Harness, word: &str) {
    assert_eq!(instead(h), "Say yes or no.");
    h.wait(1_000);
    assert_eq!(allowed(&h.say(word)), Some(word == "yes"));
}

/// The same once she no longer does.
fn answers_later(h: &mut Harness, word: &str) {
    assert_eq!(instead(h), "Say yes or no with my name.");
    let effects = h.say(&format!("Eileen, {word}"));
    assert_eq!((allowed(&effects), instead(h)), (None, "Say yes or no once I have asked."));
    assert_eq!(heard(h, &effects), AGAIN);
    answers(h, word);
}

const DEAF: &str =
    "I can't hear you either while my microphone is off. Stop me and start me again to turn it on.";

/// A yes costs money. Whoever does what the note says, whenever that is, gives the answer that they
/// clicked and never the other one.
#[test]
fn what_a_refused_click_has_the_user_say_is_the_answer_that_they_clicked() {
    for (word, yes) in [("yes", true), ("no", false)] {
        let mut h = Harness::new();
        answered(&mut h, RESET);
        refused(&mut h, yes);
        assert_eq!(instead(&h), "Say yes or no once I have asked.", "at the next pause");
        at_the_pause(&mut h);
        answers(&mut h, word);

        let mut h = Harness::new();
        let speak = asking(&mut h);
        refused(&mut h, yes);
        assert_eq!(instead(&h), "Say yes or no once I have asked.", "she is asking");
        h.step(Input::Playback(PlaybackEvent::Drained { speak }));
        answers(&mut h, word);

        let mut h = asked();
        h.wait(21_000);
        refused(&mut h, yes);
        answers_later(&mut h, word);

        let mut h = muted();
        let turn = brain_turn(&h.step(typed("How far is the sea?"))).expect("asked").0;
        h.step(paid(RESET));
        h.step(delta(turn, "Two miles."));
        h.step(done(turn));
        refused(&mut h, yes);
        assert_eq!(instead(&h), DEAF);
        h.step(Input::User(UserInput::SetMute(false)));
        assert_eq!(instead(&h), "Say yes or no once I have asked.");
        at_the_pause(&mut h);
        answers(&mut h, word);

        // Without a speaker no pause has her ask, and what she tries to say comes to the HUD.
        let mut h = Harness::new();
        answered(&mut h, RESET);
        lose(&mut h);
        refused(&mut h, yes);
        assert_eq!(instead(&h), "Say yes or no with my name.");
        assert_eq!(allowed(&h.say(&format!("Eileen, {word}"))), None);
        lose(&mut h);
        assert_eq!(h.hud_line(), Some(AGAIN));
        answers(&mut h, word);
    }
}

#[test]
fn a_refused_click_says_so_when_no_voice_counts_either() {
    for (word, yes) in [("yes", true), ("no", false)] {
        let mut h = asked();
        h.step(microphone(true));
        refused(&mut h, yes);
        let call = "No spoken answer counts either while another app uses the microphone.";
        assert_eq!(instead(&h), call);
        assert_eq!(allowed(&h.say(&format!("Eileen, {word}"))), None);
        for (muted, says) in [(true, DEAF), (false, call)] {
            h.step(Input::User(UserInput::SetMute(muted)));
            assert_eq!(instead(&h), says, "muted: {muted}");
        }
        h.step(microphone(false));
        assert_eq!(instead(&h), "Say yes or no.", "she still listens");
        h.wait(30_000);
        refused(&mut h, yes);
        answers_later(&mut h, word);

        // She asks again after the first answer beside a video, and then listens as before.
        let mut h = asked();
        h.step(plays(true));
        refused(&mut h, yes);
        let video = "No spoken answer counts either while something else plays, so pause it first.";
        assert_eq!(instead(&h), video);
        let effects = h.say(word);
        assert_eq!(allowed(&effects), None);
        h.hear(&effects);
        assert_eq!(instead(&h), video);
        h.step(plays(false));
        answers(&mut h, word);
    }
}

#[test]
fn a_no_by_hand_drops_what_waits() {
    for by_key in [false, true] {
        let mut h = asked();
        let effects = h.say("Eileen, how deep is it?");
        h.hear(&effects);
        let id = open(&h);
        let no = if by_key { Input::User(UserInput::Deny(id)) } else { click(id, false, true) };
        let effects = h.step(no);
        assert_eq!(resolved(&effects).map(|(allowed, _)| allowed), Some(false));
        assert_eq!((said(&effects), row(&h)), (Vec::new(), None), "the click is the answer");
        assert_eq!(h.core.brain.waiting_authority(), None);
    }
}

#[test]
fn a_typed_yes_gets_the_question_again_and_takes_no_questions_place() {
    let mut h = asked();
    let effects = h.say("Eileen, how deep is it?");
    h.hear(&effects);
    let effects = h.step(typed("yes"));
    assert_eq!(heard(&mut h, &effects), AGAIN);
    h.wait(1_000);
    let (_, message) = brain_turn(&h.say("yes")).expect("sent");
    assert!(message.contains("how deep is it?"), "{message}");
}

/// It says that they heard her, and neither yes nor no. Nor is it anything to ask the brain.
#[test]
fn an_okay_takes_no_questions_place() {
    for words in ["okay", "Okay, thanks.", "that's fine", "all right"] {
        let mut h = asked();
        let effects = h.say("Eileen, how deep is it?");
        h.hear(&effects);
        let effects = h.say(&format!("Eileen, {words}"));
        assert_eq!(heard(&mut h, &effects), AGAIN, "{words}");
        h.wait(1_000);
        let (_, message) = brain_turn(&h.say("yes")).expect("sent");
        assert!(message.contains("how deep is it?"), "{words}: {message}");
    }
}

/// A yes to something else that she said can sound the same.
#[test]
fn an_answer_aloud_counts_while_her_question_is_the_last_thing_she_said() {
    let mut h = asked();
    h.wait(1_000);
    let effects = h.say("Eileen, what time is it?");
    h.hear(&effects);
    assert_eq!(row(&h).unwrap().seconds_left_voice, None, "she does not listen for it any more");
    h.wait(1_000);
    let effects = h.say("Eileen, yes.");
    assert_eq!((resolved(&effects), heard(&mut h, &effects).as_str()), (None, AGAIN));
    h.wait(1_000);
    assert!(resolved(&h.say("yes")).is_some());
}

#[test]
fn a_program_does_not_have_her_ask_again_while_she_listens() {
    let mut h = asked();
    h.wait(1_000);
    let text = Personal::new("go on".to_owned());
    let effects = h.step(Input::User(UserInput::Cli { text }));
    assert_eq!(said(&effects), Vec::<String>::new());
    assert!(resolved(&h.say("yes")).is_some());
}

#[test]
fn an_answer_counts_by_when_it_began() {
    // Too early: the end of her question may still be in the room.
    let mut h = Harness::new();
    let speak = asking(&mut h);
    h.step(Input::Playback(PlaybackEvent::Drained { speak }));
    h.wait(200);
    let effects = say_for(&mut h, 900, "Yes.");
    assert_eq!(resolved(&effects), None);
    assert_eq!(heard(&mut h, &effects), AGAIN);
    h.wait(300);
    assert!(resolved(&say_for(&mut h, 900, "Yes.")).is_some(), "now it counts");

    // In time, though it ends after that.
    let mut h = asked();
    h.wait(18_000);
    assert!(resolved(&say_for(&mut h, 3_000, "Yes.")).is_some());

    // Too late: she no longer listens for it, unless her name makes it one for her.
    let mut h = asked();
    h.wait(20_000);
    let effects = say_for(&mut h, 500, "Yes.");
    assert_eq!((resolved(&effects), said(&effects)), (None, Vec::new()));
    assert_eq!(h.greyed().map(|(_, words)| words), Some("Yes."));
    let effects = h.say("Eileen, yes.");
    assert_eq!(resolved(&effects), None);
    assert_eq!(heard(&mut h, &effects), AGAIN);
    h.wait(1_000);
    assert!(resolved(&h.say("Eileen, yes.")).is_some());
}

/// A video can say yes too, and it would be the user's money. She says so once, and then only to
/// somebody who calls her by name.
#[test]
fn a_yes_does_not_count_while_other_audio_plays() {
    let again = format!("{AGAIN} I can't take an answer aloud while something else plays.");
    let mut h = asked();
    h.step(plays(true));
    let only = VoiceApproval::HudOnly { reason: HudOnlyReason::OtherAudio };
    assert_eq!(row(&h).unwrap().voice, only);
    let effects = h.say("Yes.");
    assert_eq!((resolved(&effects), heard(&mut h, &effects)), (None, again.clone()));
    h.wait(1_000);
    for word in ["Yes.", "No.", "go on"] {
        let effects = h.say(word);
        assert_eq!((resolved(&effects), said(&effects)), (None, Vec::new()), "{word}");
        assert_eq!(h.greyed().map(|(_, words)| words), Some(word));
    }
    let effects = h.say("Eileen, yes.");
    assert_eq!((resolved(&effects), heard(&mut h, &effects)), (None, again), "by name");
    let effects = h.step(click(open(&h), true, true));
    assert_eq!(resolved(&effects), Some((true, &ApprovalSource::HudClick)), "a click counts");
}

/// The user pauses the music and says yes at once, and the news that it is over takes a moment.
#[test]
fn a_yes_just_after_other_audio_has_her_ask_again() {
    // The news comes after the yes, or in the middle of it.
    for within in [false, true] {
        let mut h = asking_beside();
        let effects = if within {
            let turn = TurnId::from_parts(60, 60);
            let begins = VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 };
            h.step(Input::Voice(begins));
            assert_eq!(said(&h.step(plays(false))), Vec::<String>::new());
            h.step(Input::Voice(end_of_turn(turn, "Yes.")))
        } else {
            assert_eq!(said(&h.say("Yes.")), Vec::<String>::new());
            h.wait(1_000);
            h.step(plays(false))
        };
        assert_eq!((resolved(&effects), heard(&mut h, &effects).as_str()), (None, AGAIN));
        h.wait(1_000);
        assert!(resolved(&h.say("Yes.")).is_some(), "{within}: she listens again");
    }

    // What was said long before is no answer that the user still waits for.
    let mut h = asking_beside();
    h.say("Yes.");
    h.wait(3_000);
    assert_eq!(said(&h.step(plays(false))), Vec::<String>::new());
}

/// Her question would come in the place of what the user has asked for since, which can be all that
/// they have of it.
#[test]
fn a_yes_that_something_newer_followed_does_not_bring_her_question_back() {
    let mute = || Input::User(UserInput::SetMute(true));
    for (before, after) in [(None, None), (None, Some(mute())), (Some(mute()), None)] {
        let mut h = asking_beside();
        h.say("Yes.");
        for input in before.into_iter().chain([typed("what time is it")]) {
            h.step(input);
        }
        // No speaker takes it, or she is muted.
        lose(&mut h);
        if let Some(input) = after {
            h.step(input);
        }
        let line = h.hud_line().map(str::to_owned);
        assert!(line.as_deref().is_some_and(|line| line.starts_with("It's ")), "{line:?}");
        assert_eq!(said(&h.step(plays(false))), Vec::<String>::new());
        assert_eq!(h.hud_line().map(str::to_owned), line);
    }
}

pub(super) const fn plays(playing: bool) -> Input {
    Input::Activity(ActivityEvent::OtherAudio { playing })
}

/// A core that has asked while a video plays, and has said that only a click counts.
fn asking_beside() -> Harness {
    let mut h = asked();
    h.step(plays(true));
    let effects = h.say("Eileen, how deep is it?");
    assert!(heard(&mut h, &effects).ends_with("while something else plays."));
    h.wait(3_000);
    h
}

/// Speech from the ring, after the speech process was away, may have begun at any time.
#[test]
fn speech_heard_late_is_no_answer() {
    let mut h = asked();
    let turn = TurnId::from_parts(50, 50);
    let begins = VoiceEvent::SpeechStarted { turn, source: 0, replayed: true, frame: 0 };
    h.step(Input::Voice(begins));
    let effects = h.step(Input::Voice(end_of_turn(turn, "Yes.")));
    assert_eq!(resolved(&effects), None, "{effects:?}");
    let effects = h.step(Input::Voice(end_of_turn(TurnId::from_parts(51, 51), "Yes.")));
    assert_eq!(resolved(&effects), None, "nor one whose start was lost: {effects:?}");
}

#[test]
fn a_yes_in_the_middle_of_her_question_lets_her_finish_it() {
    // Heard as an interruption, for which she pauses, or not.
    for interrupts in [false, true] {
        let mut h = Harness::new();
        let speak = asking(&mut h);
        h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 50 }));
        if interrupts {
            for window in [1, 2] {
                h.step(Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
            }
        }
        assert_eq!(h.core.turns().barge_in(), interrupts);
        let effects = say_for(&mut h, 200, "Yes.");
        assert_eq!((resolved(&effects), said(&effects)), (None, Vec::new()));
        assert_eq!(h.core.turns().speaking(), Some(speak), "she goes on");
        assert!(!h.core.turns().barge_in());
        h.step(Input::Playback(PlaybackEvent::Drained { speak }));
        h.wait(1_000);
        assert!(resolved(&h.say("Yes.")).is_some());
    }
}

/// Her own "Shall I go on" makes "go on" an answer, and one that does not count brings the question
/// back rather than nothing at all, or her words without her ears.
#[test]
fn go_on_has_her_ask_again_and_listen() {
    let mut h = Harness::new();
    let speak = asking(&mut h);
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 50 }));
    h.say("Eileen, stop");
    h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 50 }));
    let effects = h.say("Eileen, go on");
    assert_eq!((resolved(&effects), heard(&mut h, &effects).as_str()), (None, ANSWERS));
    h.wait(1_000);
    assert!(resolved(&h.say("yes")).is_some(), "she listens again");

    let mut h = asked();
    h.wait(21_000);
    let effects = h.say("Eileen, go on");
    assert_eq!((resolved(&effects), heard(&mut h, &effects).as_str()), (None, AGAIN), "too late");
    h.wait(1_000);
    assert!(resolved(&h.say("go on")).is_some());
}

/// The user says "go on" before the HUD has what no speaker took. So that is what they go on with,
/// and her question comes with the next one.
#[test]
fn go_on_leaves_what_has_just_come_on_the_hud() {
    let mut h = asked();
    h.wait(1_000);
    let (speak, time) = spoken(&h.step(typed("what time is it"))).remove(0);
    h.step(clause_ready(speak));
    let effects = h.step(Input::Playback(PlaybackEvent::Stalled));
    let (timer, at) = timer_set(&effects).expect("the wait for where she stopped has an end");
    h.step(Input::User(UserInput::SetMute(true)));
    h.step(typed("go on"));
    assert_eq!(h.hud_line(), None, "where she stopped is not known yet");
    h.now_ms = at.0 / 1_000_000;
    h.step(Input::Timer(timer));
    assert_eq!(h.hud_line(), Some(time.join(" ").as_str()));
    h.step(typed("go on"));
    assert_eq!(h.hud_line(), Some(AGAIN), "the user could read it by then");
}

#[test]
fn an_answer_is_nothing_but_a_yes_or_a_no() {
    for (said, answer) in [
        ("Yes.", Some(true)),
        ("yes, go ahead please", Some(true)),
        ("Go on, thank you.", Some(true)),
        ("please do", Some(true)),
        ("of course", Some(true)),
        ("yeah for now", Some(true)),
        ("continue with the usage credits", Some(true)),
        ("No.", Some(false)),
        ("no, don't go on", Some(false)),
        ("don\u{2019}t do it", Some(false)),
        ("not now, thanks", Some(false)),
        ("yes, no", None),
        ("yes and what about tomorrow", None),
        ("no idea", None),
        ("okay, go on", Some(true)),
        ("all right, not now", Some(false)),
        ("okay", None),
        ("thanks", None),
        ("", None),
    ] {
        assert_eq!(yes_or_no(said), answer, "{said}");
    }
}
