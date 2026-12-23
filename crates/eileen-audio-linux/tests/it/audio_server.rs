//! A fake audio server for `LinuxAudioEndpoints` and the streams, written with the client's own
//! codec (`eileen_audioserver_linux::packet` and `tagstruct`): a Unix socket in a folder of the
//! test's own, removed when the fake drops, and a named thread for each client, which runs the
//! test's script on it, so a client is served while another's stream is open. It holds a USB
//! headset's speakers, their monitor and its microphone, a webcam's microphone, a display's
//! speakers with their monitor, and the placeholder that stands in for speakers where there are
//! none, as `PulseAudio` 17.0 and `pipewire-pulse` describe them. Its scripts can answer requests
//! and serve a stream.

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::SyncSender;
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_audioserver_linux::packet::{self, DESCRIPTOR, ERROR, Frame, NO_TAG, REPLY};
use eileen_audioserver_linux::packet::{CORK_PLAYBACK_STREAM, CORK_RECORD_STREAM};
use eileen_audioserver_linux::packet::{CREATE_PLAYBACK_STREAM, CREATE_RECORD_STREAM};
use eileen_audioserver_linux::packet::{DELETE_PLAYBACK_STREAM, DELETE_RECORD_STREAM};
use eileen_audioserver_linux::packet::{GET_SERVER_INFO, GET_SINK_INFO, GET_SOURCE_INFO};
use eileen_audioserver_linux::tagstruct::{Proplist, SampleSpec, Value};

/// The headset's devices, by name.
pub(super) const SINK: &str = "alsa_output.usb-Headset-00.analog-stereo";
pub(super) const MONITOR: &str = "alsa_output.usb-Headset-00.analog-stereo.monitor";
pub(super) const SOURCE: &str = "alsa_input.usb-Headset-00.mono-fallback";

/// The webcam's microphone, by name.
pub(super) const WEBCAM: &str = "alsa_input.usb-Webcam-00.mono-fallback";

/// The display's speakers and their monitor, by name.
pub(super) const DISPLAY: &str = "alsa_output.pci-0000_01_00.1.hdmi-stereo";
pub(super) const DISPLAY_MONITOR: &str = "alsa_output.pci-0000_01_00.1.hdmi-stereo.monitor";

/// The sink a server holds while it has no output device, which plays into nothing, and its
/// monitor, by name.
pub(super) const DUMMY: &str = "auto_null";
pub(super) const DUMMY_MONITOR: &str = "auto_null.monitor";

/// The channel the fake gives each stream: not 0, so a client that took one for granted would
/// miss its stream's audio and events.
const CHANNEL: u32 = 3;

/// Signed 16-bit little-endian at 48 kHz: the speakers and their monitor in stereo, the
/// microphone in mono.
const STEREO: SampleSpec = SampleSpec { format: 3, channels: 2, rate: 48_000 };
const MONO: SampleSpec = SampleSpec { format: 3, channels: 1, rate: 48_000 };

/// How long a script waits for the client's next packet, so a client that neither writes nor
/// closes ends its script rather than holding the fake.
const READ_WAIT: Duration = Duration::from_secs(10);

