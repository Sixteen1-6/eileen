//! The thread with a scripted decoder behind it, on a real thread ([`rig`]).

mod rig;

use std::pin::pin;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::task::{Context, Wake, Waker};
use std::time::Duration;

use eileen_contracts::speech::LanguageSupport;
use eileen_trace::names;
use eileen_trace::test_support::capture;

use super::{CALL_MAX, Queue, Stream, WAITING_MAX};
use crate::lane::Unfit;
use crate::listen::{Heard, Recognizer as _};
use rig::{
    Call, Go, Rig, awaited, block_on, dropped, failing, flush, give, ready, says, whole, window,
};

#[test]
fn a_turn_that_has_settled_ends_at_once_and_at_no_cost() {
    let rig = Rig::new();
    let (mut asr, mut other) = (rig.asr.stream(0), rig.asr.stream(1));
    give(&mut asr, [1, 2]);
    rig.through(&[window([1]), window([1, 2])]);
    rig.partial(&mut asr, "1", false);
    asr.settle();
    rig.stands_at(&flush([1, 2]));
    assert_eq!(rig.states(), 2, "it settles a copy");
    // Another finds nothing left to do.
    asr.settle();
    rig.go(Go::On);
    rig.through(&[flush([1, 2])]);
    rig.partial(&mut asr, "1 2", true);
    assert_eq!(rig.states(), 1, "the copy goes before the words are out");
    assert_eq!(ready(asr.finish()), whole("1 2"));
    give(&mut other, [9]);
    rig.stands_at(&window([9]));
    assert_eq!(rig.states(), 1, "between turns a source has none");
    // The next turn is new from its first window, and so is its partial.
    give(&mut asr, [3]);
    assert!(says(&mut asr, "", false));
    rig.go(Go::On);
    rig.through(&[window([3])]);
    assert_eq!(rig.end(), [dropped()]);
}

#[test]
fn a_turn_that_ends_behind_its_windows_is_decoded_first_and_flushed_once() {
    let rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    give(&mut asr, [1]);
    rig.stands_at(&window([1]));
    give(&mut asr, [2]);
    asr.settle();
    let words = awaited(asr.finish());
    rig.go(Go::On);
    rig.through(&[window([1, 2])]);
    rig.stands_at(&flush([1, 2]));
    assert_eq!(rig.states(), 1, "no copy, since the turn does not go on");
    rig.go(Go::On);
    rig.through(&[flush([1, 2])]);
    assert_eq!(words.blocking_recv(), Ok(whole("1 2")));
    assert_eq!(rig.end(), [dropped()]);
}

#[test]
fn a_turn_that_ends_while_it_settles_is_flushed_once_and_loses_no_word() {
    let rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    give(&mut asr, [1, 2]);
    rig.through(&[window([1]), window([1, 2])]);
    asr.settle();
    rig.stands_at(&flush([1, 2]));
    let words = awaited(asr.finish());
    // The next turn's first window waits too, behind the end, and takes nothing from it.
    give(&mut asr, [3]);
    rig.go(Go::On);
    rig.through(&[flush([1, 2])]);
    assert_eq!(words.blocking_recv(), Ok(whole("1 2")));
    rig.through(&[window([3])]);
    assert_eq!(rig.end(), [dropped()], "what the settle found was the final");
}

#[test]
fn a_settle_gives_way_to_more_speech_which_goes_on_without_the_padding() {
    let rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    give(&mut asr, [1]);
    rig.through(&[window([1])]);
    asr.settle();
    rig.stands_at(&flush([1]));
    give(&mut asr, [2]);
    rig.go(Go::On);
    // Not the second run of the flush.
    rig.stands_at(&window([1, 2]));
    assert_eq!(rig.states(), 1, "the copy is gone");
    rig.go(Go::On);
    rig.partial(&mut asr, "1", false);
    let words = awaited(asr.finish());
    rig.through(&[flush([1, 2]), flush([1, 2])]);
    assert_eq!(words.blocking_recv(), Ok(whole("1 2")));
}

