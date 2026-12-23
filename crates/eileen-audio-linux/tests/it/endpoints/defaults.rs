//! The default endpoints of `LinuxAudioEndpoints`, against the fake audio server
//! (`audio_server`), with a bridge on a private bus that these calls never use.

use std::time::Duration;

use eileen_contracts::ids::Personal;
use eileen_dbus_linux::DEFAULT_DEADLINE;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_platform::{AudioEndpoints, Deadline, EndpointInfo, PlatformError, StreamCategory};
use eileen_stdx::clock::{self, Clock};

use super::endpoints_on;
use crate::audio_server::{DUMMY, FakeAudioServer, HEADSET, MONITOR, Machine, SOURCE};

/// The endpoint the fake audio server's device `id` is, named `name`, with `channels` at 48 kHz.
fn endpoint(id: &str, name: &str, channels: u16) -> EndpointInfo {
    let name = Personal::new(name.to_owned());
    EndpointInfo { id: id.to_owned(), name, sample_rate_hz: 48_000, channels }
}

#[test]
fn the_default_capture_is_the_servers_default_source() {
    let audio = FakeAudioServer::answering(HEADSET);
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    for category in [StreamCategory::Speech, StreamCategory::Communications] {
        assert_eq!(
            endpoints.default_capture(category),
            Ok(endpoint(SOURCE, "USB Headset Microphone", 1)),
            "the microphone, by its name and description, in mono, whatever the category: \
             {category:?}"
        );
    }
}

#[test]
fn the_loopback_is_the_default_sinks_monitor() {
    let audio = FakeAudioServer::answering(HEADSET);
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    assert_eq!(
        endpoints.default_render_loopback(),
        Ok(endpoint(MONITOR, "Monitor of USB Headset", 2)),
        "the source that records what the default sink plays, in stereo, not the microphone"
    );
}

#[test]
fn a_device_with_no_description_is_named_by_its_name() {
    let audio = FakeAudioServer::answering(Machine { described: false, ..HEADSET });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        Ok(endpoint(SOURCE, SOURCE, 1)),
        "the microphone's name, for want of a description"
    );
    assert_eq!(
        endpoints.default_render_loopback(),
        Ok(endpoint(MONITOR, MONITOR, 2)),
        "and the monitor's"
    );
}

#[test]
fn a_server_with_no_defaults_answers_not_found() {
    let audio = FakeAudioServer::answering(Machine { sink: None, source: None, ..HEADSET });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        Err(PlatformError::NotFound { what: "default capture endpoint" }),
        "as on a machine with no microphone"
    );
    assert_eq!(
        endpoints.default_render_loopback(),
        Err(PlatformError::NotFound { what: "default render loopback" }),
        "or no speakers"
    );
}

#[test]
fn a_default_source_that_is_a_monitor_is_no_microphone() {
    // What PulseAudio and WirePlumber fall back to on a machine with no microphone.
    let audio = FakeAudioServer::answering(Machine { source: Some(MONITOR), ..HEADSET });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        Err(PlatformError::NotFound { what: "default capture endpoint" }),
        "it hears what the speakers play"
    );
    assert_eq!(
        endpoints.default_render_loopback(),
        Ok(endpoint(MONITOR, "Monitor of USB Headset", 2)),
        "which the loopback is there for"
    );
}

#[test]
fn a_default_sink_with_no_monitor_has_no_loopback() {
    let audio = FakeAudioServer::answering(Machine { monitored: false, ..HEADSET });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    assert_eq!(
        endpoints.default_render_loopback(),
        Err(PlatformError::NotFound { what: "default render loopback" }),
        "no source records what the default sink plays"
    );
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        Ok(endpoint(SOURCE, "USB Headset Microphone", 1)),
        "and the microphone is there still"
    );
}

#[test]
fn a_servers_placeholder_sink_is_no_loopback_endpoint() {
    // What both servers' default sink is on a machine with no output device. It has a monitor.
    let audio = FakeAudioServer::answering(Machine { sink: Some(DUMMY), ..HEADSET });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    assert_eq!(
        endpoints.default_render_loopback(),
        Err(PlatformError::NotFound { what: "default render loopback" }),
        "nothing plays there to be heard"
    );
}

#[test]
fn with_no_audio_server_both_answer_unavailable() {
    let bus = PrivateBus::start();
    // In a folder that does not exist, so nothing listens there.
    let folder = format!("eileen-no-audio-server-{}", std::process::id());
    let socket = std::env::temp_dir().join(folder).join("native");
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(socket);
    let unavailable = Err(PlatformError::Unavailable { what: "the audio server" });
    assert_eq!(endpoints.default_capture(StreamCategory::Speech), unavailable, "no source");
    assert_eq!(endpoints.default_render_loopback(), unavailable, "and no monitor");
}

