//! A record stream against a fake server: what the client asks for, which frames reach its
//! callback and as what samples, what its trouble callback hears, and how the stream ends.

use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::Duration;

use eileen_audioserver_linux::packet::{self, CORK_RECORD_STREAM, CREATE_RECORD_STREAM, NO_TAG};
use eileen_audioserver_linux::packet::{DELETE_RECORD_STREAM, RECORD_STREAM_KILLED};
use eileen_audioserver_linux::packet::{RECORD_STREAM_MOVED, RECORD_STREAM_SUSPENDED};
use eileen_audioserver_linux::tagstruct::{SampleSpec, Value, Writer};
use eileen_audioserver_linux::{
    AudioServerError, Channels, Rate, RecordIdentity, RecordSpec, RecordStream, STOP_WITHIN,
    Trouble,
};
use eileen_platform::Deadline;
use eileen_stdx::clock::{self, Clock};

use crate::fake::{self, Client, FakeServer};

/// A deadline no call to a fake server comes near.
const DEADLINE: Deadline = Deadline::after(Duration::from_secs(5));

/// How long a test waits for what the stream's thread hands it.
const WAIT: Duration = Duration::from_secs(5);

/// The channel the fake gives the stream: not 0, so a client that took one for granted would
/// read another stream's frames.
const CHANNEL: u32 = 3;

/// Another stream's channel on the same connection.
const OTHER: u32 = 7;

/// The microphone as the speech pipe takes it: the default source, 16 kHz mono.
const MICROPHONE: RecordSpec = RecordSpec {
    source: None,
    identity: RecordIdentity::Microphone,
    rate: Rate::Hz16000,
    channels: Channels::Mono,
};

/// 10 ms of it, in bytes: 160 floats.
const FRAGMENT: u32 = 640;

/// What a stream's callbacks hand the test: each buffer, and each trouble.
struct Heard {
    audio: Receiver<Vec<f32>>,
    trouble: Receiver<Trouble>,
}

impl Heard {
    /// The next buffer, as [`buffer`] gives it.
    fn buffer(&self) -> Vec<u32> {
        buffer(&self.audio)
    }

    /// Every trouble until the stream's thread ends and drops its callbacks.
    fn troubles_to_the_end(&self) -> Vec<Trouble> {
        let mut heard = Vec::new();
        loop {
            match self.trouble.recv_timeout(WAIT) {
                Ok(trouble) => heard.push(trouble),
                Err(RecvTimeoutError::Disconnected) => return heard,
                Err(RecvTimeoutError::Timeout) => panic!("the thread did not end: {heard:?}"),
            }
        }
    }
}

/// The next buffer on `audio`, as bits, so that a sign or a NaN's payload counts.
fn buffer(audio: &Receiver<Vec<f32>>) -> Vec<u32> {
    audio.recv_timeout(WAIT).unwrap().iter().map(|sample| sample.to_bits()).collect()
}

/// An audio callback that takes nothing.
fn ignore(_samples: &[f32]) {}

/// Opens `spec` on `server`'s socket, with callbacks that hand what they get to the test.
fn open<T: Send + 'static>(server: &FakeServer<T>, spec: RecordSpec) -> (RecordStream, Heard) {
    let (buffers, audio) = sync_channel(64);
    let (troubles, trouble) = sync_channel(64);
    let on_audio = move |samples: &[f32]| buffers.send(samples.to_vec()).unwrap();
    let on_trouble = move |heard| troubles.send(heard).unwrap();
    let stream = RecordStream::open_at(server.socket(), spec, DEADLINE, on_audio, on_trouble);
    (stream.unwrap(), Heard { audio, trouble })
}

/// Shakes hands, creates the stream on [`CHANNEL`], and answers the start.
fn open_and_start(client: &mut Client, fragsize: u32) {
    client.shake_hands();
    let _create = client.create_record(CHANNEL, fragsize);
    let (command, tag, values) = client.read();
    assert_eq!(command, CORK_RECORD_STREAM, "a start is an uncork");
    assert_eq!(values, [Value::U32(CHANNEL), Value::Bool(false)], "of the stream's channel");
    client.reply(tag, &[]);
}

