//! What the lane keeps of speech and what a written recording keeps of it (section 2.12): no
//! words heard during a call, even in memory, and when written, a placeholder for a final the
//! bus did not hear, no partial text and nothing off the record.

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::config::PrivacyConfig;
use eileen_contracts::core_io::{ActivityEvent, Input};
use eileen_contracts::ids::{Envelope, MonoTime, Personal, TraceCtx, TurnId, WallTime};
use eileen_contracts::record::RecordLine;
use eileen_contracts::speech::{TurnEndReason, VoiceEvent};
use eileen_record::blob::{MemoryBlobs, blob_ref};
use eileen_record::reader::Reader;
use eileen_record::writer::Writer;
use eileen_trace::Redactor;

use super::{InputLane, Recorder};

pub(crate) fn partial(turn: TurnId, words: &str) -> Input {
    Input::Voice(VoiceEvent::Partial { turn, text: Personal::new(words.into()), stable: true })
}

pub(crate) fn end(turn: TurnId, words: &str) -> Input {
    Input::Voice(VoiceEvent::EndOfTurn {
        turn,
        text: Personal::new(words.into()),
        smart_turn_pct: 90,
        silence_ms: 420,
        asr_confidence_pct: 85,
        reason: TurnEndReason::SmartTurn,
        source: 1,
        level_db: -30,
        frame: 0,
    })
}

const fn mic(active: bool) -> Input {
    Input::Activity(ActivityEvent::MicInUseElsewhere(active))
}

/// The inputs of each line, in order.
pub(crate) fn saved_inputs(lines: impl Iterator<Item = RecordLine>) -> Vec<Input> {
    lines
        .map(|line| {
            let RecordLine::Input(record) = line else { panic!("expected an input") };
            record.input
        })
        .collect()
}

/// A lane that took `inputs` as steps 1, 2 and on.
fn capture(inputs: &[Input]) -> Arc<InputLane> {
    let capacity = NonZeroUsize::new(inputs.len()).unwrap();
    let lane = Arc::new(InputLane { capacity, window: Mutex::default() });
    let mut recorder = Recorder { lane: Arc::downgrade(&lane), ..Recorder::default() };
    for (seq, body) in (1..).zip(inputs) {
        recorder.capture(&Envelope {
            seq,
            at: WallTime(123),
            mono: MonoTime(seq),
            ctx: TraceCtx::default(),
            body: body.clone(),
        });
    }
    lane
}

#[test]
fn a_turn_heard_in_a_call_has_no_words_when_its_final_comes_after() {
    let (call, next) = (TurnId::from_parts(1, 8), TurnId::from_parts(1, 9));
    let inputs = [
        mic(true),
        partial(call, "talk to you"),
        mic(false),
        end(call, "talk to you soon"),
        partial(next, "after"),
        end(next, "after the call"),
    ];
    let records = capture(&inputs).snapshot().records;
    assert_eq!(
        records.iter().map(|record| record.input.clone()).collect::<Vec<_>>(),
        [
            mic(true),
            partial(call, ""),
            mic(false),
            end(call, ""),
            partial(next, "after"),
            end(next, "after the call"),
        ],
        "no copy of the call's last words, and the next turn as heard"
    );
}

