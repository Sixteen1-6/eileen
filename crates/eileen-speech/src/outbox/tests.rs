//! Events of made-up turns through the outbox, the test being the recognizer, and what is sent read
//! back with the core's codec.

use std::cell::Cell;

use eileen_contracts::ids::{Personal, TurnId};
use eileen_contracts::speech::{FrameBody, TurnEndReason, VoiceEvent};
use tokio::sync::oneshot;

use super::{Ended, MAX, Outbox};
use crate::lane::Unfit;
use crate::listen::{Final, Heard};
use crate::pipe::{Replies, decode};
use crate::turn::End;

/// The newest audio frame read, whenever something is sent.
const NEWEST: u64 = 9_000;

fn id(n: u128) -> TurnId {
    TurnId::from_parts(1, n)
}

fn heard(text: &str) -> Heard {
    Heard { text: text.to_owned(), confidence_pct: 80 }
}

fn started(n: u128) -> VoiceEvent {
    VoiceEvent::SpeechStarted { turn: id(n), source: 0, replayed: false, frame: 0 }
}

fn partial(n: u128, text: &str) -> VoiceEvent {
    VoiceEvent::Partial { turn: id(n), text: Personal::new(text.to_owned()), stable: false }
}

/// The end of turn `n`, begun at audio frame `since`.
fn ended(n: u128, since: u64, words: Final) -> Ended {
    let end = End { reason: TurnEndReason::SmartTurn, silence_ms: 224, smart_turn_pct: 97 };
    Ended { turn: id(n), since, end, level_db: -20, words }
}

/// The end of turn `n` whose words the test sends.
fn late(n: u128, since: u64) -> (oneshot::Sender<Heard>, Ended) {
    let (there, words) = oneshot::channel();
    (there, ended(n, since, Final::Awaited(words)))
}

fn hung() -> Unfit {
    Unfit::Stuck { engine: "the recognizer" }
}

/// What was sent: each event's audio frame, and what it says in short.
fn read(bytes: &[u8]) -> Vec<(u64, String)> {
    decode(bytes)
        .into_iter()
        .map(|frame| {
            let FrameBody::Event(event) = frame.body else { panic!("not an event") };
            let said = if let VoiceEvent::Partial { text, .. } = event.event {
                text.into_inner().chars().take(20).collect()
            } else if let VoiceEvent::EndOfTurn { text, asr_confidence_pct, .. } = event.event {
                format!("end: {} {asr_confidence_pct}", text.get())
            } else if let VoiceEvent::SpeechStarted { .. } = event.event {
                "a turn starts".to_owned()
            } else {
                panic!("not expected: {event:?}")
            };
            (frame.seq, said)
        })
        .collect()
}

/// Sends what can go to a core with nothing on its way, from a recognizer that works.
fn sent(outbox: &mut Outbox) -> Vec<(u64, String)> {
    let mut bytes = Vec::new();
    outbox.send(&mut Replies::stamped(NEWEST, &mut bytes), || Ok(()));
    read(&bytes)
}

fn said(events: &[(u64, &str)]) -> Vec<(u64, String)> {
    events.iter().map(|&(seq, text)| (seq, text.to_owned())).collect()
}

#[test]
fn nothing_passes_an_end_of_its_own_source_that_waits_for_its_words() {
    let mut outbox = Outbox::new();
    outbox.say(0, 8, started(1));
    let (one, end) = late(1, 1);
    outbox.end(0, 20, end);
    outbox.say(0, 31, started(2));
    let (two, end) = late(2, 24);
    outbox.end(0, 45, end);
    outbox.say(0, 60, partial(3, "the third turn"));
    assert_eq!(sent(&mut outbox), said(&[(8, "a turn starts")]));
    // The second turn's words come first, and change nothing.
    two.send(heard("second")).unwrap();
    assert_eq!(sent(&mut outbox), said(&[]));
    one.send(heard("first")).unwrap();
    assert_eq!(
        sent(&mut outbox),
        said(&[
            (20, "end: first 80"),
            (31, "a turn starts"),
            (45, "end: second 80"),
            (60, "the third turn"),
        ]),
        "each with the audio frame that caused it, not the newest"
    );
}

