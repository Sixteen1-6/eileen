use std::time::Duration;

use eileen_contracts::ids::{SpeakId, TraceCtx};
use eileen_contracts::speech::{
    Frame, FrameBody, FrameHeader, LanguageSupport, PcmHeader, SpeechCmd, SpeechEventFrame,
    VoiceEvent,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};

use super::CommandSynth;
use crate::engine::{EngineError, Synth, Synthesis};

// A short pipe splits frames even when both ends write a whole frame at once.
fn pair() -> (CommandSynth, DuplexStream) {
    connected(64)
}

fn connected(capacity: usize) -> (CommandSynth, DuplexStream) {
    let (client, engine) = tokio::io::duplex(capacity);
    let (read, write) = tokio::io::split(client);
    (CommandSynth::new(LanguageSupport::Any, read, write, None), engine)
}

async fn receive(pipe: &mut DuplexStream) -> SpeechCmd {
    let mut bytes = [0; FrameHeader::SIZE];
    pipe.read_exact(&mut bytes).await.unwrap();
    let (_, header) = FrameHeader::decode(&bytes).unwrap();
    let mut body = vec![0; header.len as usize];
    pipe.read_exact(&mut body).await.unwrap();
    let FrameBody::Command(command) = Frame::decode(&header, &body).unwrap().body else {
        panic!("expected command");
    };
    command.cmd
}

async fn clause(pipe: &mut DuplexStream) -> SpeakId {
    let SpeechCmd::Speak { speak, voice, clauses, whole_line } = receive(pipe).await else {
        panic!("expected Speak");
    };
    assert_eq!(voice, "Sam");
    assert_eq!(clauses, ["Hello,\nSam!"]);
    assert_eq!(whole_line, clauses[0]);
    speak
}

async fn send(pipe: &mut DuplexStream, body: FrameBody) {
    pipe.write_all(&Frame::new(body).encode().unwrap()).await.unwrap();
}

fn chunk(speak: SpeakId, samples: Vec<i16>) -> FrameBody {
    FrameBody::Pcm { header: PcmHeader { speak, clause: 0, sample_rate: 24_000 }, samples }
}

fn done(speak: SpeakId) -> FrameBody {
    FrameBody::Event(SpeechEventFrame {
        ctx: TraceCtx::default(),
        span: 0,
        event: VoiceEvent::SpeakDone { speak },
    })
}

#[tokio::test(start_paused = true)]
async fn measures_a_slow_clause_across_pcm_chunks() {
    let (mut synth, mut pipe) = pair();
    let engine = async {
        let speak = clause(&mut pipe).await;
        send(&mut pipe, chunk(speak, vec![i16::MIN, 0])).await;
        tokio::time::advance(Duration::from_millis(15)).await;
        send(&mut pipe, chunk(speak, vec![i16::MAX; 238])).await;
        send(&mut pipe, done(speak)).await;
    };
    let mut chunks = Vec::new();
    let mut emit = |pcm: &[i16]| {
        chunks.push(pcm.to_vec());
        true
    };
    let call = synth.synthesize(TraceCtx::default(), "Sam", "Hello,\nSam!", &mut emit);
    let (result, ()) = tokio::join!(call, engine);
    assert_eq!(chunks, [vec![i16::MIN, 0], vec![i16::MAX; 238]]);
    assert_eq!(result.unwrap(), Synthesis::Complete { rtf_per_mille: 1500 });
}

#[tokio::test(start_paused = true)]
async fn cancellation_skips_late_pcm_and_keeps_the_engine_ready() {
    let (mut synth, mut pipe) = pair();
    let engine = async {
        let speak = clause(&mut pipe).await;
        send(&mut pipe, chunk(speak, vec![1])).await;
        assert_eq!(receive(&mut pipe).await, SpeechCmd::Cancel { speak });
        send(&mut pipe, chunk(speak, vec![2])).await;
        send(&mut pipe, done(speak)).await;
        let next = clause(&mut pipe).await;
        assert_ne!(speak, next);
        send(&mut pipe, chunk(next, vec![3])).await;
        send(&mut pipe, done(next)).await;
    };
    let client = async {
        let mut heard = Vec::new();
        let mut emit = |pcm: &[i16]| {
            heard.extend_from_slice(pcm);
            heard.len() > 1
        };
        let first = synth.synthesize(TraceCtx::default(), "Sam", "Hello,\nSam!", &mut emit).await;
        assert_eq!(first.unwrap(), Synthesis::Cancelled);
        let second = synth.synthesize(TraceCtx::default(), "Sam", "Hello,\nSam!", &mut emit).await;
        assert!(matches!(second, Ok(Synthesis::Complete { .. })), "{second:?}");
        assert_eq!(heard, [1, 3]);
    };
    tokio::join!(client, engine);
}