#[test]
fn room_talk_never_reaches_a_recording_or_its_blobs() {
    let turn = TurnId::from_parts(1, 1);
    let words = "coffee with the neighbours";
    let inputs = [partial(turn, "coffee"), end(turn, words)];
    let lane = capture(&inputs);
    let window = lane.snapshot();
    for limit in [4, 1024] {
        let mut writer = Writer::new(Vec::new(), MemoryBlobs::default()).with_max_inline(limit);
        for line in window.recording_lines(&[], &PrivacyConfig::default(), &Redactor::new()) {
            writer.write(&line).unwrap();
        }
        let (bytes, blobs) = writer.finish().unwrap();
        assert_eq!(blobs.refs(&blob_ref(words.as_bytes())), 0, "private words in a blob");
        assert!(!String::from_utf8_lossy(&bytes).contains("coffee"), "private words inline");
        let lines = Reader::new(bytes.as_slice()).read_all(&blobs).unwrap();
        assert_eq!(lines.len(), inputs.len());
        for (line, original) in lines.iter().zip(&window.records) {
            let RecordLine::Input(saved) = line else { panic!("expected an input") };
            let mut expected = (**original).clone();
            expected.input = match original.seq {
                1 => partial(turn, ""),
                2 => end(turn, "[not addressed, 4 words]"),
                _ => panic!("unexpected step"),
            };
            assert_eq!(**saved, expected, "keep every stamp and speech field");
        }
    }
    assert!(lane.snapshot().records.iter().map(|r| &r.input).eq(&inputs), "the lane unchanged");
}

#[test]
fn only_heard_with_the_same_turn_and_words_keeps_a_final() {
    let turn = TurnId::from_parts(1, 2);
    let words = "two\u{2003}more   chairs";
    let window = capture(&[end(turn, words)]).snapshot();
    let heard = |text: &str| BusEvent::Heard { text: Personal::new(text.into()) };
    let event = |turn, body| Envelope {
        seq: 1,
        at: WallTime(123),
        mono: MonoTime(1),
        ctx: TraceCtx { turn, ..TraceCtx::default() },
        body,
    };
    let mut events = vec![
        event(None, heard(words)),
        event(Some(TurnId::from_parts(1, 3)), heard(words)),
        event(Some(turn), heard("different words")),
        event(Some(turn), BusEvent::TurnRouted { route: TurnRoute::Brain, reason: "brain".into() }),
    ];
    let saved = |events: &[Envelope<BusEvent>]| {
        saved_inputs(window.recording_lines(events, &PrivacyConfig::default(), &Redactor::new()))
    };
    assert_eq!(
        saved(&events),
        [end(turn, "[not addressed, 3 words]")],
        "no Heard of this turn with these words, and any run of white space parts two words"
    );
    events.push(event(Some(turn), heard(words)));
    assert_eq!(saved(&events), [end(turn, words)], "heard as said");
}

#[test]
fn opting_in_keeps_redacted_finals_but_no_partials_or_call_words() {
    let turn = TurnId::from_parts(1, 4);
    let call = TurnId::from_parts(1, 5);
    let window = capture(&[
        partial(turn, "private draft"),
        end(turn, "code canary-phrase"),
        mic(true),
        partial(call, "private call"),
        end(call, "on the call"),
        mic(false),
    ])
    .snapshot();
    // The core hears call speech, so the bus can carry it; the recording still may not.
    let events = [Envelope {
        seq: 1,
        at: WallTime(123),
        mono: MonoTime(5),
        ctx: TraceCtx { turn: Some(call), ..TraceCtx::default() },
        body: BusEvent::Heard { text: Personal::new("on the call".into()) },
    }];
    let redactor = Arc::new(Redactor::new());
    let _guard = redactor.add_literal("canary-phrase").unwrap();
    let mut privacy = PrivacyConfig::default();
    let saved =
        |privacy: &PrivacyConfig| saved_inputs(window.recording_lines(&events, privacy, &redactor));
    let expected = |kept: &str| {
        [
            partial(turn, ""),
            end(turn, kept),
            mic(true),
            partial(call, ""),
            end(call, ""),
            mic(false),
        ]
    };
    assert_eq!(
        saved(&privacy),
        expected("[not addressed, 2 words]"),
        "a call's final has no words to count or keep"
    );
    privacy.keep_unaddressed = true;
    assert_eq!(saved(&privacy), expected("code [redacted:secret]"));
    privacy.off_the_record = true;
    assert!(saved(&privacy).is_empty(), "nothing off the record");
}
