//! The `turn.answered` line of each turn answered aloud (`driver::answer`), on paused time: the
//! real core's three routes, a stop and a job's end, and with the stand-in for the core what the
//! core gives only now and then.

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::connectors::SidecarEvent;
use eileen_contracts::core_io::PlaybackEvent;
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainSlot, WorkerCmd, WorkerEvent};
use eileen_contracts::ids::{Envelope, Personal, SpeakId, TraceCtx, WorkerSessionId};
use eileen_contracts::jobs::Route;
use eileen_contracts::ports::InputSink;
use eileen_contracts::speech::{SpeechCmd, TurnEndReason, VoiceEvent};
use eileen_rt::channel::Receiver;
use eileen_trace::names;
use eileen_trace::test_support::Captured;
use serde_json::{Map, json};
use tokio::time::{Instant, sleep_until};

use super::super::{EPOCH_US, MODELS, VOICE, lines, on_paused_time, scripted};
use super::console::ready;
use super::{
    Act, CallOrigin, Caller, CoreConfig, CorePorts, Driver, Duration, Effect, Input, Limits,
    Probes, ShimRole, Shutdown, SidecarId, ToolCallRequest, ToolName, TurnAuthority, TurnId,
    Untrusted, Value, envelope, next_seen, ports, setup,
};
use crate::bootstrap::SliceResolver;

/// The person speaks for 1.28 s after a turn's ID is minted, then is quiet for 320 ms, so the
/// turn's last frame is the fiftieth after the one its ID was minted at.
const FRAMES: u64 = 50;
const QUIET_MS: u32 = 320;
/// The end arrives this long after the ID was minted: 400 ms after the last frame was captured.
const END_MS: u64 = 2_000;
/// Playback's first report counts 50 ms of a 24 kHz voice.
const REPORT: u32 = 1_200;

/// A run, the end of it that stands for the voice, and the time.
struct Talk {
    sink: Box<dyn InputSink>,
    seen: Receiver<(&'static str, Envelope<Effect>)>,
    start: Instant,
}

/// Runs `driver` while `test` talks to it, and gives the lines the run logged.
fn talk<F: Future<Output = ()>>(
    driver: impl FnOnce() -> Driver,
    test: impl FnOnce(Talk) -> F,
) -> Captured {
    let ((), captured) = on_paused_time(async {
        let (probes, seen) = Probes::new();
        let (voice, sink) = probes.feeder("voice", VOICE);
        let models = probes.boxed("models", MODELS, Act::Serve);
        let shutdown = Shutdown::new();
        let running = driver().run(vec![voice, models], shutdown.clone());
        let run = eileen_rt::task::spawn("test.driver", running);
        test(Talk { sink: sink.await.unwrap(), seen, start: Instant::now() }).await;
        shutdown.trigger();
        assert_eq!(run.await.unwrap(), Ok(()), "the run ends well");
    });
    captured
}

/// The real core, with the resolver `eileen run` uses.
fn core() -> Driver {
    let ports = CorePorts { resolver: Box::new(SliceResolver), ..ports() };
    Driver::new(CoreConfig::default(), ports, setup(Limits::default()))
}

/// The ID minted `ms` into the run.
fn turn_at(ms: u64) -> TurnId {
    TurnId::from_parts(u64::try_from(EPOCH_US / 1_000).unwrap() + ms, u128::from(ms))
}

const fn started(turn: TurnId, replayed: bool) -> VoiceEvent {
    VoiceEvent::SpeechStarted { turn, source: 0, replayed, frame: 10 }
}

fn ended(turn: TurnId, text: &str) -> VoiceEvent {
    VoiceEvent::EndOfTurn {
        turn,
        text: Personal::new(text.to_owned()),
        smart_turn_pct: 90,
        silence_ms: QUIET_MS,
        asr_confidence_pct: 95,
        reason: TurnEndReason::SmartTurn,
        source: 0,
        level_db: -30,
        frame: 10 + FRAMES,
    }
}

const fn played(speak: SpeakId, samples_played: u32) -> Input {
    Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played })
}

