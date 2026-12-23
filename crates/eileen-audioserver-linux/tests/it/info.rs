//! The server's information and a device's by name, against a fake server: what the client asks,
//! which reply each request takes, and how a request fails within its deadline.

use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

use eileen_audioserver_linux::packet::{self, GET_SERVER_INFO, GET_SINK_INFO, GET_SOURCE_INFO};
use eileen_audioserver_linux::packet::{DESCRIPTOR, NO_TAG};
use eileen_audioserver_linux::tagstruct::{Proplist, SampleSpec, Value};
use eileen_audioserver_linux::{AudioServer, AudioServerError, ServerInfo, SinkInfo, SourceInfo};
use eileen_platform::{Deadline, PlatformError};
use eileen_stdx::clock::{self, Clock};

use crate::fake::{Client, FakeServer};

/// A deadline no request to a fake server comes near.
const DEADLINE: Deadline = Deadline::after(Duration::from_secs(5));

/// What each request's errors name.
const SERVER_INFO: &str = "the audio server's information";
const SINK_INFO: &str = "the audio server's sink";

/// The tag of the first request, after the handshake's two.
const FIRST: u32 = 2;

/// `PA_INVALID_INDEX`.
const NO_INDEX: u32 = u32::MAX;

/// `PulseAudio`'s `PA_COMMAND_SUBSCRIBE_EVENT`, which the server sends unasked.
const SUBSCRIBE_EVENT: u32 = 66;

/// Signed 16-bit little-endian stereo at 44.1 kHz, as `WSLg`'s `RDPSink` has it.
const STEREO: SampleSpec = SampleSpec { format: 3, channels: 2, rate: 44_100 };

/// What a server of version 15 or later writes after a device's requested latency: its base
/// volume, whose tag the codec does not read, and its state.
const AFTER_THE_LATENCY: &[u8] = b"V\x00\x01\x00\x00L\x00\x00\x00\x00";

fn text(text: &str) -> Value {
    Value::String(Some(text.to_owned()))
}

/// Answers the handshake as a server of protocol version 35.
fn shake_hands(client: &mut Client) {
    let (_, auth, _) = client.read();
    client.reply(auth, &[Value::U32(35)]);
    let (_, name, _) = client.read();
    client.reply(name, &[Value::U32(7)]);
}

/// `GET_SERVER_INFO`'s reply at version 35, as `PulseAudio` 17.0 writes it.
fn server_info(sink: Option<&str>, source: Option<&str>) -> Vec<Value> {
    vec![
        text("pulseaudio"),
        text("17.0"),
        text("eileen"),
        text("ubuntu"),
        Value::SampleSpec(STEREO),
        Value::String(sink.map(str::to_owned)),
        Value::String(source.map(str::to_owned)),
        Value::U32(0x1234),
        Value::ChannelMap(vec![1, 2]),
    ]
}

/// A device's reply as far as its requested latency, with `monitor` in the monitor's two places:
/// a sink's monitor source, or the sink a source monitors.
fn device(index: u32, name: &str, monitor: (u32, Option<&str>)) -> Vec<Value> {
    let mut properties = Proplist::new();
    properties.set_text("device.class", "abstract");
    vec![
        Value::U32(index),
        text(name),
        text("a description"),
        Value::SampleSpec(STEREO),
        Value::ChannelMap(vec![1, 2]),
        Value::U32(NO_INDEX),
        Value::Cvolume(vec![0x1_0000, 0x1_0000]),
        Value::Bool(false),
        Value::U32(monitor.0),
        Value::String(monitor.1.map(str::to_owned)),
        Value::Usec(0),
        text("module-rdp-sink.c"),
        Value::U32(0x22),
        Value::Proplist(properties),
        Value::Usec(0),
    ]
}

/// Nanoseconds of monotonic time, for how long a call took.
fn now() -> u64 {
    clock::system().mono().0
}

