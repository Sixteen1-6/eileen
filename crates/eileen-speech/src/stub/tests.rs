//! The stub's engines behind the process's real stages and threads, fed audio frames and commands
//! directly, and the replies read back with the core's codec. The threads answer when they do, so
//! a test waits for what it expects, under a guard against a hang that is never a measurement.

use std::sync::Arc;

use eileen_contracts::ids::{Personal, SpeakId, TraceCtx, TurnId};
use eileen_contracts::speech::{
    AudioFlags, Frame, FrameBody, FrameReader, JudgeState, PcmHeader, SpeechCheck,
    SpeechCheckRequest, SpeechCmd, SpeechCommandFrame, TurnEndReason, VoiceEvent,
};
use eileen_stdx::clock::{Clock, SystemClock};
use tokio::time::{Instant, timeout};

use super::*;
use crate::engines::{self, Loaded};
use crate::lane::EngineThread;
use crate::listen::MintTurn;
use crate::pipe::{AudioIn, Replies, Stages};
use crate::speaking::Speaking;
use crate::stages::{Listening, Speech};

/// A window's length, ms.
const WINDOW_MS: usize = 32;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Counter(u128);

impl MintTurn for Counter {
    fn mint(&mut self) -> TurnId {
        self.0 += 1;
        TurnId::from_parts(1, 1_000 + self.0)
    }
}

struct Run<S> {
    stages: S,
    _threads: Vec<EngineThread>,
    seq: u64,
    out: Vec<u8>,
    reader: FrameReader,
    /// What was read and not looked at yet.
    sent: Vec<FrameBody>,
}

fn run(file: &str) -> Run<impl Stages> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let Loaded { ears, detector, voice, judge, threads } =
        engines::stub(Script::new(file).unwrap(), &clock).unwrap();
    let speaking = Speaking::new(voice, Instant::now());
    let stages = Speech::new(Listening::new(ears, detector, Counter::default()), speaking, judge);
    Run {
        stages,
        _threads: threads,
        seq: 0,
        out: Vec::new(),
        reader: FrameReader::for_core_after_hello(),
        sent: Vec::new(),
    }
}

impl<S: Stages> Run<S> {
    /// Hears `ms` of sound at `level`, the first window with `flags`.
    fn hear(&mut self, level: i16, ms: usize, flags: AudioFlags) {
        for window in 0..ms / WINDOW_MS {
            self.seq += 1;
            let flags = if window == 0 { flags } else { AudioFlags::default() };
            let samples = Box::new([level; AUDIO_FRAME_SAMPLES]);
            let frame = AudioIn { flags, source: 0, seq: self.seq, samples };
            self.stages.audio(frame, &mut Replies::stamped(self.seq, &mut self.out));
        }
        self.read();
    }

    /// Someone speaks for `ms` and is then quiet long enough for the turn to end.
    fn turn(&mut self, ms: usize) {
        self.hear(3_000, ms, AudioFlags::default());
        self.hear(20, 1_600, AudioFlags::default());
    }

    fn command(&mut self, cmd: SpeechCmd) {
        let frame = SpeechCommandFrame { ctx: asked_by(), span: 7, cmd };
        self.stages.command(frame, &mut Replies::stamped(self.seq, &mut self.out));
        self.read();
    }

    fn speak(&mut self, speak: SpeakId, clauses: &[&str]) {
        let clauses: Vec<String> = clauses.iter().map(|&clause| clause.to_owned()).collect();
        let whole_line = clauses.join(" ");
        self.command(SpeechCmd::Speak { speak, voice: "any".to_owned(), clauses, whole_line });
    }

    fn read(&mut self) {
        let out = std::mem::take(&mut self.out);
        let mut rest = &*out;
        while !rest.is_empty() {
            let (taken, frame) = self.reader.feed(rest).unwrap();
            rest = &rest[taken..];
            self.sent.extend(frame.map(|Frame { body, .. }| body));
        }
    }

    /// Lets the engines' threads answer until `enough` holds for what was sent.
    async fn until(&mut self, enough: impl Fn(&[FrameBody]) -> bool) -> Vec<FrameBody> {
        while !enough(&self.sent) {
            timeout(HANG, self.stages.ready()).await.expect("a hang");
            self.stages.pump(&mut Replies::stamped(self.seq, &mut self.out)).unwrap();
            self.read();
        }
        std::mem::take(&mut self.sent)
    }

    /// The events sent until `ends` turns have ended.
    async fn events(&mut self, ends: usize) -> Vec<VoiceEvent> {
        let ended = |sent: &[FrameBody]| events(sent).filter(is_end).count() >= ends;
        let sent = self.until(ended).await;
        events(&sent).collect()
    }

    /// The final words of the next `ends` turns.
    async fn heard(&mut self, ends: usize) -> Vec<String> {
        let words = |event| {
            let VoiceEvent::EndOfTurn { text, .. } = event else { return None };
            Some(text.get().clone())
        };
        self.events(ends).await.into_iter().filter_map(words).collect()
    }
}