/// Answers the stream's delete, then whether the client closes its end.
fn deleted_then_hung_up(client: &mut Client) -> bool {
    let (command, tag, values) = client.read();
    assert_eq!((command, values), (DELETE_RECORD_STREAM, vec![Value::U32(CHANNEL)]), "deleted");
    client.reply(tag, &[]);
    client.hung_up()
}

/// `samples` as float32le bytes.
fn bytes(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|sample| sample.to_le_bytes()).collect()
}

/// `samples` as bits, as [`Heard::buffer`] gives them.
fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

/// `RECORD_STREAM_MOVED`'s values for the stream on `channel`, moved to a source that is
/// `suspended` or not, as `PulseAudio` 17.0 writes them at version 35.
fn moved(channel: u32, suspended: bool) -> Vec<Value> {
    let source = Value::String(Some("alsa_input.usb-mic".to_owned()));
    let after = [Value::U32(4 * 1024 * 1024), Value::U32(FRAGMENT), Value::Usec(10_000)];
    [Value::U32(channel), Value::U32(9), source, Value::Bool(suspended)]
        .into_iter()
        .chain(after)
        .collect()
}

/// The kernel id of the calling thread, from `/proc/thread-self`, which links to its task.
fn kernel_thread_id() -> u64 {
    let task = std::fs::read_link("/proc/thread-self").unwrap();
    task.file_name().unwrap().to_str().unwrap().parse().unwrap()
}

#[test]
fn frames_reach_the_callback_in_order_with_their_samples() {
    let first = [0.5, -0.25, 1.0, f32::MIN_POSITIVE];
    let (second, third) = ([-0.0, f32::from_bits(0x7FC0_0001)], [0.125, -1.0]);
    let server = FakeServer::start(move |client| {
        open_and_start(client, 3840);
        for samples in [&first[..], &second, &third] {
            client.audio(CHANNEL, &bytes(samples));
        }
        deleted_then_hung_up(client)
    });
    let spec = RecordSpec { rate: Rate::Hz48000, channels: Channels::Stereo, ..MICROPHONE };
    let (threads, thread) = sync_channel(1);
    let (buffers, audio) = sync_channel(64);
    let on_audio = move |samples: &[f32]| {
        let _first = threads.try_send(kernel_thread_id());
        buffers.send(samples.to_vec()).unwrap();
    };
    let stream = RecordStream::open_at(server.socket(), spec, DEADLINE, on_audio, drop).unwrap();
    stream.start(DEADLINE).unwrap();
    assert_eq!(buffer(&audio), bits(&first), "the first frame, two stereo frames interleaved");
    assert_eq!(buffer(&audio), bits(&second), "then the second, a sign and a NaN kept");
    assert_eq!(buffer(&audio), bits(&third), "then the third");
    assert_eq!(thread.recv_timeout(WAIT).unwrap(), stream.thread_id(), "on the thread named");
    drop(stream);
    assert!(server.finish(), "deleted, then closed");
}

#[test]
fn frames_of_another_stream_are_dropped() {
    let (ours, again) = ([0.25, 0.5], [-0.75]);
    let server = FakeServer::start(move |client| {
        open_and_start(client, FRAGMENT);
        client.audio(OTHER, &bytes(&[9.0; 3]));
        client.audio(CHANNEL, &bytes(&ours));
        client.audio(OTHER, &bytes(&[9.0; 2000]));
        client.audio(CHANNEL, &bytes(&again));
        deleted_then_hung_up(client)
    });
    let (stream, heard) = open(&server, MICROPHONE);
    stream.start(DEADLINE).unwrap();
    assert_eq!(heard.buffer(), bits(&ours), "the stream's own frame");
    assert_eq!(heard.buffer(), bits(&again), "and the next, past one over its cap and 4 KiB");
    drop(stream);
    assert!(server.finish(), "deleted, then closed");
    assert_eq!(heard.audio.try_iter().count(), 0, "nothing of the other stream's");
}