#[test]
fn the_defaults_are_the_servers_default_sink_and_source() {
    let server = FakeServer::start(|client| {
        shake_hands(client);
        let request = client.read();
        client.reply(request.1, &server_info(Some("RDPSink"), Some("RDPSource")));
        request
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    let info = audio.server_info(DEADLINE).unwrap();
    let expected = ServerInfo {
        default_sink: Some("RDPSink".to_owned()),
        default_source: Some("RDPSource".to_owned()),
        sample_spec: STEREO,
    };
    assert_eq!(info, expected, "each default from its own place");
    drop(audio);
    assert_eq!(
        server.finish(),
        (GET_SERVER_INFO, FIRST, Vec::new()),
        "GET_SERVER_INFO with no values and the tag after the handshake's"
    );
}

#[test]
fn a_server_with_no_default_device_names_none() {
    let cases = [
        (Some(""), Some(""), "pipewire-pulse before it has the graph"),
        (Some("@DEFAULT_SINK@"), Some("@DEFAULT_SOURCE@"), "pipewire-pulse with no device"),
        (None, None, "PulseAudio with no device"),
    ];
    let server = FakeServer::start(move |client| {
        shake_hands(client);
        for (sink, source, _) in cases {
            let (_, tag, _) = client.read();
            client.reply(tag, &server_info(sink, source));
        }
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    for (_, _, case) in cases {
        let info = audio.server_info(DEADLINE).unwrap();
        assert_eq!((info.default_sink, info.default_source), (None, None), "{case}");
    }
    drop(audio);
    server.finish();
}

#[test]
fn a_reply_to_another_tag_is_dropped_and_the_right_one_taken() {
    let server = FakeServer::start(|client| {
        shake_hands(client);
        let (_, tag, _) = client.read();
        // A reply and an error to tags no request has, an event and audio, before the reply.
        client.reply(tag + 7, &server_info(Some("Other"), Some("Other")));
        client.error(tag + 8, 5);
        let event = [Value::U32(0), Value::U32(3)];
        client.send(&packet::command(SUBSCRIBE_EVENT, NO_TAG, &event).unwrap());
        let mut audio = [4, 0, 0, 0, 0].map(u32::to_be_bytes).concat();
        audio.extend([1, 2, 3, 4]);
        assert_eq!(audio.len(), DESCRIPTOR + 4, "a descriptor and its four bytes");
        client.send(&audio);
        client.reply(tag, &server_info(Some("RDPSink"), Some("RDPSource")));
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    let info = audio.server_info(DEADLINE).unwrap();
    assert_eq!(info.default_sink.as_deref(), Some("RDPSink"), "only the reply with its tag");
    drop(audio);
    server.finish();
}

#[test]
fn two_requests_answered_in_reverse_each_get_their_own() {
    let server = FakeServer::start(|client| {
        shake_hands(client);
        let mut requests = [client.read(), client.read()];
        // The later request first, so a client that took replies in turn would swap them.
        requests.sort_by_key(|&(_, tag, _)| std::cmp::Reverse(tag));
        for (command, tag, _) in requests {
            if command == GET_SINK_INFO {
                let sink = device(4, "RDPSink", (5, Some("RDPSink.monitor")));
                client.reply_then(tag, &sink, AFTER_THE_LATENCY);
            } else {
                client.reply(tag, &server_info(Some("RDPSink"), Some("RDPSource")));
            }
        }
    });
    let audio = Arc::new(AudioServer::connect_to(server.socket(), DEADLINE).unwrap());
    let caller = Arc::clone(&audio);
    let sink = eileen_stdx::thread::spawn_named("sink-caller", move || {
        caller.sink_by_name("RDPSink", DEADLINE)
    })
    .unwrap();
    let info = audio.server_info(DEADLINE).unwrap();
    let sink = sink.join().unwrap().unwrap();
    assert_eq!(info.default_sink.as_deref(), Some("RDPSink"), "the server's information");
    assert_eq!((sink.index, sink.name.as_str()), (4, "RDPSink"), "and the sink's, each its own");
    drop(audio);
    server.finish();
}

#[test]
fn an_error_reply_answers_not_found() {
    let server = FakeServer::start(|client| {
        shake_hands(client);
        let (command, tag, values) = client.read();
        // PA_ERR_NOENTITY: no sink of that name.
        client.error(tag, 5);
        (command, values)
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    let missing = audio.sink_by_name("nowhere", DEADLINE).unwrap_err();
    assert_eq!(missing, AudioServerError::NotFound { what: SINK_INFO }, "PA_ERR_NOENTITY");
    assert_eq!(
        PlatformError::from(missing),
        PlatformError::NotFound { what: SINK_INFO },
        "and its twin for the traits, with no name in it"
    );
    drop(audio);
    assert_eq!(
        server.finish(),
        (GET_SINK_INFO, vec![Value::U32(NO_INDEX), text("nowhere")]),
        "GET_SINK_INFO by name: no index, then the name"
    );
}

#[test]
fn a_server_error_the_codes_do_not_narrow_leaves_the_connection_open() {
    let server = FakeServer::start(|client| {
        shake_hands(client);
        let (_, tag, _) = client.read();
        // PA_ERR_INTERNAL, which the client answers as `Io`, as it does a connection that ended.
        client.error(tag, 10);
        let (_, tag, _) = client.read();
        client.reply(tag, &server_info(Some("RDPSink"), None));
        client.hung_up()
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    let detail = "the server's error 10".to_owned();
    let internal = AudioServerError::Io { what: SERVER_INFO, detail };
    assert_eq!(audio.server_info(DEADLINE), Err(internal), "the server's error");
    assert!(!audio.is_closed(), "on a connection that lives on");
    let info = audio.server_info(DEADLINE).unwrap();
    assert_eq!(info.default_sink.as_deref(), Some("RDPSink"), "and answers the next request");
    drop(audio);
    assert!(server.finish(), "then closes when dropped");
}

#[test]
fn a_name_with_a_nul_is_refused_before_anything_is_sent() {
    let server = FakeServer::start(|client| {
        shake_hands(client);
        client.hung_up()
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    let refused = audio.sink_by_name("RDP\0Sink", DEADLINE).unwrap_err();
    assert!(
        matches!(refused, AudioServerError::Invalid { what: SINK_INFO, .. }),
        "the protocol would send RDP alone: {refused:?}"
    );
    drop(audio);
    assert!(server.finish(), "the server heard nothing after the handshake");
}

#[test]
fn a_reply_past_the_deadline_is_late_and_dropped() {
    let (gave_up, given_up) = sync_channel(1);
    let server = FakeServer::start(move |client| {
        shake_hands(client);
        let (_, late, _) = client.read();
        given_up.recv().unwrap();
        client.reply(late, &server_info(Some("Late"), Some("Late")));
        let (_, next, _) = client.read();
        client.reply(next, &server_info(Some("RDPSink"), Some("RDPSource")));
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    let deadline = Duration::from_millis(300);
    let started = now();
    let late = audio.server_info(Deadline::after(deadline)).unwrap_err();
    let waited = Duration::from_nanos(now() - started);
    assert_eq!(late, AudioServerError::DeadlineExceeded { call: SERVER_INFO }, "late");
    assert!(waited >= deadline && waited < deadline * 5, "answered at the deadline: {waited:?}");
    gave_up.send(()).unwrap();
    let info = audio.server_info(DEADLINE).unwrap();
    assert_eq!(info.default_sink.as_deref(), Some("RDPSink"), "not the late reply");
    drop(audio);
    server.finish();
}

#[test]
fn the_default_sinks_monitor_and_its_source_are_read_by_name() {
    let server = FakeServer::start(|client| {
        shake_hands(client);
        let sink = client.read();
        let reply = device(4, "RDPSink", (5, Some("RDPSink.monitor")));
        client.reply_then(sink.1, &reply, AFTER_THE_LATENCY);
        let monitor = client.read();
        let reply = device(5, "RDPSink.monitor", (4, Some("RDPSink")));
        client.reply_then(monitor.1, &reply, AFTER_THE_LATENCY);
        let microphone = client.read();
        client.reply(microphone.1, &device(6, "RDPSource", (NO_INDEX, None)));
        [sink, monitor, microphone].map(|(command, _, values)| (command, values))
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    let sink = audio.sink_by_name("RDPSink", DEADLINE).unwrap();
    let expected = SinkInfo {
        index: 4,
        name: "RDPSink".to_owned(),
        description: Some("a description".to_owned()),
        monitor_source_name: Some("RDPSink.monitor".to_owned()),
        sample_spec: STEREO,
        channel_map: vec![1, 2],
    };
    assert_eq!(sink, expected, "the sink, read as far as its monitor's name");
    let monitor_name = sink.monitor_source_name.unwrap();
    let monitor = audio.source_by_name(&monitor_name, DEADLINE).unwrap();
    let expected = SourceInfo {
        index: 5,
        name: "RDPSink.monitor".to_owned(),
        description: Some("a description".to_owned()),
        monitor_of_sink: Some(4),
        sample_spec: STEREO,
    };
    assert_eq!(monitor, expected, "its monitor, a source that names the sink");
    let microphone = audio.source_by_name("RDPSource", DEADLINE).unwrap();
    assert_eq!(microphone.monitor_of_sink, None, "a source that monitors no sink");
    drop(audio);
    let by_name = |name| vec![Value::U32(NO_INDEX), text(name)];
    assert_eq!(
        server.finish(),
        [
            (GET_SINK_INFO, by_name("RDPSink")),
            (GET_SOURCE_INFO, by_name("RDPSink.monitor")),
            (GET_SOURCE_INFO, by_name("RDPSource")),
        ],
        "each by name"
    );
}

#[test]
fn a_device_with_a_null_or_empty_description_has_none() {
    let server = FakeServer::start(|client| {
        shake_hands(client);
        let (_, sink, _) = client.read();
        let mut reply = device(4, "RDPSink", (5, Some("RDPSink.monitor")));
        reply[2] = text("");
        client.reply(sink, &reply);
        let (_, source, _) = client.read();
        let mut reply = device(6, "RDPSource", (NO_INDEX, None));
        reply[2] = Value::String(None);
        client.reply(source, &reply);
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    let sink = audio.sink_by_name("RDPSink", DEADLINE).unwrap();
    assert_eq!(sink.description, None, "an empty description describes nothing");
    let source = audio.source_by_name("RDPSource", DEADLINE).unwrap();
    assert_eq!(source.description, None, "nor does the null string");
    assert_eq!(source.name, "RDPSource", "and the fields after it read as before");
    drop(audio);
    server.finish();
}

#[test]
fn requests_past_sixteen_unanswered_are_busy_at_once() {
    let (read_all, all_read) = sync_channel(1);
    let server = FakeServer::start(move |client| {
        shake_hands(client);
        for _ in 0..16 {
            let _request = client.read();
        }
        read_all.send(()).unwrap();
        client.hung_up()
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    for _ in 0..16 {
        let late = audio.server_info(Deadline::after(Duration::ZERO)).unwrap_err();
        assert_eq!(late, AudioServerError::DeadlineExceeded { call: SERVER_INFO }, "unanswered");
    }
    all_read.recv().unwrap();
    let started = now();
    let busy = audio.server_info(DEADLINE).unwrap_err();
    let waited = Duration::from_nanos(now() - started);
    assert_eq!(busy, AudioServerError::Refused { what: SERVER_INFO, reason: "busy" }, "busy");
    assert!(waited < DEADLINE.budget() / 2, "at once, not at the deadline: {waited:?}");
    drop(audio);
    assert!(server.finish(), "and never sent: the server heard sixteen");
}

#[test]
fn a_server_that_hangs_up_fails_waiting_and_later_requests_at_once() {
    let server = FakeServer::start(|client| {
        shake_hands(client);
        let _request = client.read();
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    assert!(!audio.is_closed(), "open, before the server hangs up");
    let detail = "the connection to the audio server ended".to_owned();
    let ended = AudioServerError::Io { what: SERVER_INFO, detail };
    let started = now();
    assert_eq!(audio.server_info(DEADLINE), Err(ended.clone()), "the waiting request");
    assert!(audio.is_closed(), "closed, by the time the request hears it has ended");
    assert_eq!(audio.server_info(DEADLINE), Err(ended), "and a later one");
    let waited = Duration::from_nanos(now() - started);
    assert!(waited < DEADLINE.budget() / 2, "at once, not at the deadline: {waited:?}");
    drop(audio);
    server.finish();
}

#[test]
fn a_full_request_queue_is_busy_at_once() {
    let (finished, done) = sync_channel(1);
    let server = FakeServer::start(move |client| {
        shake_hands(client);
        // Reads nothing more, so the client's thread blocks writing its first long request.
        // Bounded, so a caller blocked behind it fails the test rather than hanging it.
        let _done = done.recv_timeout(Duration::from_secs(10));
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    // Each request is longer than a Unix socket's send buffer (`net.core.wmem_default`, 208 KiB),
    // so the thread blocks in its first write, before it has sixteen unanswered, and the queue
    // behind it fills.
    let name = "a".repeat(256 * 1024);
    let mut queued = 0;
    let busy = loop {
        match audio.sink_by_name(&name, Deadline::after(Duration::ZERO)) {
            Err(AudioServerError::DeadlineExceeded { call: SINK_INFO }) if queued < 40 => {
                queued += 1;
            }
            other => break other,
        }
    };
    let busy_error = AudioServerError::Refused { what: SINK_INFO, reason: "busy" };
    assert_eq!(busy, Err(busy_error.clone()), "busy once the queue is full, after {queued}");
    assert!(queued >= 16, "not before the queue's sixteen places: {queued}");
    let started = now();
    let busy = audio.sink_by_name("RDPSink", DEADLINE);
    let waited = Duration::from_nanos(now() - started);
    assert_eq!(busy, Err(busy_error), "still busy while the thread is blocked");
    assert!(waited < DEADLINE.budget() / 2, "at once, not at the deadline: {waited:?}");
    drop(audio);
    finished.send(()).unwrap();
    server.finish();
}
