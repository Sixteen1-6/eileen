//! Voice activity that stops working for good, over a real connection. The process ends and is
//! started again, and the new one can hear only what this one never told the core it is done with.

use std::future::pending;
use std::time::Duration;

use eileen_contracts::harness::SessionToken;
use eileen_contracts::speech::{
    AUDIO_FRAME_SAMPLES, AudioFlags, Frame, FrameBody, LanguageSupport, SpeechHelloFrame,
    VoiceEvent,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, duplex, split};
use tokio::time::sleep;

use super::{Complete, Counter, Go, decode};
use crate::lane::Unfit;
use crate::pipe::{PipeError, serve};
use crate::silero::{Network, NetworkError, Silero};
use crate::stages::{Engines, Listening};

/// The time one audio frame covers.
const WINDOW: Duration = Duration::from_millis(32);

/// Hears speech in this many more runs, and fails from then on.
#[derive(Clone)]
struct Breaks(usize);

impl Network for Breaks {
    fn run(&mut self, _: &[f32; 576], _: &mut [f32; 256]) -> Result<f32, NetworkError> {
        let left = self.0.checked_sub(1);
        self.0 = left.ok_or_else(|| NetworkError::Failed("no memory".to_owned()))?;
        Ok(0.9)
    }
}

impl Engines for Silero<Breaks> {
    type Vad = Self;
    type Asr = Go;

    fn streams(&mut self, _source: u16) -> (Self, Go) {
        (self.another(), Go::default())
    }

    fn ready(&self) -> impl Future<Output = ()> {
        pending()
    }

    fn fit(&self) -> Result<(), Unfit> {
        Ok(())
    }
}

/// Serves `writes`, 32 ms apart, to a process whose voice activity scores `good` windows as speech
/// and none after them, and whose end-of-turn vote is always "complete". Returns how the
/// connection ended and what the core was sent.
async fn hear(good: usize, writes: Vec<Vec<Frame>>) -> (Result<(), PipeError>, Vec<Frame>) {
    // The warm-up takes two runs.
    let silero = Silero::new(Breaks(good + 2), LanguageSupport::Any).unwrap();
    let mut stages = Listening::new(silero, Complete, Counter::default());
    let (mut core, speech) = duplex(8 * 1024 * 1024);
    let token = SessionToken::new("a-test-token-not-a-secret".to_owned());
    let served = async {
        let (from_core, to_core) = split(speech);
        serve(from_core, to_core, &token, &mut stages).await
    };
    let script = async {
        for frames in writes {
            let bytes: Vec<u8> = frames.iter().flat_map(|frame| frame.encode().unwrap()).collect();
            // The process may have ended meanwhile.
            if core.write_all(&bytes).await.is_err() {
                break;
            }
            sleep(WINDOW).await;
        }
        let mut sent = Vec::new();
        core.read_to_end(&mut sent).await.unwrap();
        sent
    };
    let (ended, sent) = tokio::join!(served, script);
    let hello = Frame::new(FrameBody::Hello(SpeechHelloFrame { token: token.clone() }));
    (ended, decode(sent.strip_prefix(&*hello.encode().unwrap()).unwrap()))
}

fn audio(seq: u64, flags: AudioFlags) -> Frame {
    let samples = Box::new([1_000; AUDIO_FRAME_SAMPLES]);
    Frame { flags, seq, ..Frame::new(FrameBody::Audio(samples)) }
}

/// How the connection ends once voice activity has failed for as long as it may.
fn deaf() -> Result<(), PipeError> {
    let why = "it could not score 30 windows in a row".to_owned();
    Err(PipeError::Failing { engine: "voice activity", why })
}

/// The newest audio frame the core's ring no longer keeps, as its `on_speech_frame` reads it.
fn dropped(sent: &[Frame]) -> Option<u64> {
    let idle = |frame: &Frame| frame.body == FrameBody::Pong && frame.turn == [0; 16];
    let ends = |frame: &Frame| {
        let FrameBody::Event(event) = &frame.body else { return false };
        matches!(event.event, VoiceEvent::EndOfTurn { .. })
    };
    sent.iter().filter(|frame| idle(frame) || ends(frame)).map(|frame| frame.seq).max()
}

#[tokio::test(start_paused = true)]
async fn a_replay_that_cannot_be_scored_is_left_whole_for_the_next_process() {
    // All the core's ring holds, 180 s, and a Ping, faster than any clock ticks.
    let mut replay: Vec<Frame> = (1..=5_625).map(|seq| audio(seq, AudioFlags::REPLAYED)).collect();
    replay.push(Frame::new(FrameBody::Ping));
    let (ended, sent) = hear(0, vec![replay]).await;
    assert_eq!((ended, dropped(&sent)), (deaf(), None));
}

#[tokio::test(start_paused = true)]
async fn someone_heard_when_voice_activity_breaks_is_not_cut_off() {
    // Wherever the break falls between two of the clock's seconds.
    for good in 1..=61 {
        let live = (1..=200).map(|seq| {
            let ping = seq % 31 == 0;
            let ping = ping.then(|| Frame::new(FrameBody::Ping));
            [audio(seq, AudioFlags::NONE)].into_iter().chain(ping).collect()
        });
        let (ended, sent) = hear(good, live.collect()).await;
        assert_eq!((ended, dropped(&sent)), (deaf(), None), "after {good} good windows");
    }
}