fn events(sent: &[FrameBody]) -> impl Iterator<Item = VoiceEvent> {
    sent.iter().filter_map(|body| {
        let FrameBody::Event(frame) = body else { return None };
        Some(frame.event.clone())
    })
}

fn is_end(event: &VoiceEvent) -> bool {
    matches!(event, VoiceEvent::EndOfTurn { .. })
}

/// The turn every command here belongs to.
fn asked_by() -> TraceCtx {
    TraceCtx { turn: Some(TurnId::from_parts(5, 5)), ..TraceCtx::default() }
}

fn utterance(n: u128) -> SpeakId {
    SpeakId::from_parts(1, n)
}

#[tokio::test]
async fn each_turn_the_sound_makes_says_the_file_s_next_line() {
    let mut run = run("Eileen, what time is it?\n\n  stop  \n");
    run.hear(20, 1_000, AudioFlags::default());
    assert_eq!(run.sent, [], "a quiet room says nothing");
    run.turn(800);
    assert_eq!(run.heard(1).await, ["Eileen, what time is it?"]);
    run.turn(800);
    let said = "blank lines and the space around a line are not heard";
    assert_eq!(run.heard(1).await, ["stop"], "{said}");
    run.turn(800);
    assert_eq!(run.heard(1).await, [""], "nothing is left to say");
}

#[tokio::test]
async fn a_short_pause_in_a_sentence_does_not_use_up_the_next_line() {
    let mut run = run("Eileen, what time is it?\nstop");
    run.hear(3_000, 500, AudioFlags::default());
    run.hear(20, 700, AudioFlags::default());
    run.turn(800);
    assert_eq!(run.heard(1).await, ["Eileen, what time is it?"], "one sentence, one line");
    run.turn(800);
    assert_eq!(run.heard(1).await, ["stop"]);
}

/// The judge of unnamed speech is the real thread behind the pipe's stages, and only a line's mark
/// decides. After no word of these lines does a turn wait for more, as it would after "the": the
/// quiet here can be over before the next word is recognized.
#[tokio::test]
async fn a_line_s_mark_is_what_the_judge_says_and_is_not_heard() {
    let mut run = run("@no want coffee?\n@yes  how far is mars\n@maybe so\nEileen, stop");
    let sent = run.until(|sent| !sent.is_empty()).await;
    assert_eq!(events(&sent).collect::<Vec<_>>(), [VoiceEvent::Judge(JudgeState::Ready)]);
    for (n, (heard, said, verdict)) in (0..).zip([
        ("want coffee?", "want coffee?", Judgement::No),
        ("how far is mars", "and then how far is mars", Judgement::Yes),
        ("@maybe so", "@maybe so", Judgement::Unsure),
        ("Eileen, stop", "Eileen, stop", Judgement::Unsure),
    ]) {
        run.turn(800);
        assert_eq!(run.heard(1).await, [heard]);
        let turn = TurnId::from_parts(9, n);
        let said = Personal::new(said.to_owned());
        run.command(SpeechCmd::Judge { turn, said, before: Vec::new() });
        let sent = run.until(|sent| !sent.is_empty()).await;
        assert_eq!(events(&sent).collect::<Vec<_>>(), [VoiceEvent::Judged { turn, verdict }]);
    }
}

/// The core sends the last [`JUDGE_CHARS`] characters of what was said.
#[test]
fn a_mark_holds_for_a_line_longer_than_what_the_judge_hears() {
    let said = "så är det ".repeat(100);
    let said = said.trim_end();
    let mut marked = Script::new(&format!("@no {said}")).unwrap().marked().unwrap();
    let heard = said.chars().skip(said.chars().count() - JUDGE_CHARS).collect::<String>();
    assert_eq!(marked.verdict(&heard, &[]), Ok(Judgement::No));
    assert_eq!(marked.verdict("så är det", &[]), Ok(Judgement::Unsure), "other words");
}

#[tokio::test]
async fn a_file_without_a_mark_has_no_judge() {
    let mut run = run("stop");
    run.command(SpeechCmd::Judge {
        turn: TurnId::from_parts(9, 9),
        said: Personal::new("stop".to_owned()),
        before: Vec::new(),
    });
    run.turn(800);
    let events = run.events(1).await;
    let of_the_judge =
        |event: &VoiceEvent| matches!(event, VoiceEvent::Judge(_) | VoiceEvent::Judged { .. });
    assert!(!events.iter().any(of_the_judge), "{events:?}");
}

#[tokio::test]
async fn speech_is_sound_within_45_db_of_full_scale() {
    let mut run = run("stop");
    run.hear(160, 1_000, AudioFlags::default());
    assert_eq!(run.sent, [], "46 dB below it is the room");
    run.hear(200, 1_000, AudioFlags::default());
    run.hear(20, 1_600, AudioFlags::default());
    assert_eq!(run.heard(1).await, ["stop"], "44 dB below it is someone");
}

