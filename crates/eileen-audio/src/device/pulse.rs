//! The hosts over the audio server's streams: the only part of the devices that is Linux code.
//!
//! The streams are `eileen-audio-linux`'s, on Eileen's own client of the `PulseAudio` protocol,
//! which `pipewire-pulse` serves on Ubuntu. They are not cpal's: on Linux cpal links ALSA whatever
//! its features, and BUILD.md section 4.1 keeps it under the Windows target table.
//!
//! An open gives a corked stream and `play` uncorks it, so a mute while a device opens leaves the
//! microphone unstarted. Capture comes in 48 kHz mono whatever the device runs at, and goes
//! through the same conversion to 16 kHz as a WASAPI endpoint's; the server fits the speakers'
//! 48 kHz stereo to their device.
//!
//! The server asks for a playback stream's prebuffer before its sink runs, which can be seconds
//! later (2 s on a null sink just loaded, on `PulseAudio` 17.0), and for more only as the sink
//! plays. So the prebuffer, some 15 ms, is silence of the host's own and not the component's: a
//! device is counted once it plays, a slow one is not taken for a quiet one and opened again, and
//! one that never plays takes nothing of a reply.
//!
//! The callbacks run on a thread of the stream's own. Each open hands that thread's id to the
//! [`AudioThreads`] the composition root gives, which ask `RealtimeKit` for real time as the stream
//! goes on: neither the callbacks nor the device thread wait for the answer, and a stream whose
//! thread stays at normal priority plays all the same. The priority is let go of just before the
//! stream closes, so a mute, a lost device and a stop each end it, and the next open asks again for
//! the next stream's thread. No other thread is asked for.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{io, mem};

use eileen_audio_linux::{AudioThreads, CaptureStream, Lost, Raised, RenderStream};
use eileen_platform::{Deadline, PlatformError};
use eileen_stdx::clock::SystemClock;

use super::Device;
use super::feed::{Feed, Reason, Trouble};
use super::keeper::Host;
use crate::stream::{AudioError, CaptureCallback, RenderCallback, StreamFormat};
use crate::{SharedSink, SharedSource};

/// How long the server has to open a stream, its lookups included, and then to start it. As long
/// as WASAPI's speakers have, since a Bluetooth headset changes profile when its microphone opens.
const ANSWER_WITHIN: Deadline = Deadline::after(Duration::from_secs(5));

/// What the client's errors call the server itself, as opposed to a call it did not serve.
const SERVER: &str = "the audio server";

/// What a capture stream's buffers are.
const HEARD: StreamFormat =
    StreamFormat { sample_rate_hz: CaptureStream::RATE_HZ, channels: CaptureStream::CHANNELS };

/// The callbacks a stream is opened with, boxed so that one function serves every open.
type OnAudio = Box<dyn FnMut(&[f32]) + Send>;
type OnFill = Box<dyn FnMut(&mut [f32]) + Send>;
type OnLost = Box<dyn FnMut(Lost) + Send>;

/// The default microphone, for [`AudioConfig::capture`](crate::AudioConfig::capture), its streams'
/// threads raised by `threads`. It is opened when its stream starts, not here. A machine whose
/// default source is a sink's monitor, as both servers have it with no microphone, has none.
#[must_use]
pub fn microphone(threads: &AudioThreads) -> SharedSource {
    let host = Microphone(Server::of_this_session(threads));
    Arc::new(Mutex::new(Device::new(host, Arc::new(SystemClock::new()))))
}

/// What the default speakers play, Eileen included: echo cancellation's far-end reference, from
/// the default sink's monitor, its streams' threads raised by `threads`. It gives buffers, of
/// silence, while nothing plays.
///
/// Whether an open one follows a new default sink is up to the server. On Ubuntu's
/// `pipewire-pulse` it is moved to the new sink's monitor, and opened again there. On `PulseAudio`
/// it stays on the old sink's while there is a microphone, and hears silence that no report or
/// [`health`](crate::AudioStream::health) tells from a quiet room, until it is started again.
#[must_use]
pub fn loopback(threads: &AudioThreads) -> SharedSource {
    let host = Loopback(Server::of_this_session(threads));
    Arc::new(Mutex::new(Device::new(host, Arc::new(SystemClock::new()))))
}