#[test]
fn settled_words_stand_until_more_speech_has_new_ones() {
    let rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    give(&mut asr, [1, 2]);
    asr.settle();
    rig.through(&[window([1]), window([1, 2]), flush([1, 2]), flush([1, 2])]);
    rig.partial(&mut asr, "1 2", true);
    assert!(!asr.partial().stable, "the speaker may go on, and the words with them");
    give(&mut asr, [3]);
    assert!(says(&mut asr, "1 2", false), "it lacks a window");
    rig.through(&[window([1, 2, 3])]);
    give(&mut asr, [4]);
    rig.stands_at(&window([1, 2, 3, 4]));
    assert!(says(&mut asr, "1 2", false));
    rig.go(Go::On);
    rig.partial(&mut asr, "1 2 3", false);
    asr.settle();
    rig.through(&[flush([1, 2, 3, 4]), flush([1, 2, 3, 4])]);
    rig.partial(&mut asr, "1 2 3 4", true);
    assert_eq!(ready(asr.finish()), whole("1 2 3 4"));
}

#[test]
fn a_full_queue_ends_only_the_turn_that_finds_it_full() {
    let mut rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    give(&mut asr, [1]);
    rig.stands_at(&window([1]));
    let before = awaited(asr.finish());
    let ((), log) = capture(|| {
        // One place is the last turn's end.
        give(&mut asr, (0..WAITING_MAX - 1).map(|_| 2));
        assert_eq!(rig.asr.queue.lock().microphone.len(), WAITING_MAX);
        give(&mut asr, [2, 2]);
        asr.settle();
    });
    assert_eq!(log.events_named(names::CHANNEL_FULL).len(), 1, "one turn, one line");
    assert!(says(&mut asr, "", false), "so the turn waits out its silence");
    assert_eq!(ready(asr.finish()), Heard::default());
    give(&mut asr, [3]);
    let after = awaited(asr.finish());
    assert_eq!(rig.asr.fit(), Ok(()));
    rig.go(Go::On);
    rig.free();
    assert_eq!(before.blocking_recv(), Ok(whole("1")));
    assert_eq!(after.blocking_recv(), Ok(whole("3")));
    let rest = [flush([1]), flush([1]), window([3]), flush([3]), flush([3]), dropped()];
    assert_eq!(rig.end(), rest, "nothing is decoded of a turn that is lost");
}

#[test]
fn a_settle_that_finds_no_room_costs_the_turn_nothing() {
    let rig = Rig::new();
    let (mut asr, mut other) = (rig.asr.stream(0), rig.asr.stream(1));
    give(&mut other, [9]);
    rig.stands_at(&window([9]));
    give(&mut asr, [1]);
    give(&mut other, (1..WAITING_MAX).map(|_| 9));
    asr.settle();
    other.reset();
    let words = awaited(asr.finish());
    rig.go(Go::On);
    rig.through(&[window([1]), flush([1]), flush([1])]);
    assert_eq!(words.blocking_recv(), Ok(whole("1")));
}

#[test]
fn a_replay_of_three_minutes_waits_whole_and_no_pause_in_it_settles() {
    let mut rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    give(&mut asr, [0]);
    rig.stands_at(&window([0]));
    // 45 turns of 4 s with a pause in each, all of it before the first window is decoded.
    let mut finals = vec![awaited(asr.finish())];
    for turn in 1..=45 {
        give(&mut asr, (0..62).map(|_| turn));
        asr.settle();
        give(&mut asr, (0..63).map(|_| turn));
        finals.push(awaited(asr.finish()));
    }
    rig.go(Go::On);
    rig.free();
    for (turn, words) in finals.into_iter().enumerate() {
        let text = vec![turn.to_string(); if turn == 0 { 1 } else { 125 }].join(" ");
        assert_eq!(words.blocking_recv(), Ok(whole(&text)));
    }
    let calls = rig.end();
    let flushes = calls.iter().filter(|call| matches!(call, Call::Flush(_))).count();
    assert_eq!((calls.len() - flushes, flushes), (5_625 + 1, 46 * 2));
}

