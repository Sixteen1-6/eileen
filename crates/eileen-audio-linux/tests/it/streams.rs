//! The default devices' streams against the fake audio server (`audio_server`): what each open
//! asks the server for, what its callbacks hear and when, and what a drop leaves.

use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::Duration;

use eileen_audio_linux::{CaptureStream, Lost, RenderStream};
use eileen_audioserver_linux::packet::{CORK_PLAYBACK_STREAM, CORK_RECORD_STREAM};
use eileen_audioserver_linux::packet::{CREATE_PLAYBACK_STREAM, CREATE_RECORD_STREAM};
use eileen_audioserver_linux::packet::{DELETE_PLAYBACK_STREAM, DELETE_RECORD_STREAM};
use eileen_audioserver_linux::packet::{GET_SERVER_INFO, GET_SINK_INFO, GET_SOURCE_INFO};
use eileen_audioserver_linux::packet::{PLAYBACK_STREAM_KILLED, PLAYBACK_STREAM_MOVED};
use eileen_audioserver_linux::packet::{PLAYBACK_STREAM_SUSPENDED, RECORD_STREAM_KILLED};
use eileen_audioserver_linux::packet::{RECORD_STREAM_MOVED, RECORD_STREAM_SUSPENDED};
use eileen_audioserver_linux::packet::{STARTED, UNDERFLOW};
use eileen_audioserver_linux::tagstruct::{Proplist, SampleSpec, Value};
use eileen_platform::{Deadline, PlatformError};
use eileen_stdx::clock::{self, Clock};

use crate::audio_server::{Client, DISPLAY, DISPLAY_MONITOR, DUMMY, FakeAudioServer, Given};
use crate::audio_server::{HEADSET, MONITOR, Machine, SINK, SOURCE, Sent, WEBCAM};

/// A deadline no call to the fake server comes near.
pub(super) const DEADLINE: Deadline = Deadline::after(Duration::from_secs(5));

/// How long a test waits for what a stream's thread hands it.
pub(super) const WAIT: Duration = Duration::from_secs(5);

/// The 10 ms the fake asks a new playback stream for: 480 stereo frames.
pub(super) const FIRST: usize = 960;

/// The two capture streams.
#[derive(Debug, Clone, Copy)]
pub(super) enum Capture {
    Microphone,
    Loopback,
}

/// What a stream's callbacks hand the test: each buffer recorded or filled, each loss, and the
/// thread the first buffer came on.
pub(super) struct Heard {
    pub(super) audio: Receiver<Vec<f32>>,
    pub(super) lost: Receiver<Lost>,
    thread: Receiver<u64>,
}

impl Heard {
    /// Every loss until the stream's thread ends and drops its callbacks.
    fn lost_to_the_end(&self) -> Vec<Lost> {
        let mut heard = Vec::new();
        loop {
            match self.lost.recv_timeout(WAIT) {
                Ok(lost) => heard.push(lost),
                Err(RecvTimeoutError::Disconnected) => return heard,
                Err(RecvTimeoutError::Timeout) => panic!("the thread did not end: {heard:?}"),
            }
        }
    }
}

/// The kernel id of the calling thread, from `/proc/thread-self`, which links to its task.
fn kernel_thread_id() -> u64 {
    let task = std::fs::read_link("/proc/thread-self").unwrap();
    task.file_name().unwrap().to_str().unwrap().parse().unwrap()
}

/// Opens the capture stream `of` on `server` within `deadline`.
pub(super) fn capture(
    server: &FakeAudioServer,
    of: Capture,
    deadline: Deadline,
) -> (Result<CaptureStream, PlatformError>, Heard) {
    let (buffers, audio) = sync_channel(64);
    let (losses, lost) = sync_channel(64);
    let (threads, thread) = sync_channel(1);
    let on_audio = move |samples: &[f32]| {
        let _first = threads.try_send(kernel_thread_id());
        buffers.send(samples.to_vec()).unwrap();
    };
    let on_lost = move |heard| losses.send(heard).unwrap();
    let socket = server.socket();
    let stream = match of {
        Capture::Microphone => CaptureStream::microphone_at(socket, deadline, on_audio, on_lost),
        Capture::Loopback => CaptureStream::loopback_at(socket, deadline, on_audio, on_lost),
    };
    (stream, Heard { audio, lost, thread })
}