#[tokio::test]
async fn a_file_is_read_as_people_save_one() {
    for (file, line) in
        [("\u{feff}stop\r\n", "stop".to_owned()), (&"a".repeat(LINE_MAX), "a".repeat(LINE_MAX))]
    {
        let mut run = run(file);
        run.turn(800);
        assert_eq!(run.heard(1).await, [line], "from Notepad, and the longest line fits its event");
    }
    let longer = Script::new(&format!("stop\n\n{}a\n", "a".repeat(LINE_MAX)));
    assert_eq!(longer.err(), Some(3), "a longer one is refused by its number");
    let not_a_file = Script::load(Path::new(env!("CARGO_MANIFEST_DIR")));
    assert_eq!(not_a_file.unwrap_err().kind(), io::ErrorKind::InvalidInput);
}

#[tokio::test]
async fn a_turn_grows_word_by_word_on_the_recognizer_s_thread_and_is_whole_at_its_end() {
    let line = "open the Resolve project now please";
    let mut run = run(line);
    // The turn opens at the eighth window with all eight; a word is had every sixth after that.
    for window in 1..=20 {
        run.hear(3_000, WINDOW_MS, AudioFlags::default());
        if [8, 12, 18].contains(&window) {
            // The thread rings once it has the next word, and the next window shows it.
            timeout(HANG, run.stages.ready()).await.expect("a hang");
            run.stages.pump(&mut Replies::stamped(run.seq, &mut run.out)).unwrap();
        }
    }
    run.hear(20, 1_600, AudioFlags::default());
    let events = run.events(1).await;
    let turn = TurnId::from_parts(1, 1_001);
    assert_eq!(events[0], VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 1 });
    let partials: Vec<&str> = events
        .iter()
        .filter_map(|event| {
            let VoiceEvent::Partial { text, stable: false, turn: of } = event else { return None };
            (*of == turn).then(|| text.get().as_str())
        })
        .collect();
    assert!(partials.len() >= 3, "one for each word had while speaking: {events:#?}");
    assert!(partials.windows(2).all(|two| two[1].starts_with(two[0])), "{partials:?}");
    assert!(partials.iter().all(|partial| line.starts_with(partial)), "{partials:?}");
    assert!(partials[0].split(' ').count() < 6, "words come before the end: {partials:?}");
    let Some(VoiceEvent::EndOfTurn { text, reason, level_db, asr_confidence_pct, .. }) =
        events.last()
    else {
        panic!("{events:#?}")
    };
    assert_eq!(text, &Personal::new(line.to_owned()));
    assert_eq!((*reason, *level_db, *asr_confidence_pct), (TurnEndReason::Silence, -21, 95));
}

#[tokio::test]
async fn the_turn_after_a_lost_one_says_the_lost_line() {
    let mut run = run("first\nsecond");
    run.hear(3_000, 800, AudioFlags::default());
    run.hear(20, 320, AudioFlags::BREAK);
    run.turn(800);
    run.turn(800);
    let said = "capture broke before the first turn ended, so the next one says its line";
    assert_eq!(run.heard(2).await, ["first", "second"], "{said}");
}

#[tokio::test]
async fn a_reply_is_a_tone_as_long_as_its_words_take_to_say_from_the_voice_s_thread() {
    let mut run = run("");
    run.speak(utterance(1), &["It is nine.", "Anything else?"]);
    run.speak(utterance(1), &["No?"]);
    run.speak(utterance(2), &["Bye."]);
    let done = |sent: &[FrameBody]| {
        events(sent).filter(|event| matches!(event, VoiceEvent::SpeakDone { .. })).count() == 3
    };
    let sent = run.until(done).await;
    let mut sent = sent.into_iter().filter(|body| !is_done(body));
    for (speak, clause, chars) in [(1, 0, 11), (1, 1, 14), (1, 2, 3), (2, 0, 4)] {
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

fn is_done(body: &FrameBody) -> bool {
    matches!(body, FrameBody::Event(frame) if matches!(frame.event, VoiceEvent::SpeakDone { .. }))
}

/// The stand-ins go where the engines run: on threads of their own.
const _: fn() = || {
    const fn moves<T: Send>() {}
    moves::<(Script, Lines, Said, Loud, Tone)>();
};

#[tokio::test]
async fn a_check_is_answered_with_why_it_cannot_run() {
    let mut run = run("");
    let check = SpeechCheckRequest::NameRecognisable { name: "Eileen".to_owned() };
    run.command(SpeechCmd::Check { request: 9, check });
    run.command(SpeechCmd::Embed { request: 10, text: Personal::new("hello".to_owned()) });
    let events: Vec<VoiceEvent> = events(&run.sent).collect();
    let [VoiceEvent::CheckResult { request: 9, result }] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert!(matches!(result, SpeechCheck::Unavailable { .. }), "{result:?}");
}
