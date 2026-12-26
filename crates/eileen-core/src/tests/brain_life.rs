//! The primary brain process's life through `Core::step`: a restart after an exit, the
//! backoff and its reset after a minute up, a turn that starts a primary that is down at once,
//! an exit before the first `Ready`, the exits that are not the primary's, and what the bus and
//! Eileen say of all this.

use eileen_contracts::bus::{BusEvent, FixAction, UserError, UserErrorKind};
use eileen_contracts::core_io::{Effect, Input, TimerId};
use eileen_contracts::harness::{AccountProblem, BrainCmd, BrainEvent, BrainExit, BrainSlot};
use eileen_contracts::ids::MonoTime;
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::{Cost, Route};

use super::{Harness, ask_brain, brain_turn, delta, events, spoken};

const START: Effect = Effect::Brain(BrainCmd::Start { slot: BrainSlot::Primary });

fn ready(instance: u32) -> Input {
    Input::Brain(BrainEvent::Ready {
        which: BrainSlot::Primary,
        instance,
        route: Route::CLAUDE,
        model: "claude-haiku-5-5".to_owned(),
    })
}

fn exited(which: BrainSlot, instance: u32) -> Input {
    Input::Brain(BrainEvent::Exited { which, instance, code: Some(1), reason: BrainExit::Other })
}

/// The primary, `instance`, is gone for `reason`.
fn gone(instance: u32, reason: BrainExit) -> Input {
    let which = BrainSlot::Primary;
    Input::Brain(BrainEvent::Exited { which, instance, code: None, reason })
}

