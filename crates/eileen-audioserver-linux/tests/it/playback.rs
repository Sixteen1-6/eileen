//! A playback stream against a fake server: what the client asks for, when and how much it fills,
//! what its trouble callback hears, and how the stream ends.

use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::Duration;

use eileen_audioserver_linux::packet::{CORK_PLAYBACK_STREAM, CREATE_PLAYBACK_STREAM, REQUEST};
use eileen_audioserver_linux::packet::{DELETE_PLAYBACK_STREAM, PLAYBACK_STREAM_KILLED};
use eileen_audioserver_linux::packet::{PLAYBACK_STREAM_MOVED, PLAYBACK_STREAM_SUSPENDED};
use eileen_audioserver_linux::packet::{STARTED, UNDERFLOW};
use eileen_audioserver_linux::tagstruct::{SampleSpec, Value};
use eileen_audioserver_linux::{
    AudioServerError, Channels, PlaybackSpec, PlaybackStream, Rate, STOP_WITHIN, Trouble,
};
use eileen_platform::Deadline;
use eileen_stdx::clock::{self, Clock};

use crate::fake::{self, Client, FakeServer, Sent};

/// A deadline no call to a fake server comes near.
const DEADLINE: Deadline = Deadline::after(Duration::from_secs(5));

/// How long a test waits for what the stream's thread hands it.
const WAIT: Duration = Duration::from_secs(5);

/// The channel the fake gives the stream: not 0, so a client that took one for granted would
/// answer another stream's requests.
const CHANNEL: u32 = 3;

/// Another stream's channel on the same connection.
const OTHER: u32 = 7;

/// The target length the client asks for at 48 kHz stereo: 20 ms, 960 frames of 8 bytes.
const TARGET: u32 = 7680;

/// The target length the fake answers: 15 ms, as `PulseAudio` leaves it once latency adjusting
/// gives 5 ms of the 20 to the sink. The client's buffer is as large.
const TLENGTH: u32 = 5760;

/// A second of float32le at 48 kHz stereo, in bytes: the most a stream owes the server.
const SECOND: usize = 384_000;

/// What a stream's callbacks hand the test: how many samples each fill took, and each trouble.
struct Heard {
    filled: Receiver<usize>,
    trouble: Receiver<Trouble>,
}

impl Heard {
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

/// A fill that takes nothing.
fn silence(samples: &mut [f32]) {
    samples.fill(0.0);
}

/// Opens `spec` on `server`'s socket, with a fill that counts up from 0, one for each sample,
/// and callbacks that hand what they do to the test.
fn open<T: Send + 'static>(server: &FakeServer<T>, spec: PlaybackSpec) -> (PlaybackStream, Heard) {
    // Room for every fill of a second's request, a buffer at a time, before the test reads them.
    let (fills, filled) = sync_channel(256);
    let (troubles, trouble) = sync_channel(64);
    let mut next = 0.0;
    let fill = move |samples: &mut [f32]| {
        for sample in samples.iter_mut() {
            *sample = next;
            next += 1.0;
        }
        fills.send(samples.len()).unwrap();
    };
    let on_trouble = move |heard| troubles.send(heard).unwrap();
    let stream = PlaybackStream::open_at(server.socket(), spec, DEADLINE, fill, on_trouble);
    (stream.unwrap(), Heard { filled, trouble })
}

/// Shakes hands, creates the stream on [`CHANNEL`] with a first request of `missing` bytes, and
/// takes the play: the audio asked for, then the uncork, which it answers. Gives the audio.
///
/// With `early` bytes, the fake asks for them while the stream is still corked, after another
/// stream's request, and then suspends the stream, which the test hears before it plays: the
/// audio before the uncork is then `missing` and `early` together.
fn open_and_play(client: &mut Client, missing: u32, early: Option<u32>) -> Vec<Vec<u8>> {
    client.shake_hands();
    let _create = client.create_playback(CHANNEL, missing, TLENGTH);
    if let Some(early) = early {
        client.event(REQUEST, &[Value::U32(OTHER), Value::U32(64)]);
        client.event(REQUEST, &[Value::U32(CHANNEL), Value::U32(early)]);
        client.event(PLAYBACK_STREAM_SUSPENDED, &[Value::U32(CHANNEL), Value::Bool(true)]);
    }
    let owed = missing + early.unwrap_or(0);
    let first = client.audio_until(CHANNEL, usize::try_from(owed).unwrap());
    let (command, tag, values) = client.read();
    assert_eq!(command, CORK_PLAYBACK_STREAM, "a play is an uncork, after the first request");
    assert_eq!(values, [Value::U32(CHANNEL), Value::Bool(false)], "of the stream's channel");
    client.reply(tag, &[]);
    first
}

