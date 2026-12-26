//! A question whose calls to the model get no answer though the brain runs, through `Core::step`
//! (BUILD.md section 2.3): the HUD says that they are tried again, she says why there is no answer
//! and what to do about it, and the user waits ten seconds at most, or two when nothing had got
//! through for as long before.

use eileen_contracts::bus::{BusEvent, FixAction, UserError, UserErrorKind};
use eileen_contracts::core_io::{Effect, Input, UserInput};
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainSlot, FailedCall, ServiceProblem};
use eileen_contracts::hud::{HudInput, HudPanel};
use eileen_contracts::ids::{MonoTime, TurnId, WallTime};
use eileen_contracts::jobs::Cost;

use super::ignored::talking;
use super::jobs::{BRAIN, addressed, dispatch, dispatch_from};
use super::steering::job_args;
use super::{
    AFTERNOON_US, Harness, ask_brain, brain_turn, delta, done, events, spoken, timer_set, typed,
};
use crate::TimerKind;

const OFFLINE: &str =
    "I can't reach Claude, so I can't answer: check your internet connection, then ask me again.";
const ALL: &str = "I can't reach Claude, so that is all I have: check your internet connection, \
                   then ask me again.";
const NO_MORE: &str = "I can't reach Claude, so that is all I have.";
const LIMIT: ServiceProblem = ServiceProblem::LimitReached { model_only: false, resets_at: None };
const TRYING: &str = "Can't reach Claude, trying again";
const AGAIN: &str = "Let me start again.";
const INTERRUPT: Effect = Effect::Brain(BrainCmd::Interrupt { slot: BrainSlot::Primary });

/// The CLI's tries while nothing can be reached, from the first that fails: when each does, and how
/// long the CLI waits after it, ms.
const TRIES: [(u64, u32); 6] =
    [(0, 500), (500, 1_000), (1_500, 2_000), (3_500, 4_000), (7_500, 8_000), (15_500, 16_000)];

/// A call of the turn's got no answer, and the CLI waits `retry_in_ms` before the next, if any.
const fn no_answer(turn: TurnId, problem: ServiceProblem, retry_in_ms: Option<u32>) -> Input {
    let failed = Some(FailedCall { problem, retry_in_ms, starts_over: false });
    Input::Brain(BrainEvent::Service { instance: 1, turn, failed })
}