#[test]
fn an_opened_stream_sends_nothing_until_started() {
    let server = FakeServer::start(|client| {
        client.shake_hands();
        let create = client.create_record(CHANNEL, FRAGMENT);
        // Never started: the next packet is the drop's delete, with no uncork before it.
        let next = client.read_or_end();
        (create, next, client.hung_up())
    });
    let (stream, heard) = open(&server, MICROPHONE);
    drop(stream);
    let (create, next, hung_up) = server.finish();
    let mono = SampleSpec { format: 5, channels: 1, rate: 16_000 };
    assert_eq!(
        create[..7],
        [
            Value::SampleSpec(mono),
            Value::ChannelMap(vec![0]),
            Value::U32(u32::MAX),
            Value::String(None),
            Value::U32(u32::MAX),
            Value::Bool(true),
            Value::U32(FRAGMENT),
        ],
        "float32le mono, the default source, the server's own maximum, corked, 10 ms"
    );
    assert_eq!(create[15], Value::Bool(false), "the latency not set from the source's");
    assert_eq!(create[18], Value::Bool(true), "but early requests: the source's is the fragment");
    let Value::Proplist(properties) = &create[16] else { panic!("the properties: {create:?}") };
    assert_eq!(properties.text("media.name"), Some("Recording"), "the stream's name");
    assert_eq!(properties.text("media.role"), None, "and no role to duck for");
    assert_eq!(properties.text("application.id"), None, "known by the client's name alone");
    assert_eq!(create.len(), 28, "every field to version 22's, as version 35 reads them");
    let (command, _, values) = next.expect("deleted before the connection closed");
    assert_eq!((command, values), (DELETE_RECORD_STREAM, vec![Value::U32(CHANNEL)]), "no start");
    assert!(hung_up, "then closed");
    assert_eq!(heard.audio.try_iter().count(), 0, "and nothing heard");
}

#[test]
fn a_dropped_stream_is_deleted_before_its_connection_closes() {
    let server = FakeServer::start(|client| {
        open_and_start(client, FRAGMENT);
        let deleted = client.read_or_end();
        if let Some((_, tag, _)) = &deleted {
            client.reply(*tag, &[]);
        }
        (deleted, client.hung_up())
    });
    let (stream, _heard) = open(&server, MICROPHONE);
    stream.start(DEADLINE).unwrap();
    drop(stream);
    let (deleted, hung_up) = server.finish();
    let (command, _, values) = deleted.expect("the delete came before the connection closed");
    assert_eq!((command, values), (DELETE_RECORD_STREAM, vec![Value::U32(CHANNEL)]), "deleted");
    assert!(hung_up, "and the connection closed after the reply");
}

#[test]
fn a_killed_moved_or_suspended_stream_says_so() {
    let server = FakeServer::start(|client| {
        open_and_start(client, FRAGMENT);
        client.event(RECORD_STREAM_MOVED, &moved(OTHER, false));
        client.event(RECORD_STREAM_MOVED, &moved(CHANNEL, false));
        client.event(RECORD_STREAM_SUSPENDED, &[Value::U32(OTHER), Value::Bool(true)]);
        client.event(RECORD_STREAM_SUSPENDED, &[Value::U32(CHANNEL), Value::Bool(true)]);
        client.event(RECORD_STREAM_SUSPENDED, &[Value::U32(CHANNEL), Value::Bool(false)]);
        // Moved to a source suspended already, for which no suspension comes.
        client.event(RECORD_STREAM_MOVED, &moved(OTHER, true));
        client.event(RECORD_STREAM_MOVED, &moved(CHANNEL, true));
        client.event(RECORD_STREAM_KILLED, &[Value::U32(OTHER)]);
        client.event(RECORD_STREAM_KILLED, &[Value::U32(CHANNEL)]);
        // Killed, the stream is gone on the server: nothing is deleted.
        client.read_or_end()
    });
    let (stream, heard) = open(&server, MICROPHONE);
    stream.start(DEADLINE).unwrap();
    let troubles = heard.troubles_to_the_end();
    assert_eq!(
        troubles,
        [Trouble::Moved, Trouble::Suspended, Trouble::Moved, Trouble::Suspended, Trouble::Killed],
        "its own events alone, a resume not reported, a move to a suspended source a suspension \
         too, and nothing after the kill"
    );
    drop(stream);
    assert!(server.finish().is_none(), "the connection closed with nothing more sent");
}

