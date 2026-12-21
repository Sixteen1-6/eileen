//! One connection at a time over an in-memory duplex, on paused tokio time: the test plays the
//! core with the contracts' codec and its `for_core` reader, and a recording [`Stages`] stands
//! behind the pipe.

use std::future::pending;
use std::time::Duration;

use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::{SpeakId, TraceCtx, TurnId};
use eileen_contracts::speech::{
    AUDIO_FRAME_SAMPLES, AudioFlags, Frame, FrameBody, FrameError, FrameHeader, FrameKind,
    FrameReader, PcmHeader, SpeechCmd, SpeechCommandFrame, SpeechEventFrame, VoiceEvent,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
use tokio::time::Instant;

use super::{
    AudioIn, PING_EVERY, PipeError, Replies, ReplyError, SILENT_AFTER, Stages, WAITING_MAX,
    WRITE_WITHIN, serve,
};
use crate::lane::Unfit;

mod engines;

const TOKEN: &str = "a-test-token-not-a-secret";

fn speak() -> SpeakId {
    "speak_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F".parse().unwrap()
}

fn turn() -> TurnId {
    "turn_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F".parse().unwrap()
}

fn audio(seq: u64, flags: AudioFlags) -> Frame {
    let mut samples = Box::new([0_i16; AUDIO_FRAME_SAMPLES]);
    samples[0] = i16::try_from(seq).unwrap();
    Frame { flags, seq, ..Frame::new(FrameBody::Audio(samples)) }
}

fn command(span: u64) -> Frame {
    let cmd = SpeechCmd::Cancel { speak: speak() };
    Frame::new(FrameBody::Command(SpeechCommandFrame { ctx: TraceCtx::default(), span, cmd }))
}

fn ping() -> Frame {
    Frame::new(FrameBody::Ping)
}

fn speak_done(seq: u64) -> Frame {
    let event = VoiceEvent::SpeakDone { speak: speak() };
    let body = FrameBody::Event(SpeechEventFrame { ctx: TraceCtx::default(), span: 0, event });
    Frame { seq, ..Frame::new(body) }
}

fn pong(seq: u64, turn: Option<TurnId>) -> Frame {
    let turn = turn.map_or([0; 16], |turn| turn.ulid().to_bytes());
    Frame { seq, turn, ..Frame::new(FrameBody::Pong) }
}

/// Records what the pipe hands it. A turn opens at one audio frame, and every command is
/// answered with a `SpeakDone`, PCM when asked for (one frame, or `pcm_frames`), or an event too
/// large to send.
#[derive(Default)]
struct Recorder {
    audio: Vec<(u64, AudioFlags, i16)>,
    commands: Vec<u64>,
    opens_at: Option<u64>,
    open: Option<TurnId>,
    pcm_samples: usize,
    pcm_frames: usize,
    /// Another `SpeakDone` after the PCM.
    done_after_pcm: bool,
    oversize: bool,
    refused: Vec<ReplyError>,
}

impl Stages for Recorder {
    fn audio(&mut self, frame: AudioIn, _replies: &mut Replies<'_>) {
        if self.opens_at == Some(frame.seq) {
            self.open = Some(turn());
        }
        self.audio.push((frame.seq, frame.flags, frame.samples[0]));
    }

    fn command(&mut self, frame: SpeechCommandFrame, replies: &mut Replies<'_>) {
        self.commands.push(frame.span);
        let event = if self.oversize {
            VoiceEvent::Embedding { request: 1, vector: vec![0.5; 100_000] }
        } else {
            VoiceEvent::SpeakDone { speak: speak() }
        };
        let sent = replies.event(SpeechEventFrame { ctx: TraceCtx::default(), span: 0, event });
        self.refused.extend(sent.err());
        if self.pcm_samples > 0 {
            for clause in 0..self.pcm_frames.max(1) {
                let clause = u16::try_from(clause).unwrap();
                let header = PcmHeader { speak: speak(), clause, sample_rate: 24_000 };
                let sent = replies.pcm(header, vec![3; self.pcm_samples]);
                self.refused.extend(sent.err());
            }
        }
        if self.done_after_pcm {
            let event = VoiceEvent::SpeakDone { speak: speak() };
            let sent = replies.event(SpeechEventFrame { ctx: TraceCtx::default(), span: 0, event });
            self.refused.extend(sent.err());
        }
    }

    fn open_turn(&self) -> Option<TurnId> {
        self.open
    }

    fn ready(&self) -> impl Future<Output = ()> {
        pending()
    }

    fn pump(&mut self, _replies: &mut Replies<'_>) -> Result<(), Unfit> {
        Ok(())
    }

    fn fit(&self) -> Result<(), Unfit> {
        Ok(())
    }
}

/// The core's end of the connection.
struct Core {
    pipe: DuplexStream,
    reader: FrameReader,
    unread: Vec<u8>,
}

impl Core {
    async fn send(&mut self, frames: &[Frame]) {
        let mut bytes = Vec::new();
        for frame in frames {
            frame.encode_into(&mut bytes).unwrap();
        }
        self.pipe.write_all(&bytes).await.unwrap();
    }

    /// The next frame the speech end sent.
    async fn next(&mut self) -> Frame {
        loop {
            while !self.unread.is_empty() {
                let (taken, frame) = self.reader.feed(&self.unread).unwrap();
                drop(self.unread.drain(..taken));
                if let Some(frame) = frame {
                    return frame;
                }
            }
            let mut buf = [0_u8; 4096];
            let read = self.pipe.read(&mut buf).await.unwrap();
            assert!(read > 0, "the speech end closed the connection");
            self.unread.extend_from_slice(&buf[..read]);
        }
    }

    /// Reads the `Hello`, which every script but a deaf core's begins with.
    async fn hello(&mut self) -> Frame {
        let frame = self.next().await;
        assert_eq!(frame.body.kind(), FrameKind::Hello, "the first frame");
        frame
    }

    /// The next frame that is not the speech end's own `Ping`.
    async fn next_reply(&mut self) -> Frame {
        loop {
            let frame = self.next().await;
            if frame.body.kind() != FrameKind::Ping {
                return frame;
            }
        }
    }
}

/// Serves one connection whose pipe holds `buffer` bytes each way while `script` plays the core,
/// and returns how the connection ended and when. The core closes its end when the script ends.
async fn run<S, F>(
    buffer: usize,
    stages: &mut S,
    script: impl FnOnce(Core) -> F,
) -> (Result<(), PipeError>, Duration)
where
    S: Stages,
    F: Future<Output = ()>,
{
    let (core_side, speech_side) = tokio::io::duplex(buffer);
    let (from_core, to_core) = tokio::io::split(speech_side);
    let token = SessionToken::new(TOKEN.to_owned());
    let core = Core { pipe: core_side, reader: FrameReader::for_core(), unread: Vec::new() };
    let start = Instant::now();
    let served = async {
        let ended = serve(from_core, to_core, &token, stages).await;
        (ended, start.elapsed())
    };
    let (served, ()) = tokio::join!(served, script(core));
    served
}

#[tokio::test(start_paused = true)]
async fn the_hello_comes_first_with_the_token_and_the_cores_close_is_the_ordinary_end() {
    let mut stages = Recorder::default();
    let (ended, _) = run(4096, &mut stages, |mut core| async move {
        let FrameBody::Hello(hello) = core.hello().await.body else { panic!("not a Hello") };
        assert_eq!(hello.token.expose(), TOKEN);
    })
    .await;
    assert_eq!(ended, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn a_token_too_long_for_a_hello_ends_the_connection_before_a_byte_goes() {
    let (core_side, speech_side) = tokio::io::duplex(4096);
    let (from_core, to_core) = tokio::io::split(speech_side);
    let token = SessionToken::new("t".repeat(300));
    let ended = serve(from_core, to_core, &token, &mut Recorder::default()).await;
    let Err(PipeError::Unwritable(FrameError::BadLength { kind, len })) = ended else {
        panic!("{ended:?}");
    };
    assert_eq!((kind, len > 256), (FrameKind::Hello, true));
    let mut core_side = core_side;
    assert_eq!(core_side.read(&mut [0; 8]).await.unwrap(), 0, "nothing was written");
}

#[tokio::test(start_paused = true)]
async fn a_pong_carries_the_newest_audio_frame_and_the_turn_open_there() {
    let mut stages = Recorder { opens_at: Some(8), ..Recorder::default() };
    let (ended, _) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[ping()]).await;
        assert_eq!(core.next().await, pong(0, None), "before any audio");
        core.send(&[audio(7, AudioFlags::NONE), ping()]).await;
        assert_eq!(core.next().await, pong(7, None), "no turn open yet");
        core.send(&[audio(8, AudioFlags::NONE), ping()]).await;
        assert_eq!(core.next().await, pong(8, Some(turn())), "the turn opened at frame 8");
    })
    .await;
    assert_eq!(ended, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn the_pings_of_one_read_get_one_pong_after_the_audio_read_with_them() {
    let mut stages = Recorder::default();
    let (ended, _) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[ping(), audio(1, AudioFlags::NONE), ping(), audio(2, AudioFlags::NONE)]).await;
        assert_eq!(core.next().await, pong(2, None), "one Pong, for all the read's audio");
        core.send(&[audio(3, AudioFlags::NONE), ping()]).await;
        assert_eq!(core.next().await, pong(3, None), "no second Pong was left from the first read");
    })
    .await;
    assert_eq!(ended, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn audio_and_commands_reach_the_stages_in_order_however_the_bytes_arrive() {
    let flags = AudioFlags::REPLAYED | AudioFlags::BREAK;
    let frames = [audio(41, flags), command(1), audio(42, AudioFlags::PLAYBACK), command(2)];
    let mut stages = Recorder::default();
    let (ended, _) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        let mut bytes = Vec::new();
        for frame in &frames {
            frame.encode_into(&mut bytes).unwrap();
        }
        for piece in bytes.chunks(7) {
            core.pipe.write_all(piece).await.unwrap();
            tokio::task::yield_now().await;
        }
        // Each reply carries the audio frame it followed.
        assert_eq!(core.next().await, speak_done(41));
        assert_eq!(core.next().await, speak_done(42));
    })
    .await;
    assert_eq!(ended, Ok(()));
    assert_eq!(stages.audio, [(41, flags, 41), (42, AudioFlags::PLAYBACK, 42)]);
    assert_eq!(stages.commands, [1, 2]);
}