/// The same in the middle of an answer that the next try gives anew.
const fn starts_over(turn: TurnId) -> Input {
    let problem = ServiceProblem::Unreachable;
    let failed = Some(FailedCall { problem, retry_in_ms: Some(500), starts_over: true });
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

/// A core that is muted, so that the HUD has all that she would say.
fn muted() -> Harness {
    let mut h = Harness::new();
    h.step(Input::User(UserInput::SetMute(true)));
    h
}

/// The user types `words`, a question for the brain.
fn ask(h: &mut Harness, words: &str) -> TurnId {
    brain_turn(&h.step(typed(words))).expect("routed to the brain").0
}

fn waits(h: &Harness) -> bool {
    h.core.timers.live.contains_key(&TimerKind::Patience)
}

/// The text on the panel.
fn panel(h: &Harness) -> Option<&str> {
    let panel = h.hud.as_ref()?.panel.as_ref()?;
    if let HudPanel::Markdown(text) = panel { Some(text.get().as_str()) } else { None }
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
            None,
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
    assert!(!waits(&h), "its deadline ends with it");
}

/// It says so of the turn in flight, sent to the process that runs.
#[test]
fn calls_of_another_question_or_process_do_not_count() {
    let mut h = muted();
    let before = ask(&mut h, "how far is the sea?");
    let turn = ask(&mut h, "and the lake?");
    h.step(served(turn));
    let mut other = offline(turn, 60_000);
    if let Input::Brain(BrainEvent::Service { instance, .. }) = &mut other {
        *instance = 2;
    }
    for call in [offline(before, 60_000), other] {
        assert!(h.step(call.clone()).is_empty(), "{call:?}");
        assert_eq!(h.hud_line(), Some("Thinking..."), "{call:?}");
    }
}

#[test]
fn the_hud_says_that_it_is_tried_again_until_a_call_gets_through() {
    for (muted, before) in [(false, None), (true, Some("Thinking..."))] {
        let mut h = Harness::new();
        h.step(Input::User(UserInput::SetMute(muted)));
        let turn = brain_turn(&h.step(typed("how far is the sea?"))).unwrap().0;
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
        assert!(!waits(&h), "no deadline");
        let answer = "Two miles.";
        let mut effects = h.step(delta(turn, answer));
        effects.extend(h.step(done(turn)));
        assert_eq!(said(&effects).is_empty(), muted);
        assert_eq!(h.hud_line(), muted.then_some(answer));
    }
}

/// Nor does it take the place of her words.
#[test]
fn the_hud_does_not_say_so_once_nothing_more_can_come_of_it() {
    let mut h = muted();
    let turn = ask(&mut h, "how far is the sea?");
    h.step(offline(turn, 500));
    h.step(no_answer(turn, ServiceProblem::Unreachable, None));
    assert_eq!(h.hud_line(), Some("Thinking..."), "the CLI gave up");

    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    h.step(delta(turn, "---ignore---\n"));
    h.step(offline(turn, 500));
    assert_eq!(h.hud_line(), None, "it was not for her");

    let mut h = muted();
    let turn = ask(&mut h, "how far is the sea?");
    h.step(delta(turn, "The sea is two miles away. "));
    h.step(offline(turn, 500));
    assert_eq!(h.hud_line(), Some("The sea is two miles away."));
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

/// Or one who keeps asking would never hear why. It is the same for a question that takes the first
/// one in and for one that comes after part of the answer to that.
#[test]
fn asking_again_does_not_put_the_reason_off() {
    for part in ["", "The sea is two miles away. "] {
        let mut h = muted();
        let mut turn = ask(&mut h, "how far is the sea?");
        h.step(delta(turn, part));
        let (mut timer, until) = timer_set(&h.step(offline(turn, 500))).expect("a deadline");
        for seconds in [4, 8] {
            h.wait(4_000);
            let effects = h.step(typed("and the lake?"));
            assert!(effects.contains(&Effect::CancelTimer(timer)), "{effects:?}");
            turn = brain_turn(&effects).expect("asked").0;
            assert_eq!(h.hud_line(), Some("Thinking..."), "nothing is known of its calls");
            let again = timer_set(&h.step(offline(turn, 500))).expect("a deadline");
            assert_eq!(again.1, until, "after {seconds} seconds");
            timer = again.0;
        }
        h.now_ms = until.0 / 1_000_000;
        h.step(Input::Timer(timer));
        assert_eq!(h.hud_line(), Some(OFFLINE), "after {part:?}");
    }

    // Asked at the last moment, it has no time left once a call of its own fails.
    let mut h = muted();
    let turn = ask(&mut h, "how far is the sea?");
    h.step(offline(turn, 9_000));
    h.wait(9_900);
    let turn = ask(&mut h, "and the lake?");
    h.wait(200);
    h.step(offline(turn, 500));
    assert_eq!(h.hud_line(), Some(OFFLINE));
}

/// A laptop that was just opened needs a moment for its network, and only its wall clock went on
/// while it slept.
#[test]
fn a_minute_after_its_last_failed_call_an_outage_is_forgotten() {
    for (waited, asleep, over) in
        [(60_000, 0, false), (60_001, 0, true), (0, 60_000, false), (0, 60_001, true)]
    {
        let mut h = muted();
        let turn = ask(&mut h, "how far is the sea?");
        assert_eq!(fail_until_the_end(&mut h, turn).0, 7_500);
        h.wait(waited);
        h.asleep_ms = asleep;
        let turn = ask(&mut h, "how far is the sea?");
        let (after, effects) = fail_until_the_end(&mut h, turn);
        let expected = if over { (7_500, 1) } else { (1_500, 0) };
        assert_eq!((after, errors(&effects).len()), expected, "{waited} ms and {asleep} asleep");
        assert_eq!(h.hud_line(), Some(OFFLINE));
    }
}

/// Whatever it was that no call got through for, and whoever gave up.
#[test]
fn another_problem_goes_on_with_the_same_outage_and_is_news() {
    let mut h = muted();
    let turn = ask(&mut h, "how far is the sea?");
    h.step(no_answer(turn, LIMIT, None));
    assert_eq!(errors(&h.step(failed(turn))).len(), 1);
    h.wait(10_000);
    for news in [1, 0] {
        let turn = ask(&mut h, "how far is the sea?");
        let (after, effects) = fail_until_the_end(&mut h, turn);
        assert_eq!((after, errors(&effects).len()), (1_500, news));
    }
    let turn = ask(&mut h, "how far is the sea?");
    h.step(no_answer(turn, LIMIT, None));
    assert_eq!(errors(&h.step(failed(turn))).len(), 1, "it is again");
}

#[test]
fn she_names_what_the_last_call_failed_for() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    let (timer, at) = timer_set(&h.step(offline(turn, 500))).expect("a deadline");
    h.wait(500);
    h.step(no_answer(turn, ServiceProblem::Busy, Some(1_000)));
    h.now_ms = at.0 / 1_000_000;
    let effects = h.step(Input::Timer(timer));
    let busy =
        "Claude is having trouble right now, so I can't answer: ask me again in a few minutes.";
    assert_eq!(said(&effects), [busy]);
}

#[test]
fn an_answer_that_breaks_off_says_that_it_is_all() {
    let answer = "The sea is two miles away. Take ";
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    assert_eq!(said(&h.step(delta(turn, answer))), ["The sea is two miles away."]);
    let (_, effects) = fail_until_the_end(&mut h, turn);
    assert_eq!(said(&effects), [ALL], "without the words that broke off");
    assert_eq!(errors(&effects)[0].sentence, ALL);

    let mut h = muted();
    let turn = ask(&mut h, "how far is the sea?");
    h.step(delta(turn, answer));
    fail_until_the_end(&mut h, turn);
    assert_eq!(h.hud_line(), Some(format!("The sea is two miles away. {ALL}").as_str()));

    // On the screen, alone or not, unless that is all and the user closed it.
    for (words, closed) in [("", false), ("", true), ("Here they are. ", true)] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        h.step(delta(turn, words));
        h.step(delta(turn, "\n---hud---\n| Nile |\n| Ama"));
        if closed {
            h.step(Input::User(UserInput::Hud { input: HudInput::DismissPanel, physical: true }));
        }
        let (_, effects) = fail_until_the_end(&mut h, turn);
        let ends = !closed || !words.is_empty();
        assert_eq!(said(&effects), if ends { vec![ALL.to_owned()] } else { vec![] });
        assert_eq!(errors(&effects).len(), usize::from(ends), "the bus has what she says");
        assert_eq!(panel(&h), (!closed).then_some("| Nile |\n| Ama"));
    }
}

