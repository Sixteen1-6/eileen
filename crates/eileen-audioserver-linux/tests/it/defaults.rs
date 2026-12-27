//! A watch on the server's default devices against a fake server: what the client asks for, which
//! events have it ask again, what its reader is told and in what order, and how the watch ends.
//!
//! A server's script knows the watch has taken an answer once the watch asks again, which it does
//! only after it has left that answer for its reader. So a test that looks for what a reader is
//! told, or not told, has the script send one more event and read the request it brings first.

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

use eileen_audioserver_linux::packet::{self, GET_SERVER_INFO, RECORD_STREAM_MOVED, SUBSCRIBE};
use eileen_audioserver_linux::packet::{NO_TAG, SUBSCRIBE_EVENT};
use eileen_audioserver_linux::tagstruct::{SampleSpec, Value};
use eileen_audioserver_linux::{AudioServerError, Defaults, DefaultsWatch};
use eileen_platform::Deadline;
use eileen_stdx::clock::{self, Clock};

use crate::fake::{Client, FakeServer};

/// A deadline no call to a fake server comes near.
const DEADLINE: Deadline = Deadline::after(Duration::from_secs(5));

/// A look at what is there already.
const NOW: Deadline = Deadline::after(Duration::ZERO);

/// How long a script waits for its test, so a test that has failed does not hang on it.
const WAIT: Duration = Duration::from_secs(10);

/// `PA_SUBSCRIPTION_EVENT_SERVER | PA_SUBSCRIPTION_EVENT_CHANGE`: the server's own facility
/// changed, the one event the watch asks for.
const SERVER_CHANGED: u32 = 0x17;

/// `PA_INVALID_INDEX`, the index of that event.
const NO_INDEX: u32 = u32::MAX;

/// The devices the fake's defaults move between.
const SPEAKERS: &str = "alsa_output.pci-0000_00_1f.3.analog-stereo";
const HEADSET: &str = "alsa_output.usb-headset.analog-stereo";
const DOCK: &str = "alsa_output.usb-dock.analog-stereo";
const MICROPHONE: &str = "alsa_input.pci-0000_00_1f.3.analog-stereo";
const HEADSET_MICROPHONE: &str = "alsa_input.usb-headset.mono-fallback";

fn defaults(sink: &str, source: &str) -> Defaults {
    Defaults { sink: Some(sink.to_owned()), source: Some(source.to_owned()) }
}

/// Sends the event of the server's change.
fn change(client: &mut Client) {
    client.event(SUBSCRIBE_EVENT, &[Value::U32(SERVER_CHANGED), Value::U32(NO_INDEX)]);
}

/// Reads the client's request for the server's information and gives its tag.
fn asked(client: &mut Client) -> u32 {
    let (command, tag, values) = client.read();
    assert_eq!((command, values), (GET_SERVER_INFO, Vec::new()), "the defaults are asked for");
    tag
}

/// Answers the request `tag` with the default `sink` and `source`, as `PulseAudio` 17.0 writes
/// the reply at version 35.
fn answer(client: &mut Client, tag: u32, sink: &str, source: &str) {
    let text = |text: &str| Value::String(Some(text.to_owned()));
    let values = [
        text("pulseaudio"),
        text("17.0"),
        text("eileen"),
        text("ubuntu"),
        Value::SampleSpec(SampleSpec { format: 3, channels: 2, rate: 44_100 }),
        text(sink),
        text(source),
        Value::U32(0x1234),
        Value::ChannelMap(vec![1, 2]),
    ];
    client.reply(tag, &values);
}

/// Shakes hands, takes the subscription, and answers the first request with the speakers and the
/// microphone. Gives what the subscription asked for.
fn subscribed(client: &mut Client) -> Vec<Value> {
    client.shake_hands();
    let (command, tag, values) = client.read();
    assert_eq!(command, SUBSCRIBE, "subscribed after the handshake, before the first request");
    client.reply(tag, &[]);
    let first = asked(client);
    answer(client, first, SPEAKERS, MICROPHONE);
    values
}