/// Opens the speakers on `server`, filling each buffer with a ramp that goes on from the last.
pub(super) fn speakers(server: &FakeAudioServer) -> (Result<RenderStream, PlatformError>, Heard) {
    let (buffers, audio) = sync_channel(64);
    let (losses, lost) = sync_channel(64);
    let (threads, thread) = sync_channel(1);
    let mut next = 0_u16;
    let fill = move |samples: &mut [f32]| {
        let _first = threads.try_send(kernel_thread_id());
        for sample in samples.iter_mut() {
            *sample = f32::from(next) / 65536.0;
            next = next.wrapping_add(1);
        }
        buffers.send(samples.to_vec()).unwrap();
    };
    let on_lost = move |heard| losses.send(heard).unwrap();
    let stream = RenderStream::speakers_at(server.socket(), DEADLINE, fill, on_lost);
    (stream, Heard { audio, lost, thread })
}

/// A server that has `machine`, runs `started` once a client's stream starts, and gives each
/// frame its clients send after their handshakes.
pub(super) fn serving(
    machine: Machine,
    started: impl Fn(&mut Client) + Send + Sync + 'static,
) -> (FakeAudioServer, Receiver<Sent>) {
    let (seen, sent) = sync_channel(64);
    let server = FakeAudioServer::start(move |client, _| {
        client.shake_hands();
        client.stream(machine, &seen, &started);
    });
    (server, sent)
}

/// Nothing more from the server once a stream starts.
fn nothing(_client: &mut Client) {}

/// Every frame `server`'s clients sent, once the last of them has closed.
fn sent_in_all(server: FakeAudioServer, sent: &Receiver<Sent>) -> Vec<Sent> {
    drop(server);
    sent.iter().collect()
}

/// The commands among `sent`, in order.
fn commands(sent: &[Sent]) -> Vec<u32> {
    let command = |one: &Sent| match one {
        Sent::Packet(command, ..) => Some(*command),
        Sent::Audio(_) => None,
    };
    sent.iter().filter_map(command).collect()
}

/// The first values `command` was sent with: the spec, the channel map, the device's index and
/// name, the largest buffer and the cork, for a stream's creation.
fn values(sent: &[Sent], command: u32) -> &[Value] {
    let found = sent.iter().find_map(|one| match one {
        Sent::Packet(of, _, values) => (*of == command).then_some(values),
        Sent::Audio(_) => None,
    });
    &found.expect("the command was sent")[..6]
}

/// What a corked stream's creation starts with: float32le at 48 kHz over the channels `map`
/// places, on the device `name`, or the default one.
fn corked(map: &[u8], name: Option<&str>) -> [Value; 6] {
    let channels = u8::try_from(map.len()).unwrap();
    [
        Value::SampleSpec(SampleSpec { format: 5, channels, rate: 48_000 }),
        Value::ChannelMap(map.to_vec()),
        Value::U32(u32::MAX),
        Value::String(name.map(str::to_owned)),
        Value::U32(u32::MAX),
        Value::Bool(true),
    ]
}

#[test]
fn the_microphone_records_the_default_source_in_48_khz_mono() {
    let (server, sent) = serving(HEADSET, |client| client.audio(&[0.5, -0.25]));
    let (stream, heard) = capture(&server, Capture::Microphone, DEADLINE);
    let stream = stream.unwrap();
    stream.start(DEADLINE).unwrap();
    assert_eq!(heard.audio.recv_timeout(WAIT), Ok(vec![0.5, -0.25]), "its audio");
    assert_eq!(heard.thread.recv_timeout(WAIT), Ok(stream.thread_id()), "on the thread it names");
    drop(stream);
    let sent = sent_in_all(server, &sent);
    assert_eq!(
        values(&sent, CREATE_RECORD_STREAM),
        corked(&[0], None),
        "float32le mono, whatever source is the default, corked"
    );
    assert_eq!((CaptureStream::RATE_HZ, CaptureStream::CHANNELS), (48_000, 1), "as it says");
    assert_eq!(
        commands(&sent),
        [
            GET_SERVER_INFO,
            GET_SOURCE_INFO,
            CREATE_RECORD_STREAM,
            CORK_RECORD_STREAM,
            DELETE_RECORD_STREAM
        ],
        "the default source looked up, then created, uncorked and deleted, with nothing else asked"
    );
}