/// The default speakers, for [`AudioConfig::playback`](crate::AudioConfig::playback), their
/// streams' threads raised by `threads`.
///
/// A machine with no output device has none, nor a [`loopback`]: its server then has a placeholder
/// for a default sink, which plays into nothing and which `eileen-audio-linux` refuses. A device
/// that comes back is opened by the next try, at most 4 s later.
#[must_use]
pub fn speakers(threads: &AudioThreads) -> SharedSink {
    let host = Speakers(Server::of_this_session(threads));
    Arc::new(Mutex::new(Device::new(host, Arc::new(SystemClock::new()))))
}

/// The server a host opens its streams on: at a socket, or with none this session's; and what
/// raises their threads.
#[derive(Clone)]
struct Server {
    socket: Option<PathBuf>,
    threads: AudioThreads,
}

impl Server {
    fn of_this_session(threads: &AudioThreads) -> Self {
        Self { socket: None, threads: threads.clone() }
    }

    /// `stream`, with a higher priority asked for its thread, `thread`, for as long as it is open.
    fn raised<S>(&self, stream: S, thread: u64) -> Opened<S> {
        Opened { _raised: self.threads.raise(thread), audio: stream }
    }
}

/// An open stream and what keeps its thread's priority. They drop in this order, so the priority is
/// let go of before the thread ends and the kernel can give its id to another.
struct Opened<S> {
    _raised: Raised,
    audio: S,
}

/// The default source on its server; the same for the two below.
#[derive(Clone)]
struct Microphone(Server);

impl Host for Microphone {
    const DEVICE: &'static str = "microphone";
    type Callback = CaptureCallback;
    type Stream = Opened<CaptureStream>;

    fn open(&mut self, feed: Feed<CaptureCallback>) -> Result<Self::Stream, AudioError> {
        let stream = capture(feed, |within, on_audio, on_lost| match &self.0.socket {
            Some(socket) => CaptureStream::microphone_at(socket, within, on_audio, on_lost),
            None => CaptureStream::microphone(within, on_audio, on_lost),
        })?;
        let thread = stream.thread_id();
        Ok(self.0.raised(stream, thread))
    }

    fn play(stream: &Self::Stream) -> Result<(), AudioError> {
        stream.audio.start(ANSWER_WITHIN).map_err(refused)
    }
}

#[derive(Clone)]
struct Loopback(Server);

impl Host for Loopback {
    const DEVICE: &'static str = "loopback";
    type Callback = CaptureCallback;
    type Stream = Opened<CaptureStream>;

    fn open(&mut self, feed: Feed<CaptureCallback>) -> Result<Self::Stream, AudioError> {
        let stream = capture(feed, |within, on_audio, on_lost| match &self.0.socket {
            Some(socket) => CaptureStream::loopback_at(socket, within, on_audio, on_lost),
            None => CaptureStream::loopback(within, on_audio, on_lost),
        })?;
        let thread = stream.thread_id();
        Ok(self.0.raised(stream, thread))
    }

    fn play(stream: &Self::Stream) -> Result<(), AudioError> {
        stream.audio.start(ANSWER_WITHIN).map_err(refused)
    }
}

#[derive(Clone)]
struct Speakers(Server);

impl Host for Speakers {
    const DEVICE: &'static str = "speakers";
    type Callback = RenderCallback;
    type Stream = Opened<RenderStream>;