/// Two channels of one place, for a script to say it has come to a point and wait there until
/// its test has looked.
struct Pause {
    reached: SyncSender<()>,
    resumed: Receiver<()>,
}

/// The test's half of a [`Pause`].
struct Script {
    reached: Receiver<()>,
    resumed: SyncSender<()>,
}

fn pause() -> (Pause, Script) {
    let (reached, at) = sync_channel(1);
    let (resume, resumed) = sync_channel(1);
    (Pause { reached, resumed }, Script { reached: at, resumed: resume })
}

impl Pause {
    /// Says the script has come here and waits until the test has looked.
    fn wait(&self) {
        self.reached.send(()).unwrap();
        self.resumed.recv_timeout(WAIT).unwrap();
    }
}

impl Script {
    /// Waits until the script has come to its pause.
    fn reached(&self) {
        self.reached.recv_timeout(WAIT).unwrap();
    }

    /// Lets the script go on.
    fn resume(&self) {
        self.resumed.send(()).unwrap();
    }
}

/// Waits for what the watch tells next, and holds it to come when it is there, not when the
/// deadline runs out, since a reader that nothing woke would still find it then.
fn told(watch: &mut DefaultsWatch) -> Result<Option<Defaults>, AudioServerError> {
    let started = clock::system().mono().0;
    let told = watch.changed(DEADLINE);
    let waited = Duration::from_nanos(clock::system().mono().0 - started);
    assert!(waited < DEADLINE.budget() / 2, "woken, not timed out: {waited:?} for {told:?}");
    told
}

/// The end of a watch whose server hung up.
fn assert_ended(end: &Result<Option<Defaults>, AudioServerError>, case: &str) {
    assert!(
        matches!(end, Err(AudioServerError::Io { what: "the audio server's default devices", .. })),
        "{case}: {end:?}"
    );
}

#[test]
fn a_new_default_sink_is_reported_once_with_its_new_name() {
    let (paused, script) = pause();
    let server = FakeServer::start(move |client| {
        let mask = subscribed(client);
        change(client);
        let tag = asked(client);
        answer(client, tag, HEADSET, MICROPHONE);
        // A second event of the same change, as PulseAudio sends one for the configured default
        // and one for the default itself.
        change(client);
        let tag = asked(client);
        answer(client, tag, HEADSET, MICROPHONE);
        change(client);
        let _tag = asked(client);
        paused.wait();
        mask
    });
    let mut watch = DefaultsWatch::open_at(server.socket(), DEADLINE).unwrap();
    assert_eq!(watch.defaults(), &defaults(SPEAKERS, MICROPHONE), "the defaults at the open");
    let headset = defaults(HEADSET, MICROPHONE);
    assert_eq!(told(&mut watch), Ok(Some(headset.clone())), "the new sink, by name");
    assert_eq!(watch.defaults(), &headset, "which the reader knows from then on");
    script.reached();
    assert_eq!(watch.changed(NOW), Ok(None), "once, though the server said it twice");
    script.resume();
    let mask = server.finish();
    assert_eq!(mask, [Value::U32(0x80)], "PA_SUBSCRIPTION_MASK_SERVER and no other facility");
}

#[test]
fn a_server_change_that_renames_no_default_reports_nothing() {
    let (paused, script) = pause();
    let server = FakeServer::start(move |client| {
        let _mask = subscribed(client);
        change(client);
        let tag = asked(client);
        answer(client, tag, SPEAKERS, MICROPHONE);
        change(client);
        let tag = asked(client);
        paused.wait();
        answer(client, tag, SPEAKERS, HEADSET_MICROPHONE);
        client.hung_up()
    });
    let mut watch = DefaultsWatch::open_at(server.socket(), DEADLINE).unwrap();
    script.reached();
    assert_eq!(watch.changed(NOW), Ok(None), "the same two names again");
    script.resume();
    let source = defaults(SPEAKERS, HEADSET_MICROPHONE);
    assert_eq!(told(&mut watch), Ok(Some(source)), "then a new source, the sink kept");
    drop(watch);
    assert!(server.finish(), "and the connection closed");
}