#[test]
fn a_packet_over_4_kib_is_read_past_undecoded() {
    let server = FakeServer::start(|client| {
        open_and_start(client, FRAGMENT);
        // A move of the stream's own, padded past what the thread reads of a packet.
        let mut padded = Writer::new();
        padded.put(&Value::U32(RECORD_STREAM_MOVED)).put(&Value::U32(NO_TAG));
        for value in moved(CHANNEL, false) {
            padded.put(&value);
        }
        let mut payload = padded.into_bytes();
        payload.resize(4097, 0);
        client.send(&packet::frame(&payload).unwrap());
        client.audio(CHANNEL, &bytes(&[0.5]));
        client.event(RECORD_STREAM_KILLED, &[Value::U32(CHANNEL)]);
        client.read_or_end()
    });
    let (stream, heard) = open(&server, MICROPHONE);
    stream.start(DEADLINE).unwrap();
    assert_eq!(heard.buffer(), bits(&[0.5]), "the frame after it");
    assert_eq!(heard.troubles_to_the_end(), [Trouble::Killed], "and no move read from it");
    drop(stream);
    assert!(server.finish().is_none(), "the connection closed with nothing more sent");
}

#[test]
fn a_drop_waits_at_most_stop_within_for_an_unanswered_delete() {
    let server = FakeServer::start(|client| {
        open_and_start(client, FRAGMENT);
        // The delete is read and never answered.
        let (command, _, _) = client.read();
        (command, client.hung_up())
    });
    let (stream, _heard) = open(&server, MICROPHONE);
    stream.start(DEADLINE).unwrap();
    let started = clock::system().mono().0;
    drop(stream);
    let waited = Duration::from_nanos(clock::system().mono().0 - started);
    assert!(
        waited >= STOP_WITHIN && waited < STOP_WITHIN * 20,
        "the drop waited for the reply, but no longer than its bound: {waited:?}"
    );
    assert_eq!(server.finish(), (DELETE_RECORD_STREAM, true), "deleted, then closed unanswered");
}

#[test]
fn a_create_with_no_reply_answers_deadline_exceeded() {
    let server = FakeServer::start(|client| {
        client.shake_hands();
        let (command, _, _) = client.read();
        (command, client.hung_up())
    });
    let deadline = Duration::from_millis(300);
    let started = clock::system().mono().0;
    let late =
        RecordStream::open_at(server.socket(), MICROPHONE, Deadline::after(deadline), ignore, drop)
            .unwrap_err();
    let waited = Duration::from_nanos(clock::system().mono().0 - started);
    let call = "opening a record stream on the audio server";
    assert_eq!(late, AudioServerError::DeadlineExceeded { call }, "late at its deadline");
    assert!(waited >= deadline && waited < deadline * 5, "answered at the deadline: {waited:?}");
    assert_eq!(server.finish(), (CREATE_RECORD_STREAM, true), "the client gave up and closed");
}

#[test]
fn a_frame_over_the_cap_ends_the_stream() {
    for (case, over) in [("a sample over the fragment", FRAGMENT + 4), ("half a sample", 2)] {
        let server = FakeServer::start(move |client| {
            open_and_start(client, FRAGMENT);
            client.audio(CHANNEL, &bytes(&[0.5; 160]));
            client.audio(CHANNEL, &vec![0; usize::try_from(over).unwrap()]);
            client.hung_up()
        });
        let (stream, heard) = open(&server, MICROPHONE);
        stream.start(DEADLINE).unwrap();
        assert_eq!(heard.buffer(), bits(&[0.5; 160]), "{case}: a frame at the cap is taken");
        assert_eq!(heard.troubles_to_the_end(), [Trouble::Ended], "{case}: then the stream ends");
        assert_eq!(heard.audio.try_iter().count(), 0, "{case}: with nothing of the frame heard");
        drop(stream);
        assert!(server.finish(), "{case}: and the connection closes");
    }
}

#[test]
fn a_named_source_is_asked_for_and_a_nul_refused_before_anything_is_sent() {
    let monitor = "alsa_output.pci-0000_00_1f.3.analog-stereo.monitor";
    let server = FakeServer::start(|client| {
        client.shake_hands();
        let create = client.create_record(CHANNEL, FRAGMENT);
        let _deleted = deleted_then_hung_up(client);
        create
    });
    let spec = RecordSpec { source: Some(monitor.to_owned()), ..MICROPHONE };
    let (stream, _heard) = open(&server, spec);
    drop(stream);
    assert_eq!(server.finish()[3], Value::String(Some(monitor.to_owned())), "by its name");
    let spec = RecordSpec { source: Some("a\0b".to_owned()), ..MICROPHONE };
    let nowhere = std::path::Path::new("/");
    let refused = RecordStream::open_at(nowhere, spec, DEADLINE, ignore, drop).unwrap_err();
    assert!(
        matches!(
            refused,
            AudioServerError::Invalid { what: "the audio server's CREATE_RECORD_STREAM", .. }
        ),
        "refused before a connect: {refused:?}"
    );
}

