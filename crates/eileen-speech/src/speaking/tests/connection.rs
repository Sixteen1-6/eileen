//! A voice that hangs, on its real thread, behind a whole connection: the core is heard all the
//! while.

use std::cell::Cell;
use std::rc::Rc;

use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::MonoTime;
use eileen_contracts::speech::AUDIO_FRAME_SAMPLES;
use eileen_stdx::clock::Clock;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::yield_now;

use super::*;
use crate::pipe::{AudioIn, PipeError, Stages, serve};
use crate::voice::scripted::{Fault, NAME, Scripted};

/// The paused clock of the test's runtime, also for a thread outside it.
struct Paused {
    runtime: Handle,
    start: Instant,
}

impl Clock for Paused {
    fn mono(&self) -> MonoTime {
        let _entered = self.runtime.enter();
        MonoTime(u64::try_from(self.start.elapsed().as_nanos()).unwrap())
    }

    fn wall(&self) -> WallTime {
        WallTime(0)
    }
}

/// Speaking behind the pipe, and a count of the audio.
struct Voiced {
    speaking: Speaking,
    heard: Rc<Cell<usize>>,
}

impl Stages for Voiced {
    fn audio(&mut self, _frame: AudioIn, _replies: &mut Replies<'_>) {
        self.heard.set(self.heard.get() + 1);
    }

    fn command(&mut self, frame: SpeechCommandFrame, replies: &mut Replies<'_>) {
        let SpeechCommandFrame { ctx, span: _, cmd } = frame;
        let SpeechCmd::Speak { speak, voice, clauses, .. } = cmd else { panic!("{cmd:?}") };
        self.speaking.speak(ctx, speak, &voice, clauses, replies);
    }

    fn open_turn(&self) -> Option<TurnId> {
        None
    }

    fn ready(&self) -> impl Future<Output = ()> {
        self.speaking.ready()
    }

    fn pump(&mut self, replies: &mut Replies<'_>) -> Result<(), Unfit> {
        self.speaking.pump(replies);
        Ok(())
    }

    fn fit(&self) -> Result<(), Unfit> {
        self.speaking.fit(true)
    }
}

fn command(n: u128) -> Frame {
    let (speak, voice, clauses) = (utterance(n), NAME.to_owned(), vec!["Yes.".to_owned(); 2]);
    let cmd = SpeechCmd::Speak { speak, voice, clauses, whole_line: String::new() };
    Frame::new(FrameBody::Command(SpeechCommandFrame { ctx: asked_by(), span: 0, cmd }))
}

#[tokio::test(start_paused = true)]
async fn a_voice_that_hangs_never_stops_the_listening_and_ends_the_process_once_it_may() {
    let ((began, mut has_begun), (let_go, gate)) = (oneshot::channel(), oneshot::channel());
    let synth =
        Scripted { began: Some(began), gate: Some(gate), ..Scripted::new(Fault::RunsUntilLetGo) };
    let start = Instant::now();
    let clock = Arc::new(Paused { runtime: Handle::current(), start });
    let (voice, thread) = Voice::start(synth, clock).unwrap();
    let heard = Rc::new(Cell::new(0));
    let speaking = Speaking::new(Some(voice), start + seconds(60));
    let mut stages = Voiced { speaking, heard: Rc::clone(&heard) };

    let (core_side, speech_side) = tokio::io::duplex(64 * 1024);
    let (from_core, to_core) = tokio::io::split(speech_side);
    let token = SessionToken::new("a-test-token-not-a-secret".to_owned());
    let served = async {
        let ended = serve(from_core, to_core, &token, &mut stages).await;
        // As the run does on every way out: the clause is stopped, and the thread has 1.5 s.
        drop(stages);
        let joined = thread.join_by(Instant::now() + Duration::from_millis(1_500)).await;
        (ended, joined, start.elapsed())
    };
    let core = async {
        let (mut from_speech, mut to_speech) = tokio::io::split(core_side);
        let write = async {
            for second in 0..60 {
                let mut bytes = Vec::new();
                if second == 0 || second == 30 {
                    command(second + 1).encode_into(&mut bytes).unwrap();
                }
                let audio = Box::new([0; AUDIO_FRAME_SAMPLES]);
                Frame::new(FrameBody::Audio(audio)).encode_into(&mut bytes).unwrap();
                Frame::new(FrameBody::Ping).encode_into(&mut bytes).unwrap();
                to_speech.write_all(&bytes).await.unwrap();
                // Time stands still while a task has something to do, so the run begins right now
                // and not when the system gets round to its thread.
                while second == 0 && has_begun.try_recv().is_err() {
                    yield_now().await;
                }
                sleep(seconds(1)).await;
            }
        };
        let read = async {
            let mut reader = FrameReader::for_core();
            let (mut pongs, mut said, mut buf) = (0, Vec::new(), [0; 4096]);
            loop {
                let read = from_speech.read(&mut buf).await.unwrap();
                if read == 0 {
                    return (pongs, said);
                }
                let mut bytes = &buf[..read];
                while !bytes.is_empty() {
                    let (read, frame) = reader.feed(bytes).unwrap();
                    bytes = &bytes[read..];
                    let Some(frame) = frame else { continue };
                    pongs += usize::from(matches!(frame.body, FrameBody::Pong));
                    said.extend(sent_as(&frame).map(|sent| (start.elapsed().as_secs(), sent)));
                }
            }
        };
        let ((), read) = tokio::join!(write, read);
        read
    };
    let ((ended, joined, lasted), (pongs, said)) = tokio::join!(served, core);

    let expected = [
        (20, Ready(1, 0, 0)),
        (20, Ready(1, 1, 0)),
        (20, Done(1)),
        (30, Ready(31, 0, 0)),
        (30, Ready(31, 1, 0)),
        (30, Done(31)),
    ];
    assert_eq!(said, expected, "the run had 20 s, and nothing waits for it after that");
    assert_eq!((pongs, heard.get()), (60, 60), "each Ping got its Pong, and all audio was taken");
    let why = "a run of its model does not come back".to_owned();
    assert_eq!(ended, Err(PipeError::Failing { engine: "the voice", why }));
    assert!(!joined, "it is still in there");
    assert_eq!(lasted, Duration::from_millis(61_500), "the hour was up, then the thread's time");
    let_go.send(()).unwrap();
}
