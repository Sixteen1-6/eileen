//! [`PlaybackStream`]: audio to one of the audio server's sinks, on a connection and a named
//! thread of its own, as a record stream has (`record.rs`), so its callback never waits behind a
//! request or another stream's audio.
//!
//! [`PlaybackStream::open`] starts the thread, `eileen-playback`, shakes hands as
//! [`AudioServer`](crate::AudioServer) does, and sends `CREATE_PLAYBACK_STREAM` as libpulse's
//! `create_stream` writes it for the version the server speaks (`pulse/stream.c`, 17.0) and
//! `command_create_playback_stream` reads it (`pulsecore/protocol-native.c`;
//! `do_create_playback_stream` in `pipewire-pulse` 1.4.0): float32le at the spec's rate and
//! channels, on the default sink or a named one, the volume left to the server, no format list,
//! the server's own maximum, prebuffer and minimum request, a target length of 20 ms, and corked.
//! Its one flag, latency adjusting, has both servers split the target length between the sink's
//! buffer and the stream's (`fix_playback_buffer_attr`), so about 20 ms is queued between the
//! callback and the speaker in all, rather than 20 ms in the stream's buffer with the sink's on
//! top, and a stop leaves little to play out. A reply with another sample spec is refused.
//!
//! The reply asks for the stream's first bytes (`missing`), and the server sends `REQUEST` only
//! for room it makes after them. Nothing is filled before [`PlaybackStream::play`]: then the
//! thread fills what is owed and uncorks the stream, so the sink starts on a full prebuffer, as
//! `eileen-audio`'s device thread opens a stream before it plays it. After that, it answers each
//! `REQUEST` of its channel at once, in whole sample frames: a part of one stays owed for the next
//! request to complete, and at most a second is owed. It fills a buffer allocated at the open, as
//! large as the target length the server answered (at most a second), and writes it after an
//! audio frame's descriptor, so a request for more takes several frames. The server's packets are
//! read into a buffer of 4 KiB, and a larger one is read past through it, as are audio frames,
//! which no server sends a playback stream, so neither a read of the socket nor a fill allocates.
//!
//! `STARTED` and `UNDERFLOW` go to the trouble callback ([`Trouble`]), and so do the playback
//! twins of a record stream's events and the connection's end. Dropping the stream sends
//! `DELETE_PLAYBACK_STREAM` and waits for its reply for at most [`STOP_WITHIN`], then stops the
//! thread, as a record stream's drop does, so the server has dropped what it holds of the stream
//! before the drop returns.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{Receiver, SyncSender};

use eileen_platform::Deadline;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Notify, mpsc};

use crate::client::{self, Connection, PROTOCOL_VERSION, Worker, handshake};
use crate::error::AudioServerError;
use crate::info::NO_INDEX;
use crate::packet::{self, DESCRIPTOR, Frame, NO_TAG};
use crate::record::{self, BUSY, Channels, End, Events, MONO, NO, NORMAL, PACKET, Rate};
use crate::record::{STARTS, STEREO, STOP_WITHIN, Start, Trouble};
use crate::tagstruct::{Proplist, Reader, SampleSpec, TagError, Value};

/// The thread's name, as logs and dumps show it.
const THREAD: &str = "eileen-playback";
/// What an open's deadline and the thread's own failures name.
const OPEN: &str = "opening a playback stream on the audio server";
/// What the stream's two calls name.
const CREATE: &str = "the audio server's CREATE_PLAYBACK_STREAM";
const PLAY: &str = "the audio server's CORK_PLAYBACK_STREAM";
/// The stream's `media.name`, as a mixer lists it under the client's name. No `media.role`.
const MEDIA_NAME: &str = "Playback";
/// The target length: 20 ms, a fiftieth of a second.
const TARGETS_PER_SECOND: u32 = 50;
/// A buffer metric left to the server, `(uint32_t) -1`.
const SERVERS: Value = Value::U32(u32::MAX);

/// A playback stream's events: killed, moved and suspended.
pub(crate) const PLAYBACK_EVENTS: Events = [
    packet::PLAYBACK_STREAM_KILLED,
    packet::PLAYBACK_STREAM_MOVED,
    packet::PLAYBACK_STREAM_SUSPENDED,
];

/// What a playback stream plays, as float32le samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackSpec {
    /// The sink's name, or `None` for the server's default sink.
    pub sink: Option<String>,
    /// The rate the server converts from.
    pub rate: Rate,
    /// The channels the server maps from.
    pub channels: Channels,
}

