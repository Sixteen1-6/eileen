//! Paid usage credits go on in the place of a used-up limit of the plan, through `Core::step`
//! (BUILD.md section 2.3, "When answers begin to cost extra"): she asks once for each limit, no
//! question goes to the brain before the yes, and only the user can say it.

use eileen_contracts::bus::{ApprovalSource, BusEvent, HudOnlyReason, TurnRoute, VoiceApproval};
use eileen_contracts::core_io::{
    ApprovalRow, AudioCmd, Effect, Input, PlaybackEvent, Record, UserInput,
};
use eileen_contracts::harness::{BrainEvent, WorkerEvent};
use eileen_contracts::hud::{HudApproval, HudInput};
use eileen_contracts::ids::{ApprovalId, Personal, SpeakId, TurnId, WallTime};
use eileen_contracts::jobs::{PaidCredits, PlanUsage};
use eileen_contracts::speech::VoiceEvent;

use super::calls::microphone;
use super::jobs::{finished, worker_ready};
use super::no_speaker::lose;
use super::screen::{at_a_pause, deep_answer};
use super::service::{muted, said};
use super::steering::start;
use super::{
    AFTERNOON_US, Harness, ask_brain, brain_turn, cli, delta, done, end_of_turn, events, spoken,
    typed,
};
use crate::credits::yes_or_no;

pub(super) const MINUTE_US: i64 = 60_000_000;
/// 3:45 pm.
pub(super) const RESET: Option<WallTime> = Some(WallTime(AFTERNOON_US + 40 * MINUTE_US));
/// 8:45 pm.
const NEXT_RESET: Option<WallTime> = Some(WallTime(AFTERNOON_US + 340 * MINUTE_US));

const THAT_ANSWER: &str = "Your Claude plan's limit is used up until 3:45 pm, and that answer cost \
                           usage credits. Shall I go on with them?";
const ANSWERS: &str = "Your Claude plan's limit is used up until 3:45 pm, and answers cost usage \
                       credits until then. Shall I go on with them?";
const AGAIN: &str =
    "Shall I go on with usage credits? Say yes or no once I have asked, or click it.";

pub(super) const fn on_credits(model_only: bool, resets_at: Option<WallTime>) -> PlanUsage {
    let on_credits = Some(PaidCredits { model_only, resets_at });
    PlanUsage { five_hour_pct: Some(100), seven_day_pct: None, resets_at, on_credits }
}

/// The brain hears that credits pay for its answer.
pub(super) const fn paid(resets_at: Option<WallTime>) -> Input {
    Input::Brain(BrainEvent::RateLimit(on_credits(false, resets_at)))
}

/// What the user heard, played to its end.
fn heard(h: &mut Harness, effects: &[Effect]) -> String {
    h.hear(effects).join(" ")
}

/// The same of what she says at the next pause.
pub(super) fn at_the_pause(h: &mut Harness) -> String {
    at_a_pause(h).join(" ")
}

/// An answer that the user heard to its end, and that told of the limit.
pub(super) fn answered(h: &mut Harness, resets_at: Option<WallTime>) {
    let turn = ask_brain(h, "Eileen, how far is the sea?");
    h.step(paid(resets_at));
    let mut effects = h.step(delta(turn, "Two miles."));
    effects.extend(h.step(done(turn)));
    assert_eq!(heard(h, &effects), "Two miles.", "it is paid for already");
}

/// A core that has asked, and hears an answer from now on.
fn asked() -> Harness {
    let mut h = Harness::new();
    answered(&mut h, RESET);
    assert_eq!(at_the_pause(&mut h), THAT_ANSWER);
    h.wait(1_000);
    h
}

/// The question on the HUD.
pub(super) fn row(h: &Harness) -> Option<&HudApproval> {
    let rows = &h.hud.as_ref()?.approvals;
    assert!(rows.len() <= 1, "{rows:?}");
    rows.first()
}

pub(super) fn open(h: &Harness) -> ApprovalId {
    row(h).expect("she has asked").id
}