/// Answers the stream's delete, then whether the client closes its end.
fn deleted_then_hung_up(client: &mut Client) -> bool {
    let (command, tag, values) = client.read();
    assert_eq!((command, values), (DELETE_PLAYBACK_STREAM, vec![Value::U32(CHANNEL)]), "deleted");
    client.reply(tag, &[]);
    client.hung_up()
}

/// The float32le samples of `frames`, in order.
fn samples(frames: &[Vec<u8>]) -> Vec<f32> {
    let bytes: Vec<u8> = frames.concat();
    bytes.as_chunks::<4>().0.iter().map(|word| f32::from_le_bytes(*word)).collect()
}

/// `PLAYBACK_STREAM_MOVED`'s values for the stream on `channel`, moved to a sink that is
/// `suspended` or not, as `PulseAudio` 17.0 writes them at version 35.
fn moved(channel: u32, suspended: bool) -> Vec<Value> {
    let sink = Value::String(Some("bluez_output.headset".to_owned()));
    let buffer = [4 * 1024 * 1024, TLENGTH, TLENGTH - TLENGTH / 4, TLENGTH / 4].map(Value::U32);
    [Value::U32(channel), Value::U32(9), sink, Value::Bool(suspended)]
        .into_iter()
        .chain(buffer)
        .chain([Value::Usec(5_000)])
        .collect()
}

#[test]
fn an_opened_stream_stays_corked_until_played() {
    let server = FakeServer::start(|client| {
        client.shake_hands();
        let create = client.create_playback(CHANNEL, TLENGTH, TLENGTH);
        // A request before any play, then a suspension, which the test hears once both are read.
        client.event(REQUEST, &[Value::U32(CHANNEL), Value::U32(1920)]);
        client.event(PLAYBACK_STREAM_SUSPENDED, &[Value::U32(CHANNEL), Value::Bool(true)]);
        // Never played: the next frame is the drop's delete, with no audio or uncork before it.
        let next = client.next_or_end();
        (create, next, client.hung_up())
    });
    let (stream, heard) = open(&server, PlaybackSpec::SPEAKERS);
    assert_eq!(heard.trouble.recv_timeout(WAIT).unwrap(), Trouble::Suspended, "both read");
    drop(stream);
    let (create, next, hung_up) = server.finish();
    let stereo = SampleSpec { format: 5, channels: 2, rate: 48_000 };
    let servers = Value::U32(u32::MAX);
    assert_eq!(
        create[..11],
        [
            Value::SampleSpec(stereo),
            Value::ChannelMap(vec![1, 2]),
            Value::U32(u32::MAX),
            Value::String(None),
            servers.clone(),
            Value::Bool(true),
            Value::U32(TARGET),
            servers.clone(),
            servers,
            Value::U32(0),
            Value::Cvolume(vec![0x1_0000; 2]),
        ],
        "float32le stereo at 48 kHz, the default sink, corked, 20 ms, the rest the server's"
    );
    assert_eq!(create[19], Value::Bool(true), "latency adjusting: the 20 ms is the whole of it");
    let Value::Proplist(properties) = &create[20] else { panic!("the properties: {create:?}") };
    assert_eq!(properties.text("media.name"), Some("Playback"), "the stream's name");
    assert_eq!(properties.text("media.role"), None, "and no role to duck for");
    assert_eq!(create[21], Value::Bool(false), "the volume left to the server");
    assert_eq!(create.len(), 29, "every field to version 21's, as version 35 reads them");
    let Some(Sent::Packet(command, _, values)) = next else { panic!("not a packet: {next:?}") };
    assert_eq!((command, values), (DELETE_PLAYBACK_STREAM, vec![Value::U32(CHANNEL)]), "no play");
    assert!(hung_up, "then closed");
    assert_eq!(heard.filled.try_iter().count(), 0, "and nothing filled");
}