#[tokio::test(start_paused = true)]
async fn a_ping_goes_every_second_and_a_core_that_answers_keeps_the_connection() {
    let mut stages = Recorder::default();
    let (ended, lasted) = run(4096, &mut stages, |mut core| async move {
        let start = Instant::now();
        core.hello().await;
        core.send(&[audio(5, AudioFlags::NONE)]).await;
        for second in 1..=8 {
            assert_eq!(core.next().await, Frame { seq: 5, ..ping() });
            assert_eq!(start.elapsed(), PING_EVERY * second);
            core.send(&[pong(0, None)]).await;
        }
    })
    .await;
    assert_eq!((ended, lasted), (Ok(()), Duration::from_secs(8)));
}

#[tokio::test(start_paused = true)]
async fn a_core_that_sends_nothing_for_five_seconds_ends_the_connection() {
    let mut stages = Recorder::default();
    let (ended, lasted) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[ping()]).await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        core.send(&[ping()]).await;
        // Silent from here: the pipe takes the speech end's Pings, so no write is late.
        tokio::time::sleep(Duration::from_secs(20)).await;
    })
    .await;
    assert_eq!(ended, Err(PipeError::Silent));
    // Five seconds after the last byte read, to the tick.
    assert_eq!(lasted, Duration::from_secs(3) + SILENT_AFTER);
}

