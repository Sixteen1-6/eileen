//! A turn is call speech when the frames it was heard in meet a call, whatever order its events
//! arrive in.

use std::collections::BTreeMap;

use eileen_stdx::rng::CoreRng;

use super::{CallFrames, MAX_SPANS, PRE_ROLL, TAKE_GUARD};

#[test]
fn a_command_said_before_or_after_a_call_is_not_call_speech_however_late_it_arrives() {
    let mut calls = CallFrames::default();
    calls.taken(1_000);
    calls.released(4_000);
    // Said and over before the call, with its words held until after the call began.
    assert!(!calls.during_call(800, 1_000 - TAKE_GUARD - 1));
    // Said after the call, its start held behind an earlier turn's late end.
    assert!(!calls.during_call(4_000 + PRE_ROLL, 4_100));
    assert!(!calls.during_call(4_500, 4_600));
}

#[test]
fn a_turn_that_runs_into_a_call_is_call_speech_however_late_its_start_arrives() {
    let mut calls = CallFrames::default();
    calls.taken(1_000);
    calls.released(4_000);
    assert!(calls.during_call(900, 1_000), "its last words were said during the call");
    assert!(calls.during_call(900, 1_000 - TAKE_GUARD), "the guard counts too");
    assert!(calls.during_call(900, 5_000), "a turn that spans the whole call");
}

#[test]
fn a_turn_whose_pre_roll_reaches_into_a_call_is_call_speech() {
    let mut calls = CallFrames::default();
    calls.taken(1_000);
    calls.released(4_000);
    // The recognizer hears PRE_ROLL frames from before a turn's start.
    assert!(calls.during_call(4_000 + PRE_ROLL - 1, 4_100));
    assert!(!calls.during_call(4_000 + PRE_ROLL, 4_100));
}

#[test]
fn speech_inside_a_call_is_call_speech_even_when_it_arrives_after_the_release() {
    let mut calls = CallFrames::default();
    calls.taken(1_000);
    assert!(calls.during_call(1_000, 1_008));
    assert!(calls.during_call(1_000 - TAKE_GUARD, 1_000 - TAKE_GUARD), "the notice comes late");
    assert!(!calls.during_call(1_000 - TAKE_GUARD - 1, 1_000 - TAKE_GUARD - 1));
    calls.released(4_000);
    assert!(calls.during_call(2_000, 2_100));
    assert!(calls.during_call(3_999, 4_100));
}

#[test]
fn a_call_still_open_covers_every_later_frame() {
    let mut calls = CallFrames::default();
    calls.taken(500);
    assert!(calls.during_call(u64::MAX, u64::MAX));
    assert!(!calls.during_call(0, 100));
}

#[test]
fn a_release_without_its_take_counts_back_to_the_last_known_call() {
    let mut calls = CallFrames::default();
    calls.released(300);
    assert!(calls.during_call(0, 0), "the take was lost, so the call may have run since the start");
    assert!(calls.during_call(299 + PRE_ROLL, 400));
    assert!(!calls.during_call(300 + PRE_ROLL, 400));
    calls.taken(1_000);
    calls.released(1_200);
    calls.released(2_000);
    assert!(calls.during_call(1_500, 1_600));
    assert!(!calls.during_call(2_000 + PRE_ROLL, 2_100));
    assert!(!calls.during_call(500, 600));
}

#[test]
fn a_take_close_after_the_last_call_overlaps_it_and_a_second_take_changes_nothing() {
    let mut calls = CallFrames::default();
    calls.taken(1_000);
    calls.released(1_100);
    calls.taken(1_105);
    calls.taken(5_000);
    assert!(calls.during_call(1_102 + PRE_ROLL, 1_102 + PRE_ROLL), "the gap was under the guard");
    calls.released(1_300);
    assert!(calls.during_call(1_299 + PRE_ROLL, 1_299 + PRE_ROLL));
    assert!(!calls.during_call(1_300 + PRE_ROLL, 1_400));
}