#[test]
fn the_loopback_records_the_default_sinks_monitor_by_name() {
    let (server, sent) = serving(HEADSET, |client| client.audio(&[0.125]));
    let (stream, heard) = capture(&server, Capture::Loopback, DEADLINE);
    let stream = stream.unwrap();
    stream.start(DEADLINE).unwrap();
    assert_eq!(heard.audio.recv_timeout(WAIT), Ok(vec![0.125]), "its audio");
    assert_eq!(heard.thread.recv_timeout(WAIT), Ok(stream.thread_id()), "on the thread it names");
    drop(stream);
    let sent = sent_in_all(server, &sent);
    assert_eq!(
        values(&sent, CREATE_RECORD_STREAM),
        corked(&[0], Some(MONITOR)),
        "what the default sink plays, not the default source, which is the microphone"
    );
}

#[test]
fn the_speakers_play_the_fill_on_the_default_sink_in_48_khz_stereo() {
    let (server, sent) = serving(HEADSET, nothing);
    let (stream, heard) = speakers(&server);
    let stream = stream.unwrap();
    stream.start(DEADLINE).unwrap();
    let filled = heard.audio.recv_timeout(WAIT).unwrap();
    assert_eq!(filled.len(), FIRST, "the 10 ms the server asked for at the creation");
    assert_eq!(heard.thread.recv_timeout(WAIT), Ok(stream.thread_id()), "on the thread it names");
    drop(stream);
    let sent = sent_in_all(server, &sent);
    assert_eq!(
        values(&sent, CREATE_PLAYBACK_STREAM),
        corked(&[1, 2], None),
        "float32le stereo, whatever sink is the default, corked"
    );
    assert_eq!((RenderStream::RATE_HZ, RenderStream::CHANNELS), (48_000, 2), "as it says");
    assert_eq!(sent.get(2), Some(&Sent::Audio(filled)), "the fill's samples, before the uncork");
    assert_eq!(
        commands(&sent),
        [GET_SERVER_INFO, CREATE_PLAYBACK_STREAM, CORK_PLAYBACK_STREAM, DELETE_PLAYBACK_STREAM],
        "the default sink looked up, then the stream created, uncorked and deleted"
    );
}

#[test]
fn an_open_stream_moves_nothing_until_it_starts_and_its_drop_deletes_it() {
    for (of, expected) in [
        (
            Capture::Microphone,
            [GET_SERVER_INFO, GET_SOURCE_INFO, CREATE_RECORD_STREAM, DELETE_RECORD_STREAM],
        ),
        (
            Capture::Loopback,
            [GET_SERVER_INFO, GET_SINK_INFO, CREATE_RECORD_STREAM, DELETE_RECORD_STREAM],
        ),
    ] {
        let (server, sent) = serving(HEADSET, nothing);
        let (stream, heard) = capture(&server, of, DEADLINE);
        drop(stream.unwrap());
        assert_eq!(commands(&sent_in_all(server, &sent)), expected, "{of:?}: never uncorked");
        assert_eq!(heard.audio.iter().count(), 0, "{of:?}: and nothing heard");
    }
    let (server, sent) = serving(HEADSET, nothing);
    let (stream, heard) = speakers(&server);
    drop(stream.unwrap());
    let sent = sent_in_all(server, &sent);
    assert_eq!(sent.len(), 3, "the speakers: no audio, though the server asked for some: {sent:?}");
    let expected = [GET_SERVER_INFO, CREATE_PLAYBACK_STREAM, DELETE_PLAYBACK_STREAM];
    assert_eq!(commands(&sent), expected, "or uncork");
    assert_eq!(heard.audio.iter().count(), 0, "and nothing filled");
}