/// What fixes a brain that is gone.
#[derive(Clone, Copy)]
enum Fix {
    /// The doctor's check of the `claude` CLI.
    Doctor,
    /// A page of the vendor's.
    Page(&'static str),
    /// Nothing that Eileen can open.
    Nothing,
}

/// Each reason that is an error, what Eileen says of it, and its fix.
const REASONS: [(BrainExit, &str, Fix); 10] = [
    (
        BrainExit::CliNotFound,
        "I can't find a Claude Code that I know how to start, so I can't answer: install it, or \
         update me if you have it, then start me again.",
        Fix::Doctor,
    ),
    (
        BrainExit::CliTooOld,
        "Claude Code is too old for me to use safely, so I can't answer: update it, then start \
         me again.",
        Fix::Doctor,
    ),
    (
        BrainExit::SignedOut,
        "Claude Code is not signed in, so I can't answer: sign in to it, then ask me again.",
        Fix::Doctor,
    ),
    (
        BrainExit::Account(AccountProblem::Unpaid),
        "Your Claude account has a bill to pay or no credit left, so I can't answer: settle that, \
         then ask me again.",
        Fix::Nothing,
    ),
    (
        BrainExit::Account(AccountProblem::OnHold),
        "Your Claude account is on hold, so I can't answer: settle that with Anthropic, or sign \
         in to Claude Code with another account, then ask me again.",
        Fix::Page("https://claude.ai/restricted"),
    ),
    (
        BrainExit::Account(AccountProblem::Unverified),
        "Your Claude account has to be verified first, so I can't answer: do that on Anthropic's \
         website, then ask me again.",
        Fix::Nothing,
    ),
    (
        BrainExit::Account(AccountProblem::SubscriptionOff),
        "Your organization does not let Claude Code use its plan, so I can't answer: ask its \
         administrator, or sign in to Claude Code with another account, then ask me again.",
        Fix::Nothing,
    ),
    (
        BrainExit::TimedOut,
        "Claude Code took too long to respond, so I am restarting it: ask me again in a moment.",
        Fix::Doctor,
    ),
    (
        BrainExit::BadSetting,
        "My settings name a brain I can't run, so I can't answer: change that setting, then start \
         me again.",
        Fix::Nothing,
    ),
    (
        BrainExit::Other,
        "The Claude session that answers your questions stopped, so I am restarting it: ask me \
         again in a moment.",
        Fix::Doctor,
    ),
];

/// What Eileen says aloud in `effects`.
fn said(effects: &[Effect]) -> Vec<String> {
    spoken(effects).into_iter().flat_map(|(_, clauses)| clauses).collect()
}

/// The errors the bus gets in `effects`.
fn errors(effects: &[Effect]) -> Vec<&UserError> {
    events(effects)
        .into_iter()
        .filter_map(|event| if let BusEvent::UserError(error) = event { Some(error) } else { None })
        .collect()
}

/// The timer set in `effects`, with when it fires in ms of virtual time.
fn timer(effects: &[Effect]) -> Option<(TimerId, u64)> {
    effects.iter().find_map(|effect| {
        if let Effect::SetTimer { id, at: MonoTime(at) } = effect {
            Some((*id, at / 1_000_000))
        } else {
            None
        }
    })
}

/// Lets time pass to `at_ms` and fires the timer `id`.
fn fire(h: &mut Harness, id: TimerId, at_ms: u64) -> Vec<Effect> {
    h.now_ms = at_ms;
    h.step(Input::Timer(id))
}

/// A harness whose primary, instance 1, is ready.
fn up() -> Harness {
    let mut h = Harness::new();
    h.step(ready(1));
    h
}

#[test]
fn an_exit_starts_the_primary_again_after_a_second() {
    let mut h = up();
    h.now_ms = 5_000;
    let effects = h.step(exited(BrainSlot::Primary, 1));
    assert!(!effects.contains(&START), "not at once: {effects:?}");
    let (restart, at) = timer(&effects).expect("a backoff step");
    assert_eq!(at, 6_000, "the first step is a second");
    let effects = fire(&mut h, restart, 6_000);
    assert_eq!(effects, [START], "started again");
    h.step(ready(2));
    let turn = ask_brain(&mut h, "Eileen, what is a river");
    assert!(h.step(delta(turn, "Late words. ")).is_empty(), "the old instance is not heard");
    let text = Untrusted::new("Water that flows.".to_owned());
    let mut effects = h.step(Input::Brain(BrainEvent::TextDelta { instance: 2, turn, text }));
    effects.extend(h.step(Input::Brain(BrainEvent::TurnDone {
        instance: 2,
        turn,
        cost: Cost::default(),
        context_tokens: 0,
        is_error: false,
    })));
    assert_eq!(said(&effects), ["Water that flows."], "the new instance answers");
}

#[test]
fn the_backoff_doubles_while_it_keeps_exiting_and_starts_over_after_a_minute_up() {
    let mut h = up();
    let mut steps = Vec::new();
    for instance in 1..=8 {
        let down = h.now_ms;
        let effects = h.step(exited(BrainSlot::Primary, instance));
        let (restart, at) = timer(&effects).expect("a backoff step");
        steps.push((at - down) / 1_000);
        fire(&mut h, restart, at);
        // Ready at once, then exits again a second later.
        h.step(ready(instance + 1));
        h.now_ms += 1_000;
    }
    assert_eq!(steps, [1, 2, 4, 8, 16, 32, 60, 60], "1 s doubling to 60 s");
    h.now_ms += 60_000;
    let down = h.now_ms;
    let effects = h.step(exited(BrainSlot::Primary, 9));
    let (_, at) = timer(&effects).expect("a backoff step");
    assert_eq!(at - down, 1_000, "a minute up starts the steps over");
}

#[test]
fn a_turn_while_the_primary_is_down_starts_it_at_once_and_waits_for_it() {
    let mut h = up();
    let effects = h.step(exited(BrainSlot::Primary, 1));
    let (restart, at) = timer(&effects).expect("a backoff step");
    h.wait(200);
    let effects = h.say("Eileen, what is a river");
    let start = effects.iter().position(|effect| *effect == START).expect("started now");
    let sent =
        effects.iter().position(|effect| matches!(effect, Effect::Brain(BrainCmd::Turn { .. })));
    assert!(sent.is_some_and(|sent| start < sent), "the start goes before the turn: {effects:?}");
    assert!(
        effects.iter().any(|effect| matches!(effect, Effect::CancelTimer(id) if *id == restart)),
        "the backoff step is cancelled: {effects:?}"
    );
    let effects = fire(&mut h, restart, at);
    assert!(effects.is_empty(), "a late step starts nothing more: {effects:?}");
    let turn = brain_turn(&h.say("Eileen, and a lake")).map(|(turn, _)| turn);
    assert!(turn.is_some(), "turns go on while it starts");
    assert!(!h.say("Eileen, and a pond").contains(&START), "started once");
}

#[test]
fn an_exit_before_the_first_ready_counts_and_one_turn_is_ended() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, what is a river");
    let effects = h.step(exited(BrainSlot::Primary, 1));
    assert!(timer(&effects).is_some(), "a restart is set: {effects:?}");
    assert_eq!(said(&effects).len(), 1, "the turn in flight ends: {effects:?}");
    let again = h.step(exited(BrainSlot::Primary, 1));
    assert!(timer(&again).is_none(), "an exit already counted sets nothing: {again:?}");
    assert!(h.step(delta(turn, "late")).is_empty(), "the ended turn takes no more text");
}