    fn open(&mut self, feed: Feed<RenderCallback>) -> Result<Self::Stream, AudioError> {
        let stream = render(feed, |within, on_fill, on_lost| match &self.0.socket {
            Some(socket) => RenderStream::speakers_at(socket, within, on_fill, on_lost),
            None => RenderStream::speakers(within, on_fill, on_lost),
        })?;
        let thread = stream.thread_id();
        Ok(self.0.raised(stream, thread))
    }

    fn play(stream: &Self::Stream) -> Result<(), AudioError> {
        stream.audio.start(ANSWER_WITHIN).map_err(refused)
    }
}

/// Opens a capture stream with `open`, its buffers going to `feed`.
fn capture(
    feed: Feed<CaptureCallback>,
    open: impl FnOnce(Deadline, OnAudio, OnLost) -> Result<CaptureStream, PlatformError>,
) -> Result<CaptureStream, AudioError> {
    let trouble = feed.trouble();
    let mut feed = feed.capturing(HEARD)?;
    let on_audio = Box::new(move |buffer: &[f32]| feed.push(buffer));
    open(ANSWER_WITHIN, on_audio, reporting(trouble)).map_err(refused)
}

/// Opens a playback stream with `open`, which `feed` fills after its prebuffer.
fn render(
    feed: Feed<RenderCallback>,
    open: impl FnOnce(Deadline, OnFill, OnLost) -> Result<RenderStream, PlatformError>,
) -> Result<RenderStream, AudioError> {
    let trouble = feed.trouble();
    open(ANSWER_WITHIN, filling(feed), reporting(trouble)).map_err(refused)
}

/// The callback that fills a playback stream: its first buffer, the prebuffer, with silence, and
/// each after it from `feed` (the module's doc).
fn filling(mut feed: Feed<RenderCallback>) -> OnFill {
    let mut plays = false;
    Box::new(move |out| {
        if mem::replace(&mut plays, true) {
            feed.fill(out);
        } else {
            out.fill(0.0);
        }
    })
}

/// The callback that tells the device thread why its stream has to be opened again. It runs on
/// the audio thread, and hears nothing of what a stream goes on after: a suspended device, which
/// the device thread sees go quiet, and an underflow.
fn reporting(trouble: Arc<Trouble>) -> OnLost {
    Box::new(move |lost| trouble.report(reason(lost)))
}

const fn reason(lost: Lost) -> Reason {
    match lost {
        Lost::Changed => Reason::Changed,
        Lost::Gone => Reason::Gone,
        Lost::Failed => Reason::Failed,
    }
}