#[test]
fn a_missing_default_is_not_found() {
    let microphone = "default capture endpoint";
    let loopback = "default render loopback";
    let cases = [
        (Capture::Microphone, Machine { source: None, ..HEADSET }, microphone),
        // With no microphone, a server's default source is a sink's monitor, not none.
        (Capture::Microphone, Machine { source: Some(MONITOR), ..HEADSET }, microphone),
        (Capture::Loopback, Machine { sink: None, ..HEADSET }, loopback),
        (Capture::Loopback, Machine { monitored: false, ..HEADSET }, loopback),
    ];
    for (of, machine, what) in cases {
        let (server, _sent) = serving(machine, nothing);
        let (stream, _heard) = capture(&server, of, DEADLINE);
        assert_eq!(stream.unwrap_err(), PlatformError::NotFound { what }, "{of:?} on {machine:?}");
    }
    let (server, _sent) = serving(Machine { sink: None, ..HEADSET }, nothing);
    let (stream, _heard) = speakers(&server);
    let what = "default render endpoint";
    assert_eq!(stream.unwrap_err(), PlatformError::NotFound { what }, "the speakers with no sink");
}

#[test]
fn a_servers_placeholder_sink_is_no_speakers() {
    // As both servers have it with no output device: their default sink plays into nothing.
    let (server, sent) = serving(Machine { sink: Some(DUMMY), ..HEADSET }, nothing);
    let (stream, _heard) = speakers(&server);
    let what = "default render endpoint";
    assert_eq!(stream.unwrap_err(), PlatformError::NotFound { what }, "as with no sink at all");
    assert_eq!(commands(&sent_in_all(server, &sent)), [GET_SERVER_INFO], "and no stream there");
}

#[test]
fn a_servers_placeholder_sink_has_no_loopback() {
    let (server, sent) = serving(Machine { sink: Some(DUMMY), ..HEADSET }, nothing);
    let (stream, _heard) = capture(&server, Capture::Loopback, DEADLINE);
    let what = "default render loopback";
    assert_eq!(stream.unwrap_err(), PlatformError::NotFound { what }, "though it has a monitor");
    assert_eq!(commands(&sent_in_all(server, &sent)), [GET_SERVER_INFO], "and no stream there");
}

/// What a server saves a stream's source, volume and mute under, to give them to the next stream
/// with the same: the first of these properties it has, its own before its `client`'s, as
/// `PulseAudio` 17.0 (`pa_proplist_get_stream_group`) and `WirePlumber` 0.4.17 (`findSuitableKey`)
/// and 0.5.13 (`formKey`) have them.
fn saved_under(client: &Proplist, stream: &Proplist) -> Option<(&'static str, String)> {
    ["media.role", "application.id", "application.name", "media.name"].into_iter().find_map(|key| {
        let text = stream.text(key).or_else(|| client.text(key))?;
        Some((key, text.to_owned()))
    })
}

#[test]
fn a_server_saves_the_microphones_settings_apart_from_the_loopbacks() {
    let [microphone, loopback] = [Capture::Microphone, Capture::Loopback].map(|of| {
        let ((seen, sent), (names, clients)) = (sync_channel(64), sync_channel(64));
        let server = FakeAudioServer::start(move |client, _| {
            names.send(client.shake_hands()).unwrap();
            client.stream(HEADSET, &seen, &nothing);
        });
        let (stream, _heard) = capture(&server, of, DEADLINE);
        drop(stream.unwrap());
        let sent = sent_in_all(server, &sent);
        // The second client is the stream's.
        let client = clients.iter().nth(1).unwrap();
        let stream = sent.iter().find_map(|one| match one {
            Sent::Packet(CREATE_RECORD_STREAM, _, values) => values.iter().find_map(|value| {
                if let Value::Proplist(properties) = value { Some(properties) } else { None }
            }),
            Sent::Packet(..) | Sent::Audio(_) => None,
        });
        let stream = stream.expect("the creation carries the stream's properties");
        (saved_under(&client, stream), stream.text("media.name").map(str::to_owned))
    });
    assert_ne!(microphone.0, loopback.0, "a mute of one, or a move, would be given to the other");
    assert_ne!(microphone.1, loopback.1, "and a mixer would list the two alike");
    let eileens = Some(("application.name", "Eileen".to_owned()));
    assert_eq!(microphone.0, eileens, "what the user has set on the microphone still holds");
}

