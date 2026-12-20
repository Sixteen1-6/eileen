//! The stub's stages fed audio frames and commands directly, and the replies read back with the
//! core's codec.

use eileen_contracts::ids::Personal;
use eileen_contracts::speech::{
    AudioFlags, Frame, FrameBody, FrameReader, SpeechCheckRequest, TurnEndReason,
};

use super::*;

/// A window's length, ms.
const WINDOW_MS: usize = 32;

#[derive(Default)]
struct Counter(u128);

impl MintTurn for Counter {
    fn mint(&mut self) -> TurnId {
        self.0 += 1;
        TurnId::from_parts(1, self.0)
    }
}

struct Run {
    stub: Stub<Counter>,
    seq: u64,
    out: Vec<u8>,
}

impl Run {
    fn new(file: &str) -> Self {
        Self { stub: Stub::new(Script::new(file), Counter::default()), seq: 0, out: Vec::new() }
    }

    /// Hears `ms` of sound at `level`, the first window with `flags`.
    fn hear(&mut self, level: i16, ms: usize, flags: AudioFlags) {
        for window in 0..ms / WINDOW_MS {
            self.seq += 1;
            let flags = if window == 0 { flags } else { AudioFlags::default() };
            let samples = Box::new([level; AUDIO_FRAME_SAMPLES]);
            let frame = AudioIn { flags, source: 0, seq: self.seq, samples };
            self.stub.audio(frame, &mut Replies::stamped(self.seq, &mut self.out));
        }
    }

    /// Someone speaks for `ms` and then pauses long enough for the turn to end.
    fn turn(&mut self, ms: usize) {
        self.hear(3_000, ms, AudioFlags::default());
        self.hear(20, 320, AudioFlags::default());
    }

    fn command(&mut self, cmd: SpeechCmd) {
        let frame = SpeechCommandFrame { ctx: TraceCtx::default(), span: 7, cmd };
        self.stub.command(frame, &mut Replies::stamped(self.seq, &mut self.out));
    }

    fn speak(&mut self, speak: SpeakId, clauses: &[&str]) {
        let clauses: Vec<String> = clauses.iter().map(|&clause| clause.to_owned()).collect();
        let whole_line = clauses.join(" ");
        self.command(SpeechCmd::Speak { speak, voice: "any".to_owned(), clauses, whole_line });
    }

    /// What the core was sent since the last look.
    fn sent(&mut self) -> Vec<FrameBody> {
        let (out, mut reader) =
            (std::mem::take(&mut self.out), FrameReader::for_core_after_hello());
        let (mut rest, mut bodies) = (&*out, Vec::new());
        while !rest.is_empty() {
            let (taken, frame) = reader.feed(rest).unwrap();
            rest = &rest[taken..];
            bodies.extend(frame.map(|Frame { body, .. }| body));
        }
        bodies
    }

    fn events(&mut self) -> Vec<VoiceEvent> {
        let event =
            |body| if let FrameBody::Event(frame) = body { Some(frame.event) } else { None };
        self.sent().into_iter().filter_map(event).collect()
    }

    /// The final words of each turn that ended since the last look.
    fn heard(&mut self) -> Vec<String> {
        let ended = |event| {
            if let VoiceEvent::EndOfTurn { text, .. } = event {
                Some(text.get().clone())
            } else {
                None
            }
        };
        self.events().into_iter().filter_map(ended).collect()
    }
}

fn utterance(n: u128) -> SpeakId {
    SpeakId::from_parts(1, n)
}

#[test]
fn each_turn_the_sound_makes_says_the_file_s_next_line() {
    let mut run = Run::new("Eileen, what time is it?\n\n  stop  \n");
    run.hear(20, 1_000, AudioFlags::default());
    assert_eq!(run.events(), [], "a quiet room says nothing");
    run.turn(800);
    assert_eq!(run.heard(), ["Eileen, what time is it?"]);
    run.turn(800);
    assert_eq!(run.heard(), ["stop"], "blank lines and the space around a line are not heard");
    run.turn(800);
    assert_eq!(run.heard(), Vec::<String>::new(), "nothing is left to say");
    run.hear(20, 1_000, AudioFlags::default());
    assert_eq!(run.heard(), [""], "and the turn ends when its silence runs out");
}