/// What a call the server did not serve means. No server is no device, as no default device is;
/// anything else, a call the server does not know included, keeps its cause, whose words are the
/// client's own and never a device's name.
fn refused(error: PlatformError) -> AudioError {
    match error {
        PlatformError::Unavailable { what: SERVER } | PlatformError::NotFound { .. } => {
            AudioError::NoDevice
        }
        PlatformError::Unavailable { .. }
        | PlatformError::Os { .. }
        | PlatformError::DeadlineExceeded { .. }
        | PlatformError::Refused { .. }
        | PlatformError::Invalid { .. }
        | PlatformError::Io { .. } => AudioError::Io(io::Error::other(error)),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
    use std::thread::{self, JoinHandle};

    use eileen_audio_linux::ThreadId;
    use eileen_contracts::ids::WallTime;
    use eileen_platform::ThreadTicket;
    use eileen_stdx::clock::{Clock, ManualClock};
    use eileen_stdx::thread::spawn_named;
    use eileen_trace::test_support::capture;

    use super::super::RENDERED;
    use super::super::feed::{Home, Run, lock};
    use super::super::keeper::{Keeper, Next, Order, Orders};
    use super::super::tests::settle;
    use super::*;
    use crate::testing::{Scratch, recorder};

    /// The protocol's commands that the stand-in server answers, by `PulseAudio`'s numbers.
    const REPLY: u32 = 2;
    const CREATE_PLAYBACK: u32 = 3;
    const DELETE_PLAYBACK: u32 = 4;
    const CREATE_RECORD: u32 = 5;
    const DELETE_RECORD: u32 = 6;
    const AUTH: u32 = 8;
    const SET_CLIENT_NAME: u32 = 9;
    const SERVER_INFO: u32 = 20;
    const SINK_INFO: u32 = 21;
    const SOURCE_INFO: u32 = 23;
    const CORK_PLAYBACK: u32 = 41;
    const CORK_RECORD: u32 = 58;

    /// The channel the stand-in gives a stream, and `u32::MAX`, a packet's channel and no index.
    const CHANNEL: u32 = 3;
    const NONE: u32 = u32::MAX;

    /// The stand-in's default sink where it has a device, and the same where the server ends a
    /// stream once the test says so; the first's monitor, its default source, a microphone, and its
    /// default sink where it has no device.
    const SINK: &str = "speakers";
    const GOING: &str = "unplugged";
    const MONITOR: &str = "speakers.monitor";
    const SOURCE: &str = "headset";
    const PLACEHOLDER: &str = "auto_null";

    /// A request the stand-in heard: its command, and its values as the protocol tags them.
    type Request = (u32, Vec<u8>);

    /// A tagged number.
    fn number(value: u32) -> Vec<u8> {
        [&b"L"[..], &value.to_be_bytes()].concat()
    }

    /// A tagged string.
    fn text(value: &str) -> Vec<u8> {
        [b"t", value.as_bytes(), b"\0"].concat()
    }

    /// A tagged sample spec: float32le at 48 kHz.
    fn float_spec(channels: u8) -> Vec<u8> {
        [&[b'a', 5, channels][..], &48_000_u32.to_be_bytes()].concat()
    }

    /// The values of the reply to `command`, as far as the client reads them, from a server whose
    /// default sink is `sink`.
    fn answer(command: u32, sink: &str) -> Vec<u8> {
        // A mono device: its index, name, description, spec, channel map, owner, volume and mute.
        let device = |name| {
            let volume = [&b"v\x01"[..], &0x1_0000_u32.to_be_bytes()].concat();
            let owner = number(NONE);
            [number(1), text(name), text(name), float_spec(1), b"m\x01\0".to_vec(), owner, volume]
                .concat()
        };
        match command {
            AUTH => number(35),
            SET_CLIENT_NAME => number(7),
            // The server's name and version, the user's and the host's, each the null string.
            SERVER_INFO => [b"NNNN".to_vec(), float_spec(2), text(sink), text(SOURCE)].concat(),
            SINK_INFO => [device(SINK), b"0".to_vec(), number(2), text(MONITOR)].concat(),
            SOURCE_INFO => [device(SOURCE), b"0".to_vec(), number(NONE)].concat(),
            // The channel, the index, the largest buffer and the fragment; then, after the spec and
            // the map, a source the server does not name, as `pipewire-pulse` may answer.
            CREATE_RECORD => {
                let head = [number(CHANNEL), number(1), number(1 << 22), number(1920)].concat();
                [head, float_spec(1), b"m\x01\0".to_vec(), number(NONE), b"N".to_vec()].concat()
            }
            // The channel, the index, no bytes asked for yet, and the buffer's four sizes.
            CREATE_PLAYBACK => {
                let sizes = [1 << 22, 3840, 0, 960].map(number).concat();
                [number(CHANNEL), number(1), number(0), sizes, float_spec(2)].concat()
            }
            CORK_PLAYBACK | CORK_RECORD | DELETE_PLAYBACK | DELETE_RECORD => Vec::new(),
            other => panic!("the client sent the command {other}"),
        }
    }

    /// Answers one client's packets until it closes, with `sink` for the default sink, handing
    /// each to `heard` before its answer. On [`GOING`], it hangs up on a stream that plays, at the
    /// next word from `unplug`.
    fn serve(
        mut client: UnixStream,
        sink: &str,
        heard: &SyncSender<Request>,
        unplug: &Receiver<()>,
    ) {
        client.set_read_timeout(Some(ANSWER_WITHIN.budget())).unwrap();
        let word = |bytes: &[u8]| u32::from_be_bytes(bytes.try_into().unwrap());
        let mut descriptor = [0; 20];
        while client.read_exact(&mut descriptor).is_ok() {
            assert_eq!(word(&descriptor[4..8]), NONE, "a packet, and no audio");
            let mut payload = vec![0; usize::try_from(word(&descriptor[..4])).unwrap()];
            client.read_exact(&mut payload).unwrap();
            // The command and the tag, a tagged number each, then the values.
            let command = word(&payload[1..5]);
            heard.send((command, payload[10..].to_vec())).unwrap();
            let reply = [number(REPLY), payload[5..10].to_vec(), answer(command, sink)].concat();
            let words = [u32::try_from(reply.len()).unwrap(), NONE, 0, 0, 0];
            let descriptor = words.map(u32::to_be_bytes).concat();
            // Unread by a client that has closed.
            let _ignored = client.write_all(&[descriptor, reply].concat());
            if sink == GOING && matches!(command, CORK_PLAYBACK | CORK_RECORD) {
                let _word = unplug.recv();
                return;
            }
        }
    }

    /// A stand-in audio server, on a socket of its own.
    struct StandIn {
        scratch: Scratch,
        heard: Receiver<Request>,
        unplug: SyncSender<()>,
        server: JoinHandle<()>,
    }

    impl StandIn {
        /// Serves a client for each of `sinks`, one after another, with that default sink.
        fn start<const CLIENTS: usize>(sinks: [&'static str; CLIENTS]) -> Self {
            let scratch = Scratch::new("stand-in");
            let listener = UnixListener::bind(scratch.join("native")).unwrap();
            let (hearing, heard) = sync_channel(64);
            let (unplug, unplugged) = sync_channel(1);
            let server = spawn_named("stand-in-audio-server", move || {
                for (sink, client) in sinks.into_iter().zip(listener.incoming()) {
                    serve(client.unwrap(), sink, &hearing, &unplugged);
                }
            });
            Self { scratch, heard, unplug, server: server.unwrap() }
        }

        fn socket(&self) -> PathBuf {
            self.scratch.join("native")
        }

        /// What it heard since the last look, without the handshakes.
        fn heard(&self) -> Vec<Request> {
            let requests = self.heard.try_iter();
            requests.filter(|(command, _)| !matches!(*command, AUTH | SET_CLIENT_NAME)).collect()
        }

        /// Waits for its last client to close.
        fn end(self) {
            self.server.join().unwrap();
        }
    }

    /// The server at `socket`, for a host whose streams' threads nothing raises: each is refused.
    fn at(socket: PathBuf) -> Server {
        let refused = PlatformError::Unavailable { what: "RealtimeKit" };
        let threads = AudioThreads::raised_by(move |_| Err(refused.clone()));
        Server { socket: Some(socket), threads }
    }

    /// What a stand-in audio server hears as the host that `on` gives for it opens its device, by a
    /// lookup and a stream with a connection each, and then as it plays.
    fn asked<H: Host>(on: impl FnOnce(Server) -> H, callback: H::Callback) -> [Vec<Request>; 2] {
        let server = StandIn::start([SINK; 2]);
        let home: Home<H::Callback> = Arc::new(Mutex::new(Some(callback)));
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let trouble = Arc::new(Trouble::new(thread::current()));
        let feed = Feed::take(&home, &Arc::new(Run::default()), &clock, &trouble).unwrap();
        let stream = on(at(server.socket())).open(feed).unwrap();
        let opened = server.heard();
        H::play(&stream).unwrap();
        let played = server.heard();
        drop(stream);
        server.end();
        [opened, played]
    }

    /// The commands of `requests`, in order.
    fn commands(requests: &[Request]) -> Vec<u32> {
        requests.iter().map(|(command, _)| *command).collect()
    }

    /// The values of a creation, the last of `opened`, from the device's name on: after the sample
    /// spec, the map of its `channels` and the device's index.
    fn from_the_name(opened: &[Request], channels: usize) -> &[u8] {
        &opened.last().unwrap().1[7 + 2 + channels + 5..]
    }

    /// Each at normal priority too, since [`at`]'s threads are refused.
    #[test]
    fn each_host_opens_its_own_device_and_only_its_play_starts_it() {
        let uncork = [number(CHANNEL), b"0".to_vec()].concat();
        let [opened, played] = asked(Microphone, recorder().0);
        assert_eq!(commands(&opened), [SERVER_INFO, SOURCE_INFO, CREATE_RECORD], "the microphone");
        assert_eq!(from_the_name(&opened, 1)[0], b'N', "no name: whatever source is the default");
        assert_eq!(played, [(CORK_RECORD, uncork.clone())], "the microphone starts");

        let [opened, played] = asked(Loopback, recorder().0);
        assert_eq!(commands(&opened), [SERVER_INFO, SINK_INFO, CREATE_RECORD], "the loopback");
        assert!(from_the_name(&opened, 1).starts_with(&text(MONITOR)), "what the speakers play");
        assert_eq!(played, [(CORK_RECORD, uncork.clone())], "the loopback starts");

        let silence: RenderCallback = Box::new(|out, _| out.fill(0.0));
        let [opened, played] = asked(Speakers, silence);
        assert_eq!(commands(&opened), [SERVER_INFO, CREATE_PLAYBACK], "the speakers");
        assert_eq!(from_the_name(&opened, 2)[0], b'N', "no name: whatever sink is the default");
        assert_eq!(played, [(CORK_PLAYBACK, uncork)], "the speakers start");
    }

    /// What a stream's thread went through: raised, by its name, or let go of; and its id.
    type Raise = (Option<String>, u64);

    /// Threads raised as the test's channel tells, each with a ticket that says when it drops.
    fn telling() -> (AudioThreads, Receiver<Raise>) {
        let (tell, told) = sync_channel(16);
        let threads = AudioThreads::raised_by(move |id| {
            let name = std::fs::read_to_string(format!("/proc/self/task/{id}/comm")).unwrap();
            tell.send((Some(name.trim_end().to_owned()), id)).unwrap();
            let tell = tell.clone();
            Ok(ThreadTicket::new("a test's", move || {
                let _ignored = tell.send((None, id));
            }))
        });
        (threads, told)
    }

    /// Runs the host that `on` gives as the device thread does, through a device that goes while it
    /// plays, one in its place and a stop, and expects each of its streams' threads, `named` so,
    /// to be raised once and let go of once.
    fn raises_each_stream<H: Host>(
        on: impl FnOnce(Server) -> H,
        callback: H::Callback,
        named: &str,
    ) {
        // Two clients for each open: the lookup's and the stream's.
        let server = StandIn::start([GOING, GOING, SINK, SINK]);
        let (threads, told) = telling();
        let next = || told.recv_timeout(ANSWER_WITHIN.budget()).unwrap();
        let host = on(Server { socket: Some(server.socket()), threads });
        let (orders, run) = (Arc::new(Orders::default()), Arc::new(Run::default()));
        orders.place(Order { run: Arc::clone(&run), callback });
        let mut keeper = Keeper::new(host, orders, Arc::new(SystemClock::new()));

        let _next = settle(&mut keeper);
        let (name, first) = next();
        assert_eq!(name.as_deref(), Some(named), "{}: the stream's own thread", H::DEVICE);
        assert!(!commands(&server.heard()).is_empty(), "{}: it plays", H::DEVICE);

        server.unplug.send(()).unwrap();
        let mut again = Vec::new();
        while !again.iter().any(|command| matches!(*command, CORK_PLAYBACK | CORK_RECORD)) {
            // The stream's end wakes the device thread, this one here.
            thread::park_timeout(Duration::from_millis(100));
            let _next = settle(&mut keeper);
            again.extend(commands(&server.heard()));
        }
        // Each on a thread of its own, so in either order.
        let mut both = [next(), next()];
        both.sort();
        let [(None, gone), (Some(name), second)] = &both else { panic!("{both:?}") };
        assert_eq!((name.as_str(), *gone), (named, first), "{}: the next is raised", H::DEVICE);
        assert_ne!(*second, first, "{}: a stream's thread of its own", H::DEVICE);

        run.stop();
        let _next = settle(&mut keeper);
        assert_eq!(next(), (None, *second), "{}: a stop lets it go", H::DEVICE);
        server.end();
        assert!(told.try_recv().is_err(), "{}: once each", H::DEVICE);
    }

    /// A stream that, as it closes, waits to be told that its thread's priority was let go of.
    struct Closing {
        told: Receiver<Raise>,
        first: SyncSender<Option<Raise>>,
    }

    impl Drop for Closing {
        fn drop(&mut self) {
            let told = self.told.recv_timeout(ANSWER_WITHIN.budget()).ok();
            let _ignored = self.first.send(told);
        }
    }

    #[test]
    fn a_threads_priority_is_let_go_of_before_its_stream_closes() {
        let (threads, told) = telling();
        let (first, closed) = sync_channel(1);
        let id = ThreadId::current().get();
        let opened = Server { socket: None, threads }.raised(Closing { told, first }, id);
        let raised = opened.audio.told.recv_timeout(ANSWER_WITHIN.budget()).unwrap();
        assert!(matches!(raised, (Some(_), raised) if raised == id), "{raised:?}");
        drop(opened);
        assert_eq!(closed.recv().unwrap(), Some((None, id)), "while the stream still had its id");
    }

    #[test]
    fn each_stream_has_its_own_thread_raised_once_and_the_one_after_a_lost_device_again() {
        raises_each_stream(Microphone, recorder().0, "eileen-record");
        raises_each_stream(Loopback, recorder().0, "eileen-record");
        let silence: RenderCallback = Box::new(|out, _| out.fill(0.0));
        raises_each_stream(Speakers, silence, "eileen-playback");
    }

    /// Opens `host`'s device with a feed over `callback`, as the device thread does, and expects
    /// none within the deadline, with the callback back for the next open.
    fn finds_no_device<H: Host>(mut host: H, callback: H::Callback) {
        let home: Home<H::Callback> = Arc::new(Mutex::new(Some(callback)));
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let trouble = Arc::new(Trouble::new(thread::current()));
        let feed = Feed::take(&home, &Arc::new(Run::default()), &clock, &trouble).unwrap();
        let started = clock.mono();
        let answer = host.open(feed).map(|_stream| "a stream");
        let took = Duration::from_nanos(clock.mono().0 - started.0);
        assert!(matches!(answer, Err(AudioError::NoDevice)), "{}: {answer:?}", H::DEVICE);
        assert!(took < ANSWER_WITHIN.budget(), "{}: {took:?}", H::DEVICE);
        assert!(lock(&home).is_some(), "{}: the next open has no callback", H::DEVICE);
    }

    #[test]
    fn with_no_audio_server_there_is_no_device() {
        let scratch = Scratch::new("no-audio-server");
        // A socket whose server has gone, as one that crashed leaves it.
        let socket = scratch.join("native");
        drop(UnixListener::bind(&socket).unwrap());
        finds_no_device(Microphone(at(socket.clone())), recorder().0);
        finds_no_device(Loopback(at(socket.clone())), recorder().0);
        finds_no_device(Speakers(at(socket)), Box::new(|out, _| out.fill(0.0)));
    }

    #[test]
    fn the_speakers_open_once_a_real_sink_replaces_the_servers_placeholder() {
        // The first open's lookup finds the placeholder, the second's lookup and stream the sink.
        let server = StandIn::start([PLACEHOLDER, SINK, SINK]);
        let clock = Arc::new(ManualClock::new(WallTime(0)));
        let orders = Arc::new(Orders::default());
        let (host, time) = (Speakers(at(server.socket())), Arc::<ManualClock>::clone(&clock));
        let mut keeper = Keeper::new(host, Arc::clone(&orders), time);
        let run = Arc::new(Run::default());
        let callback: RenderCallback = Box::new(|out, _| out.fill(0.0));
        orders.place(Order { run: Arc::clone(&run), callback });

        let (next, captured) = capture(|| settle(&mut keeper));
        assert_eq!(commands(&server.heard()), [SERVER_INFO], "no stream on the placeholder");
        let errors: Vec<_> = captured.events.iter().map(|event| &event.fields["error"]).collect();
        assert_eq!(errors, [&AudioError::NoDevice.to_string()], "it is no device");
        let wait = Duration::from_millis(250);
        assert_eq!(next, Next::In(wait), "and is looked up again");

        clock.advance(wait);
        let _next = settle(&mut keeper);
        let opened = [SERVER_INFO, CREATE_PLAYBACK, CORK_PLAYBACK];
        assert_eq!(commands(&server.heard()), opened, "the sink's stream, created and started");
        run.stop();
        let _next = settle(&mut keeper);
        server.end();
    }

    #[test]
    fn the_prebuffer_is_silence_and_the_device_counts_from_the_buffer_after_it() {
        let voice: RenderCallback = Box::new(|out, _| out.fill(0.5));
        let (home, run) = (Arc::new(Mutex::new(Some(voice))), Arc::new(Run::default()));
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let trouble = Arc::new(Trouble::new(thread::current()));
        let mut on_fill = filling(Feed::take(&home, &run, &clock, &trouble).unwrap());
        for (played, buffers, devices) in [([0.0; 4], 0, 0), ([0.5; 4], 1, 1), ([0.5; 4], 2, 1)] {
            // What an earlier buffer left, which a fill has to set.
            let mut out = [0.9; 4];
            on_fill(&mut out);
            assert_eq!(out.map(f32::to_bits), played.map(f32::to_bits), "{buffers}: {out:?}");
            assert_eq!((run.buffers(), run.devices()), (buffers, devices));
        }
    }

    #[test]
    fn a_missing_default_device_is_no_device_and_any_other_refusal_keeps_its_cause() {
        let missing = refused(PlatformError::NotFound { what: "the default source" });
        assert!(matches!(missing, AudioError::NoDevice), "{missing:?}");
        let what = "the audio server's AUTH";
        for cause in [
            PlatformError::Unavailable { what },
            PlatformError::Refused { what, reason: "access denied" },
            PlatformError::DeadlineExceeded { call: what },
            PlatformError::Io { what, detail: "the server's error 10".to_owned() },
        ] {
            let said = cause.to_string();
            let AudioError::Io(source) = refused(cause) else { panic!("{said} was dropped") };
            assert_eq!(source.to_string(), said);
        }
    }

    #[test]
    fn each_loss_is_told_to_the_device_thread_as_its_reason() {
        let trouble = Arc::new(Trouble::new(thread::current()));
        let mut on_lost = reporting(Arc::clone(&trouble));
        assert_eq!(trouble.reason(), None, "nothing is lost yet");
        for (lost, reason) in [
            (Lost::Changed, Reason::Changed),
            (Lost::Gone, Reason::Gone),
            (Lost::Failed, Reason::Failed),
        ] {
            on_lost(lost);
            assert_eq!(trouble.reason(), Some(reason), "{lost:?}");
        }
    }

    #[test]
    fn the_speakers_are_filled_in_the_format_the_sink_promises() {
        let (sample_rate_hz, channels) = (RenderStream::RATE_HZ, RenderStream::CHANNELS);
        assert_eq!(RENDERED, StreamFormat { sample_rate_hz, channels });
    }
}