/// How the question ended: whether the user allowed it, and by what.
fn resolved(effects: &[Effect]) -> Option<(bool, &ApprovalSource)> {
    events(effects).into_iter().find_map(|event| {
        if let BusEvent::ApprovalResolved { allowed, by, .. } = event {
            Some((*allowed, by))
        } else {
            None
        }
    })
}

fn expired(effects: &[Effect]) -> bool {
    events(effects).iter().any(|event| matches!(event, BusEvent::ApprovalExpired { .. }))
}

fn rows(effects: &[Effect]) -> Vec<&ApprovalRow> {
    let mut rows = Vec::new();
    for effect in effects {
        if let Effect::Persist(Record::ApprovalRow(row)) = effect {
            rows.push(row);
        }
    }
    rows
}

/// Where the turn went and why, as the bus has it.
fn routed(effects: &[Effect]) -> Vec<(TurnRoute, &str)> {
    let mut routes = Vec::new();
    for event in events(effects) {
        if let BusEvent::TurnRouted { route, reason } = event {
            routes.push((*route, reason.as_str()));
        }
    }
    routes
}

const fn click(id: ApprovalId, yes: bool, physical: bool) -> Input {
    let input = if yes { HudInput::Approve(id) } else { HudInput::Deny(id) };
    Input::User(UserInput::Hud { input, physical })
}

/// Speech begins now, and ends after `ms` with `text`.
fn say_for(h: &mut Harness, ms: u64, text: &str) -> Vec<Effect> {
    h.turns += 1;
    let turn = TurnId::from_parts(h.turns, u128::from(h.turns) + 77);
    let begins = VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 };
    h.step(Input::Voice(begins));
    h.wait(ms);
    h.step(Input::Voice(end_of_turn(turn, text)))
}

/// Her question, not yet heard to its end.
fn asking(h: &mut Harness) -> SpeakId {
    answered(h, RESET);
    h.wait(1_000);
    let effects = h.step(Input::User(UserInput::SetMute(false)));
    let (speak, clauses) = spoken(&effects).remove(0);
    assert_eq!(clauses.join(" "), THAT_ANSWER);
    for clause in 0..u16::try_from(clauses.len()).unwrap() {
        h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause, chars: 10, samples: 100 }));
    }
    speak
}

#[test]
fn she_asks_once_the_answer_that_cost_extra_is_over() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    let mut effects = h.step(paid(RESET));
    assert!(effects.is_empty(), "the answer first: {effects:?}");
    effects = h.step(delta(turn, "Two miles."));
    assert_eq!(row(&h), None);
    let ended = h.step(done(turn));
    let question = row(&h).expect("it is on the HUD as soon as the answer is there").clone();
    assert_eq!(question.summary, THAT_ANSWER);
    assert_eq!(question.seconds_left_voice, None, "she has yet to ask aloud");
    assert!(
        events(&ended).iter().any(|event| matches!(
            event,
            BusEvent::ApprovalRequested { approval, job: None, voice: VoiceApproval::ActionWord { word, speaker_match_required: false }, .. }
                if *approval == question.id && word == "yes"
        )),
        "{ended:?}"
    );
    let kept = rows(&ended);
    assert_eq!(kept.len(), 1, "{ended:?}");
    assert_eq!((kept[0].approval, kept[0].allowed, kept[0].resolved), (question.id, None, None));
    effects.extend(ended);
    assert_eq!(heard(&mut h, &effects), "Two miles.");
    assert_eq!(at_the_pause(&mut h), THAT_ANSWER, "at the next pause");
    h.wait(60_000);
    assert!(at_the_pause(&mut h).is_empty(), "once");
    h.step(paid(RESET));
    assert!(at_the_pause(&mut h).is_empty(), "the same limit is no news");
}