/// The source the server gives a record stream. But for `Always`, one that names its own keeps it.
#[derive(Debug, Clone, Copy)]
pub(super) enum Given {
    /// The default one.
    Default,
    /// This one, which it has saved for the stream, as it saves a user's choice in a mixer.
    Saved(&'static str),
    /// This one, whatever source the stream names, as no server here does.
    Always(&'static str),
    /// One its reply does not name, as `pipewire-pulse`'s does not when the stream is linked to
    /// another app's that plays on no sink.
    Unnamed,
}

/// What the server holds: its default sink and source, whether its devices are described, whether
/// the sink has a monitor, and the source a record stream that names none gets.
#[derive(Debug, Clone, Copy)]
pub(super) struct Machine {
    pub(super) sink: Option<&'static str>,
    pub(super) source: Option<&'static str>,
    pub(super) described: bool,
    pub(super) monitored: bool,
    pub(super) given: Given,
}

/// The headset's speakers, with their monitor, and microphone as the defaults, each described.
pub(super) const HEADSET: Machine = Machine {
    sink: Some(SINK),
    source: Some(SOURCE),
    described: true,
    monitored: true,
    given: Given::Default,
};

/// What a client sent.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Sent {
    /// A packet: its command, tag and values.
    Packet(u32, u32, Vec<Value>),
    /// The samples of its playback stream.
    Audio(Vec<f32>),
}

/// The fake server. A script's panic fails the test when the fake drops.
pub(super) struct FakeAudioServer {
    socket: PathBuf,
    stop: Arc<AtomicBool>,
    clients: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl FakeAudioServer {
    /// Listens in a fresh folder, and runs `script` on each client with its number, from 0, in the
    /// order they connect.
    pub(super) fn start(script: impl Fn(&mut Client, u32) + Send + Sync + 'static) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        // Under the temporary folder, since a socket's path has at most 108 bytes.
        let dir = std::env::temp_dir().join(format!("eileen-audio-{}-{n}", std::process::id()));
        let _ignored = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("native");
        let listener = UnixListener::bind(&socket).unwrap();
        let (stop, clients) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
        let (stopped, counted) = (Arc::clone(&stop), Arc::clone(&clients));
        let script = Arc::new(script);
        let thread = eileen_stdx::thread::spawn_named("fake-audio-server", move || {
            let mut scripts = Vec::new();
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let stream = stream.unwrap();
                stream.set_read_timeout(Some(READ_WAIT)).unwrap();
                let (script, n) = (Arc::clone(&script), counted.fetch_add(1, Ordering::SeqCst));
                let client = move || script(&mut Client(stream), n);
                scripts
                    .push(eileen_stdx::thread::spawn_named("fake-audio-client", client).unwrap());
            }
            for script in scripts {
                script.join().unwrap();
            }
        });
        Self { socket, stop, clients, thread: Some(thread.unwrap()) }
    }

    /// A server that answers each client's every request as `machine` has it.
    pub(super) fn answering(machine: Machine) -> Self {
        Self::start(move |client, _| client.answer(machine, usize::MAX))
    }

    /// The socket the endpoints connect to.
    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }

    /// How many clients have connected so far.
    pub(super) fn clients(&self) -> u32 {
        self.clients.load(Ordering::SeqCst)
    }
}

impl Drop for FakeAudioServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the thread's accept. A client still connected keeps its script until it closes,
        // and the thread waits for each.
        drop(UnixStream::connect(&self.socket));
        let ended = self.thread.take().map(JoinHandle::join);
        let _ignored = std::fs::remove_dir_all(self.socket.parent().unwrap());
        if !std::thread::panicking() {
            ended.unwrap().unwrap();
        }
    }
}

/// The client's end, as a script sees it.
pub(super) struct Client(UnixStream);

impl Client {
    /// The client's next packet, its command, tag and values, or `None` once it has closed.
    pub(super) fn read(&mut self) -> Option<(u32, u32, Vec<Value>)> {
        match self.next()? {
            Sent::Packet(command, tag, values) => Some((command, tag, values)),
            Sent::Audio(samples) => panic!("{} samples where a packet was due", samples.len()),
        }
    }

    /// The client's next frame, or `None` once it has closed.
    fn next(&mut self) -> Option<Sent> {
        let mut head = [0; DESCRIPTOR];
        self.0.read_exact(&mut head).ok()?;
        let frame = packet::descriptor(head).unwrap();
        let mut payload = vec![0; usize::try_from(frame.length()).unwrap()];
        self.0.read_exact(&mut payload).unwrap();
        if let Frame::Audio { channel, .. } = frame {
            assert_eq!(channel, CHANNEL, "audio of the client's stream");
            let (samples, partial) = payload.as_chunks::<4>();
            assert_eq!(partial, [0; 0], "in whole samples");
            return Some(Sent::Audio(samples.iter().map(|one| f32::from_le_bytes(*one)).collect()));
        }
        let mut message = packet::message(&payload).unwrap();
        let values = std::iter::from_fn(|| {
            (!message.body.rest().is_empty()).then(|| message.body.value().unwrap())
        });
        Some(Sent::Packet(message.command, message.tag, values.collect()))
    }

    /// Sends the client's stream the event `command`, whose values after the channel are `after`.
    pub(super) fn event(&mut self, command: u32, after: &[Value]) {
        self.send(command, NO_TAG, &[&[Value::U32(CHANNEL)], after].concat());
    }

    /// Sends `samples` as the audio of the client's stream, in one frame.
    pub(super) fn audio(&mut self, samples: &[f32]) {
        let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
        let head = packet::audio_descriptor(CHANNEL, u32::try_from(bytes.len()).unwrap());
        let _ignored = self.0.write_all(&[&head[..], &bytes].concat());
    }

