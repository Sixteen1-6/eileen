use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use eileen_contracts::harness::{BrainEvent, BrainSlot, SessionSpec};
use eileen_contracts::ids::TurnId;
use eileen_contracts::jobs::Cost;
use eileen_trace::Redactor;

use super::{BrainStart, ClaudeBrain, MAX_UNREAD_EXITS, MAX_WAITING_TURNS, Turns};
use crate::session::tests::{brain as brain_spec, coding_worker};
use crate::{BrainBackend as _, DriverError, HarnessConfig};

/// The output of a future that answers without waiting, as every refusal before a spawn does.
fn at_once<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    match future.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("a refusal answers at once"),
    }
}

fn turn(n: u128) -> TurnId {
    TurnId::from_parts(1_700_000_000_000, n)
}

/// Starts instance `instance` of the spare from `spec` on a backend whose CLI was never
/// located, so every start ends before a spawn.
fn start(brain: &mut ClaudeBrain, spec: SessionSpec, instance: u32) -> Result<(), DriverError> {
    let start = BrainStart { spec, which: BrainSlot::Spare, instance };
    at_once(brain.start(start, &Arc::new(Redactor::new())))
}

fn exited(instance: u32) -> BrainEvent {
    BrainEvent::Exited { which: BrainSlot::Spare, instance, code: None }
}

#[test]
fn an_init_starts_the_oldest_waiting_turn_and_a_result_ends_it() {
    let mut turns = Turns::default();
    turns.sent(turn(1));
    assert_eq!(turns.current(), None, "a turn written is not in progress before its init");
    turns.began();
    assert_eq!(turns.current(), Some(turn(1)), "the init starts it");
    turns.sent(turn(2));
    assert_eq!(turns.current(), Some(turn(1)), "a turn written behind it waits");
    assert_eq!(turns.ended(), Some(turn(1)), "the result ends the turn in progress");
    assert_eq!(turns.current(), None, "what the CLI writes between turns belongs to none");
    assert_eq!(turns.ended(), None, "a second result ends nothing");
    turns.began();
    assert_eq!(turns.ended(), Some(turn(2)), "the next init starts the next turn");
}

#[test]
fn a_turn_cut_short_without_a_result_does_not_name_the_next_turns_text() {
    let mut turns = Turns::default();
    turns.sent(turn(1));
    turns.began();
    // Interrupted: the steer's turn is written, and the CLI writes its init with no `result`
    // for the first turn.
    turns.sent(turn(2));
    turns.began();
    assert_eq!(turns.current(), Some(turn(2)), "text after the second init is the second turn's");
    assert_eq!(turns.ended(), Some(turn(2)), "and so is the result");
    turns.began();
    assert_eq!(turns.current(), None, "an init with no turn waiting starts none");
}

/// What happens today if the CLI answers a steer inside the turn it interrupts, writing no init
/// for it: the steer's id stays waiting, and the next turn's text carries it. The core drops
/// text whose turn is not the live one, so that turn is never heard.
// FIXME(#5): acceptance 3's owner-run interrupt check records what the CLI writes for a steer;
// if it folds the steer into the running turn, tie each turn to its own init or result.
#[test]
fn a_steer_answered_without_an_init_of_its_own_shifts_the_later_turns_ids() {
    let mut turns = Turns::default();
    turns.sent(turn(1));
    turns.began();
    turns.sent(turn(2));
    assert_eq!(turns.ended(), Some(turn(1)), "the steer answered inside the first turn");
    turns.sent(turn(3));
    turns.began();
    assert_eq!(turns.current(), Some(turn(2)), "the third turn's text carries the steer's id");
}

#[test]
fn only_so_many_turns_wait_for_their_init() {
    let mut turns = Turns::default();
    for n in 0..MAX_WAITING_TURNS {
        assert!(turns.has_room(), "room for turn {n}");
        turns.sent(turn(u128::try_from(n).unwrap()));
    }
    assert!(!turns.has_room(), "full at the cap");
    turns.began();
    assert!(turns.has_room(), "an init makes room");
}

#[test]
fn a_spec_without_the_brain_toolset_is_refused_and_its_instance_exits() {
    let mut brain = ClaudeBrain::new(HarnessConfig::default());
    assert_eq!(start(&mut brain, coding_worker(), 4), Err(DriverError::NotABrain), "a worker's");
    assert_eq!(at_once(brain.next_event()), Some(exited(4)), "the instance never ran");
    assert_eq!(at_once(brain.next_event()), None, "and gives nothing else");
    let message = "What time is it?".to_owned();
    assert_eq!(at_once(brain.turn(turn(1), message)), Err(DriverError::NoSession), "no turn");
}

#[test]
fn a_spec_refused_before_a_spawn_leaves_the_earlier_instances_events_unread() {
    let mut brain = ClaudeBrain::new(HarnessConfig::default());
    let done = BrainEvent::TurnDone {
        instance: 1,
        turn: turn(1),
        cost: Cost::default(),
        context_tokens: 0,
        is_error: false,
    };
    brain.pending.extend([done.clone(), exited(1)]);
    assert_eq!(start(&mut brain, coding_worker(), 2), Err(DriverError::NotABrain), "refused");
    assert_eq!(at_once(brain.next_event()), Some(done), "the earlier turn's end is still given");
    assert_eq!(at_once(brain.next_event()), Some(exited(1)), "then the earlier exit");
    assert_eq!(at_once(brain.next_event()), Some(exited(2)), "then the refused instance's");
}

#[test]
fn a_brain_whose_cli_was_never_located_exits_without_a_spawn() {
    let mut brain = ClaudeBrain::new(HarnessConfig::default());
    assert_eq!(start(&mut brain, brain_spec(), 1), Err(DriverError::NoExecutable), "no CLI");
    assert_eq!(at_once(brain.next_event()), Some(exited(1)), "a failed start is an exit");
    let mut asks_for_more = brain_spec();
    asks_for_more.memory_limit_mb = Some(512);
    let refused = Err(DriverError::Unsupported { command: "a job memory limit" });
    assert_eq!(start(&mut brain, asks_for_more, 2), refused, "never run without its limit");
    assert_eq!(at_once(brain.next_event()), Some(exited(2)), "that instance exits too");
}

#[test]
fn the_exits_of_earlier_instances_stay_until_read_and_then_refuse_another_start() {
    let mut brain = ClaudeBrain::new(HarnessConfig::default());
    let instances: Vec<u32> = (1..=u32::try_from(MAX_UNREAD_EXITS).unwrap()).collect();
    for &instance in &instances {
        assert_eq!(start(&mut brain, brain_spec(), instance), Err(DriverError::NoExecutable));
    }
    assert_eq!(start(&mut brain, brain_spec(), 9), Err(DriverError::ExitsUnread), "none read");
    for &instance in &instances {
        assert_eq!(at_once(brain.next_event()), Some(exited(instance)), "each exit, in order");
    }
    assert_eq!(at_once(brain.next_event()), None, "the refused start left no exit");
    assert_eq!(start(&mut brain, brain_spec(), 9), Err(DriverError::NoExecutable), "room again");
}
