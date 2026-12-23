//! The speech process's end of the speech pipe (BUILD.md section 3.3.7, decision D81), over any
//! byte stream: the `Hello` first, then the core's frames in and the heartbeat and replies out.
//!
//! [`PipeEnd`] is the protocol with no I/O and no clock: it reads the core's frames with the
//! contracts' codec, remembers the newest audio frame it read, and writes the frames every
//! connection needs. [`serve`] runs one connection on it and hands audio and commands to the
//! [`Stages`] behind the pipe (the models, or the transcript stub), in the order they came.
//!
//! The core's bytes are untrusted: a frame the codec refuses ends the connection, since the
//! stream is out of step after it. The connection also ends when the core closes it (the
//! ordinary end, after which the process exits and the core decides what follows, unless it
//! closed partway through a frame), when the core takes no byte for [`WRITE_WITHIN`] while some
//! wait, and when it sends nothing for [`SILENT_AFTER`] while this end reads. Nothing here opens
//! the pipe or checks its server; that is the transport's half (section 3.3.7), which hands
//! `serve` a connection it has checked.
//!
//! An engine too slow for this task works on a thread of its own and is heard through three calls
//! of [`Stages`]: `ready` and `pump` bring what it sends between two reads, and `fit`, asked once
//! a second and after each audio frame and each pump, tells whether it still works. An engine whose
//! call hangs stops the `Pong`s and nothing else, and one that keeps failing ends the connection
//! ([`Unfit`]).

use std::io;
use std::time::Duration;

use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::TurnId;
use eileen_contracts::speech::{
    AUDIO_FRAME_SAMPLES, AudioFlags, Frame, FrameBody, FrameError, FrameReader, PcmHeader,
    SpeechCommandFrame, SpeechEventFrame, SpeechHelloFrame,
};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::time::{Instant, MissedTickBehavior};

use crate::lane::Unfit;

/// A `Ping` goes this often, as the core's does (section 3.3.7).
pub(crate) const PING_EVERY: Duration = Duration::from_secs(1);

/// How long the core may take no byte while some wait for it: the core's own write deadline.
pub(crate) const WRITE_WITHIN: Duration = Duration::from_secs(2);

/// How long the core may send nothing while this end reads. It sends a `Ping` every second and
/// answers each of ours, so five silent seconds, the time after which the core counts a heartbeat
/// missed (decision D83), mean the core is no longer serving the connection.
pub(crate) const SILENT_AFTER: Duration = Duration::from_secs(5);

/// The bytes one read takes at most: about half a second of audio frames.
const READ_BYTES: usize = 16 * 1024;

/// The bytes one write offers at most. A named pipe's client copies a whole write aside and
/// reports it taken at once, so offering everything that waits would let the write deadline
/// stand for megabytes; in pieces it stands for this much on a pipe, a socket and the tests'
/// duplex alike.
const WRITE_BYTES: usize = 64 * 1024;

/// The stages take no more frames, reading stops, no `Ping` is added and [`Replies`] refuses
/// more PCM, while more than this waits for the core: two of the largest frames. The core then
/// takes a piece within [`WRITE_WITHIN`] or the connection ends, so what waits stays under this,
/// [`EVENT_ROOM`], one reply, one `Ping` and one `Pong`.
const WAITING_MAX: usize = 2 * 1024 * 1024;

/// How far past [`WAITING_MAX`] an event may still go. The stages take a frame only while
/// [`WAITING_MAX`] or less waits, and the events one frame causes are few and at most 256 KiB
/// each, so the cap PCM fills never splits them: an `EndOfTurn` after a `Partial` still goes. A
/// pump can have any number of them, so it asks [`Replies::has_room`] before each.
const EVENT_ROOM: usize = 1024 * 1024;