impl PlaybackSpec {
    /// What `eileen-audio`'s sinks take (`device.rs`'s `RENDERED`): 48 kHz stereo, on the
    /// default sink.
    pub const SPEAKERS: Self = Self { sink: None, rate: Rate::Hz48000, channels: Channels::Stereo };

    const fn sample_spec(&self) -> SampleSpec {
        record::sample_spec(self.rate, self.channels)
    }
}

/// A playback stream on the audio server, on a connection and a thread of its own, which call
/// its callbacks. Dropping it deletes the stream on the server (the module's doc), then waits for
/// the thread, so no callback comes after the drop.
#[derive(Debug)]
pub struct PlaybackStream {
    plays: Option<mpsc::Sender<Start>>,
    deleted: Receiver<()>,
    thread_id: u64,
    _thread: Worker,
}

impl PlaybackStream {
    /// Opens a corked stream as `spec` says on this session's audio server, at the socket
    /// [`socket_path`](crate::socket_path) finds from the environment, within `deadline`.
    /// `fill` sets every sample of each buffer it is handed, interleaved (one it leaves plays
    /// what the buffer held before), and `on_trouble` hears what [`Trouble`] lists, both on the
    /// stream's thread.
    pub fn open(
        spec: PlaybackSpec,
        deadline: Deadline,
        fill: impl FnMut(&mut [f32]) + Send + 'static,
        on_trouble: impl FnMut(Trouble) + Send + 'static,
    ) -> Result<Self, AudioServerError> {
        Self::open_at(&client::session_socket()?, spec, deadline, fill, on_trouble)
    }

    /// Opens a corked stream on the audio server at `socket`, as [`PlaybackStream::open`] does,
    /// within `deadline`, the connect and the handshake included. A sink name with a NUL is
    /// refused before anything is sent, since the protocol's strings end at their first.
    pub fn open_at(
        socket: &Path,
        spec: PlaybackSpec,
        deadline: Deadline,
        fill: impl FnMut(&mut [f32]) + Send + 'static,
        on_trouble: impl FnMut(Trouble) + Send + 'static,
    ) -> Result<Self, AudioServerError> {
        if spec.sink.as_deref().is_some_and(|name| name.contains('\0')) {
            let detail = "a sink name with a NUL, which the protocol would cut short".to_owned();
            return Err(AudioServerError::Invalid { what: CREATE, detail });
        }
        let (plays, orders) = mpsc::channel(STARTS);
        let (done, deleted) = std::sync::mpsc::sync_channel(1);
        let socket = socket.to_owned();
        let callbacks = Callbacks { fill, on_trouble };
        let work = move |ready| async move {
            playback(&socket, &spec, ready, orders, done, callbacks).await;
        };
        let (thread, thread_id) = Worker::start(THREAD, OPEN, deadline, work)?;
        Ok(Self { plays: Some(plays), deleted, thread_id, _thread: thread })
    }

    /// Fills what the server has asked for so far and uncorks the stream, within `deadline`:
    /// the sink starts on it, and each request after it is filled as it comes.
    pub fn play(&self, deadline: Deadline) -> Result<(), AudioServerError> {
        let plays = self.plays.as_ref().ok_or_else(|| client::ended(PLAY))?;
        let (reply, answer) = std::sync::mpsc::sync_channel(1);
        plays.try_send(reply).map_err(client::refused(PLAY, BUSY))?;
        client::wait(&answer, PLAY, deadline)
    }

    /// The kernel id (`gettid`) of the thread the callbacks run on, as a record stream gives it
    /// ([`RecordStream::thread_id`](crate::RecordStream::thread_id)).
    #[must_use]
    pub const fn thread_id(&self) -> u64 {
        self.thread_id
    }
}

impl Drop for PlaybackStream {
    fn drop(&mut self) {
        // With no play left to come, the thread deletes the stream, and says when it is gone.
        drop(self.plays.take());
        let _answered = self.deleted.recv_timeout(STOP_WITHIN);
    }
}

/// The caller's callbacks, which the stream's thread alone calls.
struct Callbacks<F, T> {
    fill: F,
    on_trouble: T,
}