#[test]
fn the_oldest_calls_merge_when_there_are_too_many_and_cover_their_gap() {
    let mut calls = CallFrames::default();
    let span = |n: u64| (n * 1_000 + 100, n * 1_000 + 200);
    for n in 0..=(MAX_SPANS as u64) {
        let (from, until) = span(n);
        calls.taken(from);
        calls.released(until);
    }
    assert_eq!(calls.spans.len(), MAX_SPANS);
    // The first gap is now private: older audio, the safe side.
    assert!(calls.during_call(500, 500));
    for n in 0..=(MAX_SPANS as u64) {
        let (from, until) = span(n);
        assert!(calls.during_call(from, from) && calls.during_call(until - 1, until - 1), "{n}");
    }
    let (_, last) = span(MAX_SPANS as u64);
    assert!(!calls.during_call(last + PRE_ROLL, last + PRE_ROLL));
    let (_, before_last) = span(MAX_SPANS as u64 - 1);
    assert!(!calls.during_call(before_last + PRE_ROLL, before_last + PRE_ROLL));
}

#[test]
fn a_merge_never_shrinks_a_span_that_reached_back_past_the_oldest() {
    let mut calls = CallFrames::default();
    // Out of order stamps: the second call's guard reaches back past the first call's start.
    calls.taken(1_016);
    calls.released(1_005);
    calls.taken(1_005);
    calls.released(1_200);
    let reached = 1_005 - TAKE_GUARD;
    assert!(calls.during_call(reached, reached));
    for n in 0..(MAX_SPANS as u64) {
        calls.taken(10_000 + n * 100);
        calls.released(10_050 + n * 100);
    }
    assert!(calls.during_call(reached, reached), "merging made old audio less private");
}

#[test]
fn a_turn_that_ends_in_the_guard_before_the_take_is_judged_by_which_came_first() {
    // The shape of a turn the guard reaches back over, ended before the take's stamp: judged
    // when its end comes, it is live if the end comes first and private if the take overtook
    // it. Both are safe while the stamp comes within TAKE_GUARD of the real grab.
    let mut calls = CallFrames::default();
    assert!(!calls.during_call(182, 190), "the end came first");
    calls.taken(193);
    assert!(calls.during_call(182, 190), "the take overtook the end");
}

#[test]
fn a_take_stamped_later_than_the_guard_misses_speech_after_the_grab() {
    // The limit the core's wiring must cover with the arrival rule: grabbed at 1,000 but
    // stamped at 1,040, so a turn heard at 1,010 to 1,020 falls outside the span.
    let mut calls = CallFrames::default();
    calls.taken(1_040);
    calls.released(2_000);
    assert!(!calls.during_call(1_010 + PRE_ROLL, 1_020));
}

/// One event as the core takes it. The audio component stamps a call's edge with the next
/// frame it will capture and sends it in the order of the events it forwards, so an edge
/// stamped at frame `x` comes before every event caused by a frame at or after `x`.
#[derive(Debug, Clone, Copy)]
enum Arrives {
    Taken(u64),
    Released(u64),
    Start { turn: usize, frame: u64 },
    End { turn: usize, frame: u64 },
}

impl Arrives {
    /// The frame whose capture caused it.
    const fn frame(self) -> u64 {
        match self {
            Self::Taken(frame)
            | Self::Released(frame)
            | Self::Start { frame, .. }
            | Self::End { frame, .. } => frame,
        }
    }

    const fn is_edge(self) -> bool {
        matches!(self, Self::Taken(_) | Self::Released(_))
    }
}

/// A turn's frames: the start's and the end's.
type Heard = (u64, u64);

/// What a scenario's frames mean: the real grab and release, their stamps, and the events.
struct Scenario {
    grab: u64,
    release: u64,
    taken: u64,
    released: u64,
    turns: Vec<Heard>,
    events: Vec<Arrives>,
}