/// Why a connection ended, other than the core closing it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PipeError {
    /// The core sent a frame the codec refused.
    #[error("the core sent a frame the speech pipe refuses: {0}")]
    Refused(#[source] FrameError),
    /// A frame of this end's own did not encode, such as a `Hello` whose token is too long.
    #[error("a frame for the core could not be written: {0}")]
    Unwritable(#[source] FrameError),
    /// Reading the connection failed.
    #[error("reading the speech pipe failed: {0}")]
    Read(io::ErrorKind),
    /// Writing the connection failed.
    #[error("writing the speech pipe failed: {0}")]
    Write(io::ErrorKind),
    /// The core took no byte for [`WRITE_WITHIN`] while some waited.
    #[error("the core took nothing from the speech pipe for {} s", WRITE_WITHIN.as_secs())]
    WriteTimedOut,
    /// The core sent nothing for [`SILENT_AFTER`].
    #[error("the core sent nothing on the speech pipe for {} s", SILENT_AFTER.as_secs())]
    Silent,
    /// The core closed the connection partway through a frame.
    #[error("the core closed the speech pipe partway through a frame")]
    Cut,
    /// An engine the process is no use without keeps failing ([`Unfit::Failing`]).
    #[error("{engine} does not work: {why}")]
    Failing {
        /// The engine.
        engine: &'static str,
        /// What went wrong.
        why: String,
    },
}

/// Why a reply was not sent. Nothing of it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ReplyError {
    /// The codec refused it, as for an event over its kind's maximum.
    #[error("a reply did not encode: {0}")]
    Refused(#[source] FrameError),
    /// More than [`WAITING_MAX`] already waits for the core, or [`EVENT_ROOM`] more for an
    /// event.
    #[error("too many bytes already wait for the core")]
    Full,
}

/// One audio frame from the core: a 32 ms window at 16 kHz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AudioIn {
    /// What was true of the frame at capture, and whether it comes late or after a gap.
    pub(crate) flags: AudioFlags,
    /// The audio source; 0 is the PC microphone.
    pub(crate) source: u16,
    /// The frame's number among those captured since the core started.
    pub(crate) seq: u64,
    /// The samples.
    pub(crate) samples: Box<[i16; AUDIO_FRAME_SAMPLES]>,
}

/// What the core sent that the stages act on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum FromCore {
    /// Microphone audio.
    Audio(AudioIn),
    /// A command.
    Command(SpeechCommandFrame),
}

/// The protocol of one connection, with no I/O: it lives as long as the connection does, so a
/// new connection starts from a fresh one and counts audio from nothing again.
#[derive(Debug)]
pub(crate) struct PipeEnd {
    reader: FrameReader,
    /// The newest audio frame read on this connection, 0 before the first.
    heard: u64,
    /// A `Ping` came and no `Pong` has answered it.
    owes_pong: bool,
    /// The reader holds part of a frame.
    mid_frame: bool,
    /// The engine that hangs, as the stages last said: no `Pong` goes while one does.
    stuck: Option<&'static str>,
}

impl PipeEnd {
    /// Starts a connection: appends the `Hello` with `token` to `out`, so no frame of this end
    /// can go before it.
    pub(crate) fn open(token: &SessionToken, out: &mut Vec<u8>) -> Result<Self, FrameError> {
        let hello = SpeechHelloFrame { token: token.clone() };
        Frame::new(FrameBody::Hello(hello)).encode_into(out)?;
        Ok(Self {
            reader: FrameReader::for_speech(),
            heard: 0,
            owes_pong: false,
            mid_frame: false,
            stuck: None,
        })
    }

    /// The number every frame this end sends carries: the newest audio frame it has read.
    pub(crate) const fn heard(&self) -> u64 {
        self.heard
    }

    /// Whether the bytes taken so far end partway through a frame.
    pub(crate) const fn mid_frame(&self) -> bool {
        self.mid_frame
    }

    /// Takes bytes from the front of `input`, never past the end of the current frame, and
    /// returns how many it took and what the frame they completed asks of the stages, if
    /// anything. A `Ping` is remembered for [`PipeEnd::pong`]; the core's `Pong` asks nothing.
    pub(crate) fn feed(&mut self, input: &[u8]) -> Result<(usize, Option<FromCore>), FrameError> {
        let (taken, frame) = self.reader.feed(input)?;
        if taken > 0 {
            self.mid_frame = frame.is_none();
        }
        let Some(Frame { flags, source, seq, turn: _, body }) = frame else {
            return Ok((taken, None));
        };
        let from_core = match body {
            FrameBody::Audio(samples) => {
                self.heard = seq;
                Some(FromCore::Audio(AudioIn { flags, source, seq, samples }))
            }
            FrameBody::Command(command) => Some(FromCore::Command(command)),
            FrameBody::Ping => {
                self.owes_pong = true;
                None
            }
            // The reader refuses the last three at their headers: only this end sends them.
            FrameBody::Pong | FrameBody::Event(_) | FrameBody::Pcm { .. } | FrameBody::Hello(_) => {
                None
            }
        };
        Ok((taken, from_core))
    }

