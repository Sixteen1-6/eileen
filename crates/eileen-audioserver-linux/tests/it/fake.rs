//! A fake audio server: a Unix socket in a folder of the test's own under the temporary folder,
//! which a guard removes, a failing test included, and a named thread that accepts one client
//! and runs the test's script on it with blocking reads and writes, each read bounded. A script
//! can shake hands, serve a record or playback stream's creation, send audio and events, and read
//! the client's audio.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_audioserver_linux::packet::{self, CREATE_RECORD_STREAM, DESCRIPTOR, ERROR, Frame};
use eileen_audioserver_linux::packet::{CREATE_PLAYBACK_STREAM, NO_TAG, REPLY};
use eileen_audioserver_linux::tagstruct::{SampleSpec, Value, Writer};

/// How long a script's read waits for the client, at most, so a client that neither writes nor
/// closes fails the script rather than hanging the test.
const READ_WAIT: Duration = Duration::from_secs(10);

/// A folder of one test's own, removed with everything in it when the guard drops. Under the
/// temporary folder rather than Cargo's, which is too deep for a socket's path (108 bytes).
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("eileen-pulse-{}-{n}", std::process::id()));
        let _ignored = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a leftover folder in the temporary folder is harmless.
        let _ignored = std::fs::remove_dir_all(&self.0);
    }
}

/// The fake server. The script's panic, if any, fails the test at [`FakeServer::finish`].
pub(super) struct FakeServer<T> {
    socket: PathBuf,
    thread: JoinHandle<T>,
    _dir: Scratch,
}

impl<T: Send + 'static> FakeServer<T> {
    /// Listens at `native` in a fresh folder, and runs `script` on the first client.
    pub(super) fn start(script: impl FnOnce(&mut Client) -> T + Send + 'static) -> Self {
        let dir = Scratch::new();
        let socket = dir.0.join("native");
        let listener = UnixListener::bind(&socket).unwrap();
        let thread = eileen_stdx::thread::spawn_named("fake-pulse", move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(READ_WAIT)).unwrap();
            script(&mut Client(stream))
        })
        .unwrap();
        Self { socket, thread, _dir: dir }
    }

    /// The socket the client connects to.
    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }

    /// Waits for the script to end and gives what it returned.
    pub(super) fn finish(self) -> T {
        self.thread.join().unwrap()
    }
}

/// A socket file that nothing listens at, as a server that has died leaves behind.
pub(super) struct Stale {
    socket: PathBuf,
    _dir: Scratch,
}

impl Stale {
    /// Binds `native` in a fresh folder and closes the listener, which leaves the file.
    pub(super) fn new() -> Self {
        let dir = Scratch::new();
        let socket = dir.0.join("native");
        drop(UnixListener::bind(&socket).unwrap());
        Self { socket, _dir: dir }
    }

    /// The socket file.
    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }
}

/// What `PulseAudio` 17.0 writes after a record stream's source state at version 35: the
/// configured latency, 10 ms, then the stream's format, a PCM format info whose tag the codec
/// does not read.
const AFTER_THE_SOURCE: &[u8] = b"U\x00\x00\x00\x00\x00\x00\x27\x10fB\x01PN";

/// `CREATE_RECORD_STREAM`'s reply at version 35 as far as the source's state, as
/// `PulseAudio` 17.0 writes it: the stream on `channel`, its fragment, and its sample spec and
/// channel map.
pub(super) fn record_reply(
    channel: u32,
    fragsize: u32,
    spec: SampleSpec,
    map: &[u8],
) -> Vec<Value> {
    vec![
        Value::U32(channel),
        // The source output's index, and the buffer's maximum, 4 MiB.
        Value::U32(41),
        Value::U32(4 * 1024 * 1024),
        Value::U32(fragsize),
        Value::SampleSpec(spec),
        Value::ChannelMap(map.to_vec()),
        Value::U32(1),
        Value::String(Some("alsa_input.pci-0000_00_1f.3.analog-stereo".to_owned())),
        Value::Bool(false),
    ]
}

/// What `PulseAudio` 17.0 writes after a playback stream's sink state at version 35: the
/// configured sink latency, 5 ms, then the stream's format, as after a record stream's source.
const AFTER_THE_SINK: &[u8] = b"U\x00\x00\x00\x00\x00\x00\x13\x88fB\x01PN";

