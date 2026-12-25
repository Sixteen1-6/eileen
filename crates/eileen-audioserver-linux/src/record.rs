//! [`RecordStream`]: audio from one of the audio server's sources, on a connection and a named
//! thread of its own, as WP10's record has every stream ("The audio-server client on Linux"), so
//! its callback never waits behind a request and no request waits behind its audio.
//!
//! [`RecordStream::open`] starts the thread, `eileen-record`, and shakes hands as
//! [`AudioServer`](crate::AudioServer) does, with the same [`Worker`] and [`handshake`]. It then
//! sends `CREATE_RECORD_STREAM` as libpulse's `create_stream` writes it for the version the server
//! speaks (`pulse/stream.c`, 17.0) and `command_create_record_stream` reads it
//! (`pulsecore/protocol-native.c`; `do_create_record_stream` in `pipewire-pulse` 1.4.0): float32le
//! at the spec's rate and channels, no format list, the server's own maximum buffer, a fragment of
//! 10 ms, and corked. Its one flag, early requests (from version 14), has `PulseAudio` ask the
//! source for a latency of the fragment (`fix_record_buffer_attr_pre`) and keep the fragment when
//! the stream moves, so audio comes every 10 ms rather than a source's buffer at a time;
//! `pipewire-pulse` sets that latency from the fragment anyway (`fix_record_buffer_attr`). The
//! source starts for it only when [`RecordStream::start`] uncorks it, as `eileen-audio`'s device
//! thread opens a stream before it plays it, so a mute in between leaves the microphone unstarted.
//! A reply with another sample spec is refused, since the frames are read as the one asked for.
//!
//! # The settings a server keeps
//!
//! A server saves what the user sets on a stream in a mixer, its source, volume and mute, and gives
//! it to the next stream it takes for the same one: `PulseAudio`'s `module-stream-restore` and
//! `WirePlumber`'s `state-stream.lua` (`restore-stream.lua` before 0.5) know a stream by the first
//! of `media.role`, `application.id`, `application.name` and `media.name` it has, its own over its
//! client's. So two streams of one client that name neither of the first two share what is saved,
//! and [`RecordSpec::identity`] keeps the microphone's from the loopback's.
//!
//! A saved source is given only to a stream that names none, and it need not be the default. The
//! reply names the source the stream has, a sink's monitor included, and [`RecordStream::source`]
//! gives it.
//!
//! # The open stream
//!
//! The open stream's thread reads the socket as the stream's own. A frame on its channel is read
//! into a buffer allocated at the open, as large as the fragment the server answered (at most a
//! second), decoded into a second one, and handed to the callback. Any other packet is read into a
//! third, of 4 KiB, and another channel's frame, or a packet larger than that (no reply or event
//! the stream takes is), is read past through it undecoded, so nothing the thread reads allocates.
//! Neither server sends a larger audio frame than the fragment: `PulseAudio` cuts each chunk at it
//! (`native_connection_send_memblock`), and so does `pipewire-pulse` (`do_process_done`), each in
//! whole sample frames. A frame over that cap, or one of a partial sample frame, ends the stream,
//! as one over the codec's cap ends a connection. The server's events for the stream go to the
//! trouble callback ([`Trouble`]), and so does the end.
//!
//! After each quarter of a second of audio the thread sleeps for a millisecond ([`REST`]), once the
//! buffer is handed over and long before the next is due. A server keeps what a stopped process
//! does not read (up to 4 MiB, 21 s of 48 kHz mono), and gives it all at once when the process goes
//! on. Under a real-time policy, taking that without a sleep would end the whole process: the
//! kernel kills one whose real-time thread runs for `RLIMIT_RTTIME`, 200 ms under `RealtimeKit`,
//! without a system call that blocks.
//!
//! Dropping the stream sends `DELETE_RECORD_STREAM` and waits for its reply for at most
//! [`STOP_WITHIN`], then stops the thread, which closes the connection. So a mute ends the capture
//! on the server, and GNOME's microphone indicator with it, before the drop returns, and a server
//! that does not answer holds it no longer than `eileen-audio`'s stop waits for a device.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::Duration;