const fn stopped(speak: SpeakId, samples_played: u32) -> Input {
    Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played })
}

fn speak(n: u128) -> Effect {
    Effect::Speech(SpeechCmd::Speak {
        speak: SpeakId::from_parts(1, n),
        voice: String::new(),
        clauses: vec!["Hello.".to_owned()],
        whole_line: "Hello.".to_owned(),
    })
}

impl Talk {
    /// Waits until `ms` into the run, the speech process's heart beating once a second.
    async fn at(&self, ms: u64) {
        let until = self.start + Duration::from_millis(ms);
        while let beat = Instant::now() + Duration::from_secs(1)
            && beat < until
        {
            sleep_until(beat).await;
            self.send(Input::Sidecar(SidecarId::Speech, SidecarEvent::Heartbeat));
        }
        sleep_until(until).await;
    }

    fn send(&self, input: Input) {
        self.sink.send(envelope(input)).unwrap();
    }

    /// Sends `input` as one about `turn`, which the stand-in for the core gives its effects.
    fn about(&self, turn: TurnId, input: Input) {
        let ctx = TraceCtx { turn: Some(turn), ..TraceCtx::default() };
        self.sink.send(Envelope { ctx, ..envelope(input) }).unwrap();
    }

    /// The person says `text` in a turn whose ID is minted `ms` into the run.
    async fn says(&self, ms: u64, text: &str) -> TurnId {
        let turn = turn_at(ms);
        // 224 ms for the run that opens a turn, and what the way here takes.
        self.at(ms + 234).await;
        self.send(Input::Voice(started(turn, false)));
        self.at(ms + END_MS).await;
        self.send(Input::Voice(ended(turn, text)));
        turn
    }

    /// The next effect `pick` takes, the others passed over.
    async fn next<T>(&mut self, pick: impl Fn(&Effect) -> Option<T>) -> T {
        loop {
            let (_, effect) = next_seen(&mut self.seen).await.expect("the effect went missing");
            if let Some(found) = pick(&effect.body) {
                return found;
            }
        }
    }

    /// The utterance the core starts next.
    async fn speaks(&mut self) -> SpeakId {
        self.next(|effect| {
            let Effect::Speech(SpeechCmd::Speak { speak, .. }) = effect else { return None };
            Some(*speak)
        })
        .await
    }

    /// The brain is ready, and has been asked `text` in a turn minted `ms` into the run.
    async fn asks_brain(&mut self, ms: u64, text: &str) -> TurnId {
        self.send(Input::Sidecar(SidecarId::Speech, ready()));
        self.send(Input::Brain(BrainEvent::Ready {
            which: BrainSlot::Primary,
            instance: 1,
            route: Route::CLAUDE,
            model: "a-model".to_owned(),
        }));
        let turn = self.says(ms, text).await;
        let asked = |effect: &Effect| matches!(effect, Effect::Brain(BrainCmd::Turn { .. }));
        self.next(|effect| asked(effect).then_some(())).await;
        turn
    }

    fn brain_says(&self, turn: TurnId, text: &str) {
        let text = Untrusted::new(text.to_owned());
        self.send(Input::Brain(BrainEvent::TextDelta { instance: 1, turn, text }));
    }
}

/// The fields of every `turn.answered` line, each without its message.
fn answered(captured: &Captured) -> Vec<Value> {
    let fields = |event: &eileen_trace::EventRecord| {
        assert_eq!(event.level, "INFO", "the log's files hold INFO and up");
        let fields = event.fields.iter().filter(|(name, _)| *name != "message");
        Value::Object(
            fields.map(|(name, value)| (name.clone(), value.clone())).collect::<Map<_, _>>(),
        )
    };
    captured.events_named(names::TURN_ANSWERED).into_iter().map(fields).collect()
}