#[test]
fn each_request_is_filled_with_the_bytes_asked() {
    let (done, finished) = sync_channel(1);
    let server = FakeServer::start(move |client| {
        // 1920 bytes asked while corked: owed with the first request, and filled at the play.
        let mut frames = open_and_play(client, TLENGTH, Some(1920));
        let whole = 4 * usize::try_from(TLENGTH).unwrap();
        // The last asks for more than a second, of which a second is owed and no more.
        let requests =
            [(1920, 1920), (1925, 1920), (3, 8), (4 * TLENGTH, whole), (400_000, SECOND)];
        for (asked, due) in requests {
            // Another stream's request first, which is not this stream's to fill.
            client.event(REQUEST, &[Value::U32(OTHER), Value::U32(64)]);
            client.event(REQUEST, &[Value::U32(CHANNEL), Value::U32(asked)]);
            frames.extend(client.audio_until(CHANNEL, due));
        }
        done.send(()).unwrap();
        (frames, deleted_then_hung_up(client))
    });
    let (stream, heard) = open(&server, PlaybackSpec::SPEAKERS);
    assert_eq!(heard.trouble.recv_timeout(WAIT).unwrap(), Trouble::Suspended, "asked while corked");
    stream.play(DEADLINE).unwrap();
    finished.recv_timeout(WAIT).unwrap();
    drop(stream);
    let (frames, hung_up) = server.finish();
    let sizes: Vec<usize> = frames.iter().map(Vec::len).collect();
    let mut due = vec![5760, 1920, 1920, 1920, 8, 5760, 5760, 5760, 5760];
    due.extend([5760; SECOND / 5760]);
    due.push(SECOND % 5760);
    assert_eq!(
        sizes, due,
        "the first request and the one asked while corked; each after it in whole sample frames, \
         5 bytes of 1925 carried to the 3 asked next; a request past the buffer a buffer at a \
         time; and of one past a second, a second"
    );
    let samples = samples(&frames);
    let counted: Vec<f32> =
        std::iter::successors(Some(0.0), |n| Some(n + 1.0)).take(104_642).collect();
    assert_eq!(samples, counted, "every sample filled, once each, in order");
    assert_eq!(heard.filled.try_iter().sum::<usize>(), samples.len(), "and no more filled");
    assert!(hung_up, "deleted, then closed");
}

#[test]
fn underflow_and_started_are_reported() {
    let server = FakeServer::start(|client| {
        let _first = open_and_play(client, TLENGTH, None);
        client.event(STARTED, &[Value::U32(OTHER)]);
        client.event(STARTED, &[Value::U32(CHANNEL)]);
        client.event(UNDERFLOW, &[Value::U32(OTHER), Value::S64(0)]);
        // From version 23, the offset the sink ran dry at.
        client.event(UNDERFLOW, &[Value::U32(CHANNEL), Value::S64(5760)]);
        client.event(STARTED, &[Value::U32(CHANNEL)]);
        client.event(PLAYBACK_STREAM_KILLED, &[Value::U32(CHANNEL)]);
        client.read_or_end()
    });
    let (stream, heard) = open(&server, PlaybackSpec::SPEAKERS);
    stream.play(DEADLINE).unwrap();
    assert_eq!(
        heard.troubles_to_the_end(),
        [Trouble::Started, Trouble::Underflow, Trouble::Started, Trouble::Killed],
        "its own start, underflow and start again, not the other stream's, and the kill"
    );
    drop(stream);
    assert!(server.finish().is_none(), "the connection closed with nothing more sent");
}

#[test]
fn a_killed_or_moved_stream_says_so() {
    let server = FakeServer::start(|client| {
        let _first = open_and_play(client, TLENGTH, None);
        client.event(PLAYBACK_STREAM_MOVED, &moved(OTHER, false));
        client.event(PLAYBACK_STREAM_MOVED, &moved(CHANNEL, false));
        client.event(PLAYBACK_STREAM_SUSPENDED, &[Value::U32(OTHER), Value::Bool(true)]);
        client.event(PLAYBACK_STREAM_SUSPENDED, &[Value::U32(CHANNEL), Value::Bool(true)]);
        client.event(PLAYBACK_STREAM_SUSPENDED, &[Value::U32(CHANNEL), Value::Bool(false)]);
        // Moved to a sink suspended already, for which no suspension comes.
        client.event(PLAYBACK_STREAM_MOVED, &moved(CHANNEL, true));
        client.event(PLAYBACK_STREAM_KILLED, &[Value::U32(OTHER)]);
        client.event(PLAYBACK_STREAM_KILLED, &[Value::U32(CHANNEL)]);
        // Killed, the stream is gone on the server: nothing is deleted.
        client.read_or_end()
    });
    let (stream, heard) = open(&server, PlaybackSpec::SPEAKERS);
    stream.play(DEADLINE).unwrap();
    assert_eq!(
        heard.troubles_to_the_end(),
        [Trouble::Moved, Trouble::Suspended, Trouble::Moved, Trouble::Suspended, Trouble::Killed],
        "its own events alone, a resume not reported, a move to a suspended sink a suspension \
         too, and nothing after the kill"
    );
    drop(stream);
    assert!(server.finish().is_none(), "the connection closed with nothing more sent");
    // A server that goes away mid-stream.
    let server = FakeServer::start(|client| {
        let _first = open_and_play(client, TLENGTH, None);
    });
    let (stream, heard) = open(&server, PlaybackSpec::SPEAKERS);
    stream.play(DEADLINE).unwrap();
    assert_eq!(heard.troubles_to_the_end(), [Trouble::Ended], "the connection's end");
    drop(stream);
    server.finish();
}