#[test]
fn a_microphone_the_user_put_on_a_monitor_opens_on_the_default_microphone() {
    // The server saved the monitor for the microphone's stream, and gives it to each that names no
    // source: with the first refused alone, no later open would have a microphone.
    for monitor in [MONITOR, DISPLAY_MONITOR] {
        let machine = Machine { given: Given::Saved(monitor), ..HEADSET };
        let (server, sent) = serving(machine, |client| client.audio(&[0.5]));
        let (stream, heard) = capture(&server, Capture::Microphone, DEADLINE);
        let stream = stream.unwrap();
        stream.start(DEADLINE).unwrap();
        assert_eq!(heard.audio.recv_timeout(WAIT), Ok(vec![0.5]), "{monitor}: its audio");
        assert_eq!(heard.thread.recv_timeout(WAIT), Ok(stream.thread_id()), "the second's thread");
        drop(stream);
        assert_eq!(heard.lost_to_the_end(), [], "{monitor}: no word of the first stream");
        let sent = sent_in_all(server, &sent);
        assert_eq!(
            commands(&sent),
            [
                GET_SERVER_INFO,
                GET_SOURCE_INFO,
                CREATE_RECORD_STREAM,
                GET_SOURCE_INFO,
                DELETE_RECORD_STREAM,
                CREATE_RECORD_STREAM,
                CORK_RECORD_STREAM,
                DELETE_RECORD_STREAM
            ],
            "{monitor}: the first deleted before the second is made, and never uncorked"
        );
        assert_eq!(values(&sent, CREATE_RECORD_STREAM), corked(&[0], None), "the first");
        assert_eq!(
            values(&sent[4..], CREATE_RECORD_STREAM),
            corked(&[0], Some(SOURCE)),
            "{monitor}: the second names the default microphone"
        );
    }
}

#[test]
fn a_microphone_the_server_keeps_on_a_monitor_is_not_found_and_never_starts() {
    // The default source is the headset's microphone, and the server puts the stream on a monitor
    // though it names that microphone.
    for monitor in [MONITOR, DISPLAY_MONITOR] {
        let machine = Machine { given: Given::Always(monitor), ..HEADSET };
        let (server, sent) = serving(machine, nothing);
        let (stream, heard) = capture(&server, Capture::Microphone, DEADLINE);
        let what = "default capture endpoint";
        assert_eq!(stream.unwrap_err(), PlatformError::NotFound { what }, "{monitor}");
        assert_eq!(
            commands(&sent_in_all(server, &sent)),
            [
                GET_SERVER_INFO,
                GET_SOURCE_INFO,
                CREATE_RECORD_STREAM,
                GET_SOURCE_INFO,
                DELETE_RECORD_STREAM,
                CREATE_RECORD_STREAM,
                DELETE_RECORD_STREAM
            ],
            "{monitor}: both streams deleted, and neither uncorked"
        );
        assert_eq!(heard.audio.iter().count(), 0, "{monitor}: and nothing heard");
    }
}

#[test]
fn a_microphone_the_user_chose_over_the_default_opens() {
    let machine = Machine { given: Given::Saved(WEBCAM), ..HEADSET };
    let (server, sent) = serving(machine, |client| client.audio(&[0.5]));
    let (stream, heard) = capture(&server, Capture::Microphone, DEADLINE);
    let stream = stream.unwrap();
    stream.start(DEADLINE).unwrap();
    assert_eq!(heard.audio.recv_timeout(WAIT), Ok(vec![0.5]), "its audio");
    drop(stream);
    assert_eq!(
        commands(&sent_in_all(server, &sent)),
        [
            GET_SERVER_INFO,
            GET_SOURCE_INFO,
            CREATE_RECORD_STREAM,
            GET_SOURCE_INFO,
            CORK_RECORD_STREAM,
            DELETE_RECORD_STREAM
        ],
        "looked up, since it is not the default, and found no monitor"
    );
}