/// The thread's work: opens the stream and tells the caller how it went, with the thread's id,
/// then runs it, and reports how it ended.
async fn playback<F: FnMut(&mut [f32]), T: FnMut(Trouble)>(
    socket: &Path,
    spec: &PlaybackSpec,
    ready: SyncSender<Result<u64, AudioServerError>>,
    plays: mpsc::Receiver<Start>,
    deleted: SyncSender<()>,
    mut callbacks: Callbacks<F, T>,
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
    if ready.try_send(Ok(thread_id)).is_err() {
        return;
    }
    match run(connection, created, plays, &mut callbacks).await {
        End::Deleted => {
            let _ignored = deleted.try_send(());
        }
        End::Trouble(trouble) => (callbacks.on_trouble)(trouble),
    }
}

/// Connects, shakes hands and creates the stream, corked.
async fn create(
    socket: &Path,
    spec: &PlaybackSpec,
) -> Result<(Connection, Created), AudioServerError> {
    let (mut connection, hello) = handshake(socket).await?;
    let values = request(spec, hello.version.min(PROTOCOL_VERSION));
    let created = connection.call(CREATE, packet::CREATE_PLAYBACK_STREAM, &values, created).await?;
    if created.sample_spec != spec.sample_spec() {
        let detail = "the server answered another sample spec than the one asked".to_owned();
        return Err(AudioServerError::Invalid { what: CREATE, detail });
    }
    Ok((connection, created))
}

/// `CREATE_PLAYBACK_STREAM`'s values for `spec`, as a client of protocol `version` (from 13, the
/// oldest the handshake takes) writes them, with each flag off but the cork and latency adjusting.
fn request(spec: &PlaybackSpec, version: u32) -> Vec<Value> {
    let sample_spec = spec.sample_spec();
    let channels = sample_spec.channels;
    let map = if channels == 1 { MONO.to_vec() } else { STEREO.to_vec() };
    let target = sample_spec.rate / TARGETS_PER_SECOND * 4 * u32::from(channels);
    let mut properties = Proplist::new();
    properties.set_text("media.name", MEDIA_NAME);
    let mut values = vec![
        Value::SampleSpec(sample_spec),
        Value::ChannelMap(map),
        Value::U32(NO_INDEX),
        Value::String(spec.sink.clone()),
        // The server's own maximum, corked, the target length, the server's own prebuffer and
        // minimum request, the sync group libpulse gives a connection's first stream, and a
        // normal volume, which the server takes only when it is set (below).
        SERVERS,
        Value::Bool(true),
        Value::U32(target),
        SERVERS,
        SERVERS,
        Value::U32(0),
        Value::Cvolume(vec![NORMAL; usize::from(channels)]),
    ];
    // Version 12's seven flags: no remapping or remixing, nothing fixed, free to move, one rate.
    values.extend([NO; 7]);
    // Version 13's: not started muted, latency adjusting (the module's doc), the properties.
    values.extend([NO, Value::Bool(true), Value::Proplist(properties)]);
    if version >= 14 {
        // The volume not set, so the server gives the one it keeps for Eileen; no early requests.
        values.extend([NO; 2]);
    }
    if version >= 15 {
        // No mute set, and neither suspension flag.
        values.extend([NO; 3]);
    }
    if version >= 17 {
        // A volume of its own, not one relative to the sink's.
        values.push(NO);
    }
    if version >= 18 {
        // Not passed through undecoded.
        values.push(NO);
    }
    if version >= 21 {
        // No formats beside the sample spec.
        values.push(Value::U8(0));
    }
    values
}

/// What `CREATE_PLAYBACK_STREAM`'s reply gives, as far as its sample spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Created {
    /// The stream's channel: its index on this connection, which its frames and events carry.
    pub(crate) channel: u32,
    /// The stream's first request, in bytes.
    pub(crate) missing: u32,
    /// The target length the server took, in bytes.
    pub(crate) tlength: u32,
    /// The stream's sample spec.
    pub(crate) sample_spec: SampleSpec,
}

/// Reads `CREATE_PLAYBACK_STREAM`'s reply as far as the sample spec, which every version from 12
/// has at the same place; the channel map, the sink, its state, the latency and the format after
/// it are left unread.
pub(crate) fn created(reply: &mut Reader<'_>) -> Result<Created, TagError> {
    let channel = reply.u32()?;
    // The sink input's index.
    reply.u32()?;
    let missing = reply.u32()?;
    // The buffer's maximum, the target length, the prebuffer and the minimum request.
    reply.u32()?;
    let tlength = reply.u32()?;
    reply.u32()?;
    reply.u32()?;
    let sample_spec = reply.sample_spec()?;
    Ok(Created { channel, missing, tlength, sample_spec })
}

