//! What a written recording keeps of speech (section 2.12), read back through the writer and
//! its blobs: a placeholder for a final the bus did not hear, no partial text, no call words and
//! nothing off the record.

use std::sync::Arc;

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::config::PrivacyConfig;
use eileen_contracts::core_io::{ActivityEvent, Effect, EffectFamily, Input};
use eileen_contracts::ids::{Envelope, MonoTime, Personal, TraceCtx, TurnId, WallTime};
use eileen_contracts::record::RecordLine;
use eileen_contracts::speech::{TurnEndReason, VoiceEvent};
use eileen_record::blob::{MemoryBlobs, blob_ref};
use eileen_record::reader::Reader;
use eileen_record::writer::Writer;
use eileen_trace::{Redactor, names};

use super::super::{InputLane, on_paused_time};
use super::{
    CoreConfig, Driver, Limits, Probes, Resolver, Shutdown, envelope, next_seen, nz, ports, setup,
};

fn partial(turn: TurnId, words: &str) -> Input {
    Input::Voice(VoiceEvent::Partial { turn, text: Personal::new(words.into()), stable: true })
}

fn end(turn: TurnId, words: &str) -> Input {
    Input::Voice(VoiceEvent::EndOfTurn {
        turn,
        text: Personal::new(words.into()),
        smart_turn_pct: 90,
        silence_ms: 420,
        asr_confidence_pct: 85,
        reason: TurnEndReason::SmartTurn,
        source: 1,
        level_db: -30,
    })
}

fn capture(inputs: &[Input]) -> Arc<InputLane> {
    let mut driver = Driver::new(CoreConfig::default(), ports(), setup(Limits::default()));
    let lane = driver.record_inputs(nz(inputs.len()));
    for (seq, body) in (1..).zip(inputs) {
        driver.recorder.capture(&Envelope {
            seq,
            at: WallTime(123),
            mono: MonoTime(seq),
            ctx: TraceCtx::default(),
            body: body.clone(),
        });
    }
    lane
}

fn saved_inputs(lines: impl Iterator<Item = RecordLine>) -> Vec<Input> {
    lines
        .map(|line| {
            let RecordLine::Input(record) = line else { panic!("expected an input") };
            record.input
        })
        .collect()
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
    assert!(lane.snapshot().records.iter().map(|r| &r.input).eq(&inputs));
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
    let mic = |active| Input::Activity(ActivityEvent::MicInUseElsewhere(active));
    let lane = capture(&[
        partial(turn, "private draft"),
        end(turn, "code canary-phrase"),
        mic(true),
        partial(call, "private call"),
        end(call, "on the call"),
        mic(false),
    ]);
    let window = lane.snapshot();
    let redactor = Arc::new(Redactor::new());
    let _guard = redactor.add_literal("canary-phrase").unwrap();
    assert_eq!(
        saved_inputs(window.recording_lines(&[], &PrivacyConfig::default(), &redactor)),
        [
            partial(turn, ""),
            end(turn, "[not addressed, 2 words]"),
            mic(true),
            partial(call, ""),
            end(call, ""),
            mic(false),
        ],
        "a call's final has no words to count"
    );
    let mut privacy = PrivacyConfig { keep_unaddressed: true, ..PrivacyConfig::default() };
    assert_eq!(
        saved_inputs(window.recording_lines(&[], &privacy, &redactor)),
        [
            partial(turn, ""),
            end(turn, "code [redacted:secret]"),
            mic(true),
            partial(call, ""),
            end(call, ""),
            mic(false),
        ]
    );
    privacy.off_the_record = true;
    assert_eq!(window.recording_lines(&[], &privacy, &redactor).count(), 0);
}

#[test]
fn only_the_addressed_final_reaches_the_bus_and_its_card_is_redacted_on_write() {
    let room = TurnId::from_parts(1, 6);
    let named = TurnId::from_parts(1, 7);
    let words = "Eileen, check 4111 1111 1111 1111";
    let ((window, events), trace) = on_paused_time(async {
        let mut ports = ports();
        ports.resolver = Box::new(Resolver::NoMatch);
        let mut driver = Driver::new(CoreConfig::default(), ports, setup(Limits::default()));
        let lane = driver.record_inputs(nz(8));
        let (probes, mut seen) = Probes::new();
        let (probe, sink) = probes.feeder("events", &[EffectFamily::Emit, EffectFamily::Persist]);
        let shutdown = Shutdown::new();
        let run = eileen_rt::task::spawn("test.driver", driver.run(vec![probe], shutdown.clone()));
        let sink = sink.await.unwrap();
        for input in [
            partial(room, "whisper"),
            end(room, "want breakfast"),
            partial(named, "draft"),
            end(named, words),
        ] {
            sink.send(envelope(input)).unwrap();
        }

        // The addressed turn's Heard comes after both steps of the greyed turn.
        let mut events = Vec::new();
        for _ in 0..16 {
            let (_, effect) = next_seen(&mut seen).await.expect("the addressed turn");
            let json = serde_json::to_string(&effect).unwrap();
            for private in ["whisper", "breakfast", "draft"] {
                assert!(!json.contains(private), "private speech sent to the bus or store");
            }
            let Envelope { seq, at, mono, ctx, body } = effect;
            if let Effect::Emit(body) = body {
                let heard = matches!(body, BusEvent::Heard { .. });
                events.push(Envelope { seq, at, mono, ctx, body });
                if heard {
                    assert_eq!(ctx.turn, Some(named));
                    break;
                }
            }
        }
        shutdown.trigger();
        assert_eq!(run.await.unwrap(), Ok(()));
        (lane.snapshot(), events)
    });

    assert_eq!(trace.spans_named(names::CORE_STEP).len(), 4);
    let log = format!("{trace:?}");
    for private in ["whisper", "breakfast", "draft", "4111 1111"] {
        assert!(!log.contains(private), "private speech in the trace");
    }
    assert!(matches!(
        events.last().map(|event| &event.body),
        Some(BusEvent::Heard { text }) if text.get() == words
    ));
    let mut writer = Writer::new(Vec::new(), MemoryBlobs::default()).with_max_inline(4);
    for line in window.recording_lines(&events, &PrivacyConfig::default(), &Redactor::new()) {
        writer.write(&line).unwrap();
    }
    let (bytes, blobs) = writer.finish().unwrap();
    assert_eq!(blobs.refs(&blob_ref(words.as_bytes())), 0);
    let lines = Reader::new(bytes.as_slice()).read_all(&blobs).unwrap();
    assert_eq!(
        saved_inputs(lines.into_iter()),
        [
            partial(room, ""),
            end(room, "[not addressed, 2 words]"),
            partial(named, ""),
            end(named, "Eileen, check [redacted:card]"),
        ]
    );
}