#[test]
fn a_dropped_stream_is_deleted_within_its_bound() {
    let server = FakeServer::start(|client| {
        let _first = open_and_play(client, TLENGTH, None);
        let deleted = client.read_or_end();
        if let Some((_, tag, _)) = &deleted {
            client.reply(*tag, &[]);
        }
        (deleted, client.hung_up())
    });
    let (stream, _heard) = open(&server, PlaybackSpec::SPEAKERS);
    stream.play(DEADLINE).unwrap();
    drop(stream);
    let (deleted, hung_up) = server.finish();
    let (command, _, values) = deleted.expect("the delete came before the connection closed");
    assert_eq!((command, values), (DELETE_PLAYBACK_STREAM, vec![Value::U32(CHANNEL)]), "deleted");
    assert!(hung_up, "and the connection closed after the reply");
    // A server that reads the delete and never answers it.
    let server = FakeServer::start(|client| {
        let _first = open_and_play(client, TLENGTH, None);
        let (command, _, _) = client.read();
        (command, client.hung_up())
    });
    let (stream, _heard) = open(&server, PlaybackSpec::SPEAKERS);
    stream.play(DEADLINE).unwrap();
    let started = clock::system().mono().0;
    drop(stream);
    let waited = Duration::from_nanos(clock::system().mono().0 - started);
    assert!(
        waited >= STOP_WITHIN && waited < STOP_WITHIN * 20,
        "the drop waited for the reply, but no longer than its bound: {waited:?}"
    );
    assert_eq!(server.finish(), (DELETE_PLAYBACK_STREAM, true), "deleted, then closed unanswered");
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
    let spec = PlaybackSpec::SPEAKERS;
    let late =
        PlaybackStream::open_at(server.socket(), spec, Deadline::after(deadline), silence, drop)
            .unwrap_err();
    let waited = Duration::from_nanos(clock::system().mono().0 - started);
    let call = "opening a playback stream on the audio server";
    assert_eq!(late, AudioServerError::DeadlineExceeded { call }, "late at its deadline");
    assert!(waited >= deadline && waited < deadline * 5, "answered at the deadline: {waited:?}");
    assert_eq!(server.finish(), (CREATE_PLAYBACK_STREAM, true), "the client gave up and closed");
}

#[test]
fn a_named_sink_is_asked_for_and_a_nul_refused_before_anything_is_sent() {
    let sink = "alsa_output.usb-headset.analog-stereo";
    let server = FakeServer::start(|client| {
        client.shake_hands();
        let create = client.create_playback(CHANNEL, 1280, 1280);
        let _deleted = deleted_then_hung_up(client);
        create
    });
    let spec =
        PlaybackSpec { sink: Some(sink.to_owned()), rate: Rate::Hz16000, channels: Channels::Mono };
    let (stream, _heard) = open(&server, spec);
    drop(stream);
    let create = server.finish();
    assert_eq!(create[1], Value::ChannelMap(vec![0]), "mono");
    assert_eq!(create[3], Value::String(Some(sink.to_owned())), "by its name");
    assert_eq!(create[6], Value::U32(1280), "20 ms of 16 kHz mono");
    let spec = PlaybackSpec { sink: Some("a\0b".to_owned()), ..PlaybackSpec::SPEAKERS };
    let nowhere = std::path::Path::new("/");
    let refused = PlaybackStream::open_at(nowhere, spec, DEADLINE, silence, drop).unwrap_err();
    assert!(
        matches!(
            refused,
            AudioServerError::Invalid { what: "the audio server's CREATE_PLAYBACK_STREAM", .. }
        ),
        "refused before a connect: {refused:?}"
    );
}

#[test]
fn a_reply_with_another_sample_spec_is_refused() {
    let server = FakeServer::start(|client| {
        client.shake_hands();
        let (_, tag, _) = client.read();
        let other = SampleSpec { format: 3, channels: 2, rate: 44_100 };
        client.reply(tag, &fake::playback_reply(CHANNEL, TLENGTH, TLENGTH, other, &[1, 2]));
        client.hung_up()
    });
    let spec = PlaybackSpec::SPEAKERS;
    let refused = PlaybackStream::open_at(server.socket(), spec, DEADLINE, silence, drop);
    assert_eq!(
        refused.unwrap_err(),
        AudioServerError::Invalid {
            what: "the audio server's CREATE_PLAYBACK_STREAM",
            detail: "the server answered another sample spec than the one asked".to_owned(),
        },
        "the samples would be sent as the spec asked for"
    );
    assert!(server.finish(), "and the connection closed, which ends the stream on the server");
}