#[test]
fn an_error_costs_its_turn_the_words_and_no_other_turn() {
    // It fails in the window after a settle, in the settle, and in the final's second run.
    for fails_in in 0..3 {
        let rig = Rig::new();
        let mut asr = rig.asr.stream(0);
        give(&mut asr, [1, 2]);
        rig.through(&[window([1]), window([1, 2])]);
        let words = if fails_in == 2 {
            let words = awaited(asr.finish());
            rig.through(&[flush([1, 2])]);
            rig.stands_at(&flush([1, 2]));
            rig.go(Go::Fail);
            words
        } else {
            asr.settle();
            if fails_in == 0 {
                rig.through(&[flush([1, 2]), flush([1, 2])]);
                rig.partial(&mut asr, "1 2", true);
                give(&mut asr, [3]);
                rig.stands_at(&window([1, 2, 3]));
            } else {
                rig.stands_at(&flush([1, 2]));
            }
            give(&mut asr, [4]);
            asr.settle();
            rig.go(Go::Fail);
            // Nothing more of the turn is decoded.
            awaited(asr.finish())
        };
        assert_eq!(words.blocking_recv(), Ok(Heard::default()), "{fails_in}");
        assert_eq!(rig.asr.fit(), Ok(()));
        give(&mut asr, [5]);
        asr.settle();
        rig.through(&[window([5]), flush([5]), flush([5])]);
        rig.partial(&mut asr, "5", true);
        assert_eq!(ready(asr.finish()), whole("5"), "{fails_in}");
        assert_eq!(rig.end(), [dropped()]);
    }
}

/// The final of a turn of one window that the decoder fails on.
fn failed_turn(rig: &Rig, asr: &mut Stream) -> Option<Heard> {
    give(asr, [1]);
    rig.stands_at(&window([1]));
    let words = awaited(asr.finish());
    rig.go(Go::Fail);
    words.blocking_recv().ok()
}

#[test]
fn three_failed_turns_in_a_row_are_a_broken_decoder() {
    let rig = Rig::new();
    let (mut asr, mut other) = (rig.asr.stream(0), rig.asr.stream(3));
    for _ in 0..2 {
        assert_eq!(failed_turn(&rig, &mut asr), Some(Heard::default()));
    }
    assert_eq!(rig.asr.fit(), Ok(()));
    // A window that is taken in proves nothing: the model may not have run on it. A turn decoded
    // to its end does, here one of a source of its own and once by a settle, once by its end.
    for settles in [true, false] {
        give(&mut other, [2]);
        rig.through(&[window([2])]);
        if settles {
            other.settle();
            rig.through(&[flush([2]), flush([2])]);
            rig.partial(&mut other, "2", true);
            ready(other.finish());
        } else {
            let words = awaited(other.finish());
            rig.through(&[flush([2]), flush([2])]);
            words.blocking_recv().unwrap();
        }
        for _ in 0..2 {
            failed_turn(&rig, &mut asr);
        }
        assert_eq!(rig.asr.fit(), Ok(()));
    }
    give(&mut other, [2]);
    rig.through(&[window([2])]);
    assert_eq!(failed_turn(&rig, &mut asr), None, "closed, so nobody takes it for silence");
    let why = "3 turns in a row failed, the last with: no memory";
    assert_eq!(rig.asr.fit(), failing(why));
    // The thread is over, with the turn that was open.
    give(&mut other, [3]);
    assert_eq!(ready(other.finish()), Heard::default());
    assert_eq!(rig.calls.recv(), Ok(dropped()));
    assert_eq!(rig.asr.fit(), failing(why), "the reason stands");
}