use eileen_platform::Deadline;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::client::{self, Connection, PROTOCOL_VERSION, Worker, handshake};
use crate::error::AudioServerError;
use crate::info::{self, NO_INDEX};
use crate::packet::{self, DESCRIPTOR, Frame, NO_TAG};
use crate::tagstruct::{Proplist, Reader, SampleSpec, TagError, Value};

/// The most a drop waits for the server to answer its delete: `eileen-audio`'s `STOP_WITHIN`.
pub const STOP_WITHIN: Duration = Duration::from_millis(50);

/// The thread's name, as logs and dumps show it.
const THREAD: &str = "eileen-record";
/// What an open's deadline and the thread's own failures name.
const OPEN: &str = "opening a record stream on the audio server";
/// What the stream's two calls name.
const CREATE: &str = "the audio server's CREATE_RECORD_STREAM";
const START: &str = "the audio server's CORK_RECORD_STREAM";
/// How many starts may wait for the thread, and how many for their replies; a playback stream's
/// plays too.
pub(crate) const STARTS: usize = 4;
/// Why a start that the thread cannot take now is refused.
pub(crate) const BUSY: &str = "busy";
/// `PA_SAMPLE_FLOAT32LE`.
const FLOAT32LE: u8 = 5;
/// The fragment: 10 ms, a hundredth of a second.
const FRAGMENTS_PER_SECOND: u32 = 100;
/// `PA_CHANNEL_POSITION_MONO`, `FRONT_LEFT` and `FRONT_RIGHT`.
pub(crate) const MONO: [u8; 1] = [0];
pub(crate) const STEREO: [u8; 2] = [1, 2];
/// `PA_VOLUME_NORM`, a stream's volume left as it is.
pub(crate) const NORMAL: u32 = 0x1_0000;
/// A flag the stream does not set.
pub(crate) const NO: Value = Value::Bool(false);
/// The most of a packet the thread reads, and the piece it reads past the rest in: well over
/// the largest reply or event it takes, a move's, whose device name `PulseAudio` caps at 128.
pub(crate) const PACKET: usize = 4096;
/// How long the thread sleeps after each quarter of a second of audio (the module's doc).
const REST: Duration = Duration::from_millis(1);
const TURNS_PER_SECOND: usize = 4;

/// A stream's rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rate {
    /// 16 kHz, the speech pipe's.
    Hz16000,
    /// 48 kHz, as `eileen-audio`'s sinks take it.
    Hz48000,
}

/// A stream's channels, interleaved in each buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channels {
    /// One.
    Mono,
    /// Two: left, then right.
    Stereo,
}

/// Which of Eileen's record streams a stream is, to the server that saves what the user sets on it
/// (the module's doc) and to the user who reads its name in a mixer. Neither has a `media.role`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordIdentity {
    /// The microphone, "Recording": the server knows it by the client's
    /// [`APPLICATION_NAME`](crate::APPLICATION_NAME) alone.
    Microphone,
    /// What the speakers play, "Echo cancellation", whose reference it is: the server knows it by
    /// an `application.id` no other stream has.
    Loopback,
}

impl RecordIdentity {
    /// The stream's own properties.
    fn properties(self) -> Proplist {
        let mut properties = Proplist::new();
        match self {
            Self::Microphone => properties.set_text("media.name", "Recording"),
            Self::Loopback => {
                properties.set_text("application.id", "eileen.loopback");
                properties.set_text("media.name", "Echo cancellation");
            }
        }
        properties
    }
}

/// What a record stream records, as float32le samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordSpec {
    /// The source's name, such as a sink's monitor ([`SinkInfo`](crate::SinkInfo)'s
    /// `monitor_source_name`), or `None` for the one the server has saved for the stream, else its
    /// default source.
    pub source: Option<String>,
    /// Which stream it is, to the server and in a mixer.
    pub identity: RecordIdentity,
    /// The rate the server converts to.
    pub rate: Rate,
    /// The channels the server mixes to.
    pub channels: Channels,
}

impl RecordSpec {
    const fn sample_spec(&self) -> SampleSpec {
        sample_spec(self.rate, self.channels)
    }
}

/// The float32le sample spec of `rate` and `channels`, as a stream asks for it.
pub(crate) const fn sample_spec(rate: Rate, channels: Channels) -> SampleSpec {
    let channels = match channels {
        Channels::Mono => 1,
        Channels::Stereo => 2,
    };
    let rate = match rate {
        Rate::Hz16000 => 16_000,
        Rate::Hz48000 => 48_000,
    };
    SampleSpec { format: FLOAT32LE, channels, rate }
}