#[test]
fn a_fast_path_answer_is_timed_from_the_end_of_speech_to_its_first_sound() {
    let captured = talk(core, async |mut talk| {
        talk.send(Input::Sidecar(SidecarId::Speech, ready()));
        let turn = turn_at(1_000);
        talk.at(1_234).await;
        talk.send(Input::Voice(started(turn, false)));
        // The person pauses and speaks on, so the same start comes again.
        talk.at(2_400).await;
        talk.send(Input::Voice(started(turn, false)));
        talk.at(1_000 + END_MS).await;
        talk.send(Input::Voice(ended(turn, "Eileen, what time is it?")));
        let speak = talk.speaks().await;
        // The sound began at 3,030 ms; its first 50 ms are reported once they are handed over.
        talk.at(3_080).await;
        talk.send(played(speak, REPORT));
        talk.at(3_130).await;
        talk.send(played(speak, 2 * REPORT));
        talk.at(3_200).await;
    });
    // Speech ended at 1,000 + 50 * 32 - 320 = 2,280 ms. Exactly these fields, so no words.
    let line = json!({
        "turn_id": turn_at(1_000).to_string(), "route": "fast_path", "first_sound_ms": 750,
        "silence_ms": 320, "settle_ms": 400, "words_ms": 0, "voice_ms": 30,
    });
    assert_eq!(answered(&captured), [line]);
}

#[test]
fn a_brain_answer_waits_for_its_first_clause_and_only_that() {
    let captured = talk(core, async |mut talk| {
        let question = "Eileen, how far away is the moon?";
        let turn = talk.asks_brain(1_000, question).await;
        // The same end again, which the core drops.
        talk.at(3_600).await;
        talk.send(Input::Voice(ended(turn, question)));
        talk.at(4_500).await;
        talk.brain_says(turn, "It is far away. ");
        let speak = talk.speaks().await;
        talk.at(4_600).await;
        talk.brain_says(turn, "Light takes a second or so. ");
        assert_eq!(talk.speaks().await, speak, "more of the same answer");
        talk.at(4_700).await;
        talk.send(played(speak, REPORT));
        talk.at(4_800).await;
    });
    let line = json!({
        "turn_id": turn_at(1_000).to_string(), "route": "brain", "first_sound_ms": 2_370,
        "silence_ms": 320, "settle_ms": 400, "words_ms": 1_500, "voice_ms": 150,
    });
    assert_eq!(answered(&captured), [line]);
}

#[test]
fn a_job_is_its_turn_s_route_and_its_announcement_is_no_answer() {
    let captured = talk(core, async |mut talk| {
        let turn = talk.asks_brain(1_000, "Eileen, create a file called hello dot txt").await;
        talk.at(4_000).await;
        talk.send(Input::ToolCall(ToolCallRequest {
            caller: Caller::Shim { connection: 1, role: ShimRole::Brain },
            origin: CallOrigin::Brain { turn, authority: TurnAuthority::Addressed },
            tool: ToolName::new("jobs_dispatch").unwrap(),
            args: Untrusted::new(json!({
                "kind": "general", "task": "create hello.txt", "title_hint": "the hello file",
            })),
            paths: Vec::new(),
            urls: Vec::new(),
            traceparent: None,
            tool_use_id: None,
        }));
        let session: WorkerSessionId = talk
            .next(|effect| {
                let Effect::Worker(session, WorkerCmd::Start(_)) = effect else { return None };
                Some(*session)
            })
            .await;
        talk.brain_says(turn, "I am on it. ");
        let speak = talk.speaks().await;
        let (clause, chars, samples) = (0, 12, REPORT);
        let ready = VoiceEvent::ClauseReady { speak, clause, chars, samples };
        talk.send(Input::Voice(ready));
        talk.at(4_100).await;
        talk.send(played(speak, REPORT));
        talk.send(Input::Playback(PlaybackEvent::Drained { speak }));
        talk.send(Input::Brain(BrainEvent::TurnDone {
            instance: 1,
            turn,
            cost: eileen_contracts::jobs::Cost::default(),
            context_tokens: 0,
            is_error: false,
        }));
        talk.at(9_000).await;
        talk.send(Input::Worker(session, WorkerEvent::Exited { code: Some(1) }));
        let announcement = talk.speaks().await;
        assert_ne!(announcement, speak, "the job's end is announced");
        talk.at(12_000).await;
        talk.send(played(announcement, REPORT));
        talk.at(12_100).await;
    });
    let line = json!({
        "turn_id": turn_at(1_000).to_string(), "route": "job", "first_sound_ms": 1_770,
        "silence_ms": 320, "settle_ms": 400, "words_ms": 1_000, "voice_ms": 50,
    });
    assert_eq!(answered(&captured), [line]);
}