/// Tells the test, at the very moment an answer comes or can come no more, what the queue says of
/// the thread.
struct AtAnswer(Arc<Queue>, SyncSender<Option<String>>);

impl Wake for AtAnswer {
    fn wake(self: Arc<Self>) {
        self.1.send(self.0.lock().over.clone()).unwrap();
    }
}

#[test]
fn no_final_is_answered_or_closed_before_the_thread_says_it_is_broken() {
    for (how, why) in [(Go::Fail, "3 turns in a row failed"), (Go::Panic, "its thread is gone")] {
        let rig = Rig::new();
        let mut asr = rig.asr.stream(0);
        for _ in 0..2 {
            failed_turn(&rig, &mut asr);
        }
        give(&mut asr, [1]);
        rig.through(&[window([1])]);
        let mut finals = vec![awaited(asr.finish())];
        rig.stands_at(&flush([1]));
        // One is being answered, and one waits.
        give(&mut asr, [2]);
        finals.push(awaited(asr.finish()));
        let (said, at_answer) = sync_channel(2);
        let waker = Waker::from(Arc::new(AtAnswer(Arc::clone(&rig.asr.queue), said)));
        for words in &mut finals {
            assert!(pin!(words).poll(&mut Context::from_waker(&waker)).is_pending());
        }
        rig.go(how);
        for _ in 0..2 {
            let over = at_answer.recv().unwrap();
            assert!(over.as_ref().is_some_and(|over| over.starts_with(why)), "{over:?}");
        }
        assert_eq!(rig.calls.recv(), Ok(dropped()), "{how:?}");
    }
}

#[test]
fn a_thread_that_dies_rings_and_every_later_turn_is_without_words() {
    let rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    give(&mut asr, [1]);
    rig.stands_at(&window([1]));
    rig.go(Go::Panic);
    rig.rung();
    assert_eq!(rig.asr.fit(), failing("its thread is gone"));
    give(&mut asr, [2]);
    asr.settle();
    assert_eq!(ready(asr.finish()), Heard::default());
    asr.reset();
    block_on(rig.asr.ended());
}

#[test]
fn a_call_of_over_30_s_is_stuck_until_it_comes_back() {
    let rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    give(&mut asr, [1, 2]);
    rig.stands_at(&window([1]));
    rig.clock.advance(CALL_MAX);
    assert_eq!((CALL_MAX.as_secs(), rig.asr.fit()), (30, Ok(())));
    rig.clock.advance(Duration::from_nanos(1));
    assert_eq!(rig.asr.fit(), Err(Unfit::Stuck { engine: "speech recognition" }));
    rig.go(Go::On);
    // The next call has its own time, however long its window has waited.
    rig.stands_at(&window([1, 2]));
    assert_eq!(rig.asr.fit(), Ok(()));
    rig.go(Go::On);
    for settle in [true, false] {
        let words = if settle {
            asr.settle();
            None
        } else {
            give(&mut asr, [3]);
            rig.through(&[window([1, 2, 3])]);
            Some(awaited(asr.finish()))
        };
        let call = if settle { flush([1, 2]) } else { flush([1, 2, 3]) };
        rig.stands_at(&call);
        rig.clock.advance(CALL_MAX + Duration::from_nanos(1));
        assert_eq!(rig.asr.fit(), Err(Unfit::Stuck { engine: "speech recognition" }));
        rig.go(Go::On);
        rig.through(&[call]);
        words.map_or_else(
            || rig.partial(&mut asr, "1 2", true),
            |words| assert_eq!(words.blocking_recv(), Ok(whole("1 2 3"))),
        );
        assert_eq!(rig.asr.fit(), Ok(()), "a call that came back is forgiven");
    }
}

