//! The adapter against a fake engine written in Rust: the test plays the command's side of the
//! protocol over an in-memory pipe, on paused time, and each launch hands the test a fresh
//! pipe as the supervisor would start a fresh process.

use std::collections::BTreeMap;
use std::time::Duration;

use eileen_contracts::ids::{SpeakId, TraceCtx};
use eileen_contracts::speech::{
    Frame, FrameBody, FrameHeader, FrameReader, LanguageSupport, PcmHeader, SpeechCmd,
    SpeechCommandFrame, SpeechEventFrame, VoiceEvent,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::{ACK_LIMIT, CLAUSE_LIMIT, CommandSynth, LOAD_LIMIT, Launch, Pipe};
use crate::engine::{Chunk, EngineError, Pace, Synth, Synthesis, Utterance};

const SPEAK: SpeakId = SpeakId::from_parts(1, 42);
const NEXT: SpeakId = SpeakId::from_parts(2, 43);
const CLAUSES: [&str; 2] = ["Hello,\nSam.", "The render is done."];
const LINE: &str = "Hello,\nSam. The render is done.";

/// Each launch hands the engine's end of a new pipe to the test. A short pipe splits frames
/// even when both ends write a whole frame at once.
struct Fake {
    engines: mpsc::Sender<DuplexStream>,
    capacity: usize,
}

impl Launch for Fake {
    fn launch(&mut self) -> Result<Pipe, EngineError> {
        let (client, engine) = tokio::io::duplex(self.capacity);
        self.engines.try_send(engine).map_err(|_| EngineError::Start)?;
        let (read, write) = tokio::io::split(client);
        Ok(Pipe::new(read, write, None))
    }
}

fn synth_with(capacity: usize) -> (CommandSynth<Fake>, mpsc::Receiver<DuplexStream>) {
    let (engines, launches) = mpsc::channel(8);
    (CommandSynth::new(LanguageSupport::Any, Fake { engines, capacity }), launches)
}

fn synth() -> (CommandSynth<Fake>, mpsc::Receiver<DuplexStream>) {
    synth_with(64)
}

fn clauses() -> Vec<String> {
    CLAUSES.map(str::to_owned).to_vec()
}

fn utterance(speak: SpeakId, clauses: &[String]) -> Utterance<'_> {
    Utterance { ctx: TraceCtx::default(), speak, voice: "Sam", clauses, whole_line: LINE }
}

fn pcm(speak: SpeakId, clause: u16, samples: Vec<i16>) -> FrameBody {
    FrameBody::Pcm { header: PcmHeader { speak, clause, sample_rate: 24_000 }, samples }
}

fn event(event: VoiceEvent) -> FrameBody {
    FrameBody::Event(SpeechEventFrame { ctx: TraceCtx::default(), span: 0, event })
}

fn ready(speak: SpeakId, clause: u16, chars: u32, samples: u32) -> FrameBody {
    event(VoiceEvent::ClauseReady { speak, clause, chars, samples })
}

fn done(speak: SpeakId) -> FrameBody {
    event(VoiceEvent::SpeakDone { speak })
}

fn chars(text: &str) -> u32 {
    u32::try_from(text.chars().count()).unwrap()
}

/// The fake engine: one running instance of the command.
struct Engine(DuplexStream);

impl Engine {
    async fn next(launches: &mut mpsc::Receiver<DuplexStream>) -> Self {
        Self(launches.recv().await.expect("the adapter started the engine"))
    }

    /// Reads one frame with the shared codec, as a Rust engine would.
    async fn command(&mut self) -> SpeechCmd {
        let mut reader = FrameReader::for_speech();
        let mut byte = [0];
        loop {
            self.0.read_exact(&mut byte).await.unwrap();
            if let (1, Some(frame)) = reader.feed(&byte).unwrap() {
                assert_eq!((frame.seq, frame.turn, frame.source), (0, [0; 16], 0), "zero header");
                let FrameBody::Command(command) = frame.body else { panic!("expected a command") };
                return command.cmd;
            }
        }
    }

