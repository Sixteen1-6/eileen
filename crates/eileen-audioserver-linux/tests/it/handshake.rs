//! The handshake against a fake server: what the client sends, which replies it takes, and how
//! it fails within its deadline.

use std::time::Duration;

use eileen_audioserver_linux::packet::{self, AUTH, MAX_FRAME, NO_TAG, SET_CLIENT_NAME};
use eileen_audioserver_linux::tagstruct::Value;
use eileen_audioserver_linux::{AudioServer, AudioServerError};
use eileen_platform::{Deadline, PlatformError};
use eileen_stdx::clock::{self, Clock};

use crate::fake::{Client, FakeServer, Stale};

/// A deadline no handshake with a fake server comes near.
const DEADLINE: Deadline = Deadline::after(Duration::from_secs(5));

/// `PulseAudio`'s `PA_COMMAND_SUBSCRIBE_EVENT`, which the server sends unasked.
const SUBSCRIBE_EVENT: u32 = 66;

/// A descriptor of the five words `words`.
fn descriptor(words: [u32; 5]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_be_bytes()).collect()
}

/// Reads the client's `AUTH`, checks its tag, and gives its values.
fn read_auth(client: &mut Client) -> Vec<Value> {
    let (command, tag, values) = client.read();
    assert_eq!((command, tag), (AUTH, 0), "AUTH comes first, with the first tag");
    values
}

/// Reads the client's `SET_CLIENT_NAME`, checks its tag, and gives its values.
fn read_name(client: &mut Client) -> Vec<Value> {
    let (command, tag, values) = client.read();
    assert_eq!((command, tag), (SET_CLIENT_NAME, 1), "SET_CLIENT_NAME comes second");
    values
}

/// Nanoseconds of monotonic time, for how long a call took.
fn now() -> u64 {
    clock::system().mono().0
}