#[test]
fn a_final_nobody_waits_for_is_not_decoded_to_its_end() {
    let rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    // Given up while it waits, as it is decoded, and as a settle does its work.
    give(&mut asr, [1]);
    rig.stands_at(&window([1]));
    drop(asr.finish());
    give(&mut asr, [2]);
    rig.go(Go::On);
    rig.through(&[window([2])]);
    let words = asr.finish();
    rig.stands_at(&flush([2]));
    drop(words);
    give(&mut asr, [3]);
    rig.go(Go::On);
    rig.through(&[window([3])]);
    asr.settle();
    rig.stands_at(&flush([3]));
    drop(asr.finish());
    give(&mut asr, [4]);
    rig.go(Go::On);
    rig.through(&[window([4])]);
    let words = awaited(asr.finish());
    rig.through(&[flush([4]), flush([4])]);
    assert_eq!(words.blocking_recv(), Ok(whole("4")));
    assert_eq!(rig.end(), [dropped()]);
}

#[test]
fn a_final_nobody_waits_for_takes_the_windows_that_wait_with_it() {
    let rig = Rig::new();
    let mut asr = rig.asr.stream(7);
    give(&mut asr, [1]);
    rig.stands_at(&window([1]));
    give(&mut asr, [1, 1]);
    drop(asr.finish());
    give(&mut asr, [2]);
    rig.go(Go::On);
    rig.stands_at(&window([2]));
    assert_eq!(rig.states(), 1, "the state of the turn nobody wants is gone");
    assert_eq!(rig.end(), [dropped()]);
}

#[test]
fn a_lost_turn_does_not_settle() {
    let rig = Rig::new();
    let (mut asr, mut other) = (rig.asr.stream(0), rig.asr.stream(1));
    give(&mut other, [1]);
    rig.through(&[window([1])]);
    give(&mut asr, [5]);
    rig.stands_at(&window([5]));
    give(&mut asr, (0..WAITING_MAX).map(|_| 5));
    // No room for its window, nor for the end of its state.
    give(&mut other, [2]);
    asr.reset();
    other.settle();
    assert_eq!(ready(other.finish()), Heard::default());
    // Behind the settle, so that it has run once this does.
    let mut tablet = rig.asr.stream(2);
    give(&mut tablet, [3]);
    rig.go(Go::On);
    rig.stands_at(&window([3]));
    assert_eq!(rig.end(), [dropped()], "nothing is decoded of a turn that is lost");
}

#[test]
fn a_source_that_goes_takes_its_turn_with_it() {
    let rig = Rig::new();
    let (mut phone, mut tablet) = (rig.asr.stream(7), rig.asr.stream(2));
    give(&mut phone, [1]);
    rig.stands_at(&window([1]));
    give(&mut phone, [1, 1]);
    drop(phone);
    assert!(!rig.asr.queue.lock().partials.contains_key(&7));
    give(&mut tablet, [9]);
    rig.go(Go::On);
    rig.stands_at(&window([9]));
    assert_eq!(rig.states(), 1, "only the tablet's");
    assert_eq!(rig.end(), [dropped()]);
}

#[test]
fn a_stream_that_goes_leaves_the_turn_of_the_one_that_replaced_it() {
    let rig = Rig::new();
    let (mut old, mut new, mut tablet) = (rig.asr.stream(7), rig.asr.stream(7), rig.asr.stream(2));
    give(&mut new, [5]);
    rig.through(&[window([5])]);
    // What the old one still sends is of a turn older than the open one.
    give(&mut old, [1]);
    old.settle();
    give(&mut tablet, [9]);
    rig.through(&[window([9])]);
    let words = awaited(old.finish());
    drop(old);
    give(&mut tablet, [10]);
    rig.stands_at(&window([9, 10]));
    assert_eq!(rig.states(), 2, "the new one's and the tablet's");
    assert_eq!(words.blocking_recv(), Ok(Heard::default()), "its turn was lost");
    rig.go(Go::On);
    give(&mut new, [6]);
    rig.through(&[window([5, 6])]);
}