#[tokio::test(start_paused = true)]
async fn bytes_that_wait_after_a_stall_are_read_before_the_silence_is_judged() {
    // The clock jumps six seconds while the core's next frames already wait in the pipe, as when
    // this process is held up longer than the silence deadline: they are read, and the
    // connection holds.
    let mut stages = Recorder::default();
    let (ended, _) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[audio(1, AudioFlags::NONE), ping()]).await;
        assert_eq!(core.next_reply().await, pong(1, None));
        core.send(&[audio(2, AudioFlags::NONE), ping()]).await;
        tokio::time::advance(SILENT_AFTER + Duration::from_secs(1)).await;
        assert_eq!(core.next_reply().await, pong(2, None), "the waiting frames were read");
    })
    .await;
    assert_eq!(ended, Ok(()));
    assert_eq!(stages.audio.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_read_held_back_is_taken_once_the_core_drains_and_its_pong_comes_after() {
    // Four commands and a Ping in one read, each command answered with a megabyte of PCM: the
    // fourth waits until the core has taken enough, then is answered, and the Pong for the read
    // follows its reply. Every reply carries the audio frame read before the commands.
    let mut stages = Recorder { pcm_samples: 500_000, ..Recorder::default() };
    let (ended, _) = run(64 * 1024, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[audio(9, AudioFlags::NONE), command(1), command(2), command(3)]).await;
        core.send(&[command(4), ping()]).await;
        for clause in 0..4 {
            assert_eq!(core.next_reply().await, speak_done(9), "command {}", clause + 1);
            let Frame { seq, body: FrameBody::Pcm { samples, .. }, .. } = core.next_reply().await
            else {
                panic!("not PCM");
            };
            assert_eq!((seq, samples.len()), (9, 500_000));
        }
        assert_eq!(core.next_reply().await, pong(9, None), "after the fourth reply");
    })
    .await;
    assert_eq!(ended, Ok(()));
    assert_eq!(stages.commands, [1, 2, 3, 4]);
}