    /// Reads the `Speak` request and checks everything but its id and clauses.
    async fn utterance(&mut self) -> (SpeakId, Vec<String>) {
        let SpeechCmd::Speak { speak, voice, clauses, whole_line } = self.command().await else {
            panic!("expected Speak");
        };
        assert_eq!((voice.as_str(), whole_line.as_str()), ("Sam", LINE), "voice and line");
        (speak, clauses)
    }

    async fn send(&mut self, body: FrameBody) {
        self.write(&Frame::new(body).encode().unwrap()).await;
    }

    async fn write(&mut self, bytes: &[u8]) {
        self.0.write_all(bytes).await.unwrap();
    }

    /// Speaks one clause in the given chunks, then closes it with matching counts.
    async fn clause(&mut self, speak: SpeakId, clause: u16, text: &str, chunks: &[&[i16]]) {
        let mut total = 0;
        for samples in chunks {
            total += u32::try_from(samples.len()).unwrap();
            self.send(pcm(speak, clause, samples.to_vec())).await;
        }
        self.send(ready(speak, clause, chars(text), total)).await;
    }

    /// Answers a whole utterance correctly.
    async fn reply(&mut self) {
        let (speak, clauses) = self.utterance().await;
        for (clause, text) in (0..).zip(&clauses) {
            self.clause(speak, clause, text, &[&[7, 7]]).await;
        }
        self.send(done(speak)).await;
    }
}

/// An owned copy of what reached playback.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Heard {
    Pcm(u16, Vec<i16>),
    End(u16, u32, u16),
}