#[test]
fn a_new_stream_of_a_source_starts_a_turn_of_its_own() {
    let rig = Rig::new();
    let mut old = rig.asr.stream(7);
    give(&mut old, [1]);
    rig.through(&[window([1])]);
    let (mut new, mut tablet) = (rig.asr.stream(7), rig.asr.stream(2));
    give(&mut new, [5]);
    rig.stands_at(&window([5]));
    assert_eq!(rig.states(), 1, "the old turn is gone");
    rig.go(Go::On);
    // Its end comes when nothing of the new turn waits.
    drop(old);
    give(&mut tablet, [9]);
    rig.stands_at(&window([9]));
    assert_eq!(rig.states(), 2, "the new turn stays");
    rig.go(Go::On);
    give(&mut new, [6]);
    rig.through(&[window([5, 6])]);
}

#[test]
fn a_break_with_nothing_behind_it_gives_up_the_settle_that_runs() {
    let rig = Rig::new();
    let (mut asr, mut tablet) = (rig.asr.stream(0), rig.asr.stream(2));
    give(&mut asr, [1]);
    rig.through(&[window([1])]);
    asr.settle();
    rig.stands_at(&flush([1]));
    asr.reset();
    give(&mut tablet, [9]);
    rig.go(Go::On);
    rig.stands_at(&window([9]));
    assert_eq!(rig.states(), 1, "only the tablet's");
    assert_eq!(rig.end(), [dropped()]);
}

#[test]
fn an_empty_end_of_a_replaced_stream_leaves_the_turn_of_the_new_one() {
    let rig = Rig::new();
    let (mut old, mut new, mut tablet) = (rig.asr.stream(7), rig.asr.stream(7), rig.asr.stream(2));
    give(&mut new, [5]);
    rig.through(&[window([5])]);
    assert_eq!(awaited(old.finish()).blocking_recv(), Ok(Heard::default()));
    give(&mut tablet, [2]);
    rig.stands_at(&window([2]));
    give(&mut tablet, (0..WAITING_MAX).map(|_| 2));
    // A turn with no windows that finds no room has no state to free.
    assert_eq!(ready(old.finish()), Heard::default());
    tablet.reset();
    rig.go(Go::On);
    give(&mut tablet, [9]);
    rig.stands_at(&window([9]));
    assert_eq!(rig.states(), 2, "the new one's and the tablet's");
    rig.go(Go::On);
    give(&mut new, [6]);
    rig.through(&[window([5, 6])]);
}

#[test]
fn a_break_of_the_next_turn_leaves_the_settle_that_the_final_waits_on() {
    let mut rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    give(&mut asr, [1, 2]);
    rig.through(&[window([1]), window([1, 2])]);
    asr.settle();
    rig.stands_at(&flush([1, 2]));
    let words = awaited(asr.finish());
    // A false start right after the end.
    give(&mut asr, [3]);
    asr.reset();
    rig.go(Go::On);
    rig.free();
    assert_eq!(words.blocking_recv(), Ok(whole("1 2")));
    assert_eq!(rig.end(), [flush([1, 2]), dropped()], "the end of the turn is decoded once");
}

#[test]
fn a_stream_that_goes_frees_its_turn_also_when_a_new_one_is_there() {
    let rig = Rig::new();
    let (mut old, mut tablet) = (rig.asr.stream(7), rig.asr.stream(2));
    give(&mut old, [1]);
    rig.through(&[window([1])]);
    let new = rig.asr.stream(7);
    drop(old);
    give(&mut tablet, [9]);
    rig.stands_at(&window([9]));
    assert_eq!(rig.states(), 1, "only the tablet's");
    drop(new);
    assert_eq!(rig.end(), [dropped()]);
}