#[test]
fn an_answer_with_no_sound_has_no_line() {
    let captured = talk(core, async |mut talk| {
        talk.send(Input::Sidecar(SidecarId::Speech, ready()));
        // Stopped before its first sound, by a turn that is answered with none.
        talk.says(1_000, "Eileen, what time is it?").await;
        let first = talk.speaks().await;
        talk.says(3_100, "Eileen, stop").await;
        talk.at(5_200).await;
        talk.send(stopped(first, 0));
        // The speech process made nothing of this one.
        talk.says(6_000, "Eileen, what time is it?").await;
        let second = talk.speaks().await;
        talk.send(Input::Voice(VoiceEvent::SpeakDone { speak: second }));
        talk.at(9_000).await;
    });
    assert!(answered(&captured).is_empty(), "nothing sounded");
}

/// What the stand-in for the core answers each input about a turn with: the test's own effects,
/// one utterance for each user's input, numbered from 1.
fn speaks_for_each_user_input() -> Driver {
    let mut said = 0;
    let reply = move |input: &Input| {
        if !matches!(input, Input::User(_)) {
            return Vec::new();
        }
        said += 1;
        let routed = BusEvent::TurnRouted { route: TurnRoute::Brain, reason: String::new() };
        vec![Effect::Emit(routed), speak(said)]
    };
    scripted(Limits::default(), reply).0
}

#[test]
fn only_the_first_answer_of_a_turn_counts() {
    let captured = talk(speaks_for_each_user_input, async |talk| {
        // Two answers that sound: the first is the line.
        let one = talk.says(1_000, "").await;
        talk.about(one, super::super::toggle());
        talk.about(one, super::super::toggle());
        talk.at(3_100).await;
        talk.send(played(SpeakId::from_parts(1, 1), REPORT));
        talk.at(3_900).await;
        talk.send(played(SpeakId::from_parts(1, 2), REPORT));
        // The first stopped before its first sound: the second is not timed in its place.
        let other = talk.says(5_000, "").await;
        talk.about(other, super::super::toggle());
        talk.at(7_100).await;
        talk.send(stopped(SpeakId::from_parts(1, 3), 0));
        talk.about(other, super::super::toggle());
        talk.at(7_900).await;
        talk.send(played(SpeakId::from_parts(1, 4), REPORT));
        talk.at(8_000).await;
    });
    let turns = lines(&captured, names::TURN_ANSWERED, "turn_id", "route");
    assert_eq!(turns, [(turn_at(1_000).to_string().as_str(), "brain")]);
    assert_eq!(answered(&captured)[0]["voice_ms"], 50, "the first answer's");
}

#[test]
fn an_answer_cut_off_before_playback_s_first_report_is_timed_by_what_it_played() {
    let captured = talk(speaks_for_each_user_input, async |talk| {
        let turn = talk.says(1_000, "").await;
        talk.about(turn, super::super::toggle());
        let speak = SpeakId::from_parts(1, 1);
        talk.at(3_060).await;
        // Held before its first sample, which is no sound yet, and then stopped 20 ms in.
        let clause = 0;
        talk.send(Input::Playback(PlaybackEvent::Paused { speak, clause, samples_played: 0 }));
        talk.at(3_200).await;
        talk.send(stopped(speak, 480));
        talk.at(3_300).await;
    });
    let [line] = &answered(&captured)[..] else { panic!("one line") };
    assert_eq!(line["voice_ms"], 180, "the sound began 20 ms before the stop");
    assert_eq!(line["first_sound_ms"], 900);
}