/// What a packet the server sends a playback stream unasked says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Heard {
    /// `REQUEST`: room for this many bytes more.
    Request(u32),
    /// What the trouble callback hears of it.
    Troubles(&'static [Trouble]),
}

/// The channel and meaning of a playback stream's packet, the command `command` with `body`, as
/// both servers write them (`PulseAudio`'s `playback_stream_process_msg` and the senders of the
/// events, `pipewire-pulse`'s `stream.c`): `None` for any other command, and for a resume.
pub(crate) fn event(command: u32, body: &mut Reader<'_>) -> Result<Option<(u32, Heard)>, TagError> {
    let troubles: &'static [Trouble] = match command {
        packet::REQUEST => {
            let channel = body.u32()?;
            return Ok(Some((channel, Heard::Request(body.u32()?))));
        }
        packet::STARTED => &[Trouble::Started],
        // From version 23 the offset it happened at follows, which is not read.
        packet::UNDERFLOW => &[Trouble::Underflow],
        _ => {
            let troubles = record::event(PLAYBACK_EVENTS, command, body)?;
            return Ok(troubles.map(|(channel, troubles)| (channel, Heard::Troubles(troubles))));
        }
    };
    Ok(Some((body.u32()?, Heard::Troubles(troubles))))
}

/// A second of `spec`'s audio, in bytes: the most the thread owes, and fills at once.
fn second(spec: SampleSpec) -> usize {
    let rate = usize::try_from(spec.rate).unwrap_or(usize::MAX).max(1);
    rate.saturating_mul(4 * usize::from(spec.channels.max(1)))
}

/// What the thread fills and writes, allocated at the open: the samples the callback fills, and
/// their bytes after an audio frame's descriptor.
struct Out {
    /// A sample frame's bytes.
    frame: usize,
    samples: Vec<f32>,
    bytes: Vec<u8>,
}

impl Out {
    /// Buffers for `tlength` bytes of `spec`, in whole sample frames, from one to a second's.
    fn new(spec: SampleSpec, tlength: u32) -> Self {
        let frame = 4 * usize::from(spec.channels.max(1));
        let target = usize::try_from(tlength).unwrap_or(usize::MAX).clamp(frame, second(spec));
        let cap = target - target % frame;
        Self { frame, samples: vec![0.0; cap / 4], bytes: vec![0; DESCRIPTOR + cap] }
    }

    /// Fills what `owed` holds in whole sample frames, a buffer at a time, each written as an
    /// audio frame on `channel`; whether every one was written. A part of a sample frame stays
    /// owed.
    async fn fill<F: FnMut(&mut [f32])>(
        &mut self,
        writing: &mut (impl AsyncWrite + Unpin),
        channel: u32,
        owed: &Cell<usize>,
        fill: &mut F,
    ) -> bool {
        loop {
            let whole = owed.get() - owed.get() % self.frame;
            let length = whole.min(self.samples.len() * 4);
            if length == 0 {
                return true;
            }
            let (Some(samples), Some(frame)) =
                (self.samples.get_mut(..length / 4), self.bytes.get_mut(..DESCRIPTOR + length))
            else {
                return false;
            };
            fill(samples);
            let (head, body) = frame.split_at_mut(DESCRIPTOR);
            let length_word = u32::try_from(length).unwrap_or(u32::MAX);
            head.copy_from_slice(&packet::audio_descriptor(channel, length_word));
            for (place, sample) in body.as_chunks_mut::<4>().0.iter_mut().zip(samples.iter()) {
                *place = sample.to_le_bytes();
            }
            if writing.write_all(frame).await.is_err() {
                return false;
            }
            owed.set(owed.get().saturating_sub(length));
        }
    }
}

/// What the running stream's two halves share: the replies they wait for, by tag (a play's, or
/// the delete's, which has no caller), and the bytes owed to the server, with the waker of the
/// half that fills them.
struct Shared {
    channel: u32,
    unanswered: RefCell<BTreeMap<u32, Option<Start>>>,
    owed: Cell<usize>,
    most: usize,
    filling: Notify,
}

impl Shared {
    /// Owes the server `bytes` more, at most a second in all, and wakes the filling half.
    fn owe(&self, bytes: u32) {
        let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
        self.owed.set(self.owed.get().saturating_add(bytes).min(self.most));
        self.filling.notify_one();
    }
}