    /// Ends the connection, as a server that dies does.
    pub(super) fn hang_up(&mut self) {
        let _ignored = self.0.shutdown(Shutdown::Both);
    }

    /// Serves `machine` to a client that may open a stream, until the client closes: hands each
    /// frame it sends to `seen`, then answers it, and runs `started` once its stream starts.
    pub(super) fn stream(
        &mut self,
        machine: Machine,
        seen: &SyncSender<Sent>,
        started: &impl Fn(&mut Self),
    ) {
        while let Some(sent) = self.next() {
            // Seen before it is answered, so a test whose call has its answer finds it.
            let _ignored = seen.try_send(sent.clone());
            let Sent::Packet(command, tag, values) = sent else { continue };
            self.answer_one(machine, command, tag, &values);
            if matches!(command, CORK_RECORD_STREAM | CORK_PLAYBACK_STREAM) {
                started(self);
            }
        }
    }

    /// Answers `tag` with `command` and `values`, unread by a client that has closed.
    fn send(&mut self, command: u32, tag: u32, values: &[Value]) {
        let _ignored = self.0.write_all(&packet::command(command, tag, values).unwrap());
    }

    /// Answers `AUTH` and `SET_CLIENT_NAME` as a server of protocol version 35, and gives the
    /// properties the client named itself with.
    pub(super) fn shake_hands(&mut self) -> Proplist {
        self.shake_hands_after(None)
    }

    /// Answers `AUTH`, after waiting `late` if given, as a busy server might, then
    /// `SET_CLIENT_NAME`, as [`Client::shake_hands`] does.
    pub(super) fn shake_hands_after(&mut self, late: Option<Duration>) -> Proplist {
        let (_, auth, _) = self.read().unwrap();
        if let Some(late) = late {
            self.idle(late);
        }
        self.send(REPLY, auth, &[Value::U32(35)]);
        let (_, name, values) = self.read().unwrap();
        self.send(REPLY, name, &[Value::U32(7)]);
        let [Value::Proplist(properties)] = values.as_slice() else {
            panic!("the client's properties alone: {values:?}")
        };
        properties.clone()
    }

    /// Waits `wait` for a packet that the client, which waits for an answer, does not send: a
    /// wait with no sleep in it. A client that closes meanwhile ends it early.
    fn idle(&mut self, wait: Duration) {
        self.0.set_read_timeout(Some(wait)).unwrap();
        let _timed_out = self.0.read(&mut [0]);
        self.0.set_read_timeout(Some(READ_WAIT)).unwrap();
    }

    /// Answers the next request with the error `code`, unless the client has closed.
    pub(super) fn fail(&mut self, code: u32) {
        if let Some((_, tag, _)) = self.read() {
            self.send(ERROR, tag, &[Value::U32(code)]);
        }
    }

    /// Shakes hands, then answers up to `requests` requests ([`Client::serve`]).
    pub(super) fn answer(&mut self, machine: Machine, requests: usize) {
        self.shake_hands();
        self.serve(machine, requests);
    }

    /// Answers up to `requests` requests as `machine` has it, a device it lacks with
    /// `PA_ERR_NOENTITY`, and hangs up after them, unless the client closes first.
    pub(super) fn serve(&mut self, machine: Machine, requests: usize) {
        for _ in 0..requests {
            let Some((command, tag, values)) = self.read() else { return };
            self.answer_one(machine, command, tag, &values);
        }
    }

    /// Answers the request `command` with `values`, tagged `tag`, as `machine` has it.
    fn answer_one(&mut self, machine: Machine, command: u32, tag: u32, values: &[Value]) {
        match reply(machine, command, values).or_else(|| stream_reply(machine, command, values)) {
            Some(reply) => self.send(REPLY, tag, &reply),
            None => self.send(ERROR, tag, &[Value::U32(5)]),
        }
    }
}