#[test]
fn a_question_waits_for_the_yes_that_sends_it() {
    let mut h = asked();
    h.wait(30_000);
    let effects = h.say("Eileen, and how deep is it?");
    assert_eq!(brain_turn(&effects), None, "{effects:?}");
    assert_eq!(routed(&effects), [(TurnRoute::Clarify, "paid_credits")]);
    assert_eq!(heard(&mut h, &effects), ANSWERS, "why it waits");
    h.wait(1_000);
    let effects = h.say("Yes, go ahead.");
    let (allowed, by) = resolved(&effects).expect("answered");
    let voice = ApprovalSource::Voice { action_word: "yes".to_owned(), speaker_match: None };
    assert!(allowed && *by == voice, "{by:?}");
    assert_eq!(rows(&effects).iter().map(|row| row.allowed).collect::<Vec<_>>(), [Some(true)]);
    assert_eq!(routed(&effects), [(TurnRoute::Brain, "credits_yes")]);
    let (turn, message) = brain_turn(&effects).expect("sent");
    assert!(message.contains("[heard] Eileen, and how deep is it?"), "{message}");
    assert_eq!(row(&h), None, "answered");
    let answer = h.step(delta(turn, "Ten fathoms. "));
    assert_eq!(said(&answer), ["Ten fathoms."]);
    h.step(done(turn));
    h.hear(&answer);
    ask_brain(&mut h, "Eileen, how cold is it?");
}

#[test]
fn a_yes_with_nothing_waiting_lets_the_next_question_go() {
    let mut h = asked();
    let effects = h.say("go on");
    assert_eq!(routed(&effects), [(TurnRoute::FastPath, "credits_yes")], "no command here");
    assert_eq!(heard(&mut h, &effects), "Okay, I'll go on.");
    ask_brain(&mut h, "Eileen, how cold is it?");
}

#[test]
fn after_a_no_nothing_waits_and_the_next_question_asks_again() {
    let mut h = asked();
    let effects = h.say("Eileen, how deep is it?");
    h.hear(&effects);
    h.wait(1_000);
    let effects = h.say("No, thanks.");
    assert_eq!(resolved(&effects).map(|(allowed, _)| allowed), Some(false));
    assert_eq!(routed(&effects), [(TurnRoute::FastPath, "credits_no")]);
    assert_eq!(heard(&mut h, &effects), "Okay, I'll wait until 3:45 pm.");
    assert_eq!(row(&h), None);
    assert!(at_the_pause(&mut h).is_empty(), "she lets it be");

    let effects = h.say("Eileen, how cold is it?");
    assert_eq!(heard(&mut h, &effects), ANSWERS);
    h.wait(1_000);
    let (_, message) = brain_turn(&h.say("yes")).expect("sent");
    assert!(message.contains("how cold is it?") && !message.contains("deep"), "{message}");
}

#[test]
fn only_the_newest_question_waits() {
    let mut h = asked();
    for words in ["Eileen, how deep is it?", "Eileen, how cold is it?"] {
        let effects = h.say(words);
        assert_eq!(heard(&mut h, &effects), ANSWERS);
        h.wait(1_000);
    }
    let (_, message) = brain_turn(&h.say("yes")).expect("sent");
    assert!(message.contains("how cold is it?") && !message.contains("deep"), "{message}");
}

/// Nor does it keep her from hearing the answer.
#[test]
fn what_a_program_asks_takes_no_place_of_what_the_user_asked() {
    let mut h = asked();
    let effects = h.say("Eileen, how deep is it?");
    h.hear(&effects);
    h.wait(1_000);
    let effects = h.step(cli("Eileen, what does this log say?"));
    assert_eq!(routed(&effects), [(TurnRoute::Clarify, "paid_credits")]);
    assert_eq!((said(&effects), h.hud_line()), (Vec::new(), Some(ANSWERS)), "she listens");
    h.wait(21_000);
    let effects = h.step(cli("Eileen, what does this log say?"));
    assert_eq!(heard(&mut h, &effects), ANSWERS);
    h.wait(1_000);
    let (_, message) = brain_turn(&h.say("yes")).expect("sent");
    assert!(message.contains("how deep is it?") && !message.contains("log"), "{message}");

    let mut h = asked();
    h.step(cli("Eileen, what does this log say?"));
    let (_, message) = brain_turn(&h.say("yes")).expect("sent");
    assert!(message.contains("what does this log say?"), "{message}");
}

