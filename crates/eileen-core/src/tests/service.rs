//! A question whose calls to the model get no answer though the brain runs, through `Core::step`
//! (BUILD.md section 2.3): the HUD says that they are tried again, she says why there is no answer
//! and what to do about it, and the user waits ten seconds at most, or two when it just happened.

use eileen_contracts::bus::{BusEvent, FixAction, UserError, UserErrorKind};
use eileen_contracts::core_io::{Effect, Input, UserInput};
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainSlot, FailedCall, ServiceProblem};
use eileen_contracts::hud::{HudInput, HudPanel};
use eileen_contracts::ids::{MonoTime, TurnId, WallTime};
use eileen_contracts::jobs::Cost;

use super::jobs::dispatch;
use super::{AFTERNOON_US, Harness, ask_brain, delta, done, events, spoken, timer_set, typed};

const OFFLINE: &str =
    "I can't reach Claude, so I can't answer: check your internet connection, then ask me again.";
const ALL: &str = "I can't reach Claude, so that is all I have: check your internet connection, \
                   then ask me again.";
const TRYING: &str = "Can't reach Claude, trying again";
const INTERRUPT: Effect = Effect::Brain(BrainCmd::Interrupt { slot: BrainSlot::Primary });

/// The CLI's tries while nothing can be reached, from the first that fails: when each does, and how
/// long the CLI waits after it, ms.
const TRIES: [(u64, u32); 6] =
    [(0, 500), (500, 1_000), (1_500, 2_000), (3_500, 4_000), (7_500, 8_000), (15_500, 16_000)];

/// A call of the turn's got no answer, and the CLI waits `retry_in_ms` before the next, if any.
const fn no_answer(turn: TurnId, problem: ServiceProblem, retry_in_ms: Option<u32>) -> Input {
    let failed = Some(FailedCall { problem, retry_in_ms });
    Input::Brain(BrainEvent::Service { instance: 1, turn, failed })
}

const fn offline(turn: TurnId, retry_in_ms: u32) -> Input {
    no_answer(turn, ServiceProblem::Unreachable, Some(retry_in_ms))
}

/// One got through.
const fn served(turn: TurnId) -> Input {
    Input::Brain(BrainEvent::Service { instance: 1, turn, failed: None })
}

/// The turn ends with an error.
fn failed(turn: TurnId) -> Input {
    Input::Brain(BrainEvent::TurnDone {
        instance: 1,
        turn,
        cost: Cost::default(),
        context_tokens: 0,
        is_error: true,
    })
}

/// The clauses a step gave to her voice.
fn said(effects: &[Effect]) -> Vec<String> {
    spoken(effects).into_iter().flat_map(|(_, clauses)| clauses).collect()
}

fn errors(effects: &[Effect]) -> Vec<&UserError> {
    let mut errors = Vec::new();
    for event in events(effects) {
        if let BusEvent::UserError(error) = event {
            errors.push(error);
        }
    }
    errors
}

/// Fails the tries of `turn` until its question ends; after how long that is, and with which
/// effects.
fn fail_until_the_end(h: &mut Harness, turn: TurnId) -> (u64, Vec<Effect>) {
    let start = h.now_ms;
    for (at, wait) in TRIES {
        h.now_ms = start + at;
        let effects = h.step(offline(turn, wait));
        if effects.contains(&INTERRUPT) {
            return (at, effects);
        }
        assert!(said(&effects).is_empty(), "{effects:?}");
    }
    panic!("the question goes on");
}

#[test]
fn a_question_that_gets_no_answer_is_told_why_and_what_to_do() {
    let limit = |model_only, resets_at| ServiceProblem::LimitReached { model_only, resets_at };
    let reset = Some(WallTime(AFTERNOON_US + 40 * 60_000_000));
    let past = Some(WallTime(AFTERNOON_US));
    let usage = Some("https://claude.ai/settings/usage");
    let no_time =
        "Your Claude plan's limit is used up, so I can't answer: ask me again when it resets.";
    for (problem, words, page) in [
        (
            limit(false, reset),
            "Your Claude plan's limit is used up until 3:45 pm, so I can't answer: ask me again \
             then.",
            usage,
        ),
        (limit(false, None), no_time, usage),
        (limit(false, past), no_time, usage),
        (
            limit(true, reset),
            "Your Claude plan's limit for the model I use is used up until 3:45 pm, so I can't \
             answer: ask me again then, or start me with another model.",
            usage,
        ),
        (ServiceProblem::Unreachable, OFFLINE, None),
        (
            ServiceProblem::Busy,
            "Claude is having trouble right now, so I can't answer: ask me again in a few minutes.",
            Some("https://status.claude.com"),
        ),
    ] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
        let effects = h.step(no_answer(turn, problem, None));
        assert!(effects.is_empty(), "its end comes next: {effects:?}");
        let effects = h.step(failed(turn));
        assert_eq!(said(&effects), [words]);
        let error = UserError {
            kind: UserErrorKind::NoAnswer,
            sentence: words.to_owned(),
            fix: page.map(|uri| FixAction::OpenUri { uri: uri.to_owned() }),
        };
        assert_eq!(errors(&effects), [&error]);
    }
}