/// Runs the open stream until the server answers the drop's delete or kills it, or the
/// connection ends. Sending and reading run side by side on the socket's two halves: the reader
/// owes what the server asks, and the sender fills it once the stream plays.
async fn run<F: FnMut(&mut [f32]), T: FnMut(Trouble)>(
    connection: Connection,
    created: Created,
    mut plays: mpsc::Receiver<Start>,
    callbacks: &mut Callbacks<F, T>,
) -> End {
    let Connection { mut stream, mut next_tag } = connection;
    let (mut reading, mut writing) = stream.split();
    let Callbacks { fill, on_trouble } = callbacks;
    let mut out = Out::new(created.sample_spec, created.tlength);
    let shared = Shared {
        channel: created.channel,
        unanswered: RefCell::default(),
        owed: Cell::new(0),
        most: second(created.sample_spec),
        filling: Notify::new(),
    };
    shared.owe(created.missing);
    let channel = shared.channel;
    let send = async {
        let mut playing = false;
        loop {
            tokio::select! {
                biased;
                play = plays.recv() => {
                    let Some(play) = play else { break };
                    if shared.unanswered.borrow().len() >= STARTS {
                        let busy = AudioServerError::Refused { what: PLAY, reason: BUSY };
                        let _ignored = play.try_send(Err(busy));
                        continue;
                    }
                    let tag = next_tag;
                    next_tag = client::after(tag);
                    shared.unanswered.borrow_mut().insert(tag, Some(play));
                    playing = true;
                    let uncork = [Value::U32(channel), Value::Bool(false)];
                    if !out.fill(&mut writing, channel, &shared.owed, fill).await
                        || !record::write(&mut writing, packet::CORK_PLAYBACK_STREAM, tag, &uncork)
                            .await
                    {
                        break;
                    }
                }
                () = shared.filling.notified(), if playing => {
                    if !out.fill(&mut writing, channel, &shared.owed, fill).await {
                        break;
                    }
                }
            }
        }
        // The stream's drop, or a write that failed: delete it, and read on for the reply.
        shared.unanswered.borrow_mut().insert(next_tag, None);
        let delete = [Value::U32(channel)];
        let _written =
            record::write(&mut writing, packet::DELETE_PLAYBACK_STREAM, next_tag, &delete).await;
        std::future::pending::<End>().await
    };
    let receive = receive(&mut reading, &shared, on_trouble);
    tokio::select! {
        end = send => end,
        end = receive => end,
    }
}

/// Reads the stream's packets until one of them ends it (the module's doc).
async fn receive<T: FnMut(Trouble)>(
    reading: &mut (impl AsyncRead + Unpin),
    shared: &Shared,
    on_trouble: &mut T,
) -> End {
    let ended = End::Trouble(Trouble::Ended);
    let mut buffer = vec![0; PACKET];
    loop {
        let mut head = [0; DESCRIPTOR];
        if reading.read_exact(&mut head).await.is_err() {
            return ended;
        }
        let Ok(frame) = packet::descriptor(head) else { return ended };
        let length = usize::try_from(frame.length()).unwrap_or(usize::MAX);
        if matches!(frame, Frame::Packet { .. }) && length <= PACKET {
            let Some(payload) = buffer.get_mut(..length) else { return ended };
            if reading.read_exact(payload).await.is_err() {
                return ended;
            }
            if let Some(end) = answer(payload, shared, on_trouble) {
                return end;
            }
        } else if !record::skip(reading, length, &mut buffer).await {
            return ended;
        }
    }
}

/// What the packet `payload` means for the stream: the reply a play or the delete waits for, a
/// request, or one of its events. Any other packet is dropped.
fn answer<T: FnMut(Trouble)>(payload: &[u8], shared: &Shared, on_trouble: &mut T) -> Option<End> {
    let Ok(mut message) = packet::message(payload) else { return None };
    if message.tag != NO_TAG {
        let Some(play) = shared.unanswered.borrow_mut().remove(&message.tag)? else {
            return Some(End::Deleted);
        };
        // A caller past its deadline has dropped its half, and the reply goes with it.
        let _ignored = play.try_send(client::outcome(PLAY, message).map(|_body| ()));
        return None;
    }
    match event(message.command, &mut message.body) {
        Ok(Some((of, heard))) if of == shared.channel => match heard {
            Heard::Request(bytes) => {
                shared.owe(bytes);
                None
            }
            Heard::Troubles(&[Trouble::Killed]) => Some(End::Trouble(Trouble::Killed)),
            Heard::Troubles(troubles) => {
                for trouble in troubles {
                    on_trouble(*trouble);
                }
                None
            }
        },
        Ok(Some(_) | None) | Err(_) => None,
    }
}