    /// Takes the stages' word on their engines. While one is stuck its `Pong`s are owed and not
    /// sent, which is how the core learns of it: after five seconds without one it ends the
    /// process and starts it again. An engine that keeps failing ends the connection instead.
    fn judge(&mut self, engines: Result<(), Unfit>) -> Result<(), PipeError> {
        let stuck = match engines {
            Ok(()) => None,
            Err(Unfit::Stuck { engine }) => Some(engine),
            Err(Unfit::Failing { engine, why }) => return Err(PipeError::Failing { engine, why }),
        };
        if stuck != self.stuck {
            if let Some(engine) = stuck {
                tracing::error!(engine, "a call hangs; no Pong until it is back");
            } else {
                tracing::info!("the call that hung is back");
            }
        }
        self.stuck = stuck;
        Ok(())
    }

    /// Appends one `Pong` when a `Ping` waits for its answer, however many came: a `Pong`
    /// carries nothing of a `Ping`'s. `turn` is the turn open at the newest audio frame, which
    /// tells the core's ring whether that frame is finished with (decision D81).
    pub(crate) fn pong(
        &mut self,
        turn: Option<TurnId>,
        out: &mut Vec<u8>,
    ) -> Result<(), FrameError> {
        if !self.owes_pong || self.stuck.is_some() {
            return Ok(());
        }
        let turn = turn.map_or([0; 16], |turn| turn.ulid().to_bytes());
        Frame { seq: self.heard, turn, ..Frame::new(FrameBody::Pong) }.encode_into(out)?;
        self.owes_pong = false;
        Ok(())
    }

    /// Appends this end's own `Ping`.
    pub(crate) fn ping(&self, out: &mut Vec<u8>) -> Result<(), FrameError> {
        Frame { seq: self.heard, ..Frame::new(FrameBody::Ping) }.encode_into(out)
    }
}

/// Where the stages put what they send while they take one frame or are pumped. Each frame carries
/// the number of the audio frame it follows, so an `EndOfTurn` tells the core's ring which audio
/// is done.
#[derive(Debug)]
pub(crate) struct Replies<'a> {
    seq: u64,
    out: &'a mut Vec<u8>,
}

impl Replies<'_> {
    /// The newest audio frame read, which what is sent now follows.
    pub(crate) const fn heard(&self) -> u64 {
        self.seq
    }

    /// Whether an event or PCM sent now is refused by nothing but the codec. A refused reply is
    /// gone, so whoever has more to send than one frame causes asks this first.
    pub(crate) const fn has_room(&self) -> bool {
        self.out.len() <= WAITING_MAX
    }

    /// Sends an event, unless over [`WAITING_MAX`] and [`EVENT_ROOM`] already wait. A refused
    /// one is not sent at all.
    pub(crate) fn event(&mut self, event: SpeechEventFrame) -> Result<(), ReplyError> {
        self.event_at(self.seq, event)
    }

    /// [`Replies::event`] for one that waited for an engine: it carries `seq`, the audio frame
    /// that caused it. An `EndOfTurn` tells the core's ring that its audio up to there is done
    /// with, and the frames read while it waited may be the next turn's.
    pub(crate) fn event_at(&mut self, seq: u64, event: SpeechEventFrame) -> Result<(), ReplyError> {
        self.send(seq, FrameBody::Event(event), WAITING_MAX + EVENT_ROOM)
    }

    /// Sends synthesized samples for playback, unless over [`WAITING_MAX`] already waits. A
    /// refused frame is not sent at all.
    pub(crate) fn pcm(&mut self, header: PcmHeader, samples: Vec<i16>) -> Result<(), ReplyError> {
        self.send(self.seq, FrameBody::Pcm { header, samples }, WAITING_MAX)
    }

    /// Queues a frame unless over `cap` already waits, so what waits for the core stays bounded
    /// however many replies a stage sends for one frame.
    fn send(&mut self, seq: u64, body: FrameBody, cap: usize) -> Result<(), ReplyError> {
        if self.out.len() > cap {
            return Err(ReplyError::Full);
        }
        Frame { seq, ..Frame::new(body) }.encode_into(self.out).map_err(ReplyError::Refused)
    }
}

