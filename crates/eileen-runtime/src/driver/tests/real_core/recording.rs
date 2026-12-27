//! With the real core behind the driver: what reaches the bus, the trace and a written
//! recording of a greyed turn and an addressed one (section 2.12).

use eileen_contracts::bus::BusEvent;
use eileen_contracts::config::PrivacyConfig;
use eileen_contracts::core_io::{Effect, EffectFamily, Input};
use eileen_contracts::ids::{Envelope, TurnId};
use eileen_contracts::speech::VoiceEvent;
use eileen_record::blob::{MemoryBlobs, blob_ref};
use eileen_record::reader::Reader;
use eileen_record::writer::Writer;
use eileen_trace::{Redactor, names};

use super::super::{on_paused_time, started as run_started};
use super::{
    CoreConfig, Driver, Limits, Probes, Resolver, Shutdown, envelope, next_seen, nz, ports, setup,
};
use crate::driver::recorder::tests::{end, partial, saved_inputs};

/// The speech process's start of a turn: the core routes a final only for the turn it is
/// hearing.
const fn started(turn: TurnId) -> Input {
    Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 })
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
            started(room),
            partial(room, "whisper"),
            end(room, "want breakfast"),
            started(named),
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

    assert_eq!(trace.spans_named(names::CORE_STEP).len(), 7, "the first step, then each input's");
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
            run_started(),
            started(room),
            partial(room, ""),
            end(room, "[not addressed, 2 words]"),
            started(named),
            partial(named, ""),
            end(named, "Eileen, check [redacted:card]"),
        ]
    );
}