#[test]
fn the_handshake_offers_no_shared_memory_a_zero_cookie_and_eileens_name_alone() {
    let server = FakeServer::start(|client| {
        let auth = read_auth(client);
        client.reply(0, &[Value::U32(35)]);
        let name = read_name(client);
        client.reply(1, &[Value::U32(7)]);
        (auth, name, client.hung_up())
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    assert_eq!((audio.version(), audio.client_index()), (35, 7), "what the server answered");
    drop(audio);
    let (auth, name, hung_up) = server.finish();
    assert_eq!(
        auth,
        [Value::U32(35), Value::Arbitrary(vec![0; 256])],
        "version 35 with neither the shared-memory nor the memfd flag, and 256 zero bytes"
    );
    let [Value::Proplist(properties)] = name.as_slice() else {
        panic!("one property list: {name:?}")
    };
    assert_eq!(properties.text("application.name"), Some("Eileen"), "the client's name");
    assert_eq!(properties.entries().len(), 1, "and nothing else: no media.role to duck for");
    assert!(hung_up, "dropping the client closes its socket");
}

#[test]
fn a_server_that_never_answers_is_late_at_the_deadline_and_hung_up_on() {
    let server = FakeServer::start(|client| {
        let _auth = read_auth(client);
        client.hung_up()
    });
    let deadline = Duration::from_millis(300);
    let started = now();
    let late = AudioServer::connect_to(server.socket(), Deadline::after(deadline)).unwrap_err();
    let waited = Duration::from_nanos(now() - started);
    assert_eq!(late, AudioServerError::DeadlineExceeded { call: "connecting to the audio server" });
    assert!(waited >= deadline && waited < deadline * 5, "answered at the deadline: {waited:?}");
    assert!(server.finish(), "the client gave up and closed its socket");
}

#[test]
fn replies_to_other_tags_events_and_audio_are_dropped() {
    let server = FakeServer::start(|client| {
        let _auth = read_auth(client);
        // A version too old to accept, so a client that took this reply would fail.
        client.reply(5, &[Value::U32(9)]);
        let event = [Value::U32(0), Value::U32(3)];
        client.send(&packet::command(SUBSCRIBE_EVENT, NO_TAG, &event).unwrap());
        let mut audio = descriptor([4, 0, 0, 0, 0]);
        audio.extend([1, 2, 3, 4]);
        client.send(&audio);
        client.reply(0, &[Value::U32(35)]);
        let _name = read_name(client);
        // A late second reply to AUTH, whose tag is answered already.
        client.reply(0, &[Value::U32(99)]);
        client.reply(1, &[Value::U32(7)]);
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    assert_eq!((audio.version(), audio.client_index()), (35, 7), "only the tagged replies");
    drop(audio);
    server.finish();
}

#[test]
fn an_oversize_frame_is_refused_at_its_descriptor() {
    let server = FakeServer::start(|client| {
        let _auth = read_auth(client);
        client.send(&descriptor([MAX_FRAME + 1, u32::MAX, 0, 0, 0]));
        client.hung_up()
    });
    let started = now();
    let refused = AudioServer::connect_to(server.socket(), DEADLINE).unwrap_err();
    let waited = Duration::from_nanos(now() - started);
    assert_eq!(
        refused,
        AudioServerError::Invalid {
            what: "the audio server's AUTH",
            detail: "a frame of 4194305 bytes, over the cap of 4 MiB".to_owned(),
        },
        "refused before a byte of it is read"
    );
    assert!(waited < DEADLINE.budget() / 2, "at once, not at the deadline: {waited:?}");
    assert!(server.finish(), "and the connection closed, out of step after such a frame");
}

#[test]
fn an_error_reply_answers_its_code() {
    let server = FakeServer::start(|client| {
        let _auth = read_auth(client);
        // PA_ERR_ACCESS: `PulseAudio`'s answer to a client it does not let in.
        client.error(0, 1);
        client.hung_up()
    });
    let refused = AudioServer::connect_to(server.socket(), DEADLINE).unwrap_err();
    let expected =
        AudioServerError::Refused { what: "the audio server's AUTH", reason: "access denied" };
    assert_eq!(refused, expected, "PA_ERR_ACCESS");
    assert_eq!(
        PlatformError::from(refused),
        PlatformError::Refused { what: "the audio server's AUTH", reason: "access denied" },
        "and its twin for the traits"
    );
    assert!(server.finish(), "the connection closed");
}

#[test]
fn a_server_older_than_version_13_is_refused_before_its_name_is_sent() {
    let server = FakeServer::start(|client| {
        let _auth = read_auth(client);
        client.reply(0, &[Value::U32(12)]);
        client.hung_up()
    });
    let refused = AudioServer::connect_to(server.socket(), DEADLINE).unwrap_err();
    assert!(
        matches!(refused, AudioServerError::Refused { what: "the audio server's AUTH", .. }),
        "too old to take a property list: {refused:?}"
    );
    assert!(server.finish(), "closed with nothing more sent");
}

#[test]
fn a_server_of_version_13_the_oldest_taken_is_given_the_name() {
    let server = FakeServer::start(|client| {
        let _auth = read_auth(client);
        client.reply(0, &[Value::U32(13)]);
        let _name = read_name(client);
        client.reply(1, &[Value::U32(3)]);
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    assert_eq!((audio.version(), audio.client_index()), (13, 3), "version 13 is spoken to");
    drop(audio);
    server.finish();
}

#[test]
fn the_flags_above_auths_version_are_not_the_version() {
    let server = FakeServer::start(|client| {
        let _auth = read_auth(client);
        // Version 35 with the shared-memory and memfd flags (bits 31 and 30) set.
        client.reply(0, &[Value::U32(0xC000_0023)]);
        let _name = read_name(client);
        client.reply(1, &[Value::U32(7)]);
    });
    let audio = AudioServer::connect_to(server.socket(), DEADLINE).unwrap();
    assert_eq!(audio.version(), 35, "the low 16 bits alone");
    drop(audio);
    server.finish();
}

#[test]
fn a_reply_with_bytes_after_its_last_value_is_invalid() {
    let server = FakeServer::start(|client| {
        let _auth = read_auth(client);
        client.reply(0, &[Value::U32(35), Value::U32(0)]);
        client.hung_up()
    });
    let refused = AudioServer::connect_to(server.socket(), DEADLINE).unwrap_err();
    assert_eq!(
        refused,
        AudioServerError::Invalid {
            what: "the audio server's AUTH",
            detail: "bytes left after the last value".to_owned(),
        },
        "a reply is read in full"
    );
    assert!(server.finish(), "and the connection closed");
}

#[test]
fn a_socket_file_with_no_server_behind_it_is_unavailable() {
    let stale = Stale::new();
    let refused = AudioServer::connect_to(stale.socket(), DEADLINE).unwrap_err();
    assert_eq!(refused, AudioServerError::Unavailable { what: "the audio server" }, "refused");
}

#[test]
fn no_server_at_the_socket_is_unavailable() {
    let missing = std::env::temp_dir().join(format!("eileen-pulse-none-{}", std::process::id()));
    let absent = AudioServer::connect_to(&missing.join("native"), DEADLINE).unwrap_err();
    assert_eq!(absent, AudioServerError::Unavailable { what: "the audio server" }, "no socket");
}