/// A pause cut the question, and she begins to say why it waits.
#[test]
fn the_rest_of_a_question_joins_the_part_that_waits() {
    let mut h = asked();
    h.wait(30_000);
    let effects = h.say("Eileen, how deep is it");
    let (speak, why) = spoken(&effects).remove(0);
    assert_eq!(why.join(" "), ANSWERS);
    h.wait(900);
    let effects = h.say("at the harbour?");
    assert_eq!(routed(&effects), [(TurnRoute::Clarify, "paid_credits")]);
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{effects:?}");
    assert_eq!(h.greyed(), None, "not shown as words for somebody else");
    assert_eq!(heard(&mut h, &effects), ANSWERS, "why the whole of it waits");
    h.wait(1_000);
    let (_, message) = brain_turn(&h.say("yes")).expect("sent");
    assert!(message.contains("[heard] Eileen, how deep is it at the harbour?"), "{message}");
}

/// Without echo cancellation the microphone hears her say why.
#[test]
fn her_own_words_do_not_join_the_part_that_waits() {
    let mut h = asked();
    h.wait(30_000);
    let (speak, _) = spoken(&h.say("Eileen, how deep is it")).remove(0);
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 50, samples: 1_000 }));
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 1_000 }));
    h.wait(900);
    let effects = h.say("your cloud plan's limit is used up");
    assert_eq!(routed(&effects), []);
    assert!(!effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{effects:?}");
}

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

/// A yes to what it says would be taken for the one to her question.
#[test]
fn a_deep_answer_is_not_said_while_she_listens() {
    let mut h = Harness::new();
    let (_, session) = start(&mut h, "deep_answer", "the sky");
    h.step(Input::Worker(session, worker_ready()));
    h.step(paid(RESET));
    let words = "Your Claude plan's limit is used up until 3:45 pm, and answers cost usage credits \
                 until then. The sky waits. Shall I go on with credits?";
    assert_eq!(at_the_pause(&mut h), words);
    h.wait(1_000);
    // What had come before she stopped it.
    let effects = h.step(deep_answer(session));
    assert_eq!(said(&effects), Vec::<String>::new());
    assert!(h.hud.as_ref().is_some_and(|hud| hud.panel.is_some()), "it is there to read");
    let effects = h.say("Yes.");
    assert!(resolved(&effects).is_some());
    h.hear(&effects);
    assert!(!at_a_pause(&mut h).is_empty(), "now she says that it is there");
}

#[test]
fn a_yes_holds_until_the_limit_resets_and_the_next_limit_asks_again() {
    let mut h = asked();
    let effects = h.say("sure");
    h.hear(&effects);
    // Another session names the same limit by the hour.
    let same = Some(WallTime(AFTERNOON_US + 45 * MINUTE_US));
    answered(&mut h, same);
    assert!(at_the_pause(&mut h).is_empty() && row(&h).is_none(), "it is the same one");
    h.wait(41 * 60_000);
    answered(&mut h, NEXT_RESET);
    let words = "Your Claude plan's limit is used up until 8:45 pm, and that answer cost usage \
                 credits. Shall I go on with them?";
    assert_eq!(at_the_pause(&mut h), words);
}