#[test]
fn exits_that_are_not_the_primary_s_start_nothing() {
    let mut h = up();
    for input in
        [exited(BrainSlot::Spare, 2), exited(BrainSlot::Fallback, 3), exited(BrainSlot::Primary, 7)]
    {
        let effects = h.step(input);
        assert!(timer(&effects).is_none() && !effects.contains(&START), "{effects:?}");
    }
    // Before the first `Ready` no instance is known, so only the slot tells them apart.
    let mut h = Harness::new();
    for input in [exited(BrainSlot::Spare, 1), exited(BrainSlot::Fallback, 1)] {
        let effects = h.step(input);
        assert!(timer(&effects).is_none() && !effects.contains(&START), "{effects:?}");
    }
}

#[test]
fn a_question_hears_why_the_brain_can_not_answer_it() {
    for (reason, sentence, _) in REASONS {
        // Before the first `Ready`, and with a brain that was up when it was asked.
        for mut h in [Harness::new(), up()] {
            let turn = ask_brain(&mut h, "Eileen, what is a river");
            let effects = h.step(gone(1, reason));
            assert_eq!(said(&effects), [sentence], "{reason:?}");
            assert!(h.step(delta(turn, "late")).is_empty(), "the turn is over");
        }
    }
    // An answer that had begun is not followed by the reason, which the bus still gives.
    let mut h = up();
    let turn = ask_brain(&mut h, "Eileen, what is a river");
    assert_eq!(said(&h.step(delta(turn, "Water that flows. "))), ["Water that flows."]);
    let effects = h.step(gone(1, BrainExit::TimedOut));
    assert!(said(&effects).is_empty(), "{effects:?}");
    assert_eq!(errors(&effects).len(), 1, "{effects:?}");
}

#[test]
fn each_reason_has_its_sentence_and_the_check_that_can_tell_more() {
    for (reason, sentence, fix) in REASONS {
        let mut h = up();
        let effects = h.step(gone(1, reason));
        let fix = match fix {
            Fix::Doctor => Some(FixAction::Doctor { area: "claude".to_owned() }),
            Fix::Page(uri) => Some(FixAction::OpenUri { uri: uri.to_owned() }),
            Fix::Nothing => None,
        };
        let error =
            UserError { kind: UserErrorKind::BrainStopped, sentence: sentence.to_owned(), fix };
        assert_eq!(errors(&effects), [&error], "{reason:?}");
        assert!(said(&effects).is_empty(), "nobody asked: {effects:?}");
    }
}

#[test]
fn an_exit_the_core_ordered_is_no_error_and_still_leaves_no_one_without_a_brain() {
    let mut h = up();
    let effects = h.step(gone(1, BrainExit::Ordered));
    assert!(errors(&effects).is_empty(), "{effects:?}");
    let (restart, at) = timer(&effects).expect("a backoff step");
    assert_eq!(fire(&mut h, restart, at), [START]);
    // A question it held has no answer and no error to give.
    let mut h = up();
    ask_brain(&mut h, "Eileen, what is a river");
    let effects = h.step(gone(1, BrainExit::Ordered));
    assert_eq!(said(&effects), ["Sorry, I could not get an answer to that."]);
    assert!(errors(&effects).is_empty(), "{effects:?}");
}