/// The reply to `command` with `values` as `machine` has it, as far as the decoders read, or
/// `None` for a device it lacks.
fn reply(machine: Machine, command: u32, values: &[Value]) -> Option<Vec<Value>> {
    let text = |text: Option<&str>| Value::String(text.map(str::to_owned));
    let device = |index, name, description, spec: SampleSpec, monitor: &[Value]| {
        let channels = usize::from(spec.channels);
        let head = [
            Value::U32(index),
            text(Some(name)),
            text(machine.described.then_some(description)),
            Value::SampleSpec(spec),
            Value::ChannelMap(if channels == 1 { vec![0] } else { vec![1, 2] }),
            Value::U32(u32::MAX),
            Value::Cvolume(vec![0x1_0000; channels]),
            Value::Bool(false),
        ];
        Some([&head[..], monitor].concat())
    };
    let name = match values {
        [_, Value::String(Some(name))] => name.as_str(),
        _ => "",
    };
    match (command, name) {
        (GET_SERVER_INFO, _) => {
            let strings = ["pulseaudio", "17.0", "eileen", "ubuntu"].map(|one| text(Some(one)));
            let defaults = [Value::SampleSpec(STEREO), text(machine.sink), text(machine.source)];
            Some([&strings[..], &defaults[..]].concat())
        }
        (GET_SINK_INFO, SINK) => {
            let monitor = machine.monitored.then_some(MONITOR);
            let index = if monitor.is_some() { 2 } else { u32::MAX };
            device(1, SINK, "USB Headset", STEREO, &[Value::U32(index), text(monitor)])
        }
        (GET_SOURCE_INFO, MONITOR) => {
            device(2, MONITOR, "Monitor of USB Headset", STEREO, &[Value::U32(1)])
        }
        (GET_SOURCE_INFO, SOURCE) => {
            device(3, SOURCE, "USB Headset Microphone", MONO, &[Value::U32(u32::MAX)])
        }
        (GET_SINK_INFO, DISPLAY) => {
            device(4, DISPLAY, "Display", STEREO, &[Value::U32(5), text(Some(DISPLAY_MONITOR))])
        }
        (GET_SOURCE_INFO, DISPLAY_MONITOR) => {
            device(5, DISPLAY_MONITOR, "Monitor of Display", STEREO, &[Value::U32(4)])
        }
        (GET_SINK_INFO, DUMMY) => {
            device(6, DUMMY, "Dummy Output", STEREO, &[Value::U32(7), text(Some(DUMMY_MONITOR))])
        }
        (GET_SOURCE_INFO, DUMMY_MONITOR) => {
            device(7, DUMMY_MONITOR, "Monitor of Dummy Output", STEREO, &[Value::U32(6)])
        }
        (GET_SOURCE_INFO, WEBCAM) => device(8, WEBCAM, "Webcam", MONO, &[Value::U32(u32::MAX)]),
        _ => None,
    }
}

/// The reply to a stream's `command` with `values` as `machine` has it, as far as the decoders
/// read, or `None` for a device it lacks. A stream gets the spec it asks for, in 10 ms fragments,
/// a record stream's reply names the source it is given, and a playback stream's creation asks for
/// its first 10 ms.
fn stream_reply(machine: Machine, command: u32, values: &[Value]) -> Option<Vec<Value>> {
    if matches!(command, CORK_RECORD_STREAM | CORK_PLAYBACK_STREAM)
        || matches!(command, DELETE_RECORD_STREAM | DELETE_PLAYBACK_STREAM)
    {
        return Some(Vec::new());
    }
    let [Value::SampleSpec(spec), Value::ChannelMap(map), Value::U32(_), Value::String(name), ..] =
        values
    else {
        return None;
    };
    let bytes = Value::U32(spec.rate / 100 * 4 * u32::from(spec.channels));
    let most = Value::U32(4 * 1024 * 1024);
    let (channel, spec) = (Value::U32(CHANNEL), Value::SampleSpec(*spec));
    match command {
        CREATE_RECORD_STREAM => {
            let source = match (name.as_deref(), machine.given) {
                (_, Given::Always(source)) => Some(source),
                (Some(name), _) => Some(name),
                (None, Given::Default) => Some(machine.source?),
                (None, Given::Saved(source)) => Some(source),
                (None, Given::Unnamed) => None,
            };
            // Its index and name, as a lookup by its name gives them.
            let given = match source {
                Some(source) => {
                    let by_name = [Value::U32(u32::MAX), Value::String(Some(source.to_owned()))];
                    reply(machine, GET_SOURCE_INFO, &by_name)?[..2].to_vec()
                }
                None => vec![Value::U32(u32::MAX), Value::String(None)],
            };
            let head = [channel, Value::U32(41), most, bytes, spec, Value::ChannelMap(map.clone())];
            Some([&head[..], &given].concat())
        }
        CREATE_PLAYBACK_STREAM => {
            assert_eq!(*name, None, "the default sink, which no name asks for");
            machine.sink?;
            let least = Value::U32(960);
            let buffer = [bytes.clone(), most, bytes, least.clone(), least];
            Some([&[channel, Value::U32(52)], &buffer[..], &[spec]].concat())
        }
        _ => None,
    }
}