#[test]
fn a_microphone_whose_source_the_server_does_not_name_opens() {
    let machine = Machine { given: Given::Unnamed, ..HEADSET };
    let (server, sent) = serving(machine, |client| client.audio(&[0.5]));
    let (stream, heard) = capture(&server, Capture::Microphone, DEADLINE);
    let stream = stream.unwrap();
    stream.start(DEADLINE).unwrap();
    assert_eq!(heard.audio.recv_timeout(WAIT), Ok(vec![0.5]), "its audio");
    drop(stream);
    assert_eq!(
        commands(&sent_in_all(server, &sent)),
        [
            GET_SERVER_INFO,
            GET_SOURCE_INFO,
            CREATE_RECORD_STREAM,
            CORK_RECORD_STREAM,
            DELETE_RECORD_STREAM
        ],
        "on the check of the default source alone"
    );
}

#[test]
fn no_audio_server_is_unavailable() {
    // In a folder that does not exist, so nothing listens there.
    let folder = format!("eileen-no-audio-server-{}", std::process::id());
    let socket = std::env::temp_dir().join(folder).join("native");
    let unavailable = PlatformError::Unavailable { what: "the audio server" };
    let (heard, lost) = (|_: &[f32]| {}, |_| {});
    let microphone = CaptureStream::microphone_at(&socket, DEADLINE, heard, lost);
    assert_eq!(microphone.unwrap_err(), unavailable, "the microphone");
    let loopback = CaptureStream::loopback_at(&socket, DEADLINE, heard, lost);
    assert_eq!(loopback.unwrap_err(), unavailable, "the loopback");
    let speakers = RenderStream::speakers_at(&socket, DEADLINE, |_: &mut [f32]| {}, lost);
    assert_eq!(speakers.unwrap_err(), unavailable, "and the speakers");
}

/// A move's values after its channel: to the device `name`, which is not suspended.
fn moved_to(name: &str) -> [Value; 3] {
    [Value::U32(9), Value::String(Some(name.to_owned())), Value::Bool(false)]
}

#[test]
fn each_trouble_is_the_reason_a_host_reports_or_none() {
    for of in [Capture::Microphone, Capture::Loopback] {
        let (server, _sent) = serving(HEADSET, |client| {
            client.event(RECORD_STREAM_SUSPENDED, &[Value::Bool(true)]);
            client.event(RECORD_STREAM_SUSPENDED, &[Value::Bool(false)]);
            client.event(RECORD_STREAM_MOVED, &moved_to("alsa_input.usb-webcam"));
            client.event(RECORD_STREAM_KILLED, &[]);
        });
        let (stream, heard) = capture(&server, of, DEADLINE);
        let stream = stream.unwrap();
        stream.start(DEADLINE).unwrap();
        assert_eq!(
            heard.lost_to_the_end(),
            [Lost::Changed, Lost::Gone],
            "{of:?}: moved, then killed, and nothing of the suspension before them"
        );
        drop(stream);
    }
    let (server, _sent) = serving(HEADSET, |client| {
        client.event(STARTED, &[]);
        client.event(UNDERFLOW, &[Value::U32(0)]);
        client.event(PLAYBACK_STREAM_SUSPENDED, &[Value::Bool(true)]);
        client.event(PLAYBACK_STREAM_MOVED, &moved_to(DISPLAY));
        client.event(PLAYBACK_STREAM_KILLED, &[]);
    });
    let (stream, heard) = speakers(&server);
    let stream = stream.unwrap();
    stream.start(DEADLINE).unwrap();
    assert_eq!(
        heard.lost_to_the_end(),
        [Lost::Changed, Lost::Gone],
        "the speakers: nothing of the start, the underflow and the suspension either"
    );
}

#[test]
fn a_server_that_hangs_up_fails_the_stream() {
    let (server, _sent) = serving(HEADSET, Client::hang_up);
    let (stream, heard) = capture(&server, Capture::Microphone, DEADLINE);
    let stream = stream.unwrap();
    // The hang-up can come before the start's answer is read.
    let _started = stream.start(DEADLINE);
    assert_eq!(heard.lost_to_the_end(), [Lost::Failed], "the microphone");
    drop(stream);
    let (stream, heard) = speakers(&server);
    let stream = stream.unwrap();
    let _started = stream.start(DEADLINE);
    assert_eq!(heard.lost_to_the_end(), [Lost::Failed], "the speakers");
}