#[cfg(test)]
impl<'a> Replies<'a> {
    /// Replies stamped with audio frame `seq`, for the stages' own tests.
    pub(crate) const fn stamped(seq: u64, out: &'a mut Vec<u8>) -> Self {
        Self { seq, out }
    }
}

/// Every frame in `bytes`, read as the core reads them once the `Hello` is in.
#[cfg(test)]
pub(crate) fn decode(bytes: &[u8]) -> Vec<Frame> {
    let mut reader = FrameReader::for_core_after_hello();
    let mut frames = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (taken, frame) = reader.feed(rest).unwrap();
        frames.extend(frame);
        rest = &rest[taken..];
    }
    frames
}

/// What sits behind the pipe: the models, or the transcript stub. Its calls run on the
/// connection's task between two reads, so each returns quickly; work that takes long belongs
/// on a thread of the stage's own, which `ready`, `pump` and `fit` join to the pipe.
pub(crate) trait Stages {
    /// Takes one audio frame, in capture order.
    fn audio(&mut self, frame: AudioIn, replies: &mut Replies<'_>);
    /// Takes one command.
    fn command(&mut self, frame: SpeechCommandFrame, replies: &mut Replies<'_>);
    /// The turn open after the audio taken so far, which each `Pong` reports.
    fn open_turn(&self) -> Option<TurnId>;
    /// Waits until there is something for [`Stages::pump`]: an engine rang, or a time came.
    /// [`serve`] calls `pump` whenever it is done and drops it whenever something else comes first,
    /// so dropping it must lose nothing.
    fn ready(&self) -> impl Future<Output = ()>;
    /// Sends what `ready` spoke of, as long as [`Replies::has_room`]. What stays behind must make
    /// `ready` complete again, or nothing calls for it. The replies carry the newest audio frame
    /// read.
    fn pump(&mut self, replies: &mut Replies<'_>) -> Result<(), Unfit>;
    /// Whether the engines still work. [`serve`] asks on its own clock, once a second, so that an
    /// engine that hangs is noticed though it never rings; and after each audio frame and each
    /// pump, before a `Pong` or an event lets the core drop audio that an engine only failed on.
    /// [`Unfit::Failing`] says what an answer of that kind throws away.
    fn fit(&self) -> Result<(), Unfit>;
}

/// Runs one connection until it ends: `Ok` when the core closed it.
///
/// Reading and writing share the task and neither waits for the other, so a long reply on its
/// way out never keeps the core's audio from being read, which would stall both ends until a
/// write deadline. Each write offers at most [`WRITE_BYTES`], and `to_core` must deliver what
/// it reports written without a flush, as a named pipe and a socket do.
pub(crate) async fn serve<R, W, S>(
    mut from_core: R,
    mut to_core: W,
    token: &SessionToken,
    stages: &mut S,
) -> Result<(), PipeError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    S: Stages,
{
    let mut out = Vec::new();
    let mut end = PipeEnd::open(token, &mut out).map_err(PipeError::Unwritable)?;
    let mut buf = vec![0_u8; READ_BYTES];
    // The part of `buf` the last read filled that the stages have not taken yet.
    let mut unread = 0..0;
    let start = Instant::now();
    let mut ping = tokio::time::interval_at(start + PING_EVERY, PING_EVERY);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut heard_at = start;
    let mut write_by = start + WRITE_WITHIN;
    let mut was_reading = true;
    // An engine had its say since the last read.
    let mut pumped = false;
    loop {
        let waiting = !out.is_empty();
        let room = out.len() <= WAITING_MAX;
        let reading = unread.is_empty() && room;
        let mut rang = false;
        if reading && !was_reading {
            // What the core sent while reads were held back waits unread in the pipe: that
            // silence is this end's own, so the core's counts again from here.
            heard_at = Instant::now();
        }
        was_reading = reading;
        let piece = out.len().min(WRITE_BYTES);
        tokio::select! {
            biased;
            _ = ping.tick() => {
                end.judge(stages.fit())?;
                if room {
                    end.ping(&mut out).map_err(PipeError::Unwritable)?;
                }
            }
            // Before the deadline, so a write that can go now is not refused for a late check.
            wrote = to_core.write(out.get(..piece).unwrap_or_default()), if waiting => {
                let wrote = wrote.map_err(|error| PipeError::Write(error.kind()))?;
                if wrote == 0 {
                    return Err(PipeError::Write(io::ErrorKind::WriteZero));
                }
                drop(out.drain(..wrote.min(out.len())));
                write_by = Instant::now() + WRITE_WITHIN;
            }
            () = tokio::time::sleep_until(write_by), if waiting => {
                return Err(PipeError::WriteTimedOut);
            }
            // The engines and the core take turns. An engine comes before a read, since a replay
            // keeps reads always ready, and after the next one once it had its say, since one that
            // rings without end would keep the core from being heard.
            () = stages.ready(), if room && !pumped => rang = true,
            read = from_core.read(&mut buf), if reading => {
                let read = read.map_err(|error| PipeError::Read(error.kind()))?;
                if read == 0 {
                    return if end.mid_frame() { Err(PipeError::Cut) } else { Ok(()) };
                }
                heard_at = Instant::now();
                unread = 0..read;
                pumped = false;
            }
            // After the read, so bytes the core sent while this process was held up (by memory
            // pressure, say) are read before its silence is judged.
            () = tokio::time::sleep_until(heard_at + SILENT_AFTER), if reading => {
                return Err(PipeError::Silent);
            }
            () = stages.ready(), if room && pumped => rang = true,
        }
        if rang {
            pumped = true;
            let said = stages.pump(&mut Replies { seq: end.heard(), out: &mut out });
            // Asked before what was said can leave: the end of a turn whose engine failed would let
            // the core drop audio that the next process has to hear. That the engines are well now
            // does not free the `Pong`s of a stuck one; the next audio frame or tick does.
            said.and_then(|()| stages.fit()).or_else(|unfit| end.judge(Err(unfit)))?;
        }
        if !unread.is_empty() && out.len() <= WAITING_MAX {
            let bytes = buf.get(unread.clone()).unwrap_or_default();
            unread.start += take(&mut end, bytes, stages, &mut out)?;
            if unread.is_empty() {
                end.pong(stages.open_turn(), &mut out).map_err(PipeError::Unwritable)?;
            }
        }
        if !waiting && !out.is_empty() {
            // The deadline counts from when bytes began to wait, then from each byte taken.
            write_by = Instant::now() + WRITE_WITHIN;
        }
    }
}

/// Hands the frames in `bytes` to the stages, in order, while no more than [`WAITING_MAX`]
/// waits for the core, and returns how many bytes it took. Once a read is taken whole, `serve`
/// answers its `Ping`s: the stages have taken all its audio by then, so the `Pong`'s frame
/// number and turn describe audio they have heard, and the core's ring may drop it.
fn take<S: Stages>(
    end: &mut PipeEnd,
    bytes: &[u8],
    stages: &mut S,
    out: &mut Vec<u8>,
) -> Result<usize, PipeError> {
    let mut taken = 0;
    // The reader takes at least one byte of a non-empty input (the `speech_frame` fuzz entry
    // checks it), so this ends.
    while taken < bytes.len() && out.len() <= WAITING_MAX {
        let (took, frame) =
            end.feed(bytes.get(taken..).unwrap_or_default()).map_err(PipeError::Refused)?;
        taken += took;
        let mut replies = Replies { seq: end.heard(), out };
        match frame {
            Some(FromCore::Audio(audio)) => {
                stages.audio(audio, &mut replies);
                end.judge(stages.fit())?;
            }
            Some(FromCore::Command(command)) => stages.command(command, &mut replies),
            None => {}
        }
    }
    Ok(taken)
}

#[cfg(test)]
mod tests;