#[tokio::test(start_paused = true)]
async fn refuses_bad_frames_before_playback() {
    let speak = SpeakId::from_parts(0, 1);
    let mut oversized = [0; FrameHeader::SIZE];
    oversized[0] = 4;
    oversized[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    for bad in [
        oversized.to_vec(),
        vec![4; 8],
        Frame::new(chunk(speak, Vec::new())).encode().unwrap(),
        Frame::new(done(speak)).encode().unwrap(),
        Frame::new(FrameBody::Pcm {
            header: PcmHeader { speak, clause: 0, sample_rate: 0 },
            samples: vec![4],
        })
        .encode()
        .unwrap(),
        Frame::new(chunk(SpeakId::from_parts(9, 9), vec![1])).encode().unwrap(),
        Frame::new(FrameBody::Ping).encode().unwrap(),
    ] {
        let (mut synth, mut pipe) = pair();
        let engine = async move {
            clause(&mut pipe).await;
            pipe.write_all(&bad).await.unwrap();
        };
        let mut emit = |_: &[i16]| panic!("invalid audio reached the callback");
        let call = synth.synthesize(TraceCtx::default(), "Sam", "Hello,\nSam!", &mut emit);
        let (result, ()) = tokio::join!(call, engine);
        assert!(matches!(result, Err(EngineError::Malformed)), "{result:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_stalled_engine_loses_its_connection() {
    let (mut synth, mut pipe) = pair();
    let mut emit = |_: &[i16]| true;
    let call = synth.synthesize(TraceCtx::default(), "Sam", "Hello,\nSam!", &mut emit);
    let (result, _) = tokio::join!(call, clause(&mut pipe));
    assert!(matches!(result, Err(EngineError::Timeout)), "{result:?}");
    assert_eq!(pipe.read(&mut [0]).await.unwrap(), 0, "client closed the pipe");
}

#[tokio::test(start_paused = true)]
async fn an_unacknowledged_cancel_has_a_short_deadline() {
    let (mut synth, mut pipe) = pair();
    let engine = async {
        let speak = clause(&mut pipe).await;
        send(&mut pipe, chunk(speak, vec![1])).await;
        assert_eq!(receive(&mut pipe).await, SpeechCmd::Cancel { speak });
    };
    let start = tokio::time::Instant::now();
    let mut stop = |_: &[i16]| false;
    let call = synth.synthesize(TraceCtx::default(), "Sam", "Hello,\nSam!", &mut stop);
    let (result, ()) = tokio::join!(call, engine);
    assert!(matches!(result, Err(EngineError::Timeout)), "{result:?}");
    assert!(start.elapsed() < Duration::from_secs(1), "cancel waited for the whole clause");
}

#[tokio::test(start_paused = true)]
async fn ready_audio_cannot_outlive_the_clause_deadline() {
    // Let the deadline expire with the client off the CPU and both frames ready to read.
    let (mut synth, mut pipe) = connected(1024);
    let mut emit = |_: &[i16]| panic!("late audio reached playback");
    let mut call = synth.synthesize(TraceCtx::default(), "Sam", "Hello,\nSam!", &mut emit);
    let speak = tokio::select! {
        biased;
        result = &mut call => panic!("ended before receiving audio: {result:?}"),
        speak = clause(&mut pipe) => speak,
    };
    tokio::time::advance(Duration::from_secs(61)).await;
    send(&mut pipe, chunk(speak, vec![1])).await;
    send(&mut pipe, done(speak)).await;
    assert!(matches!(call.await, Err(EngineError::Timeout)), "enforce the absolute deadline");
}