/// Sends a buffer, moves the stream to another source, sends another, and ends the stream.
fn audio_across_a_move(client: &mut Client) {
    client.audio(&[0.25]);
    client.event(RECORD_STREAM_MOVED, &moved_to("alsa_input.usb-webcam"));
    client.audio(&[0.75]);
    client.event(RECORD_STREAM_KILLED, &[]);
}

#[test]
fn a_moved_capture_stream_hands_on_no_more_audio() {
    // As PulseAudio moves both when the headset is unplugged: to the default source, the next
    // microphone, which for the loopback is not what the speakers play. The microphone's host opens
    // it again, since the next source can as well be a monitor.
    for of in [Capture::Loopback, Capture::Microphone] {
        let (server, _sent) = serving(HEADSET, audio_across_a_move);
        let (stream, heard) = capture(&server, of, DEADLINE);
        let stream = stream.unwrap();
        stream.start(DEADLINE).unwrap();
        assert_eq!(heard.lost_to_the_end(), [Lost::Changed, Lost::Gone], "{of:?}: it moved");
        assert_eq!(heard.audio.iter().collect::<Vec<_>>(), [[0.25]], "{of:?}: its audio");
        drop(stream);
    }
}

#[test]
fn a_microphone_moved_onto_a_monitor_hears_nothing_of_it_and_is_not_found_again() {
    // The headset, the only microphone, is unplugged with the display's speakers still there: the
    // default source is their monitor, which the server moves the open microphone to.
    let unplugged = Machine { sink: Some(DISPLAY), source: Some(DISPLAY_MONITOR), ..HEADSET };
    let (seen, _sent) = sync_channel(64);
    let server = FakeAudioServer::start(move |client, n| {
        // Two clients to a microphone: its lookup and its stream.
        let machine = if n < 2 { HEADSET } else { unplugged };
        client.shake_hands();
        client.stream(machine, &seen, &|client: &mut Client| {
            client.event(RECORD_STREAM_MOVED, &moved_to(DISPLAY_MONITOR));
            client.audio(&[0.75]);
            client.event(RECORD_STREAM_KILLED, &[]);
        });
    });
    let (stream, heard) = capture(&server, Capture::Microphone, DEADLINE);
    let stream = stream.unwrap();
    stream.start(DEADLINE).unwrap();
    assert_eq!(heard.lost_to_the_end(), [Lost::Changed, Lost::Gone], "its host hears of the move");
    assert_eq!(heard.audio.iter().count(), 0, "and nothing of what the speakers play");
    drop(stream);
    let (stream, _heard) = capture(&server, Capture::Microphone, DEADLINE);
    let what = "default capture endpoint";
    assert_eq!(stream.unwrap_err(), PlatformError::NotFound { what }, "nor does the next open");
}

#[test]
fn an_open_loopback_hears_nothing_of_a_new_default_sink() {
    // The default becomes the display's sink after the first loopback has started. The server
    // tells the loopback nothing, since it asked for no events, and goes on sending it what the
    // headset's monitor hears now: silence.
    let (seen, sent) = sync_channel(64);
    let server = FakeAudioServer::start(move |client, n| {
        // Two clients to a loopback: its lookup and its stream.
        let sink = if n < 2 { SINK } else { DISPLAY };
        client.shake_hands();
        client.stream(Machine { sink: Some(sink), ..HEADSET }, &seen, &|client: &mut Client| {
            client.audio(&[0.0; 480]);
        });
    });
    let (stream, heard) = capture(&server, Capture::Loopback, DEADLINE);
    let stream = stream.unwrap();
    stream.start(DEADLINE).unwrap();
    assert_eq!(heard.audio.recv_timeout(WAIT), Ok(vec![0.0; 480]), "silence, as if all is well");
    drop(stream);
    assert_eq!(heard.lost_to_the_end(), [], "and no word of the new default");
    let (stream, _heard) = capture(&server, Capture::Loopback, DEADLINE);
    drop(stream.unwrap());
    let sent = sent_in_all(server, &sent);
    let (first, second) = sent.split_at(5);
    assert_eq!(
        commands(first),
        [
            GET_SERVER_INFO,
            GET_SINK_INFO,
            CREATE_RECORD_STREAM,
            CORK_RECORD_STREAM,
            DELETE_RECORD_STREAM
        ],
        "it asked for no events (SUBSCRIBE), which alone would tell it"
    );
    assert_eq!(
        values(first, CREATE_RECORD_STREAM)[3],
        Value::String(Some(MONITOR.to_owned())),
        "it recorded the headset's monitor by its name"
    );
    assert_eq!(
        values(second, CREATE_RECORD_STREAM)[3],
        Value::String(Some(DISPLAY_MONITOR.to_owned())),
        "one opened after the change records the new default's monitor"
    );
}

