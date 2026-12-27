//! When a not sure is not enough (BUILD.md section 2.8, "When only a yes goes on"): the brain costs
//! the user something, so it is not asked on a guess when other signs say that nobody means her.

use eileen_contracts::core_io::{AudioCmd, Effect, Input};
use eileen_contracts::hud::JudgeGap;
use eileen_contracts::ids::TurnId;
use eileen_contracts::speech::{JudgeState, Judgement, VoiceCalibration, VoiceEvent};

use super::super::credits::{answered, paid};
use super::{IGNORE, asks, brain_turn, greyed, judge, judging, passed, verdict};
use crate::CoreConfig;
use crate::tests::{Harness, ask_brain, delta, done, end_of_turn};

const ROOM: &str = "did you feed the cat";

/// What comes of [`ROOM`] when the judge says `said`.
fn judged(h: &mut Harness, said: Judgement) -> (TurnId, Vec<Effect>) {
    let turn = asks(h, ROOM).turn;
    (turn, h.step(verdict(turn, said)))
}

/// A not sure greys the words, and a yes does not.
fn takes_only_a_yes(h: &mut Harness) -> bool {
    let (_, effects) = judged(h, Judgement::Unsure);
    if !greyed(h, &effects, ROOM) {
        return false;
    }
    let (_, effects) = judged(h, Judgement::Yes);
    assert!(passed(&effects).is_some(), "a yes goes on: {effects:?}");
    true
}

/// The brain ignores what the judge let through.
fn ignores(h: &mut Harness, turn: TurnId) {
    h.step(delta(turn, IGNORE));
    h.step(done(turn));
}

/// Somebody who speaks across the room is quieter than the user at the computer.
#[test]
fn a_voice_much_quieter_than_the_users_needs_a_yes() {
    for (level_ref_db, only) in [(-23, true), (-24, false)] {
        let voice = VoiceCalibration { level_ref_db, noise_floor_db: -60, name_aliases: vec![] };
        let config = CoreConfig { calibration: Some(voice), ..CoreConfig::default() };
        let mut h = Harness::with(config, Vec::new());
        h.step(judge(JudgeState::Ready));
        assert_eq!(takes_only_a_yes(&mut h), only, "said at -30 dB, usually {level_ref_db}");
    }
}

/// One quiet part is enough: the words may be two people's.
#[test]
fn a_quiet_part_counts_for_the_words_it_joins() {
    let voice = VoiceCalibration { level_ref_db: -30, noise_floor_db: -60, name_aliases: vec![] };
    let config = CoreConfig { calibration: Some(voice), ..CoreConfig::default() };
    let mut h = Harness::with(config, Vec::new());
    h.step(judge(JudgeState::Ready));
    h.turns += 1;
    let quiet = TurnId::from_parts(h.turns, 9);
    let start = VoiceEvent::SpeechStarted { turn: quiet, source: 0, replayed: false, frame: 0 };
    h.step(Input::Voice(start));
    let mut end = end_of_turn(quiet, "the cat");
    if let VoiceEvent::EndOfTurn { level_db, .. } = &mut end {
        *level_db = -50;
    }
    h.step(Input::Voice(end));
    let both = asks(&mut h, "is hungry");
    let effects = h.step(verdict(both.turn, Judgement::Unsure));
    assert!(greyed(&h, &effects, "the cat is hungry"), "{effects:?}");
}

/// The answer that she owes would be thrown away for words that may be the room's.
#[test]
fn a_question_that_has_no_answer_yet_is_not_given_up_for_a_guess() {
    let mut h = judging();
    let question = "Eileen, how far is the sea?";
    ask_brain(&mut h, question);
    h.wait(3_000);
    let (_, effects) = judged(&mut h, Judgement::Unsure);
    assert!(greyed(&h, &effects, ROOM), "{effects:?}");
    let (turn, effects) = judged(&mut h, Judgement::Yes);
    let (_, message) = brain_turn(&effects).expect("a yes joins it");
    assert!(message.contains(&format!("[heard] {question} {ROOM}")), "{message}");

    // Once she answers, there is nothing to lose.
    h.step(delta(turn, "Two miles. It is a nice walk. "));
    h.step(done(turn));
    let (turn, effects) = judged(&mut h, Judgement::Unsure);
    let stops = |e: &Effect| matches!(e, Effect::Audio(AudioCmd::Stop { .. }));
    assert!(effects.iter().any(stops), "she stops for it: {effects:?}");
    assert!(h.greyed().is_none_or(|(greyed, _)| greyed != turn));
}

#[test]
fn five_ignored_in_a_row_and_only_a_yes_goes_on_for_ten_minutes() {
    let mut h = judging();
    for _ in 0..5 {
        let (turn, effects) = judged(&mut h, Judgement::Unsure);
        assert!(passed(&effects).is_some(), "{effects:?}");
        ignores(&mut h, turn);
        // A no between them changes nothing about the count.
        judged(&mut h, Judgement::No);
    }
    h.wait(599_000);
    let (_, effects) = judged(&mut h, Judgement::Unsure);
    assert!(greyed(&h, &effects, ROOM), "{effects:?}");
    h.wait(1_000);
    let (turn, effects) = judged(&mut h, Judgement::Unsure);
    assert!(passed(&effects).is_some(), "ten minutes are over: {effects:?}");
    ignores(&mut h, turn);
    let (_, effects) = judged(&mut h, Judgement::Unsure);
    assert!(greyed(&h, &effects, ROOM), "the sixth in a row: {effects:?}");

    // One that was for her ends it.
    let (turn, _) = judged(&mut h, Judgement::Yes);
    let mut effects = h.step(delta(turn, "I have no hands. Ask somebody who has. "));
    effects.extend(h.step(done(turn)));
    h.hear(&effects);
    let (_, effects) = judged(&mut h, Judgement::Unsure);
    assert!(passed(&effects).is_some(), "{effects:?}");
}

/// No answer may cost extra before the user's yes, so nobody asks the brain about talk.
#[test]
fn nothing_goes_on_while_a_question_waits_for_the_yes_to_paid_credits() {
    let mut h = judging();
    assert_eq!(h.name_needed(), None);
    answered(&mut h, super::super::credits::RESET);
    h.wait(3_000);
    let effects = h.say(ROOM);
    assert!(greyed(&h, &effects, ROOM), "{effects:?}");
    assert_eq!(h.name_needed(), Some(JudgeGap::Credits), "and the screen says why");
}

/// The word that answers cost extra comes while words wait.
#[test]
fn a_yes_does_not_go_on_either_once_answers_cost_extra() {
    let mut h = judging();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(delta(turn, "Two miles."));
    h.wait(3_000);
    let ask = asks(&mut h, ROOM);
    h.step(paid(super::super::credits::RESET));
    h.step(done(turn));
    let effects = h.step(verdict(ask.turn, Judgement::Yes));
    assert!(greyed(&h, &effects, ROOM), "{effects:?}");
}