#[test]
fn once_the_limit_has_reset_she_goes_on_by_herself() {
    let mut h = asked();
    h.wait(20 * 60_000);
    let effects = h.say("Eileen, how deep is it?");
    h.hear(&effects);
    h.wait(20 * 60_000);
    let effects = h.step(microphone(false));
    assert!(expired(&effects), "{effects:?}");
    assert_eq!(routed(&effects), [(TurnRoute::Brain, "credits_reset")]);
    let (turn, message) = brain_turn(&effects).expect("sent");
    assert!(message.contains("how deep is it?"), "{message}");
    assert_eq!(row(&h), None);
    let mut effects = h.step(delta(turn, "Ten fathoms."));
    effects.extend(h.step(done(turn)));
    assert_eq!(heard(&mut h, &effects), "Ten fathoms.");
    ask_brain(&mut h, "Eileen, how cold is it?");

    // The computer slept past the half hour in which somebody waits for the answer.
    let mut h = asked();
    let effects = h.say("Eileen, how deep is it?");
    h.hear(&effects);
    h.wait(50 * 60_000);
    let effects = h.step(microphone(false));
    assert!(expired(&effects), "{effects:?}");
    assert_eq!(brain_turn(&effects), None, "nobody does any more");
    ask_brain(&mut h, "Eileen, how cold is it?");
}

/// Not from the first one, which can be a moment from being over.
#[test]
fn the_half_hour_counts_from_the_question_that_waits() {
    let mut h = asked();
    let id = open(&h);
    h.wait(29 * 60_000);
    let effects = h.say("Eileen, how deep is it?");
    assert_eq!(heard(&mut h, &effects), ANSWERS);
    h.wait(5 * 60_000);
    let effects = h.step(microphone(false));
    assert!(!expired(&effects), "{effects:?}");
    let (_, message) = brain_turn(&h.step(click(id, true, true))).expect("sent");
    assert!(message.contains("how deep is it?"), "{message}");
}

#[test]
fn a_question_that_nobody_answers_is_a_no_after_half_an_hour() {
    let mut h = asked();
    let effects = h.say("Eileen, how deep is it?");
    h.hear(&effects);
    let deadline = row(&h).expect("open").deadline;
    let (_, at) = h.now();
    let left_ms = u64::try_from((deadline.0 - at.0) / 1_000).unwrap();
    assert_eq!(left_ms, 30 * 60_000);
    h.wait(left_ms - 1);
    h.step(microphone(false));
    assert!(row(&h).is_some());
    let (timer, _) = h.core.timers.live[&crate::TimerKind::Question];
    h.wait(1);
    let effects = h.step(Input::Timer(timer));
    assert!(expired(&effects), "{effects:?}");
    let kept: Vec<_> = rows(&effects).iter().map(|row| (row.allowed, row.by.clone())).collect();
    assert_eq!(kept, [(Some(false), Some(ApprovalSource::Deadline))]);
    assert_eq!((row(&h), h.core.brain.waiting_authority()), (None, None));
    let effects = h.say("Eileen, how cold is it?");
    assert_eq!((brain_turn(&effects), heard(&mut h, &effects).as_str()), (None, ANSWERS));
}

#[test]
fn a_limit_of_one_model_stops_only_what_uses_it() {
    let mut h = Harness::new();
    let (_, session) = start(&mut h, "general", "Write a note");
    h.step(Input::Worker(session, worker_ready()));
    h.step(Input::Worker(session, WorkerEvent::RateLimit(on_credits(true, RESET))));
    h.step(Input::Worker(session, finished()));
    at_a_pause(&mut h);
    assert_eq!(row(&h), None, "the brain has another model");
    ask_brain(&mut h, "Eileen, how far is the sea?");

    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(Input::Brain(BrainEvent::RateLimit(on_credits(true, None))));
    let mut effects = h.step(delta(turn, "Two miles."));
    effects.extend(h.step(done(turn)));
    h.hear(&effects);
    let words = "Your Claude plan's limit for the model I use is used up, and that answer cost \
                 usage credits. Shall I go on with them?";
    assert_eq!(at_the_pause(&mut h), words);
}

#[test]
fn a_job_can_tell_of_the_limit_too() {
    let mut h = Harness::new();
    let (_, session) = start(&mut h, "general", "Write a note");
    h.step(Input::Worker(session, worker_ready()));
    h.step(Input::Worker(session, WorkerEvent::RateLimit(on_credits(false, RESET))));
    h.step(Input::Worker(session, finished()));
    at_a_pause(&mut h);
    let words = &row(&h).expect("she asks").summary;
    assert_eq!(words, ANSWERS, "no answer of hers cost anything yet");
}