#[test]
fn a_stream_that_goes_while_the_queue_is_full_frees_its_turn() {
    let rig = Rig::new();
    let (mut phone, mut tablet, mut watch) =
        (rig.asr.stream(1), rig.asr.stream(2), rig.asr.stream(3));
    give(&mut phone, [1]);
    rig.through(&[window([1])]);
    give(&mut tablet, [2]);
    rig.stands_at(&window([2]));
    give(&mut tablet, (0..WAITING_MAX).map(|_| 2));
    drop(phone);
    tablet.reset();
    give(&mut watch, [3]);
    rig.go(Go::On);
    rig.stands_at(&window([3]));
    assert_eq!(rig.states(), 1, "only the watch's");
    assert_eq!(rig.end(), [dropped()]);
}

#[test]
fn the_microphone_goes_first_and_no_source_hears_another() {
    let rig = Rig::new();
    let (mut desk, mut phone, mut tablet) =
        (rig.asr.stream(0), rig.asr.stream(7), rig.asr.stream(2));
    give(&mut phone, [71]);
    rig.stands_at(&window([71]));
    give(&mut phone, [72]);
    give(&mut tablet, [21]);
    give(&mut desk, [1, 2]);
    let phone_words = awaited(phone.finish());
    let desk_words = awaited(desk.finish());
    rig.go(Go::On);
    rig.through(&[window([1]), window([1, 2]), flush([1, 2]), flush([1, 2])]);
    assert_eq!(desk_words.blocking_recv(), Ok(whole("1 2")));
    // The others as they came.
    rig.through(&[window([71, 72]), window([21]), flush([71, 72]), flush([71, 72])]);
    assert_eq!(phone_words.blocking_recv(), Ok(whole("71 72")));
    // A settle goes on while others speak.
    tablet.settle();
    rig.stands_at(&flush([21]));
    give(&mut desk, [3]);
    give(&mut phone, [73]);
    rig.go(Go::On);
    rig.through(&[flush([21]), window([3]), window([73])]);
    rig.partial(&mut tablet, "21", true);
    assert!(says(&mut desk, "", false) && says(&mut phone, "", false));
}

#[test]
fn a_turn_whose_end_was_lost_does_not_run_into_the_next() {
    let rig = Rig::new();
    let (mut asr, mut other) = (rig.asr.stream(0), rig.asr.stream(1));
    give(&mut asr, [1]);
    rig.through(&[window([1])]);
    give(&mut other, [2]);
    rig.stands_at(&window([2]));
    give(&mut other, (0..WAITING_MAX).map(|_| 2));
    // The break needs no place in the queue.
    asr.reset();
    assert_eq!(rig.asr.queue.lock().microphone.len(), 0);
    other.reset();
    give(&mut asr, [3]);
    rig.go(Go::On);
    rig.stands_at(&window([3]));
    assert_eq!(rig.states(), 1, "both breaks freed their turns");
}

#[test]
fn a_break_takes_back_what_waits_and_the_settle_that_runs() {
    let rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    give(&mut asr, [1]);
    rig.stands_at(&window([1]));
    give(&mut asr, [1, 1, 1]);
    asr.reset();
    rig.go(Go::On);
    give(&mut asr, [2]);
    rig.through(&[window([2])]);
    asr.settle();
    rig.stands_at(&flush([2]));
    // It is no break for the others.
    let (mut phone, mut tablet) = (rig.asr.stream(7), rig.asr.stream(2));
    give(&mut phone, [7]);
    give(&mut tablet, [2]);
    tablet.reset();
    asr.reset();
    give(&mut asr, [3]);
    rig.go(Go::On);
    rig.stands_at(&window([3]));
    assert_eq!(rig.states(), 1);
    assert!(says(&mut asr, "", false));
    rig.go(Go::On);
    rig.through(&[window([7])]);
    assert_eq!(rig.end(), [dropped()]);
}