#[tokio::test(start_paused = true)]
async fn a_frame_the_core_may_not_send_ends_the_connection() {
    let mut stages = Recorder::default();
    let (ended, _) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[audio(1, AudioFlags::NONE), speak_done(0), audio(2, AudioFlags::NONE)]).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
    })
    .await;
    let refused = FrameError::WrongDirection { kind: FrameKind::Event };
    assert_eq!(ended, Err(PipeError::Refused(refused)));
    assert_eq!(stages.audio.len(), 1, "nothing after the refused frame is taken");
}

#[tokio::test(start_paused = true)]
async fn a_length_over_its_kinds_maximum_ends_the_connection_at_the_header() {
    let mut stages = Recorder::default();
    let len = 300 * 1024;
    let (ended, _) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        let header = FrameHeader {
            kind: FrameKind::Command.code(),
            flags: 0,
            source: 0,
            len,
            seq: 0,
            turn: [0; 16],
        };
        core.pipe.write_all(&header.encode()).await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
    })
    .await;
    let refused = FrameError::BadLength { kind: FrameKind::Command, len };
    assert_eq!(ended, Err(PipeError::Refused(refused)));
}

#[tokio::test(start_paused = true)]
async fn a_core_that_takes_nothing_ends_the_connection_at_the_write_deadline() {
    let mut stages = Recorder::default();
    // The pipe holds less than the Hello, and the core never reads.
    let (ended, lasted) = run(16, &mut stages, |core| async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        drop(core);
    })
    .await;
    assert_eq!((ended, lasted), (Err(PipeError::WriteTimedOut), WRITE_WITHIN));
}

#[tokio::test(start_paused = true)]
async fn audio_is_read_while_a_long_reply_waits_for_the_core() {
    // A pipe of 256 bytes each way: the reply to the command (16 KiB of PCM) cannot leave until
    // the core reads, and the core first writes ten more audio frames, which only fit if the
    // speech end reads them meanwhile.
    let mut stages = Recorder { pcm_samples: 8000, ..Recorder::default() };
    let (ended, _) = run(256, &mut stages, |mut core| async move {
        core.hello().await;
        let mut frames = vec![audio(1, AudioFlags::NONE), command(1)];
        frames.extend((2..=11).map(|seq| audio(seq, AudioFlags::NONE)));
        core.send(&frames).await;
        assert_eq!(core.next().await, speak_done(1));
        let FrameBody::Pcm { samples, .. } = core.next().await.body else { panic!("not PCM") };
        assert_eq!(samples, vec![3; 8000]);
    })
    .await;
    assert_eq!(ended, Ok(()), "neither end waited for the other");
    assert_eq!(stages.audio.len(), 11);
}

#[tokio::test(start_paused = true)]
async fn reading_stops_while_more_than_the_maximum_waits_for_the_core() {
    // Each command is answered with a megabyte of PCM, and the core takes none of it. The three
    // commands of the first read leave three megabytes waiting, over the maximum, so the audio
    // the core sends next is never read and the write deadline ends the connection.
    let mut stages = Recorder { pcm_samples: 500_000, ..Recorder::default() };
    let (ended, lasted) = run(256, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[command(1), command(2), command(3)]).await;
        let mut bytes = Vec::new();
        for seq in 1..=40 {
            audio(seq, AudioFlags::NONE).encode_into(&mut bytes).unwrap();
        }
        let wrote = tokio::time::timeout(Duration::from_secs(10), core.pipe.write_all(&bytes));
        let delivered = matches!(wrote.await, Ok(Ok(())));
        assert!(!delivered, "the pipe took 42 KiB of audio that nothing read");
    })
    .await;
    assert_eq!((ended, lasted), (Err(PipeError::WriteTimedOut), WRITE_WITHIN));
    assert_eq!(stages.commands, [1, 2, 3]);
    const { assert!(3 * 1_000_000 > WAITING_MAX, "the replies are over the maximum") };
    assert!(stages.audio.is_empty(), "no audio was read past the maximum");
}

#[tokio::test(start_paused = true)]
async fn the_frames_of_one_read_are_taken_only_while_what_waits_stays_under_the_maximum() {
    // Four commands arrive in one read, each answered with a megabyte of PCM. After the third,
    // over the maximum waits, so the fourth stays unread until the core takes some.
    let mut stages = Recorder { pcm_samples: 500_000, ..Recorder::default() };
    let (ended, lasted) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[command(1), command(2), command(3), command(4)]).await;
        tokio::time::sleep(Duration::from_secs(10)).await;
    })
    .await;
    assert_eq!((ended, lasted), (Err(PipeError::WriteTimedOut), WRITE_WITHIN));
    assert_eq!(stages.commands, [1, 2, 3]);
}