/// "Ask me again" would do it twice.
#[test]
fn what_was_done_is_told_before_the_reason() {
    for words in ["", "I'm on it. "] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, make the hello file");
        h.step(delta(turn, words));
        h.step(dispatch(turn));
        let (_, effects) = fail_until_the_end(&mut h, turn);
        assert_eq!(said(&effects), ["Started the hello file.", NO_MORE], "after {words:?}");
        assert_eq!(errors(&effects)[0].sentence, NO_MORE);
    }
}

/// Talk in the room goes on, and each piece of it would have her say it again.
#[test]
fn words_that_may_not_be_for_her_get_a_reason_that_is_news_alone() {
    let mut h = talking();
    for (words, reason) in [("and streams", &[OFFLINE][..]), ("and lakes", &[])] {
        let turn = ask_brain(&mut h, words);
        let (_, effects) = fail_until_the_end(&mut h, turn);
        assert_eq!(said(&effects), reason, "{words}");
        assert_eq!(errors(&effects).len(), reason.len(), "{words}");
        assert_eq!(h.greyed(), Some((turn, words)));
        h.hear(&effects);
    }
    let turn = ask_brain(&mut h, "Eileen, and the sea?");
    assert_eq!(said(&fail_until_the_end(&mut h, turn).1), [OFFLINE], "who asks is told each time");

    // What the user did not hear is still news.
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    h.step(delta(turn, "---ignore---\n"));
    let (_, effects) = fail_until_the_end(&mut h, turn);
    assert!(said(&effects).is_empty() && errors(&effects).is_empty(), "{effects:?}");
    let turn = ask_brain(&mut h, "Eileen, and the sea?");
    assert_eq!(errors(&fail_until_the_end(&mut h, turn).1).len(), 1);
}

/// The first answer broke off, and the CLI asks for all of it again. What came of that one is no
/// part of the second.
#[test]
fn an_answer_that_starts_over_is_told_from_its_start() {
    let second = "It is two miles. Walk along the river. ";
    let clauses = ["It is two miles.", "Walk along the river."];
    for (first, before) in [
        ("The sea is two miles away. Take ", &[AGAIN][..]),
        ("The sea", &[]),
        ("The sea is two miles away. Take the road.\n---hud---\n| Road |\n| Ri", &[AGAIN]),
    ] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
        h.step(delta(turn, first));
        assert!(said(&h.step(starts_over(turn))).is_empty(), "nothing new came: {first:?}");
        h.step(offline(turn, 1_000));
        h.step(served(turn));
        let mut effects = h.step(delta(turn, second));
        effects.extend(h.step(delta(turn, "\n---hud---\n| Road |\n| River |\n")));
        effects.extend(h.step(done(turn)));
        assert_eq!(said(&effects), [before, &clauses].concat(), "after {first:?}");
        assert_eq!(panel(&h), Some("| Road |\n| River |"), "after {first:?}");
    }

    // Kept back while nobody knows whether the words were for her.
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    assert!(h.step(delta(turn, "The sea is two miles away. ")).is_empty(), "kept back");
    h.step(starts_over(turn));
    assert_eq!(said(&h.step(delta(turn, second))), clauses);

    // On the HUD it takes the place of the first one, and she says it if she can by then.
    for unmuted in [false, true] {
        let mut h = muted();
        let turn = ask(&mut h, "how far is the sea?");
        h.step(delta(turn, "The sea is two miles away. Take "));
        h.step(starts_over(turn));
        assert_eq!(h.hud_line(), Some("The sea is two miles away."), "until that comes");
        h.step(Input::User(UserInput::SetMute(!unmuted)));
        let effects = h.step(delta(turn, second));
        assert_eq!(said(&effects), if unmuted { &clauses[..] } else { &[] });
        assert_eq!(h.hud_line(), (!unmuted).then_some(second.trim()));
    }
}