/// `CREATE_PLAYBACK_STREAM`'s reply at version 35 as far as the sink's state, as `PulseAudio`
/// 17.0 writes it: the stream on `channel`, its first request `missing`, its target length
/// `tlength`, and its sample spec and channel map.
pub(super) fn playback_reply(
    channel: u32,
    missing: u32,
    tlength: u32,
    spec: SampleSpec,
    map: &[u8],
) -> Vec<Value> {
    vec![
        Value::U32(channel),
        // The sink input's index, the request, and the buffer: 4 MiB at most, the target, a
        // prebuffer of the target less the minimum request, and a minimum request of a quarter.
        Value::U32(52),
        Value::U32(missing),
        Value::U32(4 * 1024 * 1024),
        Value::U32(tlength),
        Value::U32(tlength - tlength / 4),
        Value::U32(tlength / 4),
        Value::SampleSpec(spec),
        Value::ChannelMap(map.to_vec()),
        Value::U32(0),
        Value::String(Some("alsa_output.pci-0000_00_1f.3.analog-stereo".to_owned())),
        Value::Bool(false),
    ]
}

/// What the client sent: a packet, or audio.
pub(super) enum Sent {
    /// A packet's command, tag and values.
    Packet(u32, u32, Vec<Value>),
    /// Audio for the stream on a channel.
    Audio(u32, Vec<u8>),
}

impl std::fmt::Debug for Sent {
    /// Audio by its length alone, so a failure's message stays short.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Packet(command, tag, values) => {
                f.debug_tuple("Packet").field(command).field(tag).field(values).finish()
            }
            Self::Audio(channel, bytes) => write!(f, "Audio({channel}, {} bytes)", bytes.len()),
        }
    }
}

/// The client's end, as the script sees it.
pub(super) struct Client(UnixStream);

impl Client {
    /// Answers the handshake as a server of protocol version 35.
    pub(super) fn shake_hands(&mut self) {
        let (_, auth, _) = self.read();
        self.reply(auth, &[Value::U32(35)]);
        let (_, name, _) = self.read();
        self.reply(name, &[Value::U32(7)]);
    }

    /// Answers the client's `CREATE_RECORD_STREAM` with the stream on `channel` and the fragment
    /// `fragsize`, at the sample spec and channel map it asked for, and gives what it asked.
    pub(super) fn create_record(&mut self, channel: u32, fragsize: u32) -> Vec<Value> {
        let (command, tag, values) = self.read();
        assert_eq!(command, CREATE_RECORD_STREAM, "the stream is created after the handshake");
        let [Value::SampleSpec(spec), Value::ChannelMap(map), ..] = values.as_slice() else {
            panic!("a sample spec and a channel map first: {values:?}")
        };
        self.reply_then(tag, &record_reply(channel, fragsize, *spec, map), AFTER_THE_SOURCE);
        values
    }

    /// Answers the client's `CREATE_PLAYBACK_STREAM` with the stream on `channel`, the first
    /// request `missing` and the target length `tlength`, at the sample spec and channel map it
    /// asked for, and gives what it asked.
    pub(super) fn create_playback(
        &mut self,
        channel: u32,
        missing: u32,
        tlength: u32,
    ) -> Vec<Value> {
        let (command, tag, values) = self.read();
        assert_eq!(command, CREATE_PLAYBACK_STREAM, "the stream is created after the handshake");
        let [Value::SampleSpec(spec), Value::ChannelMap(map), ..] = values.as_slice() else {
            panic!("a sample spec and a channel map first: {values:?}")
        };
        let reply = playback_reply(channel, missing, tlength, *spec, map);
        self.reply_then(tag, &reply, AFTER_THE_SINK);
        values
    }