#[test]
fn the_bell_rings_for_news_and_for_nothing_else() {
    let rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    let has_rung =
        || pin!(rig.asr.ready()).poll(&mut Context::from_waker(Waker::noop())).is_ready();
    give(&mut asr, [1]);
    rig.through(&[window([1])]);
    give(&mut asr, [2]);
    rig.stands_at(&window([1, 2]));
    assert!(!has_rung(), "a window without a word");
    rig.go(Go::On);
    rig.rung();
    asr.settle();
    rig.through(&[flush([1, 2]), flush([1, 2])]);
    rig.rung();
    // A turn that ends on settled words has nothing more to say; the next one's end has.
    ready(asr.finish());
    give(&mut asr, [3]);
    rig.through(&[window([3])]);
    let mut words = awaited(asr.finish());
    rig.stands_at(&flush([3]));
    assert!(!has_rung());
    rig.go(Go::On);
    rig.through(&[flush([3])]);
    rig.rung();
    assert_eq!(words.try_recv(), Ok(whole("3")), "it rings once the words are there");
}

#[test]
fn the_end_cuts_the_running_call_short_and_waits_until_the_decoder_is_gone() {
    // It cuts a window's run, and the final's own.
    for in_final in [false, true] {
        let rig = Rig::hooked(true);
        let mut asr = rig.asr.stream(0);
        give(&mut asr, [1]);
        if in_final {
            rig.through(&[window([1])]);
        }
        let words = awaited(asr.finish());
        rig.stands_at(&if in_final { flush([1]) } else { window([1]) });
        block_on(rig.asr.ended());
        assert_eq!(rig.calls.try_recv(), Ok(dropped()), "on its own thread");
        assert_eq!(rig.alive.strong_count(), 0);
        let words = words.blocking_recv();
        assert!(words.is_err(), "closed, with no answer that looks like silence: {words:?}");
        give(&mut asr, [2]);
        assert_eq!(ready(asr.finish()), Heard::default());
    }
}

#[test]
fn a_thread_nobody_holds_any_more_ends_after_the_run_it_is_on() {
    // One run more would follow in each: a window's, a settle's and a final's.
    for work in 0..3 {
        let rig = Rig::new();
        let mut asr = rig.asr.stream(0);
        give(&mut asr, [1]);
        let mut words = None;
        if work == 0 {
            rig.stands_at(&window([1]));
            give(&mut asr, [2]);
        } else {
            rig.through(&[window([1])]);
            if work == 1 {
                asr.settle();
            } else {
                words = Some(awaited(asr.finish()));
            }
            rig.stands_at(&flush([1]));
        }
        let (queue, (told, ending)) = (Arc::clone(&rig.asr.queue), sync_channel(1));
        rig.stop.hook(move || told.send(queue.lock().over.is_some()).unwrap());
        drop(rig.asr);
        assert_eq!(ending.recv(), Ok(true), "so a run that is cut short is no failure");
        drop(rig.go);
        assert_eq!(rig.calls.recv(), Ok(dropped()), "{work}");
        assert!(words.is_none_or(|words| words.blocking_recv().is_err()));
    }
}

#[tokio::test(start_paused = true)]
async fn a_call_that_never_returns_does_not_keep_the_process() {
    let rig = Rig::new();
    let mut asr = rig.asr.stream(0);
    give(&mut asr, [1]);
    rig.stands_at(&window([1]));
    let ended = tokio::time::timeout(Duration::from_millis(1_500), rig.asr.ended()).await;
    assert!(ended.is_err(), "`run` leaves without it");
    drop(rig.go);
    assert_eq!(rig.calls.recv(), Ok(dropped()));
}

#[test]
fn each_source_passes_on_what_the_decoder_is() {
    let rig = Rig::new();
    let asr = rig.asr.stream(0);
    assert_eq!(asr.languages, LanguageSupport::Listed(vec!["en".to_owned()]));
    assert_eq!(asr.cost, Some(Duration::from_millis(15)));
}