#[tokio::test(start_paused = true)]
async fn the_silence_deadline_waits_while_this_end_holds_back_its_reads() {
    // Three megabytes wait for a core that takes 64 KiB a second and sends nothing: reading
    // stays off for the whole run, so the core's silence is this end's own doing and never ends
    // the connection. Once the core closes its end, the next write fails: with reading off, this
    // end never reads the close itself.
    let mut stages = Recorder { pcm_samples: 500_000, ..Recorder::default() };
    let (ended, lasted) = run(64 * 1024, &mut stages, |mut core| async move {
        core.send(&[command(1), command(2), command(3)]).await;
        let mut taken = vec![0_u8; 64 * 1024];
        for _ in 0..8 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            core.pipe.read_exact(&mut taken).await.unwrap();
        }
    })
    .await;
    let broken = Err(PipeError::Write(std::io::ErrorKind::BrokenPipe));
    assert_eq!((ended, lasted), (broken, Duration::from_secs(8)));
    assert_eq!(stages.commands, [1, 2, 3]);
}

#[tokio::test(start_paused = true)]
async fn an_event_over_its_maximum_is_refused_to_the_stage_and_nothing_of_it_is_sent() {
    let mut stages = Recorder { oversize: true, ..Recorder::default() };
    let (ended, _) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[command(1), ping()]).await;
        assert_eq!(core.next_reply().await, pong(0, None), "the connection goes on");
    })
    .await;
    assert_eq!(ended, Ok(()));
    let [ReplyError::Refused(FrameError::BadLength { kind: FrameKind::Event, .. })] =
        stages.refused[..]
    else {
        panic!("{:?}", stages.refused);
    };
}

#[tokio::test(start_paused = true)]
async fn replies_to_one_frame_are_refused_once_over_the_maximum_waits() {
    // One command answered with four megabytes of PCM: three fit under the maximum before the
    // fourth is asked for, so the fourth is refused to the stage and the connection goes on.
    let mut stages = Recorder { pcm_samples: 500_000, pcm_frames: 4, ..Recorder::default() };
    let (ended, _) = run(64 * 1024, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[command(1)]).await;
        assert_eq!(core.next_reply().await, speak_done(0));
        for clause in 0..3 {
            let FrameBody::Pcm { header, .. } = core.next_reply().await.body else {
                panic!("not PCM");
            };
            assert_eq!(header.clause, clause);
        }
        core.send(&[ping()]).await;
        assert_eq!(core.next_reply().await, pong(0, None), "no fourth frame came before it");
    })
    .await;
    assert_eq!(ended, Ok(()));
    assert_eq!(stages.refused, [ReplyError::Full]);
}

#[tokio::test(start_paused = true)]
async fn an_event_still_goes_after_pcm_has_filled_what_may_wait() {
    // Three megabytes of PCM pass the maximum, and the event after them still goes, as an end
    // of turn after a partial must.
    let mut stages = Recorder {
        pcm_samples: 500_000,
        pcm_frames: 3,
        done_after_pcm: true,
        ..Recorder::default()
    };
    let (ended, _) = run(64 * 1024, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[command(1)]).await;
        assert_eq!(core.next_reply().await, speak_done(0));
        for _ in 0..3 {
            assert_eq!(core.next_reply().await.body.kind(), FrameKind::Pcm);
        }
        assert_eq!(core.next_reply().await, speak_done(0));
    })
    .await;
    assert_eq!(ended, Ok(()));
    assert_eq!(stages.refused, []);
}

#[tokio::test(start_paused = true)]
async fn a_core_that_closes_partway_through_a_frame_ends_it_as_cut() {
    // Once inside the 32-byte header, once inside the body.
    for cut in [20, 40] {
        let mut stages = Recorder::default();
        let (ended, _) = run(4096, &mut stages, |mut core| async move {
            core.hello().await;
            core.send(&[audio(1, AudioFlags::NONE)]).await;
            let bytes = audio(2, AudioFlags::NONE).encode().unwrap();
            core.pipe.write_all(&bytes[..cut]).await.unwrap();
        })
        .await;
        assert_eq!(ended, Err(PipeError::Cut), "cut at byte {cut}");
        assert_eq!(stages.audio.len(), 1);
    }
}
