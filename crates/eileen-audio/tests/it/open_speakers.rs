//! The whole component in a room with open speakers: what the stand-in for the speech process says,
//! or a video the computer plays, comes out of the room's speaker, back into its microphone 30 ms
//! later and 10 dB down, and the frames the stand-in then reads have it taken out. It holds the wiring that `echo::tests` leaves
//! out: the taps in the render and loopback callbacks, and the stage between the microphone and
//! the pipe. On paused tokio time, over the memory transport, with no audio device.

use std::sync::{Arc, Mutex};

use eileen_audio::fake::{MemoryLimits, memory_transport};
use eileen_audio::{
    AudioConfig, Bed, BedSource, Pace, RoomConfig, RoomMixer, SharedSource, SpeechConnection,
    StreamFormat, WavClip,
};
use eileen_contracts::ids::SpeakId;
use eileen_contracts::speech::{AudioFlags, Frame, FrameBody, FrameReader, PcmHeader};
use tokio::time::{Instant, timeout};

use crate::support::{Running, WAIT, ms};

/// How long she speaks, in the pieces of 100 ms the stand-in sends.
const PIECES: usize = 80;

/// Samples in one of those pieces, at the voice's 24 kHz.
const PIECE: usize = 2_400;

/// Something as broad and uneven as speech: noise in syllables of 200 ms with 100 ms between them.
fn voice() -> Vec<i16> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    (0..PIECES * PIECE)
        .map(|n| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let noise = i16::from_le_bytes([state.to_le_bytes()[2], state.to_le_bytes()[3]]);
            if n % 7_200 < 4_800 { noise / 8 } else { 0 }
        })
        .collect()
}

/// A frame of audio the stand-in read.
struct Heard {
    seq: u64,
    playback: bool,
    energy: f64,
}

/// Reads what the component writes for 100 ms.
async fn read(connection: &mut SpeechConnection, frames: &mut FrameReader, heard: &mut Vec<Heard>) {
    let until = Instant::now() + ms(100);
    let mut buf = vec![0_u8; 8_192];
    while let Some(left) = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
        let Ok(read) = timeout(left, connection.reader().read(&mut buf, WAIT)).await else { break };
        let mut rest = &buf[..read.unwrap()];
        while !rest.is_empty() {
            let (taken, frame) = frames.feed(rest).unwrap();
            rest = &rest[taken..];
            if let Some(Frame { seq, flags, body: FrameBody::Audio(samples), .. }) = frame {
                let energy = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
                heard.push(Heard { seq, playback: flags.contains(AudioFlags::PLAYBACK), energy });
            }
        }
    }
}

/// The room's format.
const ROOM: StreamFormat = StreamFormat { sample_rate_hz: 48_000, channels: 1 };

/// What the stand-in reads over 8 s in a room whose microphone hears its speaker 30 ms later and
/// 10 dB down. The voice is hers, or that of a video the computer plays while she is quiet, and
/// the component has the room's loopback or none.
async fn hear(hers: bool, loopback: bool) -> Vec<Heard> {
    let video = voice().iter().flat_map(|s| [f32::from(*s) / 32_767.0; 2]).collect();
    let bed =
        Bed { clip: WavClip::new(ROOM, video).unwrap(), gain: 1.0, from: BedSource::Speakers };
    let room = RoomMixer::new(RoomConfig {
        format: ROOM,
        pace: Pace::RealTime,
        echo_delay: ms(30),
        echo_gain: 0.3,
        near: None,
        bed: (!hers).then_some(bed),
    })
    .unwrap();
    let speakers: SharedSource = Arc::new(Mutex::new(room.loopback()));
    let (transport, mut stand_ins) = memory_transport(MemoryLimits::default());
    let config = AudioConfig {
        speech: Some(Arc::new(transport)),
        capture: Some(Arc::new(Mutex::new(room.source()))),
        loopback: loopback.then_some(speakers),
        playback: Some(Arc::new(Mutex::new(room.sink()))),
    };
    let running = Running::start(&config, 4_096);
    let mut connection = stand_ins.connect().unwrap();
    let mut frames = FrameReader::for_speech();
    let mut heard = Vec::new();
    let speak = SpeakId::from_parts(1_700_000_000_000, 1);
    let header = PcmHeader { speak, clause: 0, sample_rate: 24_000 };
    for piece in voice().chunks(PIECE) {
        if hers {
            let frame = Frame::new(FrameBody::Pcm { header, samples: piece.to_vec() });
            connection.writer().write_all(&frame.encode().unwrap(), WAIT).await.unwrap();
        }
        read(&mut connection, &mut frames, &mut heard).await;
    }
    running.stop().await;
    assert!(heard.len() >= 240, "{} frames of 8 s", heard.len());
    assert!(heard.iter().zip(1..).all(|(frame, n)| frame.seq == n), "none lost or reordered");
    heard
}

/// How far the voice is down in the last 4 s `heard`, past the 3 s in which the canceller learns
/// the room, from what the microphone gave.
fn erle(heard: &[Heard]) -> f64 {
    let whole: f64 = voice().iter().map(|s| f64::from(*s).powi(2)).sum();
    // Half of the voice, with two samples of the microphone's to three of the voice's.
    let echo = whole / 2.0 * (2.0 / 3.0) * 0.3_f64.powi(2);
    let left: f64 = heard.iter().rev().take(125).map(|frame| frame.energy).sum();
    10.0 * (echo / left).log10()
}

#[tokio::test(start_paused = true)]
async fn her_voice_from_open_speakers_is_taken_out_of_what_the_speech_process_hears() {
    let heard = hear(true, false).await;
    let down = erle(&heard);
    assert!(down >= 20.0, "her voice is {down:.1} dB down");
    let flagged = heard.iter().filter(|frame| frame.playback).count();
    assert!(flagged * 2 > heard.len(), "she sounds in {flagged} of {} frames", heard.len());
}

#[tokio::test(start_paused = true)]
async fn a_video_from_open_speakers_is_taken_out_with_a_loopback_and_heard_without_one() {
    let with = erle(&hear(false, true).await);
    assert!(with >= 20.0, "the video is {with:.1} dB down");
    let without = erle(&hear(false, false).await);
    assert!(without < 6.0, "with no loopback the video is {without:.1} dB down");
}