/// What a stream's trouble callback hears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// The server moved the stream to another source or sink: the default changed, or the user
    /// moved it.
    Moved,
    /// Its source or sink was suspended, so no audio moves until it resumes, which is not
    /// reported: the audio moving again says so. A device with no stream started may be
    /// suspended for idleness.
    Suspended,
    /// A playback stream's audio began to play, its prebuffer full: when it first plays, and
    /// again when it plays after an `Underflow`.
    Started,
    /// A playback stream's sink played all it had: the callback filled too late, or the server
    /// asked too late. It plays again once the prebuffer refills, with `Started`.
    Underflow,
    /// The server ended the stream, as it does when its device goes away. Nothing more comes.
    Killed,
    /// The connection ended, or the server sent what ends it. Nothing more comes.
    Ended,
}

/// A record stream on the audio server, on a connection and a thread of its own, which call its
/// callbacks. Dropping it deletes the stream on the server (the module's doc), then waits for the
/// thread, so no callback comes after the drop.
#[derive(Debug)]
pub struct RecordStream {
    starts: Option<mpsc::Sender<Start>>,
    deleted: Receiver<()>,
    thread_id: u64,
    source: Option<String>,
    _thread: Worker,
}

/// What the thread tells the caller of an open stream: its kernel id, and the source's name.
type Opened = (u64, Option<String>);

/// Where a start's reply goes, or a play's.
pub(crate) type Start = SyncSender<Result<(), AudioServerError>>;

impl RecordStream {
    /// Opens a corked stream as `spec` says on this session's audio server, at the socket
    /// [`socket_path`](crate::socket_path) finds from the environment, within `deadline`.
    /// `on_audio` takes each buffer, and `on_trouble` what [`Trouble`] lists, both on the
    /// stream's thread.
    pub fn open(
        spec: RecordSpec,
        deadline: Deadline,
        on_audio: impl FnMut(&[f32]) + Send + 'static,
        on_trouble: impl FnMut(Trouble) + Send + 'static,
    ) -> Result<Self, AudioServerError> {
        Self::open_at(&client::session_socket()?, spec, deadline, on_audio, on_trouble)
    }

    /// Opens a corked stream on the audio server at `socket`, as [`RecordStream::open`] does,
    /// within `deadline`, the connect and the handshake included. A source name with a NUL is
    /// refused before anything is sent, since the protocol's strings end at their first.
    pub fn open_at(
        socket: &Path,
        spec: RecordSpec,
        deadline: Deadline,
        on_audio: impl FnMut(&[f32]) + Send + 'static,
        on_trouble: impl FnMut(Trouble) + Send + 'static,
    ) -> Result<Self, AudioServerError> {
        if spec.source.as_deref().is_some_and(|name| name.contains('\0')) {
            let detail = "a source name with a NUL, which the protocol would cut short".to_owned();
            return Err(AudioServerError::Invalid { what: CREATE, detail });
        }
        let (starts, orders) = mpsc::channel(STARTS);
        let (done, deleted) = std::sync::mpsc::sync_channel(1);
        let socket = socket.to_owned();
        let callbacks = Callbacks { on_audio, on_trouble };
        let work = move |ready| async move {
            record(&socket, &spec, ready, orders, done, callbacks).await;
        };
        let (thread, (thread_id, source)) = Worker::start(THREAD, OPEN, deadline, work)?;
        Ok(Self { starts: Some(starts), deleted, thread_id, source, _thread: thread })
    }

    /// Uncorks the stream, within `deadline`: the source starts for it, and its audio comes.
    pub fn start(&self, deadline: Deadline) -> Result<(), AudioServerError> {
        let starts = self.starts.as_ref().ok_or_else(|| client::ended(START))?;
        let (reply, answer) = std::sync::mpsc::sync_channel(1);
        starts.try_send(reply).map_err(client::refused(START, BUSY))?;
        client::wait(&answer, START, deadline)
    }