#[test]
fn two_changes_before_a_read_leave_only_the_newest() {
    let (paused, script) = pause();
    let server = FakeServer::start(move |client| {
        let _mask = subscribed(client);
        for sink in [HEADSET, DOCK] {
            change(client);
            let tag = asked(client);
            answer(client, tag, sink, MICROPHONE);
        }
        change(client);
        let tag = asked(client);
        paused.wait();
        // Back to the first, and to the one the reader knows, before it reads again.
        answer(client, tag, SPEAKERS, MICROPHONE);
        change(client);
        let tag = asked(client);
        answer(client, tag, DOCK, MICROPHONE);
        change(client);
        let _tag = asked(client);
        paused.wait();
    });
    let mut watch = DefaultsWatch::open_at(server.socket(), DEADLINE).unwrap();
    script.reached();
    let dock = defaults(DOCK, MICROPHONE);
    assert_eq!(watch.changed(NOW), Ok(Some(dock)), "the newest sink, the one between skipped");
    assert_eq!(watch.changed(NOW), Ok(None), "and nothing kept behind it");
    script.resume();
    script.reached();
    assert_eq!(watch.changed(NOW), Ok(None), "nor a change undone before the reader looked");
    script.resume();
    server.finish();
}

#[test]
fn a_change_before_the_answer_is_asked_for_again() {
    let server = FakeServer::start(|client| {
        let _mask = subscribed(client);
        change(client);
        let tag = asked(client);
        // Sent before the answer, which has the names from before it, and no event after, as
        // pipewire-pulse leaves out one that it has a like of still to send.
        change(client);
        answer(client, tag, SPEAKERS, MICROPHONE);
        let tag = asked(client);
        answer(client, tag, HEADSET, MICROPHONE);
        client.hung_up()
    });
    let mut watch = DefaultsWatch::open_at(server.socket(), DEADLINE).unwrap();
    let headset = defaults(HEADSET, MICROPHONE);
    assert_eq!(told(&mut watch), Ok(Some(headset)), "the names from after the change");
    drop(watch);
    assert!(server.finish(), "and asked no more");
}

/// The same while the watch is opening: it opens with the older names, and no event comes after to
/// correct them.
#[test]
fn a_change_before_the_first_answer_is_asked_for_again() {
    let server = FakeServer::start(|client| {
        client.shake_hands();
        let (command, tag, _) = client.read();
        assert_eq!(command, SUBSCRIBE, "subscribed before the first request");
        client.reply(tag, &[]);
        let tag = asked(client);
        change(client);
        answer(client, tag, SPEAKERS, MICROPHONE);
        let tag = asked(client);
        answer(client, tag, HEADSET, MICROPHONE);
        client.hung_up()
    });
    let mut watch = DefaultsWatch::open_at(server.socket(), DEADLINE).unwrap();
    assert_eq!(watch.defaults(), &defaults(SPEAKERS, MICROPHONE), "the first answer's names");
    let headset = defaults(HEADSET, MICROPHONE);
    assert_eq!(told(&mut watch), Ok(Some(headset)), "then those from after the change");
    drop(watch);
    assert!(server.finish(), "and asked no more");
}

