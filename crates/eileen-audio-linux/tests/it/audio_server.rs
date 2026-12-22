//! A fake audio server for `LinuxAudioEndpoints`, written with the client's own codec
//! (`eileen_audioserver_linux::packet` and `tagstruct`): a Unix socket in a folder of the test's
//! own, removed when the fake drops, and a named thread that runs the test's script on each
//! client in the order they connect. It holds a USB headset's speakers, their monitor and its
//! microphone, as `PulseAudio` 17.0 and `pipewire-pulse` describe them.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_audioserver_linux::packet::{self, DESCRIPTOR, ERROR, REPLY};
use eileen_audioserver_linux::packet::{GET_SERVER_INFO, GET_SINK_INFO, GET_SOURCE_INFO};
use eileen_audioserver_linux::tagstruct::{SampleSpec, Value};

/// The headset's devices, by name.
pub(super) const SINK: &str = "alsa_output.usb-Headset-00.analog-stereo";
pub(super) const MONITOR: &str = "alsa_output.usb-Headset-00.analog-stereo.monitor";
pub(super) const SOURCE: &str = "alsa_input.usb-Headset-00.mono-fallback";

/// Signed 16-bit little-endian at 48 kHz: the speakers and their monitor in stereo, the
/// microphone in mono.
const STEREO: SampleSpec = SampleSpec { format: 3, channels: 2, rate: 48_000 };
const MONO: SampleSpec = SampleSpec { format: 3, channels: 1, rate: 48_000 };

/// How long a script waits for the client's next packet, so a client that neither writes nor
/// closes ends its script rather than holding the fake.
const READ_WAIT: Duration = Duration::from_secs(10);

/// What the server holds: its default sink and source, and whether its devices are described.
#[derive(Debug, Clone, Copy)]
pub(super) struct Machine {
    pub(super) sink: Option<&'static str>,
    pub(super) source: Option<&'static str>,
    pub(super) described: bool,
}

/// The headset's speakers and microphone as the defaults, each described.
pub(super) const HEADSET: Machine =
    Machine { sink: Some(SINK), source: Some(SOURCE), described: true };

/// The fake server. A script's panic fails the test when the fake drops.
pub(super) struct FakeAudioServer {
    socket: PathBuf,
    stop: Arc<AtomicBool>,
    clients: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl FakeAudioServer {
    /// Listens in a fresh folder, and runs `script` on each client with its number, from 0.
    pub(super) fn start(script: impl Fn(&mut Client, u32) + Send + 'static) -> Self {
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
        let thread = eileen_stdx::thread::spawn_named("fake-audio-server", move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let stream = stream.unwrap();
                stream.set_read_timeout(Some(READ_WAIT)).unwrap();
                script(&mut Client(stream), counted.fetch_add(1, Ordering::SeqCst));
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
        // Wakes the thread's accept. A client still connected keeps its script until it closes.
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
        let mut head = [0; DESCRIPTOR];
        self.0.read_exact(&mut head).ok()?;
        let length = packet::descriptor(head).unwrap().length();
        let mut payload = vec![0; usize::try_from(length).unwrap()];
        self.0.read_exact(&mut payload).unwrap();
        let mut message = packet::message(&payload).unwrap();
        let values = std::iter::from_fn(|| {
            (!message.body.rest().is_empty()).then(|| message.body.value().unwrap())
        });
        Some((message.command, message.tag, values.collect()))
    }

    /// Answers `tag` with `command` and `values`, unread by a client that has closed.
    fn send(&mut self, command: u32, tag: u32, values: &[Value]) {
        let _ignored = self.0.write_all(&packet::command(command, tag, values).unwrap());
    }

    /// Answers `AUTH` and `SET_CLIENT_NAME` as a server of protocol version 35.
    pub(super) fn shake_hands(&mut self) {
        for answer in [35, 7] {
            let (_, tag, _) = self.read().unwrap();
            self.send(REPLY, tag, &[Value::U32(answer)]);
        }
    }

    /// Shakes hands, then answers up to `requests` requests as `machine` has it, a device it lacks
    /// with `PA_ERR_NOENTITY`, and hangs up after them, unless the client closes first.
    pub(super) fn answer(&mut self, machine: Machine, requests: usize) {
        self.shake_hands();
        for _ in 0..requests {
            let Some((command, tag, values)) = self.read() else { return };
            match reply(machine, command, &values) {
                Some(reply) => self.send(REPLY, tag, &reply),
                None => self.send(ERROR, tag, &[Value::U32(5)]),
            }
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
            device(1, SINK, "USB Headset", STEREO, &[Value::U32(2), text(Some(MONITOR))])
        }
        (GET_SOURCE_INFO, MONITOR) => {
            device(2, MONITOR, "Monitor of USB Headset", STEREO, &[Value::U32(1)])
        }
        (GET_SOURCE_INFO, SOURCE) => {
            device(3, SOURCE, "USB Headset Microphone", MONO, &[Value::U32(u32::MAX)])
        }
        _ => None,
    }
}