    /// The kernel id (`gettid`) of the thread the callbacks run on, as `RealtimeKit` names a
    /// thread. Whoever opened the stream asks for its priority by this id, from another thread:
    /// a callback has a period to keep, and does not wait for a bus.
    #[must_use]
    pub const fn thread_id(&self) -> u64 {
        self.thread_id
    }

    /// The name of the source the server gave the stream when it was created, or `None` where its
    /// reply names none: `PulseAudio`'s always does, and `pipewire-pulse`'s (1.0.5 to 1.6.2) but
    /// for a stream linked to another app's stream that plays on no sink
    /// (`reply_create_record_stream`).
    /// A later move is [`Trouble::Moved`], which does not change it.
    #[must_use]
    pub fn source(&self) -> Option<&str> {
        self.source.as_deref()
    }
}

impl Drop for RecordStream {
    fn drop(&mut self) {
        // With no start left to come, the thread deletes the stream, and says when it is gone.
        drop(self.starts.take());
        let _answered = self.deleted.recv_timeout(STOP_WITHIN);
    }
}

/// The caller's callbacks, which the stream's thread alone calls.
struct Callbacks<A, T> {
    on_audio: A,
    on_trouble: T,
}

/// How a running stream ended.
pub(crate) enum End {
    /// The server answered the drop's delete.
    Deleted,
    /// The server killed it, or the connection ended.
    Trouble(Trouble),
}

/// The thread's work: opens the stream and tells the caller how it went, with what [`Opened`]
/// holds, then runs it, and reports how it ended.
async fn record<A: FnMut(&[f32]), T: FnMut(Trouble)>(
    socket: &Path,
    spec: &RecordSpec,
    ready: SyncSender<Result<Opened, AudioServerError>>,
    starts: mpsc::Receiver<Start>,
    deleted: SyncSender<()>,
    mut callbacks: Callbacks<A, T>,
) {
    let thread_id = u64::from(rustix::thread::gettid().as_raw_pid().unsigned_abs());
    let (connection, created) = match create(socket, spec).await {
        Ok(opened) => opened,
        Err(error) => {
            let _ignored = ready.try_send(Err(error));
            return;
        }
    };
    // A caller that has stopped waiting gets nothing, and the connection's end ends the stream.
    if ready.try_send(Ok((thread_id, created.source))).is_err() {
        return;
    }
    let buffers = Buffers::new(created.sample_spec, created.fragsize);
    match run(connection, created.channel, buffers, starts, &mut callbacks).await {
        End::Deleted => {
            let _ignored = deleted.try_send(());
        }
        End::Trouble(trouble) => (callbacks.on_trouble)(trouble),
    }
}

/// Connects, shakes hands and creates the stream, corked.
async fn create(
    socket: &Path,
    spec: &RecordSpec,
) -> Result<(Connection, Created), AudioServerError> {
    let (mut connection, hello) = handshake(socket).await?;
    let values = request(spec, hello.version.min(PROTOCOL_VERSION));
    let created = connection.call(CREATE, packet::CREATE_RECORD_STREAM, &values, created).await?;
    if created.sample_spec != spec.sample_spec() {
        let detail = "the server answered another sample spec than the one asked".to_owned();
        return Err(AudioServerError::Invalid { what: CREATE, detail });
    }
    Ok((connection, created))
}

/// `CREATE_RECORD_STREAM`'s values for `spec`, as a client of protocol `version` (from 13, the
/// oldest the handshake takes) writes them, with each flag off but the cork.
fn request(spec: &RecordSpec, version: u32) -> Vec<Value> {
    let sample_spec = spec.sample_spec();
    let channels = sample_spec.channels;
    let map = if channels == 1 { MONO.to_vec() } else { STEREO.to_vec() };
    let fragment = sample_spec.rate / FRAGMENTS_PER_SECOND * 4 * u32::from(channels);
    let mut values = vec![
        Value::SampleSpec(sample_spec),
        Value::ChannelMap(map),
        Value::U32(NO_INDEX),
        Value::String(spec.source.clone()),
        // The server's own maximum, corked, and the fragment.
        Value::U32(u32::MAX),
        Value::Bool(true),
        Value::U32(fragment),
    ];
    // Version 12's seven flags: no remapping or remixing, nothing fixed, free to move, one rate.
    values.extend([NO; 7]);
    // Version 13's: no peaks, no latency set from the source's (a move would change the
    // fragment), the properties, and no sink input to follow.
    let properties = Value::Proplist(spec.identity.properties());
    values.extend([NO, NO, properties, Value::U32(NO_INDEX)]);
    if version >= 14 {
        // Early requests: the source's latency is the fragment (the module's doc).
        values.push(Value::Bool(true));
    }
    if version >= 15 {
        values.extend([NO; 2]);
    }
    if version >= 22 {
        // No formats beside the sample spec, a normal volume, and no volume or mute flags.
        values.extend([Value::U8(0), Value::Cvolume(vec![NORMAL; usize::from(channels)])]);
        values.extend([NO; 5]);
    }
    values
}