#[test]
fn a_server_that_never_answers_misses_the_deadline() {
    let audio = FakeAudioServer::start(|client, _| {
        client.answer(HEADSET, 0);
        // Reads each request and answers none, until the client closes.
        while client.read().is_some() {}
    });
    let bus = PrivateBus::start();
    let deadline = Duration::from_millis(300);
    let endpoints = endpoints_on(&bus, Deadline::after(deadline)).with_audio_server(audio.socket());
    let started = clock::system().mono().0;
    let late = endpoints.default_capture(StreamCategory::Speech);
    let waited = Duration::from_nanos(clock::system().mono().0 - started);
    assert_eq!(
        late,
        Err(PlatformError::DeadlineExceeded { call: "the audio server's information" }),
        "the defaults' request, unanswered"
    );
    assert!(waited >= deadline && waited < deadline * 5, "answered at the deadline: {waited:?}");
}

/// The deadline the next two tests give a call, and how much of it the server's handshake takes.
const SHARED: Duration = Duration::from_secs(1);
const LATE: Duration = Duration::from_millis(700);

/// `default_capture`, called through `run`, against a server that answers `AUTH` only after
/// [`LATE`] and the first request never, within [`SHARED`]: what it answered, and how long it took.
fn late_then_silent(
    run: impl FnOnce(
        &dyn Fn() -> Result<EndpointInfo, PlatformError>,
    ) -> Result<EndpointInfo, PlatformError>,
) -> (Result<EndpointInfo, PlatformError>, Duration) {
    let audio = FakeAudioServer::start(|client, _| {
        client.shake_hands_after(Some(LATE));
        while client.read().is_some() {}
    });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, Deadline::after(SHARED)).with_audio_server(audio.socket());
    let started = clock::system().mono().0;
    let answer = run(&|| endpoints.default_capture(StreamCategory::Speech));
    (answer, Duration::from_nanos(clock::system().mono().0 - started))
}

/// What `late_then_silent` should see: the request misses what the handshake left of the one
/// deadline, so the call ends at it, not at the handshake's wait and a whole deadline more.
fn assert_one_deadline(answer: &Result<EndpointInfo, PlatformError>, waited: Duration) {
    assert_eq!(
        answer,
        &Err(PlatformError::DeadlineExceeded { call: "the audio server's information" }),
        "the defaults' request, with what the slow handshake left"
    );
    assert!(
        waited >= SHARED && waited < SHARED + LATE * 2 / 3,
        "one deadline for the connect and the request together, not one each: {waited:?}"
    );
}

#[test]
fn a_calls_connect_and_requests_share_its_deadline() {
    let (answer, waited) = late_then_silent(|call| call());
    assert_one_deadline(&answer, waited);
}

#[test]
fn the_shared_deadline_is_kept_in_real_time_under_paused_tokio_time() {
    let (answer, waited) = late_then_silent(|call| {
        // A caller's test runtime, whose clock stands still while the call blocks it.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        runtime.block_on(async { call() })
    });
    assert_one_deadline(&answer, waited);
}

#[test]
fn one_connection_serves_each_call_until_it_ends_and_a_new_one_follows() {
    // The first client is hung up on after four requests, two calls' worth, as by a server
    // that restarts.
    let requests = |client: u32| if client == 0 { 4 } else { usize::MAX };
    let audio = FakeAudioServer::start(move |client, n| client.answer(HEADSET, requests(n)));
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    let microphone = Ok(endpoint(SOURCE, "USB Headset Microphone", 1));
    assert_eq!(endpoints.default_capture(StreamCategory::Speech), microphone, "connected");
    assert_eq!(endpoints.default_capture(StreamCategory::Speech), microphone, "again");
    assert_eq!(audio.clients(), 1, "both calls on the connection the first made");
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        microphone,
        "the call that finds the connection ended connects again and asks once more"
    );
    assert_eq!(audio.clients(), 2, "on a new connection");
}

#[test]
fn a_server_error_on_a_live_connection_is_the_answer_and_the_connection_is_kept() {
    let audio = FakeAudioServer::start(|client, _| {
        client.shake_hands();
        // PA_ERR_INTERNAL, which the client answers as `Io`, as it does a connection that ended.
        client.fail(10);
        client.serve(HEADSET, usize::MAX);
    });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    let detail = "the server's error 10".to_owned();
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        Err(PlatformError::Io { what: "the audio server's information", detail }),
        "the server's error, not asked again on a new connection"
    );
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        Ok(endpoint(SOURCE, "USB Headset Microphone", 1)),
        "the next call"
    );
    assert_eq!(audio.clients(), 1, "on the connection kept, which lives on");
}