#[test]
fn an_answer_paused_before_playback_s_first_report_is_timed_by_the_pause() {
    let captured = talk(speaks_for_each_user_input, async |talk| {
        let turn = talk.says(1_000, "").await;
        talk.about(turn, super::super::toggle());
        let (speak, clause) = (SpeakId::from_parts(1, 1), 0);
        talk.at(3_060).await;
        talk.send(Input::Playback(PlaybackEvent::Paused { speak, clause, samples_played: 480 }));
        // It goes on 400 ms later, and its first 50 ms are out 30 ms after that.
        talk.at(3_490).await;
        talk.send(played(speak, REPORT));
        talk.at(3_600).await;
    });
    let [line] = &answered(&captured)[..] else { panic!("one line") };
    assert_eq!(line["voice_ms"], 40, "the sound began 20 ms before the pause");
    assert_eq!(line["first_sound_ms"], 760);
}

#[test]
fn no_part_ends_before_it_starts_so_the_parts_add_up() {
    let captured = talk(speaks_for_each_user_input, async |talk| {
        // The report counts 50 ms of sound 20 ms after the words went to the voice, as when a late
        // device takes several buffers at once.
        let turn = talk.says(1_000, "").await;
        talk.about(turn, super::super::toggle());
        talk.at(3_020).await;
        talk.send(played(SpeakId::from_parts(1, 1), REPORT));
        // The wall clock went back 234 ms since this ID was minted, so by it the last frame, at
        // 6,834 ms, was captured after the end was heard.
        let turn = turn_at(5_234);
        talk.at(5_234).await;
        talk.send(Input::Voice(started(turn, false)));
        talk.at(6_800).await;
        talk.send(Input::Voice(ended(turn, "")));
        talk.about(turn, super::super::toggle());
        talk.at(6_900).await;
        talk.send(played(SpeakId::from_parts(1, 2), REPORT));
        talk.at(7_000).await;
    });
    let line = |ms, first_sound, settle, voice| {
        json!({
            "turn_id": turn_at(ms).to_string(), "route": "brain", "first_sound_ms": first_sound,
            "silence_ms": 320, "settle_ms": settle, "words_ms": 0, "voice_ms": voice,
        })
    };
    assert_eq!(answered(&captured), [line(1_000, 720, 400, 0), line(5_234, 370, 0, 50)]);
}

#[test]
fn a_turn_whose_speech_s_time_is_not_known_has_a_line_without_it() {
    let captured = talk(speaks_for_each_user_input, async |talk| {
        // One heard late, and one whose ID says it was minted more than a second before.
        for (speak, (from, minted, replayed)) in
            [(1, (1_000, 1_000, true)), (2, (5_000, 4_000, false))]
        {
            let turn = turn_at(minted);
            talk.at(from + 234).await;
            talk.send(Input::Voice(started(turn, replayed)));
            talk.at(from + END_MS).await;
            talk.send(Input::Voice(ended(turn, "")));
            talk.about(turn, super::super::toggle());
            talk.at(from + 2_100).await;
            talk.send(played(SpeakId::from_parts(1, speak), REPORT));
        }
        talk.at(7_200).await;
    });
    let line = |ms| {
        json!({
            "turn_id": turn_at(ms).to_string(), "route": "brain",
            "silence_ms": 320, "words_ms": 0, "voice_ms": 50,
        })
    };
    assert_eq!(answered(&captured), [line(1_000), line(4_000)]);
}

#[test]
fn speech_nobody_answers_lets_the_oldest_turn_go_past_thirty_two() {
    let captured = talk(speaks_for_each_user_input, async |talk| {
        let first = talk.says(1_000, "").await;
        let second = talk.says(3_500, "").await;
        // With these the first is the thirty-third from the newest, and the second the last kept.
        for turn in 1..=31 {
            talk.send(Input::Voice(started(turn_at(6_000 + turn), true)));
        }
        for turn in [first, second] {
            talk.about(turn, super::super::toggle());
        }
        talk.at(6_000).await;
        for speak in 1..=2 {
            talk.send(played(SpeakId::from_parts(1, speak), REPORT));
        }
        talk.at(6_100).await;
    });
    let turns = lines(&captured, names::TURN_ANSWERED, "turn_id", "route");
    assert_eq!(turns, [(turn_at(3_500).to_string().as_str(), "brain")]);
}