/// What `CREATE_RECORD_STREAM`'s reply gives, as far as its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Created {
    /// The stream's channel: its index on this connection, which its frames and events carry.
    pub(crate) channel: u32,
    /// The fragment, in bytes: the most audio one frame brings.
    pub(crate) fragsize: u32,
    /// The stream's sample spec.
    pub(crate) sample_spec: SampleSpec,
    /// The source's name, where the server gives one ([`RecordStream::source`]).
    pub(crate) source: Option<String>,
}

/// Reads `CREATE_RECORD_STREAM`'s reply as far as the source's name, which every version from 13
/// has at the same place; the source's state, the latency and the format after it are left unread.
pub(crate) fn created(reply: &mut Reader<'_>) -> Result<Created, TagError> {
    let channel = reply.u32()?;
    // The source output's index, and the buffer's maximum.
    reply.u32()?;
    reply.u32()?;
    let fragsize = reply.u32()?;
    let sample_spec = reply.sample_spec()?;
    reply.channel_map()?;
    // The source's index, which says no more than its name.
    reply.u32()?;
    let source = info::named(reply.string()?);
    Ok(Created { channel, fragsize, sample_spec, source })
}

/// A direction's three stream events: killed, moved and suspended.
pub(crate) type Events = [u32; 3];

/// A record stream's events.
pub(crate) const RECORD_EVENTS: Events =
    [packet::RECORD_STREAM_KILLED, packet::RECORD_STREAM_MOVED, packet::RECORD_STREAM_SUSPENDED];

/// The channel and troubles of a stream's event, the command `command` with `body`, among
/// `events`, as both servers write them for either direction (`PulseAudio`'s
/// `record_stream_send_killed`, `source_output_moving_cb` and `source_output_suspend_cb`, and
/// their sink input twins): `None` for any other command, and for a resume. A move to a suspended
/// device is a move and a suspension, since no suspension is sent for it.
pub(crate) fn event(
    events: Events,
    command: u32,
    body: &mut Reader<'_>,
) -> Result<Option<(u32, &'static [Trouble])>, TagError> {
    let [killed, _, suspended] = events;
    if !events.contains(&command) {
        return Ok(None);
    }
    let channel = body.u32()?;
    let troubles: &[Trouble] = if command == killed {
        &[Trouble::Killed]
    } else if command == suspended {
        if !body.boolean()? {
            return Ok(None);
        }
        &[Trouble::Suspended]
    } else {
        // The new device's index and name, then whether it is suspended.
        body.u32()?;
        body.string()?;
        if body.boolean()? { &[Trouble::Moved, Trouble::Suspended] } else { &[Trouble::Moved] }
    };
    Ok(Some((channel, troubles)))
}

/// Decodes float32le `bytes` into the front of `samples`, one for each four bytes, as far as
/// both go, and gives what it decoded.
pub(crate) fn decode<'s>(bytes: &[u8], samples: &'s mut [f32]) -> &'s [f32] {
    let (words, _partial) = bytes.as_chunks::<4>();
    let count = words.len().min(samples.len());
    for (sample, word) in samples.iter_mut().zip(words) {
        *sample = f32::from_le_bytes(*word);
    }
    samples.get(..count).unwrap_or_default()
}

/// A running stream's buffers, allocated at the open: an audio frame's bytes and their samples,
/// and any other frame's or packet's bytes.
struct Buffers {
    frame: usize,
    bytes: Vec<u8>,
    samples: Vec<f32>,
    packet: Vec<u8>,
    /// The audio the thread takes before it rests, in bytes ([`REST`]).
    turn: usize,
}