/// Opens a stream with `open` on a server that takes most of the deadline to let the first
/// connection in, the lookup's, answers `answered` of its requests, and nothing after them on it
/// or on the second connection, the stream's: the open gives up on `call`, the first request with
/// no answer, at the one deadline, with what was left of it, not after a whole one more.
fn assert_one_deadline<T: std::fmt::Debug>(
    answered: usize,
    call: &'static str,
    open: impl FnOnce(&FakeAudioServer, Deadline) -> Result<T, PlatformError>,
) {
    let (shared, late) = (Duration::from_secs(1), Duration::from_millis(700));
    let server = FakeAudioServer::start(move |client, n| {
        if n == 0 {
            client.shake_hands_after(Some(late));
            client.serve(HEADSET, answered);
        } else {
            client.shake_hands();
        }
        while client.read().is_some() {}
    });
    let started = clock::system().mono().0;
    let answer = open(&server, Deadline::after(shared));
    let waited = Duration::from_nanos(clock::system().mono().0 - started);
    assert_eq!(answer.unwrap_err(), PlatformError::DeadlineExceeded { call }, "unanswered");
    assert!(
        waited >= shared && waited < shared + late * 2 / 3,
        "{call}: one deadline for all the open asks: {waited:?}"
    );
}

/// The lookup's first request, which every open makes.
const DEFAULTS: &str = "the audio server's information";

#[test]
fn one_deadline_bounds_all_a_capture_stream_asks() {
    let creation = "opening a record stream on the audio server";
    let cases = [
        (Capture::Microphone, 0, DEFAULTS),
        (Capture::Microphone, 1, "the audio server's source"),
        (Capture::Microphone, 2, creation),
        (Capture::Loopback, 0, DEFAULTS),
        (Capture::Loopback, 1, "the audio server's sink"),
        (Capture::Loopback, 2, creation),
    ];
    for (of, answered, call) in cases {
        assert_one_deadline(answered, call, |server, deadline| capture(server, of, deadline).0);
    }
}

#[test]
fn the_same_deadline_bounds_the_check_of_the_source_a_microphone_was_given() {
    // The server takes most of the deadline to let the lookup in, puts the stream on a monitor, and
    // answers nothing on a later connection: the third, which asks about that source, or the
    // fourth, the second stream's.
    let (shared, late) = (Duration::from_secs(1), Duration::from_millis(700));
    let creation = "opening a record stream on the audio server";
    for (answered, call) in [(2, "the audio server's source"), (3, creation)] {
        let (seen, _sent) = sync_channel(64);
        let server = FakeAudioServer::start(move |client, n| {
            client.shake_hands_after((n == 0).then_some(late));
            if n < answered {
                let machine = Machine { given: Given::Saved(MONITOR), ..HEADSET };
                client.stream(machine, &seen, &nothing);
            }
            while client.read().is_some() {}
        });
        let started = clock::system().mono().0;
        let (stream, _heard) = capture(&server, Capture::Microphone, Deadline::after(shared));
        let waited = Duration::from_nanos(clock::system().mono().0 - started);
        assert_eq!(stream.unwrap_err(), PlatformError::DeadlineExceeded { call }, "unanswered");
        assert!(
            waited >= shared && waited < shared + late * 2 / 3,
            "{call}: one deadline for all the open asks: {waited:?}"
        );
    }
}

#[test]
fn one_deadline_bounds_all_the_speakers_ask() {
    let creation = "opening a playback stream on the audio server";
    for (answered, call) in [(0, DEFAULTS), (1, creation)] {
        assert_one_deadline(answered, call, |server, deadline| {
            RenderStream::speakers_at(server.socket(), deadline, |_: &mut [f32]| {}, |_| {})
        });
    }
}