    /// Reads the client's audio frames for the stream on `channel` until they hold `total`
    /// bytes, none past it, and gives each frame's bytes.
    pub(super) fn audio_until(&mut self, channel: u32, total: usize) -> Vec<Vec<u8>> {
        let mut frames: Vec<Vec<u8>> = Vec::new();
        while frames.iter().map(Vec::len).sum::<usize>() < total {
            match self.next_or_end() {
                Some(Sent::Audio(of, bytes)) if of == channel => frames.push(bytes),
                other => panic!("audio of the stream was due, not {other:?}"),
            }
        }
        let sizes: Vec<usize> = frames.iter().map(Vec::len).collect();
        assert_eq!(sizes.iter().sum::<usize>(), total, "{total} bytes, in frames of {sizes:?}");
        frames
    }

    /// Sends `bytes` as the audio of the stream on `channel`, in one frame.
    pub(super) fn audio(&mut self, channel: u32, bytes: &[u8]) {
        let length = u32::try_from(bytes.len()).unwrap();
        let mut frame: Vec<u8> =
            [length, channel, 0, 0, 0].iter().flat_map(|w| w.to_be_bytes()).collect();
        frame.extend(bytes);
        self.send(&frame);
    }

    /// Sends the command `command` with `values`, unasked.
    pub(super) fn event(&mut self, command: u32, values: &[Value]) {
        self.send(&packet::command(command, NO_TAG, values).unwrap());
    }

    /// The next packet the client sent: its command, tag and values.
    pub(super) fn read(&mut self) -> (u32, u32, Vec<Value>) {
        self.read_or_end().expect("the client closed its end")
    }

    /// The next packet the client sent, or `None` when it closes its end first.
    pub(super) fn read_or_end(&mut self) -> Option<(u32, u32, Vec<Value>)> {
        match self.next_or_end()? {
            Sent::Packet(command, tag, values) => Some((command, tag, values)),
            audio @ Sent::Audio(..) => panic!("a packet was due, not {audio:?}"),
        }
    }

    /// The next frame the client sent, or `None` when it closes its end first.
    pub(super) fn next_or_end(&mut self) -> Option<Sent> {
        let mut head = [0; DESCRIPTOR];
        match self.0.read_exact(&mut head) {
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => return None,
            ended => ended.unwrap(),
        }
        let frame = packet::descriptor(head).unwrap();
        let mut payload = vec![0; usize::try_from(frame.length()).unwrap()];
        self.0.read_exact(&mut payload).unwrap();
        if let Frame::Audio { channel, .. } = frame {
            assert_eq!(head[8..], [0; 12], "audio with no offset and no flags");
            return Some(Sent::Audio(channel, payload));
        }
        let mut message = packet::message(&payload).unwrap();
        let values = std::iter::from_fn(|| {
            (!message.body.rest().is_empty()).then(|| message.body.value().unwrap())
        })
        .collect();
        Some(Sent::Packet(message.command, message.tag, values))
    }

    /// Sends `bytes` as they are.
    pub(super) fn send(&mut self, bytes: &[u8]) {
        self.0.write_all(bytes).unwrap();
    }

    /// Replies to `tag` with `values`.
    pub(super) fn reply(&mut self, tag: u32, values: &[Value]) {
        self.send(&packet::command(REPLY, tag, values).unwrap());
    }

    /// Replies to `tag` with `values`, then the bytes `tail`, as a newer server's reply has
    /// fields after those a client reads, some of whose tags this codec does not know.
    pub(super) fn reply_then(&mut self, tag: u32, values: &[Value], tail: &[u8]) {
        let mut payload = Writer::new();
        payload.put(&Value::U32(REPLY)).put(&Value::U32(tag));
        for value in values {
            payload.put(value);
        }
        let mut payload = payload.into_bytes();
        payload.extend(tail);
        self.send(&packet::frame(&payload).unwrap());
    }

    /// Answers `tag` with the error `code`.
    pub(super) fn error(&mut self, tag: u32, code: u32) {
        self.send(&packet::command(ERROR, tag, &[Value::U32(code)]).unwrap());
    }

    /// Whether the client closes its end, sending nothing more, within [`READ_WAIT`]. A client
    /// that closes with bytes of the script's still unread resets the connection instead.
    pub(super) fn hung_up(&mut self) -> bool {
        let mut byte = [0];
        match self.0.read(&mut byte) {
            Ok(0) => true,
            Ok(_) => false,
            Err(error) => error.kind() == ErrorKind::ConnectionReset,
        }
    }
}