impl Buffers {
    /// Buffers for `fragsize` bytes of `spec`, in whole sample frames, from one to a second's.
    fn new(spec: SampleSpec, fragsize: u32) -> Self {
        let frame = 4 * usize::from(spec.channels.max(1));
        let second = frame * usize::try_from(spec.rate).unwrap_or(usize::MAX).max(1);
        let fragment = usize::try_from(fragsize).unwrap_or(usize::MAX).clamp(frame, second);
        let cap = fragment - fragment % frame;
        Self {
            frame,
            bytes: vec![0; cap],
            samples: vec![0.0; cap / 4],
            packet: vec![0; PACKET],
            turn: second / TURNS_PER_SECOND,
        }
    }

    /// Where a frame of `length` bytes is read: `None` for one over the cap or of a partial
    /// sample frame.
    fn place(&mut self, length: usize) -> Option<&mut [u8]> {
        if length.is_multiple_of(self.frame) { self.bytes.get_mut(..length) } else { None }
    }

    /// The samples of the first `length` bytes read.
    fn samples(&mut self, length: usize) -> &[f32] {
        decode(self.bytes.get(..length).unwrap_or_default(), &mut self.samples)
    }
}

/// Runs the open stream on `channel` until the server answers the drop's delete or kills it, or
/// the connection ends. Sending and reading run side by side on the socket's two halves, and
/// share the replies they wait for, by tag: a start's, or the delete's, which has no caller.
async fn run<A: FnMut(&[f32]), T: FnMut(Trouble)>(
    connection: Connection,
    channel: u32,
    buffers: Buffers,
    mut starts: mpsc::Receiver<Start>,
    callbacks: &mut Callbacks<A, T>,
) -> End {
    let Connection { mut stream, mut next_tag } = connection;
    let (mut reading, mut writing) = stream.split();
    let unanswered = RefCell::new(BTreeMap::new());
    let send = async {
        while let Some(start) = starts.recv().await {
            if unanswered.borrow().len() >= STARTS {
                let _ignored =
                    start.try_send(Err(AudioServerError::Refused { what: START, reason: BUSY }));
                continue;
            }
            let tag = next_tag;
            next_tag = client::after(tag);
            unanswered.borrow_mut().insert(tag, Some(start));
            let uncork = [Value::U32(channel), Value::Bool(false)];
            if !write(&mut writing, packet::CORK_RECORD_STREAM, tag, &uncork).await {
                break;
            }
        }
        // Every start's sender is gone: the stream's drop. Delete it and read on for the reply.
        unanswered.borrow_mut().insert(next_tag, None);
        let _written =
            write(&mut writing, packet::DELETE_RECORD_STREAM, next_tag, &[Value::U32(channel)])
                .await;
        std::future::pending::<End>().await
    };
    let receive = receive(&mut reading, channel, buffers, &unanswered, callbacks);
    tokio::select! {
        end = send => end,
        end = receive => end,
    }
}

/// Sends `command`, tagged `tag`, with `values`; whether it was written.
pub(crate) async fn write(
    writing: &mut (impl AsyncWrite + Unpin),
    command: u32,
    tag: u32,
    values: &[Value],
) -> bool {
    let Ok(bytes) = packet::command(command, tag, values) else { return false };
    writing.write_all(&bytes).await.is_ok()
}

/// Reads the stream's frames until one of them ends it, handing its audio to `on_audio` and its
/// events to `on_trouble` (the module's doc).
async fn receive<A: FnMut(&[f32]), T: FnMut(Trouble)>(
    reading: &mut (impl AsyncRead + Unpin),
    channel: u32,
    mut buffers: Buffers,
    unanswered: &RefCell<BTreeMap<u32, Option<Start>>>,
    callbacks: &mut Callbacks<A, T>,
) -> End {
    let ended = End::Trouble(Trouble::Ended);
    let mut taken = 0;
    loop {
        let mut head = [0; DESCRIPTOR];
        if reading.read_exact(&mut head).await.is_err() {
            return ended;
        }
        let Ok(frame) = packet::descriptor(head) else { return ended };
        let length = usize::try_from(frame.length()).unwrap_or(usize::MAX);
        match frame {
            Frame::Audio { channel: of, .. } if of == channel => {
                let Some(place) = buffers.place(length) else { return ended };
                if reading.read_exact(place).await.is_err() {
                    return ended;
                }
                (callbacks.on_audio)(buffers.samples(length));
                taken += length;
                if taken >= buffers.turn {
                    taken = 0;
                    tokio::time::sleep(REST).await;
                }
            }
            Frame::Packet { .. } if length <= PACKET => {
                let Some(payload) = buffers.packet.get_mut(..length) else { return ended };
                if reading.read_exact(payload).await.is_err() {
                    return ended;
                }
                if let Some(end) = answer(payload, channel, unanswered, callbacks) {
                    return end;
                }
            }
            Frame::Audio { .. } | Frame::Packet { .. } => {
                if !skip(reading, length, &mut buffers.packet).await {
                    return ended;
                }
            }
        }
    }
}