#[test]
fn an_end_that_waits_holds_back_no_other_source() {
    let mut outbox = Outbox::new();
    let (zero, end) = late(1, 1);
    outbox.end(0, 20, end);
    let (_three, end) = late(2, 5);
    outbox.end(3, 21, end);
    outbox.say(0, 22, partial(3, "after the first")); // source 0's next turn
    outbox.say(3, 23, partial(4, "after the second"));
    outbox.say(5, 24, partial(5, "waits for nothing"));
    assert_eq!(sent(&mut outbox), said(&[(24, "waits for nothing")]));
    zero.send(heard("first")).unwrap();
    assert_eq!(sent(&mut outbox), said(&[(20, "end: first 80"), (22, "after the first")]));
}

#[test]
fn a_turn_stays_open_until_its_end_is_sent() {
    let mut outbox = Outbox::new();
    outbox.say(0, 8, started(1));
    assert_eq!(outbox.open_turns().count(), 0, "a turn that goes on is its listener's to tell");
    let (one, end) = late(1, 1);
    outbox.end(0, 20, end);
    outbox.end(0, 45, ended(2, 24, Final::Ready(heard("second"))));
    sent(&mut outbox);
    let open: Vec<_> = outbox.open_turns().collect();
    assert_eq!(open, [(1, id(1)), (24, id(2))], "also one that has its words and may not pass");
    one.send(heard("first")).unwrap();
    // The core takes no more for now.
    let mut bytes = vec![0; 3 * 1024 * 1024];
    outbox.send(&mut Replies::stamped(NEWEST, &mut bytes), || Ok(()));
    assert_eq!(outbox.open_turns().count(), 2);
    assert_eq!(sent(&mut outbox).len(), 2);
    assert_eq!(outbox.open_turns().count(), 0);
}

#[test]
fn a_full_outbox_lets_the_oldest_waiting_end_go_without_its_words() {
    let mut outbox = Outbox::new();
    let (one, end) = late(1, 1);
    outbox.end(0, 20, end);
    for seq in 21..=1_000 {
        outbox.say(0, seq, partial(2, "goes on"));
    }
    let (two, end) = late(2, 21);
    outbox.end(0, 1_001, end);
    for seq in 1_002..=1_043 {
        outbox.say(0, seq, partial(3, "still"));
    }
    assert_eq!(outbox.items.len(), MAX);
    assert_eq!(sent(&mut outbox), said(&[]), "as many as may wait");
    outbox.say(0, 1_044, partial(3, "one too many"));
    let sent = sent(&mut outbox);
    assert_eq!(sent.first(), Some(&(20, "end:  0".to_owned())), "no words, and not sure of it");
    assert!(one.is_closed(), "the recognizer can see that nobody waits any more");
    // What stood behind it follows, up to the next end that waits.
    let seqs: Vec<u64> = sent.iter().map(|(seq, _)| *seq).collect();
    assert_eq!(seqs, (20..=1_000).collect::<Vec<_>>());
    assert!(!two.is_closed(), "one end is enough");
    assert_eq!(outbox.items.len(), 44);
}

#[test]
fn what_finds_no_room_waits_for_it_in_order_and_never_more_than_the_maximum() {
    let mut outbox = Outbox::new();
    // 200 KB each, near the most an event may have, so the first eleven fill the pipe.
    let long = "x".repeat(200_000);
    for seq in 1..=20 {
        outbox.say(0, seq, partial(1, &long));
    }
    let mut bytes = Vec::new();
    outbox.send(&mut Replies::stamped(NEWEST, &mut bytes), || Ok(()));
    let first = read(&bytes).len();
    assert_eq!(first, 11);
    assert!(outbox.more(), "nobody rings for these");
    // The core takes nothing, and more keeps coming: what is over the maximum goes all the same.
    for seq in 21..=1_035 {
        outbox.say(0, seq, partial(1, "short"));
    }
    outbox.send(&mut Replies::stamped(NEWEST, &mut bytes), || Ok(()));
    assert_eq!(outbox.items.len(), MAX);
    assert!(outbox.more());
    let mut seqs: Vec<u64> = read(&bytes).iter().map(|(seq, _)| *seq).collect();
    seqs.extend(sent(&mut outbox).iter().map(|(seq, _)| *seq));
    assert_eq!(seqs, (1..=1_035).collect::<Vec<_>>(), "all of them, in order");
    assert!(!outbox.more());
}

