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
        let script = Script::new(file).unwrap();
        Self { stub: Stub::new(script, Counter::default()), seq: 0, out: Vec::new() }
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

    /// Someone speaks for `ms` and is then quiet long enough for the turn to end.
    fn turn(&mut self, ms: usize) {
        self.hear(3_000, ms, AudioFlags::default());
        self.hear(20, 1_600, AudioFlags::default());
    }

    fn command(&mut self, cmd: SpeechCmd) {
        let frame = SpeechCommandFrame { ctx: asked_by(), span: 7, cmd };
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

/// The turn every command here belongs to.
fn asked_by() -> TraceCtx {
    TraceCtx { turn: Some(TurnId::from_parts(5, 5)), ..TraceCtx::default() }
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
    assert_eq!(run.heard(), [""], "nothing is left to say");
}

#[test]
fn a_short_pause_in_a_sentence_does_not_use_up_the_next_line() {
    let mut run = Run::new("Eileen, what time is it?\nstop");
    run.hear(3_000, 500, AudioFlags::default());
    run.hear(20, 700, AudioFlags::default());
    run.turn(800);
    assert_eq!(run.heard(), ["Eileen, what time is it?"], "one sentence, one line");
    run.turn(800);
    assert_eq!(run.heard(), ["stop"]);
}

#[test]
fn speech_is_sound_within_45_db_of_full_scale() {
    let mut run = Run::new("stop");
    run.hear(160, 1_000, AudioFlags::default());
    assert_eq!(run.events(), [], "46 dB below it is the room");
    run.hear(200, 1_000, AudioFlags::default());
    run.hear(20, 1_600, AudioFlags::default());
    assert_eq!(run.heard(), ["stop"], "44 dB below it is someone");
}

#[test]
fn a_file_is_read_as_people_save_one() {
    let heard = |file: &str| {
        let mut run = Run::new(file);
        run.turn(800);
        run.heard()
    };
    assert_eq!(heard("\u{feff}stop\r\n"), ["stop"], "from Notepad");
    let long = "a".repeat(LINE_MAX);
    assert_eq!(heard(&long), [long.as_str()], "the longest line fits its event");
    let longer = Script::new(&format!("stop\n\n{long}a\n"));
    assert_eq!(longer.err(), Some(3), "a longer one is refused by its number");
    let not_a_file = Script::load(Path::new(env!("CARGO_MANIFEST_DIR")));
    assert_eq!(not_a_file.unwrap_err().kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn a_turn_grows_word_by_word_and_is_whole_once_the_sound_stops() {
    let mut run = Run::new("open the Resolve project now please\nand then render it for the web");
    run.turn(640);
    let turn = TurnId::from_parts(1, 1);
    let partial = |text: &str, stable| {
        let text = Personal::new(text.to_owned());
        VoiceEvent::Partial { turn, text, stable }
    };
    let events = run.events();
    let [started, first, second, third, stopped, whole, ended] = events.as_slice() else {
        panic!("{events:#?}")
    };
    assert_eq!(*started, VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 1 });
    assert_eq!(*first, partial("open", false));
    assert_eq!(*second, partial("open the", false));
    assert_eq!(*third, partial("open the Resolve", false));
    assert_eq!(*stopped, VoiceEvent::SpeechEnded { turn });
    assert_eq!(*whole, partial("open the Resolve project now please", true));
    let VoiceEvent::EndOfTurn { reason, level_db, asr_confidence_pct, .. } = ended else {
        panic!("{ended:?}")
    };
    assert_eq!((*reason, *level_db, *asr_confidence_pct), (TurnEndReason::Silence, -21, 95));
    run.hear(3_000, 320, AudioFlags::default());
    let next = run.events();
    let Some(VoiceEvent::Partial { text, .. }) = next.get(1) else { panic!("{next:#?}") };
    let heard = "with the 0.3 s before it opened, time for three words of the next line";
    assert_eq!((text.get().as_str(), next.len()), ("and then render", 2), "{heard}");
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
        assert_eq!(ready.ctx, asked_by(), "it belongs to the turn that asked");
        let samples = u32::try_from(samples.len()).unwrap();
        assert_eq!(ready.event, VoiceEvent::ClauseReady { speak, clause, chars, samples });
    }
    assert!(sent.next().is_none());
}

/// The script goes where the engines will run: on a thread of their own.
const _: fn() = || {
    const fn moves<T: Send>() {}
    moves::<(Script, Lines, Loud)>();
};

fn is_done(body: &FrameBody) -> bool {
    matches!(body, FrameBody::Event(frame) if matches!(frame.event, VoiceEvent::SpeakDone { .. }))
}

#[test]
fn a_reply_longer_than_may_wait_is_ready_to_its_end_with_the_rest_unheard() {
    let mut run = Run::new("");
    let long = "a".repeat(1_000);
    run.speak(utterance(1), &[long.as_str(); 5]);
    let sent = run.sent();
    assert!(sent.last().is_some_and(is_done));
    assert_eq!(
        clauses(&sent),
        (vec![0, 1, 2], vec![(0, 480_000), (1, 480_000), (2, 480_000), (3, 0), (4, 0)]),
        "three fill what may wait, and the core hears of every clause it sent"
    );
    run.speak(utterance(1), &["Bye."]);
    assert_eq!(clauses(&run.sent()), (vec![5], vec![(5, 6_400)]), "the numbers go on");
}

/// The clauses with sound, and each one ready with its samples.
fn clauses(sent: &[FrameBody]) -> (Vec<u16>, Vec<(u16, u32)>) {
    let sounds = sent.iter().filter_map(|body| {
        if let FrameBody::Pcm { header, .. } = body { Some(header.clause) } else { None }
    });
    let ready = sent.iter().filter_map(|body| {
        if let FrameBody::Event(frame) = body
            && let VoiceEvent::ClauseReady { clause, samples, .. } = frame.event
        {
            Some((clause, samples))
        } else {
            None
        }
    });
    (sounds.collect(), ready.collect())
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