/// It may have got through, and the turn failed for something else.
#[test]
fn a_call_that_would_be_tried_again_does_not_explain_a_failed_turn() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(offline(turn, 500));
    let effects = h.step(failed(turn));
    assert_eq!(said(&effects), ["Sorry, I could not get an answer to that."]);
    assert!(errors(&effects).is_empty(), "{effects:?}");
    assert_eq!(h.hud_line(), None);
}

#[test]
fn the_hud_says_that_it_is_tried_again_until_a_call_gets_through() {
    for (muted, before) in [(false, None), (true, Some("Thinking..."))] {
        let mut h = Harness::new();
        h.step(Input::User(UserInput::SetMute(muted)));
        let turn = super::brain_turn(&h.step(typed("how far is the sea?"))).unwrap().0;
        assert_eq!(h.hud_line(), before);
        for (problem, line) in [
            (ServiceProblem::Unreachable, TRYING),
            (ServiceProblem::Busy, "Claude is having trouble, trying again"),
            (
                ServiceProblem::LimitReached { model_only: false, resets_at: None },
                "Your Claude plan's limit is used up, trying again",
            ),
        ] {
            let effects = h.step(no_answer(turn, problem, Some(500)));
            assert_eq!((said(&effects), h.hud_line()), (vec![], Some(line)));
        }
        h.step(served(turn));
        assert_eq!(h.hud_line(), before);
        assert!(!h.core.timers.live.contains_key(&crate::TimerKind::Patience), "no deadline");
        let answer = "Two miles.";
        let mut effects = h.step(delta(turn, answer));
        effects.extend(h.step(done(turn)));
        assert_eq!(said(&effects).is_empty(), muted);
        assert_eq!(h.hud_line(), muted.then_some(answer));
    }
}

#[test]
fn a_question_ends_as_soon_as_the_next_try_would_come_after_ten_seconds() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    let (after, effects) = fail_until_the_end(&mut h, turn);
    assert_eq!((after, said(&effects)), (7_500, vec![OFFLINE.to_owned()]));
    assert_eq!((errors(&effects).len(), h.hud_line()), (1, None));
    for late in [offline(turn, 16_000), served(turn), delta(turn, "Two miles. "), failed(turn)] {
        assert!(h.step(late.clone()).is_empty(), "it is over: {late:?}");
    }
}

/// The deadline counts from the first call that failed, however many follow.
#[test]
fn a_question_ends_after_ten_seconds_of_tries_that_come_soon_and_the_next_after_two() {
    let mut h = Harness::new();
    for seconds in [10, 2] {
        let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
        let (timer, at) = timer_set(&h.step(offline(turn, 500))).expect("a deadline");
        assert_eq!(at, MonoTime((h.now_ms + seconds * 1_000) * 1_000_000));
        for _ in 1..seconds {
            h.wait(1_000);
            assert!(h.step(offline(turn, 500)).is_empty(), "nothing new");
        }
        h.wait(1_000);
        let effects = h.step(Input::Timer(timer));
        assert!(effects.contains(&INTERRUPT), "{effects:?}");
        assert_eq!(said(&effects), [OFFLINE]);
    }
    for (wait, over) in [(1_999, false), (2_000, true)] {
        let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
        assert_eq!(h.step(offline(turn, wait)).contains(&INTERRUPT), over, "tried in {wait} ms");
        h.step(failed(turn));
    }
}

#[test]
fn the_next_question_waits_two_seconds_until_a_call_gets_through_again() {
    type Step = fn(TurnId) -> Input;
    let mut h = Harness::new();
    let ask = |h: &mut Harness| ask_brain(h, "Eileen, how far is the sea?");
    let turn = ask(&mut h);
    assert_eq!(fail_until_the_end(&mut h, turn).0, 7_500);
    // What shows that a call got through, and how that turn then ends.
    let signs: [(Step, Step); 3] =
        [(served, failed), (|turn| delta(turn, "Two miles. "), failed), (done, done)];
    for (which, (sign, end)) in signs.into_iter().enumerate() {
        let turn = ask(&mut h);
        let (after, effects) = fail_until_the_end(&mut h, turn);
        assert_eq!((after, said(&effects)), (1_500, vec![OFFLINE.to_owned()]));
        assert!(errors(&effects).is_empty(), "the bus has it: {effects:?}");
        let turn = ask(&mut h);
        h.step(sign(turn));
        h.step(end(turn));
        let turn = ask(&mut h);
        let (after, effects) = fail_until_the_end(&mut h, turn);
        assert_eq!((after, errors(&effects).len()), (7_500, 1), "sign {which}: it is news again");
    }
}