#[test]
fn an_end_nobody_answers_goes_without_words_only_while_the_recognizer_is_well() {
    let mut outbox = Outbox::new();
    let (gone, end) = late(1, 1);
    outbox.end(0, 20, end);
    outbox.say(0, 31, started(2));
    drop(gone);
    let mut bytes = Vec::new();
    outbox.send(&mut Replies::stamped(NEWEST, &mut bytes), || Err(hung()));
    assert!(bytes.is_empty(), "it may be all of the thread that went");
    assert_eq!(outbox.open_turns().collect::<Vec<_>>(), [(1, id(1))], "so the core keeps it");
    assert_eq!(sent(&mut outbox), said(&[(20, "end:  0"), (31, "a turn starts")]));
}

#[test]
fn the_recognizer_is_asked_whether_it_is_well_after_it_let_go_not_before() {
    let mut outbox = Outbox::new();
    let (going, end) = late(1, 1);
    outbox.end(0, 20, end);
    // It was well a moment ago, and its thread goes away between the question and the look.
    let going = Cell::new(Some(going));
    let fit = || {
        let well = going.take().is_some();
        if well { Ok(()) } else { Err(hung()) }
    };
    let mut bytes = Vec::new();
    for _ in 0..2 {
        outbox.send(&mut Replies::stamped(NEWEST, &mut bytes), fit);
    }
    assert!(bytes.is_empty(), "sent as a turn without words");
}

#[test]
fn a_lost_turn_takes_back_only_its_own_events() {
    let mut outbox = Outbox::new();
    let (one, end) = late(1, 1);
    outbox.end(0, 20, end);
    outbox.end(0, 25, ended(2, 22, Final::Ready(heard("second"))));
    outbox.say(0, 31, started(3));
    outbox.say(0, 31, partial(3, "lost"));
    outbox.say(0, 32, VoiceEvent::SpeechEnded { turn: id(3) });
    outbox.say(3, 33, partial(4, "someone else"));
    outbox.forget(id(3));
    outbox.say(0, 40, partial(5, "the next one"));
    one.send(heard("first")).unwrap();
    assert_eq!(
        sent(&mut outbox),
        said(&[
            (20, "end: first 80"),
            (25, "end: second 80"),
            (33, "someone else"),
            (40, "the next one"),
        ])
    );
}

#[test]
fn a_start_that_leaves_eight_frames_after_its_own_or_more_says_it_was_replayed() {
    let replayed = |caused: u64, newest: u64, replayed: bool| {
        let mut outbox = Outbox::new();
        let start = VoiceEvent::SpeechStarted { turn: id(1), source: 0, replayed, frame: 0 };
        outbox.say(0, caused, start);
        // A partial of the same frame is never changed.
        outbox.say(0, caused, partial(1, "go"));
        let mut bytes = Vec::new();
        outbox.send(&mut Replies::stamped(newest, &mut bytes), || Ok(()));
        let events: Vec<VoiceEvent> = decode(&bytes)
            .into_iter()
            .map(|frame| {
                let FrameBody::Event(event) = frame.body else { panic!("not an event") };
                event.event
            })
            .collect();
        let [VoiceEvent::SpeechStarted { replayed, .. }, VoiceEvent::Partial { .. }] = events[..]
        else {
            panic!("not a start and a partial: {events:?}")
        };
        replayed
    };
    assert!(!replayed(100, 100, false), "at once");
    assert!(!replayed(100, 107, false), "224 ms late");
    assert!(replayed(100, 108, false), "256 ms late");
    assert!(replayed(100, 100, true), "a replayed frame's start keeps its mark");
}