/// A call from `grab` to `release`, stamped up to 8 frames late on the take and up to 64 late on
/// the release (never before the take, as the audio component stamps them in order), and turns
/// before, around, inside and after it.
fn scenario(rng: &mut CoreRng) -> Scenario {
    let grab = rng.range(100, 2_000);
    let release = grab + rng.range(1, 3_000);
    let taken = grab + rng.range(0, 9);
    let released = (release + rng.range(0, 65)).max(taken + 1);
    let mut events = vec![Arrives::Taken(taken), Arrives::Released(released)];
    let mut turns = Vec::new();
    for turn in 0..usize::try_from(rng.range(1, 8)).unwrap_or(1) {
        let frame = rng.range(0, released + 2_000);
        let end = frame + rng.range(8, 400);
        events.push(Arrives::Start { turn, frame });
        events.push(Arrives::End { turn, frame: end });
        turns.push((frame, end));
    }
    events.sort_by_key(|event| (event.frame(), !event.is_edge()));
    Scenario { grab, release, taken, released, turns, events }
}

/// Delays events at random but keeps what the audio link guarantees: edges in their order and
/// before every event caused at or after their frame, and each turn's start before its end.
fn arrival(rng: &mut CoreRng, captured: &[Arrives]) -> Vec<Arrives> {
    let mut pending: Vec<Arrives> = captured.to_vec();
    let mut out = Vec::with_capacity(pending.len());
    while !pending.is_empty() {
        let ready: Vec<usize> = (0..pending.len())
            .filter(|&i| {
                let event = pending[i];
                pending[..i].iter().all(|before| match (before, event) {
                    (before, _) if before.is_edge() => false,
                    (Arrives::Start { turn: a, .. }, Arrives::End { turn: b, .. }) => *a != b,
                    _ => true,
                })
            })
            .collect();
        let pick = ready[usize::try_from(rng.below(ready.len() as u64)).unwrap_or(0)];
        out.push(pending.remove(pick));
    }
    out
}

/// What the core would decide: each turn by its frames, judged when its end comes.
fn verdicts(events: &[Arrives]) -> BTreeMap<usize, bool> {
    let mut calls = CallFrames::default();
    let mut starts = BTreeMap::new();
    let mut verdicts = BTreeMap::new();
    for event in events {
        match *event {
            Arrives::Taken(frame) => calls.taken(frame),
            Arrives::Released(frame) => calls.released(frame),
            Arrives::Start { turn, frame } => {
                starts.insert(turn, frame);
            }
            Arrives::End { turn, frame } => {
                verdicts.insert(turn, calls.during_call(starts[&turn], frame));
            }
        }
    }
    verdicts
}

/// Whether the frames a turn was heard in, its pre-roll included, meet `from..until`.
const fn meets((start, end): Heard, from: u64, until: u64) -> bool {
    start.saturating_sub(PRE_ROLL) < until && end >= from
}

#[test]
fn every_arrival_order_keeps_call_speech_private_and_other_speech_live() {
    for seed in 0..4_000 {
        let mut rng = CoreRng::from_seed(seed);
        let s = scenario(&mut rng);
        let in_order = verdicts(&s.events);
        let guarded_from = s.taken.saturating_sub(TAKE_GUARD);
        for order in 0..8 {
            let events = arrival(&mut rng, &s.events);
            let judged = verdicts(&events);
            for (turn, private) in judged {
                let heard = s.turns[turn];
                let at = format!("seed {seed}, order {order}, turn {turn} {heard:?}");
                // Ended at or after the take's stamp, so the take was in before its end.
                let take_known = heard.1 >= s.taken;
                if take_known && meets(heard, s.grab, s.release) {
                    assert!(private, "{at} leaked");
                }
                if !meets(heard, guarded_from, s.released) {
                    assert!(!private, "{at} was dropped outside the call");
                }
                // Only a turn ended inside the guard before the take depends on the order.
                if take_known || heard.1 < guarded_from {
                    assert_eq!(private, in_order[&turn], "{at}: {events:?}");
                }
            }
        }
    }
}