#[test]
fn whatever_needs_no_model_works_as_before() {
    let mut h = asked();
    let effects = h.say("Eileen, what time is it?");
    assert_eq!(heard(&mut h, &effects), "It's 3:05 pm.");
    assert!(row(&h).is_some(), "the question stays");
}

/// Whether a follow-up without her name is for her is the brain's to say, and it is not asked.
#[test]
fn talk_that_may_not_be_for_her_is_greyed_while_questions_wait() {
    let mut h = Harness::with(crate::CoreConfig::default(), vec!["and how deep"]);
    answered(&mut h, RESET);
    at_the_pause(&mut h);
    h.wait(1_000);
    let effects = h.say("and how deep");
    assert_eq!((said(&effects), brain_turn(&effects)), (Vec::new(), None));
    assert_eq!(h.greyed().map(|(_, words)| words), Some("and how deep"));
    assert_eq!(h.core.brain.waiting_authority(), None);
    let effects = h.say("I lean on the rail there");
    assert_eq!((said(&effects), brain_turn(&effects)), (Vec::new(), None), "near her name");
    assert_eq!(h.greyed().map(|(_, words)| words), Some("I lean on the rail there"));
    let effects = h.say("Eileen, and how deep");
    assert_eq!(heard(&mut h, &effects), ANSWERS);
}

/// Her name said alone stops her question, which stays to be read, and a word after it is no yes.
#[test]
fn her_name_alone_in_the_middle_of_her_question_answers_nothing() {
    let mut h = Harness::new();
    let speak = asking(&mut h);
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 50 }));
    let effects = say_for(&mut h, 200, "Eileen!");
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{effects:?}");
    let stopped = PlaybackEvent::Stopped { speak, clause: 0, samples_played: 50 };
    h.step(Input::Playback(stopped));
    assert!(row(&h).is_some(), "it is still open");
    h.wait(500);
    let effects = h.say("Yes.");
    assert_eq!(resolved(&effects), None, "she had not asked to the end");
    assert_eq!(heard(&mut h, &effects), AGAIN);
    h.wait(1_000);
    assert!(resolved(&h.say("Yes.")).is_some());
}

#[test]
fn a_call_leaves_the_question_to_the_hud_and_none_of_its_words_wait() {
    let mut h = asked();
    h.step(microphone(true));
    let question = row(&h).expect("still open");
    assert_eq!(question.voice, VoiceApproval::HudOnly { reason: HudOnlyReason::MicInUse });
    let effects = h.say("yes");
    assert_eq!(resolved(&effects), None, "{effects:?}");
    let effects = h.say("Eileen, how deep is it?");
    assert_eq!((said(&effects), brain_turn(&effects)), (Vec::new(), None));
    assert_eq!(h.hud_line(), Some(ANSWERS));
    let id = open(&h);
    let effects = h.step(click(id, true, true));
    assert_eq!(resolved(&effects), Some((true, &ApprovalSource::HudClick)));
    assert_eq!(brain_turn(&effects), None, "call words are never kept");
    h.step(microphone(false));
    ask_brain(&mut h, "Eileen, how deep is it?");
}

#[test]
fn muted_she_asks_on_the_hud() {
    let mut h = muted();
    let turn = brain_turn(&h.step(typed("How far is the sea?"))).expect("asked").0;
    h.step(paid(RESET));
    h.step(delta(turn, "Two miles."));
    h.step(done(turn));
    let question = row(&h).expect("on the HUD").clone();
    assert_eq!((question.summary, question.seconds_left_voice), (THAT_ANSWER.to_owned(), None));
    assert_eq!(h.hud_line(), Some("Two miles."), "the answer stays");
    let effects = h.step(typed("How deep is it?"));
    assert_eq!(brain_turn(&effects), None);
    assert_eq!(h.hud_line(), Some(ANSWERS));
    let (_, message) = brain_turn(&h.step(click(question.id, true, true))).expect("sent");
    assert!(message.contains("How deep is it?"), "{message}");
}