/// What came before a tool call was a message of its own, which the model does not give again.
#[test]
fn what_came_before_a_tool_call_stands_when_the_message_after_it_starts_over() {
    let called = |h: &mut Harness, turn| {
        let args = job_args("general", "the road check");
        h.step(dispatch_from(BRAIN, addressed(turn), args));
    };
    // Whether she starts again depends on what was said of that message alone.
    for (second, before) in [("At f", &[][..]), ("It is two. At f", &[AGAIN])] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, when do we leave?");
        assert_eq!(said(&h.step(delta(turn, "Let me check that.\n\n"))), ["Let me check that."]);
        called(&mut h, turn);
        for _ in 0..2 {
            h.step(delta(turn, second));
            h.step(starts_over(turn));
        }
        let effects = h.step(delta(turn, "At four. "));
        assert_eq!(said(&effects), [before, &["At four."]].concat(), "after {second:?}");
    }

    // So does what it showed.
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, which roads are there?");
    h.step(delta(turn, "Here.\n---hud---\n| Road |\n\n"));
    called(&mut h, turn);
    h.step(delta(turn, "| Hill |\n| Ri"));
    assert_eq!(panel(&h), Some("| Road |\n\n| Hill |"));
    h.step(starts_over(turn));
    h.step(delta(turn, "| River |\n"));
    assert_eq!(panel(&h), Some("| Road |\n\n| River |"));

    // On the HUD's line, and kept back while nobody knows whether the words were for her.
    let mut h = muted();
    let turn = ask(&mut h, "when do we leave?");
    h.step(delta(turn, "Let me check that.\n\n"));
    called(&mut h, turn);
    h.step(delta(turn, "It is two. At f"));
    assert_eq!(h.hud_line(), Some("Let me check that. It is two."));
    h.step(starts_over(turn));
    h.step(delta(turn, "At four. "));
    assert_eq!(h.hud_line(), Some("Let me check that. At four."));
}

/// She says that she starts again only before words, and what the first one showed goes with it.
#[test]
fn an_answer_that_starts_over_with_nothing_to_say_or_to_show_leaves_nothing_of_the_first() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(delta(turn, "The sea is two miles away.\n---hud---\n| Road |\n| Ri"));
    assert_eq!(panel(&h), Some("| Road |"));
    h.step(starts_over(turn));
    assert_eq!(panel(&h), Some("| Road |"), "until the second one comes");
    assert!(said(&h.step(delta(turn, "It is"))).is_empty(), "no words yet");
    assert_eq!(panel(&h), None);
    assert_eq!(said(&h.step(done(turn))), [AGAIN, "It is"]);

    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(delta(turn, "The sea is two miles away. "));
    h.step(starts_over(turn));
    let mut effects = h.step(delta(turn, "...\n---hud---\n| Road |\n"));
    effects.extend(h.step(done(turn)));
    assert!(said(&effects).is_empty(), "{effects:?}");
    assert_eq!(panel(&h), Some("| Road |"));

    // One that the user closed does not come up again.
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, show me the rivers");
    h.step(delta(turn, "\n---hud---\n| Nile |\n"));
    h.step(Input::User(UserInput::Hud { input: HudInput::DismissPanel, physical: true }));
    h.step(starts_over(turn));
    h.step(delta(turn, "\n---hud---\n| Amazon |\n"));
    assert_eq!(panel(&h), None);
}

#[test]
fn an_answer_that_was_to_start_over_and_did_not_ends_as_it_broke_off() {
    let first = "The sea is two miles away. Take ";
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(delta(turn, first));
    h.step(starts_over(turn));
    assert_eq!(said(&fail_until_the_end(&mut h, turn).1), [ALL]);

    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(delta(turn, first));
    h.step(starts_over(turn));
    h.step(served(turn));
    assert!(said(&h.step(done(turn))).is_empty(), "the second one had no words");
}

/// A call can fail once part of the answer is safe, and the model goes on from there.
#[test]
fn an_answer_that_goes_on_after_a_failed_call_is_told_whole() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(delta(turn, "The sea is two miles away. Take "));
    h.step(offline(turn, 500));
    h.step(served(turn));
    assert_eq!(said(&h.step(delta(turn, "the river road. "))), ["Take the river road."]);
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