#[test]
fn a_turn_grows_word_by_word_and_is_whole_once_the_sound_stops() {
    let mut run = Run::new("open the Resolve project now please");
    run.turn(600);
    let turn = TurnId::from_parts(1, 1);
    let partial = |text: &str, stable| {
        let text = Personal::new(text.to_owned());
        VoiceEvent::Partial { turn, text, stable }
    };
    let events = run.events();
    let [started, first, second, third, stopped, whole, ended] = events.as_slice() else {
        panic!("{events:#?}")
    };
    assert_eq!(*started, VoiceEvent::SpeechStarted { turn, source: 0, replayed: false });
    assert_eq!(*first, partial("open", false));
    assert_eq!(*second, partial("open the", false));
    assert_eq!(*third, partial("open the Resolve", false));
    assert_eq!(*stopped, VoiceEvent::SpeechEnded { turn });
    assert_eq!(*whole, partial("open the Resolve project now please", true));
    let VoiceEvent::EndOfTurn { reason, level_db, .. } = ended else { panic!("{ended:?}") };
    assert_eq!((*reason, *level_db), (TurnEndReason::SmartTurn, -21));
}

#[test]
fn the_turn_after_a_lost_one_says_the_lost_line() {
    let mut run = Run::new("first\nsecond");
    run.hear(3_000, 800, AudioFlags::default());
    run.hear(20, 320, AudioFlags::BREAK);
    assert_eq!(run.heard(), Vec::<String>::new(), "capture broke before the turn ended");
    run.turn(800);
    run.turn(800);
    assert_eq!(run.heard(), ["first", "second"]);
}

#[test]
fn a_reply_is_a_tone_as_long_as_its_words_take_to_say() {
    let mut run = Run::new("");
    run.speak(utterance(1), &["It is nine.", "Anything else?"]);
    run.speak(utterance(1), &["No?"]);
    run.speak(utterance(2), &["Bye."]);
    let expected = [(1, 0, 11), (1, 1, 14), (1, 2, 3), (2, 0, 4)];
    let mut sent = run.sent().into_iter().filter(|body| !is_done(body));
    for (speak, clause, chars) in expected {
        let Some(FrameBody::Pcm { header, samples }) = sent.next() else { panic!("no sound") };
        let speak = utterance(speak);
        assert_eq!(header, PcmHeader { speak, clause, sample_rate: 24_000 });
        assert_eq!(samples.len(), usize::try_from(chars).unwrap() * 1_600);
        assert!(samples.iter().any(|&sample| sample > 1_000), "it can be heard");
        let Some(FrameBody::Event(ready)) = sent.next() else { panic!("not ready") };
        let samples = u32::try_from(samples.len()).unwrap();
        assert_eq!(ready.event, VoiceEvent::ClauseReady { speak, clause, chars, samples });
    }
    assert!(sent.next().is_none());
}

fn is_done(body: &FrameBody) -> bool {
    matches!(body, FrameBody::Event(frame) if matches!(frame.event, VoiceEvent::SpeakDone { .. }))
}

#[test]
fn a_reply_longer_than_may_wait_is_cut_at_a_clause_and_still_done() {
    let mut run = Run::new("");
    let long = "a".repeat(1_000);
    run.speak(utterance(1), &[long.as_str(); 5]);
    let sent = run.sent();
    let sounds = sent.iter().filter_map(|body| {
        if let FrameBody::Pcm { samples, .. } = body { Some(samples.len()) } else { None }
    });
    assert_eq!(sounds.collect::<Vec<_>>(), [CLAUSE_MAX; 3], "then over 2 MiB would wait");
    assert_eq!(sent.len(), 7, "each is ready, and the reply is done: {}", sent.len());
    assert!(sent.last().is_some_and(is_done));
}

#[test]
fn a_check_is_answered_with_why_it_cannot_run() {
    let mut run = Run::new("");
    let check = SpeechCheckRequest::NameRecognisable { name: "Eileen".to_owned() };
    run.command(SpeechCmd::Check { request: 9, check });
    run.command(SpeechCmd::Embed { request: 10, text: Personal::new("hello".to_owned()) });
    let events = run.events();
    let [VoiceEvent::CheckResult { request: 9, result }] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert!(matches!(result, SpeechCheck::Unavailable { .. }), "{result:?}");
}