/// Reads `length` bytes past, through `piece` a piece at a time; whether they all came.
pub(crate) async fn skip(
    reading: &mut (impl AsyncRead + Unpin),
    mut length: usize,
    piece: &mut [u8],
) -> bool {
    while length > 0 {
        let Some(place) = piece.get_mut(..length.min(PACKET)) else { return false };
        if reading.read_exact(place).await.is_err() {
            return false;
        }
        length -= place.len();
    }
    true
}

/// What the packet `payload` means for the stream on `channel`: the reply a start or the delete
/// waits for, or one of the stream's events. Any other packet is dropped.
fn answer<A, T: FnMut(Trouble)>(
    payload: &[u8],
    channel: u32,
    unanswered: &RefCell<BTreeMap<u32, Option<Start>>>,
    callbacks: &mut Callbacks<A, T>,
) -> Option<End> {
    let Ok(mut message) = packet::message(payload) else { return None };
    if message.tag != NO_TAG {
        let Some(start) = unanswered.borrow_mut().remove(&message.tag)? else {
            return Some(End::Deleted);
        };
        // A caller past its deadline has dropped its half, and the reply goes with it.
        let _ignored = start.try_send(client::outcome(START, message).map(|_body| ()));
        return None;
    }
    match event(RECORD_EVENTS, message.command, &mut message.body) {
        Ok(Some((of, &[Trouble::Killed]))) if of == channel => Some(End::Trouble(Trouble::Killed)),
        Ok(Some((of, troubles))) if of == channel => {
            for trouble in troubles {
                (callbacks.on_trouble)(*trouble);
            }
            None
        }
        Ok(Some(_) | None) | Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const CHANNEL: u32 = 3;

    /// Ten seconds of audio that a server kept while this process was stopped, all there to read at
    /// once. On paused time, which moves only while the thread has nothing to do and sleeps, so the
    /// audio handed over at one time is what the thread does without a sleep, which is what the
    /// kernel counts of a real-time thread (`RLIMIT_RTTIME`).
    #[tokio::test(start_paused = true)]
    async fn a_backlog_is_taken_with_a_sleep_after_each_quarter_of_a_second_of_it() {
        let spec = sample_spec(Rate::Hz48000, Channels::Mono);
        let fragment = 1920_u16;
        let frame = [
            &packet::audio_descriptor(CHANNEL, u32::from(fragment))[..],
            &vec![0; usize::from(fragment)],
        ];
        let backlog = frame.concat().repeat(1000);
        let started = tokio::time::Instant::now();
        let mut without_a_sleep = BTreeMap::<Duration, u32>::new();
        let mut callbacks = Callbacks {
            on_audio: |samples: &[f32]| {
                assert_eq!(samples.len(), 480, "10 ms");
                *without_a_sleep.entry(started.elapsed()).or_default() += 10;
            },
            on_trouble: |_| {},
        };
        let buffers = Buffers::new(spec, u32::from(fragment));
        let unanswered = RefCell::default();
        let mut reading = backlog.as_slice();
        let end = receive(&mut reading, CHANNEL, buffers, &unanswered, &mut callbacks).await;
        assert!(matches!(end, End::Trouble(Trouble::Ended)), "the backlog's end");
        assert_eq!(without_a_sleep.values().sum::<u32>(), 10_000, "every buffer is handed over");
        let most = without_a_sleep.values().max();
        assert_eq!(most, Some(&250), "milliseconds of audio taken without a sleep");
    }
}