/// What the bus says of the primary: the models of its `BrainReady`s, and "stopped" for each
/// `UserError` that says it stopped.
fn told(effects: &[Effect]) -> Vec<&str> {
    let told = events(effects).into_iter().filter_map(|event| {
        if let BusEvent::BrainReady { model } = event {
            return Some(model.as_str());
        }
        let BusEvent::UserError(UserError { kind, .. }) = event else { return None };
        assert_eq!(*kind, UserErrorKind::BrainStopped);
        Some("stopped")
    });
    told.collect()
}

#[test]
fn the_bus_says_when_the_brain_is_ready_and_when_it_stops() {
    let mut h = Harness::new();
    assert_eq!(told(&h.step(ready(1))), ["claude-haiku-5-5"]);
    assert!(told(&h.step(ready(1))).is_empty(), "said once");
    let effects = h.step(exited(BrainSlot::Primary, 1));
    assert_eq!(told(&effects), ["stopped"]);
    let (restart, at) = timer(&effects).expect("a backoff step");
    assert!(told(&fire(&mut h, restart, at)).is_empty(), "a start is not ready yet");
    assert_eq!(told(&h.step(ready(2))), ["claude-haiku-5-5"], "ready again");
    // Ready and gone again within the minute: the last word would otherwise be that it is ready.
    assert_eq!(told(&h.step(exited(BrainSlot::Primary, 2))), ["stopped"]);
}

#[test]
fn a_brain_that_never_gets_ready_is_said_to_have_stopped_once() {
    let mut h = Harness::new();
    let mut said = Vec::new();
    for _ in 0..5 {
        let effects = h.step(exited(BrainSlot::Primary, 1));
        said.extend(told(&effects).into_iter().map(str::to_owned));
        let (restart, at) = timer(&effects).expect("a backoff step");
        fire(&mut h, restart, at);
    }
    assert_eq!(said, ["stopped"], "not at each of its retries");
}

#[test]
fn a_brain_that_never_gets_ready_is_told_again_when_the_reason_changes() {
    let mut h = Harness::new();
    let mut heard = Vec::new();
    // The CLI answers too slowly, then its update takes the old one away.
    let slow = BrainExit::TimedOut;
    let missing = BrainExit::CliNotFound;
    for reason in [slow, slow, missing, missing, slow] {
        let effects = h.step(gone(1, reason));
        heard.push(errors(&effects).len());
        let (restart, at) = timer(&effects).expect("a backoff step");
        fire(&mut h, restart, at);
    }
    assert_eq!(heard, [1, 0, 1, 0, 1], "each change, and no retry of the same");
    // The bus has said it is ready since, so the same reason is news again.
    h.step(ready(2));
    assert_eq!(errors(&h.step(gone(2, slow))).len(), 1);
}

#[test]
fn a_brain_down_since_the_bus_said_it_is_ready_is_always_told() {
    let slow = BrainExit::TimedOut;
    let mut h = up();
    assert_eq!(errors(&h.step(gone(1, slow))).len(), 1);
    h.step(ready(2));
    // The core ends that one, which is no error, and the next never gets ready.
    let effects = h.step(gone(2, BrainExit::Ordered));
    assert!(errors(&effects).is_empty(), "{effects:?}");
    let (restart, at) = timer(&effects).expect("a backoff step");
    fire(&mut h, restart, at);
    let effects = h.step(gone(3, slow));
    assert_eq!(errors(&effects).len(), 1, "the bus had last that it is ready: {effects:?}");
}

#[test]
fn a_process_that_is_not_the_primary_says_nothing_on_the_bus() {
    let mut h = Harness::new();
    let spare = BrainEvent::Ready {
        which: BrainSlot::Spare,
        instance: 7,
        route: Route::CLAUDE,
        model: "claude-haiku-5-5".to_owned(),
    };
    assert_eq!(events(&h.step(Input::Brain(spare))), Vec::<&BusEvent>::new());
    assert_eq!(events(&h.step(exited(BrainSlot::Spare, 7))), Vec::<&BusEvent>::new());
}