#[test]
fn other_events_and_frames_are_skipped() {
    let server = FakeServer::start(|client| {
        let _mask = subscribed(client);
        let others = [
            (0x10, "a sink changed"),
            (0x01, "a source came"),
            (0x07, "the server's facility, as if it were new"),
            (0x27, "or removed"),
            (0x37, "or of a type unknown"),
            (0x1F, "a facility unknown"),
        ];
        for (event, _) in others {
            client.event(SUBSCRIBE_EVENT, &[Value::U32(event), Value::U32(3)]);
        }
        // An event that does not read, another command with the change's word, and audio.
        client.event(SUBSCRIBE_EVENT, &[Value::String(None)]);
        client.event(RECORD_STREAM_MOVED, &[Value::U32(SERVER_CHANGED), Value::U32(NO_INDEX)]);
        client.audio(4, &[0; 8]);
        client.send(&packet::command(99, NO_TAG, &[]).unwrap());
        change(client);
        let tag = asked(client);
        answer(client, tag, HEADSET, MICROPHONE);
        client.read_or_end()
    });
    let mut watch = DefaultsWatch::open_at(server.socket(), DEADLINE).unwrap();
    let headset = defaults(HEADSET, MICROPHONE);
    assert_eq!(told(&mut watch), Ok(Some(headset)), "the server's own change, past them");
    drop(watch);
    assert_eq!(server.finish(), None, "asked for once, and none of the others brought a request");
}

#[test]
fn the_connections_end_ends_the_watch() {
    let server = FakeServer::start(|client| {
        let _mask = subscribed(client);
        change(client);
        let tag = asked(client);
        answer(client, tag, HEADSET, MICROPHONE);
    });
    let mut watch = DefaultsWatch::open_at(server.socket(), DEADLINE).unwrap();
    let headset = defaults(HEADSET, MICROPHONE);
    assert_eq!(told(&mut watch), Ok(Some(headset)), "a change before the end is told");
    assert_ended(&told(&mut watch), "then the end, typed");
    assert_ended(&told(&mut watch), "which stays the answer");
    server.finish();

    let server = FakeServer::start(|client| {
        let _mask = subscribed(client);
        // The descriptor of a packet of 4 GiB less a byte, over the codec's cap.
        client.send(&[u32::MAX, u32::MAX, 0, 0, 0].map(u32::to_be_bytes).concat());
        client.hung_up()
    });
    let mut watch = DefaultsWatch::open_at(server.socket(), DEADLINE).unwrap();
    let refused = told(&mut watch).unwrap_err();
    let what = "the audio server's default devices";
    assert!(
        matches!(&refused, AudioServerError::Invalid { what: of, .. } if *of == what),
        "a frame the client refuses ends it too: {refused:?}"
    );
    assert!(server.finish(), "the connection closed with it, the watch still held");
}

#[test]
fn a_dropped_watch_closes_its_connection() {
    let server = FakeServer::start(|client| {
        let _mask = subscribed(client);
        client.read_or_end()
    });
    let watch = DefaultsWatch::open_at(server.socket(), DEADLINE).unwrap();
    drop(watch);
    assert_eq!(server.finish(), None, "which ends its subscription, with nothing more sent");
}

#[test]
fn a_subscription_refused_or_unanswered_fails_the_open() {
    let server = FakeServer::start(|client| {
        client.shake_hands();
        let (_, tag, _) = client.read();
        // PA_ERR_ACCESS.
        client.error(tag, 1);
        client.hung_up()
    });
    let refused = DefaultsWatch::open_at(server.socket(), DEADLINE).unwrap_err();
    let what = "the audio server's SUBSCRIBE";
    assert_eq!(refused, AudioServerError::Refused { what, reason: "access denied" }, "refused");
    assert!(server.finish(), "and the connection closed");

    let server = FakeServer::start(|client| {
        client.shake_hands();
        let (command, _, _) = client.read();
        (command, client.hung_up())
    });
    let deadline = Duration::from_millis(300);
    let started = clock::system().mono().0;
    let late = DefaultsWatch::open_at(server.socket(), Deadline::after(deadline)).unwrap_err();
    let waited = Duration::from_nanos(clock::system().mono().0 - started);
    let call = "watching the audio server's default devices";
    assert_eq!(late, AudioServerError::DeadlineExceeded { call }, "late at its deadline");
    assert!(waited >= deadline && waited < deadline * 5, "answered at the deadline: {waited:?}");
    assert_eq!(server.finish(), (SUBSCRIBE, true), "the client gave up and closed");
}