#[test]
fn no_speaker_leaves_the_question_to_read_and_an_answer_aloud_counts() {
    let mut h = Harness::new();
    asking(&mut h);
    lose(&mut h);
    h.wait(1_000);
    assert!(resolved(&h.say("yes")).is_some());
}

#[test]
fn the_seconds_left_to_answer_count_down_and_other_news_waits() {
    let mut h = Harness::new();
    let (_, session) = start(&mut h, "general", "Write a note");
    h.step(Input::Worker(session, worker_ready()));
    answered(&mut h, RESET);
    at_a_pause(&mut h);
    assert_eq!(row(&h).and_then(|row| row.seconds_left_voice), Some(20));
    h.step(Input::Worker(session, finished()));
    for left in (1..20).rev() {
        let (timer, at) = h.core.timers.live[&crate::TimerKind::Answer];
        h.now_ms = at.0 / 1_000_000;
        let effects = h.step(Input::Timer(timer));
        assert_eq!(said(&effects), Vec::<String>::new());
        assert_eq!(row(&h).and_then(|row| row.seconds_left_voice), Some(left));
    }
    let (timer, at) = h.core.timers.live[&crate::TimerKind::Answer];
    h.now_ms = at.0 / 1_000_000;
    h.step(Input::Timer(timer));
    assert_eq!(row(&h).map(|row| row.seconds_left_voice), Some(None), "a click still counts");
    assert!(!at_a_pause(&mut h).is_empty(), "now the news");
}

#[test]
fn a_restarted_core_asks_again_at_the_first_question() {
    let mut h = asked();
    let effects = h.say("yes");
    h.hear(&effects);
    let (mut h, _) = Harness::resumed(h.core.snapshot());
    assert!(at_the_pause(&mut h).is_empty(), "nobody has asked anything");
    let effects = h.say("Eileen, how deep is it?");
    assert_eq!((brain_turn(&effects), heard(&mut h, &effects).as_str()), (None, ANSWERS));
    h.wait(1_000);
    assert!(brain_turn(&h.say("yes")).is_some());
}

/// The snapshot has room for one limit. What another session heard last says nothing of it.
#[test]
fn a_restarted_core_knows_what_the_brain_waits_for_and_no_more() {
    let of_the_job = on_credits(true, NEXT_RESET);
    for heard_last in [PlanUsage { on_credits: None, ..of_the_job }, of_the_job] {
        for (brains, waits) in [(None, false), (Some(false), true), (Some(true), true)] {
            let mut h = Harness::new();
            let (_, session) = start(&mut h, "general", "Write a note");
            if let Some(model_only) = brains {
                let usage = on_credits(model_only, RESET);
                h.step(Input::Brain(BrainEvent::RateLimit(usage)));
            }
            h.step(Input::Worker(session, WorkerEvent::RateLimit(heard_last)));
            let (mut h, _) = Harness::resumed(h.core.snapshot());
            let effects = h.say("Eileen, how deep is it?");
            assert_eq!(brain_turn(&effects).is_none(), waits, "{brains:?}, {heard_last:?}");
        }
    }
}

/// The news comes while a question waits for her to stop speaking.
#[test]
fn a_question_on_its_way_is_held_too() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    let effects = h.step(delta(turn, "Two miles. And "));
    let speak = spoken(&effects).remove(0).0;
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 10, samples: 100 }));
    let effects = h.say("Eileen, how deep is it?");
    assert_eq!(routed(&effects), [(TurnRoute::Brain, "brain")]);
    assert!(h.core.turns().waiting_for_stop());
    h.step(paid(RESET));
    let effects =
        h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 50 }));
    assert_eq!(brain_turn(&effects), None);
    assert_eq!(routed(&effects), [(TurnRoute::Clarify, "paid_credits")]);
    assert_eq!(heard(&mut h, &effects), ANSWERS);
    h.wait(1_000);
    let (_, message) = brain_turn(&h.say("yes")).expect("sent");
    assert!(message.contains("how deep is it?"), "{message}");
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