/// A brain that uses a tool calls the model more than once for a question.
#[test]
fn a_later_call_that_fails_has_ten_seconds_of_its_own() {
    let signs: [fn(TurnId) -> Input; 2] = [served, |turn| delta(turn, "Let me look that up. ")];
    for got_through in signs {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
        h.step(offline(turn, 500));
        assert_eq!(h.hud_line(), Some(TRYING));
        h.step(got_through(turn));
        assert_ne!(h.hud_line(), Some(TRYING));
        h.wait(9_000);
        assert_eq!(fail_until_the_end(&mut h, turn).0, 7_500);
    }
}

/// The user goes on asking while the first question is still tried.
#[test]
fn a_new_question_does_not_end_at_the_deadline_of_the_one_before() {
    let mut h = Harness::new();
    let first = ask_brain(&mut h, "Eileen, how far is the sea?");
    let (timer, _) = timer_set(&h.step(offline(first, 500))).expect("a deadline");
    h.wait(9_000);
    let effects = h.say("Eileen, and the lake?");
    assert!(effects.contains(&Effect::CancelTimer(timer)), "{effects:?}");
    let second = super::brain_turn(&effects).expect("asked").0;
    assert_eq!(h.hud_line(), None, "nothing is known of its calls");
    let (after, effects) = fail_until_the_end(&mut h, second);
    assert_eq!((after, said(&effects)), (7_500, vec![OFFLINE.to_owned()]));
}

#[test]
fn an_answer_that_breaks_off_says_that_it_is_all() {
    let answer = "The sea is two miles away. Take ";
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    assert_eq!(said(&h.step(delta(turn, answer))), ["The sea is two miles away."]);
    let (_, effects) = fail_until_the_end(&mut h, turn);
    assert_eq!(said(&effects), ["Take", ALL], "in the same breath");
    assert_eq!(errors(&effects)[0].sentence, OFFLINE);

    let mut h = Harness::new();
    h.step(Input::User(UserInput::SetMute(true)));
    let turn = super::brain_turn(&h.step(typed("how far is the sea?"))).unwrap().0;
    h.step(delta(turn, answer));
    fail_until_the_end(&mut h, turn);
    assert_eq!(h.hud_line(), Some(format!("{answer}{ALL}").as_str()));

    // On the screen alone, unless the user closed it.
    for closed in [false, true] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        h.step(delta(turn, "---hud---\n| Nile |\n| Ama"));
        if closed {
            h.step(Input::User(UserInput::Hud { input: HudInput::DismissPanel, physical: true }));
        }
        let (_, effects) = fail_until_the_end(&mut h, turn);
        assert_eq!(said(&effects), if closed { vec![] } else { vec![ALL.to_owned()] });
        let panel = h.hud.and_then(|state| state.panel);
        let shown =
            matches!(panel, Some(HudPanel::Markdown(text)) if text.get() == "| Nile |\n| Ama");
        assert_eq!(shown, !closed);
    }
}

/// "Ask me again" would do it twice.
#[test]
fn what_was_done_is_told_in_place_of_the_reason() {
    for (words, told) in [("", vec!["Started the hello file."]), ("I'm on it. ", vec![])] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, make the hello file");
        h.step(delta(turn, words));
        h.step(dispatch(turn));
        let (_, effects) = fail_until_the_end(&mut h, turn);
        assert_eq!(said(&effects), told, "after {words:?}");
        assert_eq!(errors(&effects).len(), 1, "the bus has the reason");
    }
}

#[test]
fn a_question_that_the_user_stopped_ends_in_silence() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    let (timer, _) = timer_set(&h.step(offline(turn, 500))).expect("a deadline");
    assert_eq!(h.hud_line(), Some(TRYING));
    let effects = h.step(typed("stop"));
    assert!(effects.contains(&Effect::CancelTimer(timer)), "{effects:?}");
    assert_eq!(h.hud_line(), None);
    assert!(h.step(offline(turn, 1_000)).is_empty(), "nothing is left to end");
}