#[test]
fn a_loopback_has_a_name_and_an_id_of_its_own() {
    let server = FakeServer::start(|client| {
        client.shake_hands();
        let create = client.create_record(CHANNEL, FRAGMENT);
        let _deleted = deleted_then_hung_up(client);
        create
    });
    let (stream, _heard) =
        open(&server, RecordSpec { identity: RecordIdentity::Loopback, ..MICROPHONE });
    drop(stream);
    let create = server.finish();
    let Value::Proplist(properties) = &create[16] else { panic!("the properties: {create:?}") };
    let texts = ["application.id", "media.name", "media.role"].map(|key| properties.text(key));
    assert_eq!(texts, [Some("eileen.loopback"), Some("Echo cancellation"), None]);
}

/// The index of the reply's source among [`fake::record_reply`]'s values; its name comes next.
const SOURCE: usize = 6;

#[test]
fn an_open_stream_says_which_source_the_server_gave_it() {
    let monitor = "alsa_output.usb-Headset.analog-stereo.monitor";
    let named = [Value::U32(2), Value::String(Some(monitor.to_owned()))];
    // As pipewire-pulse names no source.
    let unnamed = [Value::U32(u32::MAX), Value::String(None)];
    for (source, expected) in [(named, Some(monitor)), (unnamed, None)] {
        let server = FakeServer::start(move |client| {
            client.shake_hands();
            let (_, tag, _) = client.read();
            let mono = SampleSpec { format: 5, channels: 1, rate: 16_000 };
            let mut reply = fake::record_reply(CHANNEL, FRAGMENT, mono, &[0]);
            reply[SOURCE..SOURCE + 2].clone_from_slice(&source);
            client.reply(tag, &reply);
            deleted_then_hung_up(client)
        });
        let (stream, _heard) = open(&server, MICROPHONE);
        assert_eq!(stream.source(), expected, "though the stream asked for the default");
        drop(stream);
        assert!(server.finish(), "{expected:?}: deleted, then closed");
    }
}

#[test]
fn a_reply_cut_before_the_end_of_its_source_is_refused() {
    // Cut before the channel map, the source's index and its name, then inside the name.
    for (values, tail) in [(5, &b""[..]), (6, b""), (7, b""), (7, b"talsa_input")] {
        let server = FakeServer::start(move |client| {
            client.shake_hands();
            let (_, tag, _) = client.read();
            let mono = SampleSpec { format: 5, channels: 1, rate: 16_000 };
            let reply = fake::record_reply(CHANNEL, FRAGMENT, mono, &[0]);
            client.reply_then(tag, &reply[..values], tail);
            client.hung_up()
        });
        let refused = RecordStream::open_at(server.socket(), MICROPHONE, DEADLINE, ignore, drop);
        let what = "the audio server's CREATE_RECORD_STREAM";
        let detail = "the payload ends inside a value".to_owned();
        assert_eq!(
            refused.unwrap_err(),
            AudioServerError::Invalid { what, detail },
            "{values} values, then {} bytes",
            tail.len()
        );
        assert!(server.finish(), "and the connection closed");
    }
}

#[test]
fn a_reply_with_another_sample_spec_is_refused() {
    let server = FakeServer::start(|client| {
        client.shake_hands();
        let (_, tag, _) = client.read();
        let stereo = SampleSpec { format: 3, channels: 2, rate: 44_100 };
        client.reply(tag, &fake::record_reply(CHANNEL, FRAGMENT, stereo, &[1, 2]));
        client.hung_up()
    });
    let refused = RecordStream::open_at(server.socket(), MICROPHONE, DEADLINE, ignore, drop);
    assert_eq!(
        refused.unwrap_err(),
        AudioServerError::Invalid {
            what: "the audio server's CREATE_RECORD_STREAM",
            detail: "the server answered another sample spec than the one asked".to_owned(),
        },
        "the frames would be read as the spec asked for"
    );
    assert!(server.finish(), "and the connection closed, which ends the stream on the server");
}