impl From<Chunk<'_>> for Heard {
    fn from(chunk: Chunk<'_>) -> Self {
        match chunk {
            Chunk::Pcm { clause, samples } => Self::Pcm(clause, samples.to_vec()),
            Chunk::ClauseEnd { clause, samples, rtf_per_mille } => {
                Self::End(clause, samples, rtf_per_mille)
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_clause_round_trip_streams_pcm_in_order_and_reuses_the_engine() {
    let (mut synth, mut launches) = synth();
    let clauses = clauses();
    let engine = async {
        let mut engine = Engine::next(&mut launches).await;
        for expected in [SPEAK, NEXT] {
            let (speak, got) = engine.utterance().await;
            assert_eq!((speak, got.as_slice()), (expected, clauses.as_slice()), "the core's ids");
            engine.clause(speak, 0, &clauses[0], &[&[1, 2], &[3]]).await;
            engine.clause(speak, 1, &clauses[1], &[&[4]]).await;
            engine.send(done(speak)).await;
        }
        assert!(launches.try_recv().is_err(), "one process served both utterances");
    };
    let client = async {
        let mut heard = Vec::new();
        let mut sink = |chunk: Chunk<'_>| {
            heard.push(Heard::from(chunk));
            true
        };
        for (speak, cold) in [(SPEAK, true), (NEXT, false)] {
            let result = synth.speak(utterance(speak, &clauses), &mut sink).await;
            let expected = Synthesis::Complete { rtf_per_mille: 0, cold };
            assert_eq!(result, Ok(expected), "no time passed; only the first started the engine");
        }
        heard
    };
    let (heard, ()) = tokio::join!(client, engine);
    let one = [
        Heard::Pcm(0, vec![1, 2]),
        Heard::Pcm(0, vec![3]),
        Heard::End(0, 3, 0),
        Heard::Pcm(1, vec![4]),
        Heard::End(1, 1, 0),
    ];
    assert_eq!(heard, [one.clone(), one].concat(), "each clause in order, closed by its end");
}

#[tokio::test(start_paused = true)]
async fn cancel_mid_clause_sends_cancel_and_drops_late_pcm() {
    let (mut synth, mut launches) = synth();
    let clauses = clauses();
    let engine = async {
        let mut engine = Engine::next(&mut launches).await;
        let (speak, _) = engine.utterance().await;
        engine.send(pcm(speak, 0, vec![1])).await;
        assert_eq!(engine.command().await, SpeechCmd::Cancel { speak: SPEAK }, "core's id");
        engine.send(pcm(speak, 0, vec![2])).await;
        engine.send(ready(speak, 0, chars(&clauses[0]), 2)).await;
        engine.send(done(speak)).await;
        engine.reply().await;
    };
    let client = async {
        let mut heard = Vec::new();
        let mut stop = |chunk: Chunk<'_>| {
            heard.push(Heard::from(chunk));
            false
        };
        let first = synth.speak(utterance(SPEAK, &clauses), &mut stop).await;
        assert_eq!(first, Ok(Synthesis::Cancelled), "the engine acknowledged");
        assert_eq!(heard, [Heard::Pcm(0, vec![1])], "nothing after the cancel reached playback");
        let second = synth.speak(utterance(NEXT, &clauses), &mut |_| true).await;
        assert!(matches!(second, Ok(Synthesis::Complete { .. })), "the same engine: {second:?}");
    };
    tokio::join!(client, engine);
    assert!(launches.try_recv().is_err(), "the engine survived the cancel");
}

#[tokio::test(start_paused = true)]
async fn an_unacknowledged_cancel_stops_the_engine_without_counting_a_failure() {
    let (mut synth, mut launches) = synth();
    let clauses = clauses();
    let engine = async {
        for _ in 0..4 {
            let mut engine = Engine::next(&mut launches).await;
            let (speak, _) = engine.utterance().await;
            engine.send(pcm(speak, 0, vec![1])).await;
            assert_eq!(engine.command().await, SpeechCmd::Cancel { speak }, "the cancel came");
            assert_eq!(engine.0.read(&mut [0]).await.unwrap(), 0, "then the adapter closed it");
        }
        Engine::next(&mut launches).await.reply().await;
    };
    let client = async {
        for _ in 0..4 {
            let start = Instant::now();
            let result = synth.speak(utterance(SPEAK, &clauses), &mut |_| false).await;
            assert_eq!(result, Ok(Synthesis::Cancelled), "the audio stopped all the same");
            assert_eq!(start.elapsed(), ACK_LIMIT, "the cancel did not wait for the whole clause");
        }
        let last = synth.speak(utterance(NEXT, &clauses), &mut |_| true).await;
        assert!(
            matches!(last, Ok(Synthesis::Complete { cold: true, .. })),
            "not given up: {last:?}"
        );
    };
    tokio::join!(client, engine);
}

#[tokio::test(start_paused = true)]
async fn a_kept_engine_that_died_while_idle_is_replaced_within_the_utterance() {
    let (mut synth, mut launches) = synth();
    let clauses = clauses();
    let engine = async {
        // Each instance exits once it has answered.
        Engine::next(&mut launches).await.reply().await;
        Engine::next(&mut launches).await.reply().await;
    };
    let client = async {
        let first = synth.speak(utterance(SPEAK, &clauses), &mut |_| true).await;
        assert!(matches!(first, Ok(Synthesis::Complete { cold: true, .. })), "{first:?}");
        let second = synth.speak(utterance(NEXT, &clauses), &mut |_| true).await;
        assert!(matches!(second, Ok(Synthesis::Complete { cold: true, .. })), "{second:?}");
    };
    tokio::join!(client, engine);
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_exits_mid_clause_is_started_again() {
    let (mut synth, mut launches) = synth();
    let clauses = clauses();
    let engine = async {
        let mut first = Engine::next(&mut launches).await;
        let (speak, _) = first.utterance().await;
        first.send(pcm(speak, 0, vec![1])).await;
        drop(first);
        Engine::next(&mut launches).await.reply().await;
    };
    let client = async {
        let mut heard = Vec::new();
        let mut sink = |chunk: Chunk<'_>| {
            heard.push(Heard::from(chunk));
            true
        };
        let first = synth.speak(utterance(SPEAK, &clauses), &mut sink).await;
        assert_eq!(first, Err(EngineError::Exited), "the pipe closed mid-clause");
        let second = synth.speak(utterance(NEXT, &clauses), &mut sink).await;
        assert!(matches!(second, Ok(Synthesis::Complete { .. })), "restarted: {second:?}");
        heard
    };
    let (heard, ()) = tokio::join!(client, engine);
    assert_eq!(heard.first(), Some(&Heard::Pcm(0, vec![1])), "audio before the exit was played");
    assert_eq!(heard.len(), 5, "then the restarted engine's two clauses: {heard:?}");
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_keeps_exiting_is_given_up() {
    let (mut synth, mut launches) = synth();
    let clauses = clauses();
    let engine = async {
        for _ in 0..4 {
            drop(Engine::next(&mut launches).await);
        }
    };
    let client = async {
        for _ in 0..4 {
            let result = synth.speak(utterance(SPEAK, &clauses), &mut |_| true).await;
            assert_eq!(result, Err(EngineError::Exited), "started, then gone");
        }
        let result = synth.speak(utterance(SPEAK, &clauses), &mut |_| true).await;
        assert_eq!(result, Err(EngineError::GaveUp), "three restarts in the window at most");
    };
    tokio::join!(client, engine);
    assert!(launches.try_recv().is_err(), "no fifth start");
}

/// Replies the engine may never send, each checked on a fresh adapter that has played nothing.
fn malformed_first_replies() -> Vec<Vec<u8>> {
    let encode = |body| Frame::new(body).encode().unwrap();
    let mut oversized = [0; FrameHeader::SIZE];
    oversized[0] = 4;
    oversized[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    vec![
        oversized.to_vec(),
        vec![4; 8],
        encode(pcm(SPEAK, 0, Vec::new())),
        encode(FrameBody::Pcm {
            header: PcmHeader { speak: SPEAK, clause: 0, sample_rate: 16_000 },
            samples: vec![1],
        }),
        encode(pcm(NEXT, 0, vec![1])),
        encode(pcm(SPEAK, 1, vec![1])),
        encode(ready(SPEAK, 0, chars(CLAUSES[0]), 0)),
        encode(done(SPEAK)),
        encode(done(NEXT)),
        encode(event(VoiceEvent::Health { rtf_by_engine: BTreeMap::new() })),
        encode(FrameBody::Ping),
        Frame { seq: 7, ..Frame::new(pcm(SPEAK, 0, vec![1])) }.encode().unwrap(),
        encode(FrameBody::Command(SpeechCommandFrame {
            ctx: TraceCtx::default(),
            span: 0,
            cmd: SpeechCmd::Cancel { speak: SPEAK },
        })),
    ]
}

#[tokio::test(start_paused = true)]
async fn malformed_frames_never_reach_playback() {
    let clauses = clauses();
    for bad in malformed_first_replies() {
        let (mut synth, mut launches) = synth();
        let engine = async {
            let mut engine = Engine::next(&mut launches).await;
            engine.utterance().await;
            // The adapter may hang up as soon as it has read enough to refuse the frame.
            if let Err(error) = engine.0.write_all(&bad).await {
                assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe, "only a hang-up");
            }
        };
        let mut sink =
            |chunk: Chunk<'_>| -> bool { panic!("invalid audio reached playback: {chunk:?}") };
        let call = synth.speak(utterance(SPEAK, &clauses), &mut sink);
        let (result, ()) = tokio::join!(call, engine);
        assert_eq!(result, Err(EngineError::Malformed), "{bad:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_end_of_clause_must_match_what_arrived() {
    let clauses = clauses();
    let first = chars(&clauses[0]);
    for bad in [
        ready(SPEAK, 0, first, 2),
        ready(SPEAK, 0, first + 1, 1),
        ready(SPEAK, 1, chars(&clauses[1]), 1),
        ready(NEXT, 0, first, 1),
        pcm(SPEAK, 1, vec![2]),
        done(SPEAK),
    ] {
        let (mut synth, mut launches) = synth();
        let engine = async {
            let mut engine = Engine::next(&mut launches).await;
            engine.utterance().await;
            engine.send(pcm(SPEAK, 0, vec![1])).await;
            engine.send(bad.clone()).await;
        };
        let mut heard = Vec::new();
        let mut sink = |chunk: Chunk<'_>| {
            heard.push(Heard::from(chunk));
            true
        };
        let call = synth.speak(utterance(SPEAK, &clauses), &mut sink);
        let (result, ()) = tokio::join!(call, engine);
        assert_eq!(result, Err(EngineError::Malformed), "{bad:?}");
        assert_eq!(heard, [Heard::Pcm(0, vec![1])], "only the valid chunk: {bad:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_engine_slower_than_real_time_is_measured_and_not_cut_off() {
    let (mut synth, mut launches) = synth_with(4096);
    let clauses = clauses();
    let second: &[i16] = &[1; 2_400];
    let engine = async {
        let mut engine = Engine::next(&mut launches).await;
        let (speak, _) = engine.utterance().await;
        // 10 ms of audio in 15 ms, then 1 s of audio in 30 s. Paused time moves on only once
        // the adapter has read everything sent so far.
        tokio::time::sleep(Duration::from_millis(15)).await;
        engine.clause(speak, 0, &clauses[0], &[&[1; 240]]).await;
        tokio::time::sleep(Duration::from_secs(30)).await;
        engine.clause(speak, 1, &clauses[1], &[second; 10]).await;
        engine.send(done(speak)).await;
    };
    let client = async {
        let mut ends = Vec::new();
        let mut sink = |chunk: Chunk<'_>| {
            if let Chunk::ClauseEnd { .. } = chunk {
                ends.push(Heard::from(chunk));
            }
            true
        };
        let result = synth.speak(utterance(SPEAK, &clauses), &mut sink).await;
        (result, ends)
    };
    let ((result, ends), ()) = tokio::join!(client, engine);
    assert_eq!(ends, [Heard::End(0, 240, 1_500), Heard::End(1, 24_000, 30_000)], "per clause");
    let expected = Synthesis::Complete { rtf_per_mille: 29_717, cold: true };
    assert_eq!(result, Ok(expected), "30.015 s for 1.01 s");
    assert_eq!(Pace::at(1_500), Pace::WholeLine, "rendered whole before it plays");
}

#[tokio::test(start_paused = true)]
async fn a_stalled_engine_times_out_and_is_stopped() {
    let (mut synth, mut launches) = synth();
    let clauses = clauses();
    let engine = async {
        // A fresh start stalls, then a warm one stalls after its first reply.
        let mut cold = Engine::next(&mut launches).await;
        cold.utterance().await;
        assert_eq!(cold.0.read(&mut [0]).await.unwrap(), 0, "the adapter dropped the engine");
        let mut warm = Engine::next(&mut launches).await;
        warm.reply().await;
        warm.utterance().await;
        assert_eq!(warm.0.read(&mut [0]).await.unwrap(), 0, "the adapter dropped the engine");
    };
    let client = async {
        let start = Instant::now();
        let result = synth.speak(utterance(SPEAK, &clauses), &mut |_| true).await;
        assert_eq!(result, Err(EngineError::Timeout), "no audio from the fresh start");
        assert_eq!(start.elapsed(), CLAUSE_LIMIT + LOAD_LIMIT, "a fresh start may load its model");
        let warm_up = synth.speak(utterance(NEXT, &clauses), &mut |_| true).await;
        assert!(matches!(warm_up, Ok(Synthesis::Complete { .. })), "{warm_up:?}");
        let start = Instant::now();
        let result = synth.speak(utterance(SPEAK, &clauses), &mut |_| true).await;
        assert_eq!(result, Err(EngineError::Timeout), "no audio from the warm engine");
        assert_eq!(start.elapsed(), CLAUSE_LIMIT, "one clause deadline once it has spoken");
    };
    tokio::join!(client, engine);
}

#[tokio::test(start_paused = true)]
async fn audio_ready_after_the_deadline_never_plays() {
    // The deadline passes with the adapter off the CPU and both frames ready to read.
    let (mut synth, mut launches) = synth_with(1024);
    let clauses = vec![CLAUSES[0].to_owned()];
    let mut sink = |chunk: Chunk<'_>| -> bool { panic!("late audio reached playback: {chunk:?}") };
    let mut call = synth.speak(utterance(SPEAK, &clauses), &mut sink);
    let mut engine = tokio::select! {
        biased;
        result = &mut call => panic!("ended before any audio: {result:?}"),
        engine = async {
            let mut engine = Engine::next(&mut launches).await;
            engine.utterance().await;
            engine
        } => engine,
    };
    tokio::time::advance(CLAUSE_LIMIT + LOAD_LIMIT + Duration::from_secs(1)).await;
    engine.send(pcm(SPEAK, 0, vec![1])).await;
    engine.send(ready(SPEAK, 0, chars(CLAUSES[0]), 1)).await;
    assert_eq!(call.await, Err(EngineError::Timeout), "the absolute deadline holds");
}

#[tokio::test(start_paused = true)]
async fn utterances_that_cannot_be_framed_start_nothing() {
    let (mut synth, mut launches) = synth();
    let clauses = clauses();
    let blank = [" ".to_owned()];
    let huge = ["word ".repeat(60_000)];
    for (voice, clauses) in
        [("Sam", &[][..]), (" ", &clauses[..]), ("Sam", &blank[..]), ("Sam", &huge[..])]
    {
        let utterance = Utterance { voice, clauses, ..utterance(SPEAK, &[]) };
        let result = synth.speak(utterance, &mut |_| true).await;
        assert_eq!(result, Err(EngineError::Utterance), "{utterance:?}");
    }
    assert!(launches.try_recv().is_err(), "no engine started");
}

#[tokio::test(start_paused = true)]
async fn the_fuzz_seeds_hold_a_real_exchange() {
    let seeds =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/speech_frame");
    let request = std::fs::read(seeds.join("engine-request")).unwrap();
    let reply = std::fs::read(seeds.join("engine-reply")).unwrap();
    let speak = SpeakId::from_parts(0, 1);
    let (header, _) = request.split_first_chunk::<{ FrameHeader::SIZE }>().unwrap();
    let (_, header) = FrameHeader::decode(header).unwrap();
    let (speak_frame, cancel_frame) =
        request.split_at(FrameHeader::SIZE + usize::try_from(header.len).unwrap());
    let cancel = super::encode(TraceCtx::default(), SpeechCmd::Cancel { speak }).unwrap();
    assert_eq!(cancel_frame, cancel, "the seed's Cancel is the adapter's");

    let (mut synth, mut launches) = synth_with(1024);
    let clauses = ["Hello,".to_owned(), "Sam.".to_owned()];
    let engine = async {
        let mut engine = Engine::next(&mut launches).await;
        let mut written = vec![0; speak_frame.len()];
        engine.0.read_exact(&mut written).await.unwrap();
        assert_eq!(written, speak_frame, "the seed's Speak is the adapter's");
        engine.write(&reply).await;
    };
    let utterance = Utterance {
        ctx: TraceCtx::default(),
        speak,
        voice: "stock",
        clauses: &clauses,
        whole_line: "Hello, Sam.",
    };
    let mut heard = Vec::new();
    let mut sink = |chunk: Chunk<'_>| {
        heard.push(Heard::from(chunk));
        true
    };
    let (result, ()) = tokio::join!(synth.speak(utterance, &mut sink), engine);
    let expected = Synthesis::Complete { rtf_per_mille: 0, cold: true };
    assert_eq!(result, Ok(expected), "the seed is a whole reply");
    let expected = [
        Heard::Pcm(0, vec![i16::MIN, i16::MAX]),
        Heard::End(0, 2, 0),
        Heard::Pcm(1, vec![0]),
        Heard::End(1, 1, 0),
    ];
    assert_eq!(heard, expected, "both clauses in order");
}
