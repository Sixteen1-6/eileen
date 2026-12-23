//! The private bus, the one that starts a program for a name, the silent bus and the one that
//! never answers `Hello`, the method timeout (a private bus's, and a bus's at an address), the
//! connect's bound and a connect outside a runtime, the addresses a bus at an address refuses, and
//! the round-trip barrier.

use std::future::Future;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use eileen_dbus_linux::testing::{
    NoHelloBus, PrivateBus, SilentBus, next_message, nothing_ready, ready_now, round_trip, serve,
};
use eileen_dbus_linux::{DbusError, METHOD_TIMEOUT, bus_at_within, next};
use tokio::time::Instant;

/// The timeout the connect tests give a bus at an address: short, since past a handshake the
/// bound passes in real time (`a_connect_that_never_hears_hello_ends_at_its_timeout`).
const CONNECT_TIMEOUT: Duration = Duration::from_millis(100);

/// The fake service's name.
const NAME: &str = "org.eileen.Test";
/// Its object.
const PATH: &str = "/org/eileen/Test";
/// Its interface.
const INTERFACE: &str = "org.eileen.Test.Echo";

/// A fake service: it answers with its prefix and the text, and never answers `Hang`.
struct Echo {
    prefix: &'static str,
}

#[zbus::interface(name = "org.eileen.Test.Echo")]
impl Echo {
    fn echo(&self, text: &str) -> String {
        format!("{}{text}", self.prefix)
    }

    async fn hang(&self) {
        std::future::pending::<()>().await;
    }
}

/// The signals of the fake's interface, as `conn` receives them.
async fn signals(conn: &zbus::Connection) -> zbus::MessageStream {
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(INTERFACE)
        .build()
        .unwrap();
    zbus::MessageStream::for_match_rule(rule, conn, None).await.unwrap()
}

#[tokio::test]
async fn a_private_bus_carries_a_call_to_a_fake_service() {
    let bus = PrivateBus::start();
    let _service = serve(&bus, NAME, PATH, Echo { prefix: "echo: " }).await;
    let client = bus.connect().await;
    let reply =
        client.call_method(Some(NAME), PATH, Some(INTERFACE), "Echo", &("hello",)).await.unwrap();
    let text: String = reply.body().deserialize().unwrap();
    assert_eq!(text, "echo: hello", "the fake service answered over the private bus");
}

#[tokio::test]
async fn an_activating_bus_runs_its_program_for_a_call_to_its_service_alone() {
    let marker = format!("{}/activated-{}", env!("CARGO_TARGET_TMPDIR"), std::process::id());
    let marker = std::path::Path::new(&marker);
    let _ignored = std::fs::remove_file(marker);
    let command = format!("/bin/sh -c \"touch '{}'; exit 1\"", marker.display());
    let bus = PrivateBus::start_activating(NAME, &command);
    let client = bus.connect().await;
    let call = async |name: &'static str| {
        let error = client.call_method(Some(name), PATH, Some(INTERFACE), "Echo", &("hello",));
        DbusError::from_zbus("the call", &error.await.unwrap_err())
    };
    let absent = DbusError::Unavailable { what: "the call" };
    assert_eq!(call("org.eileen.Other").await, absent, "a name with no service file");
    assert!(!marker.exists(), "starts nothing");
    // The bus answers once the program has exited, so the marker is there by then.
    assert_eq!(call(NAME).await, absent, "a program that exits with an error fails the call");
    assert!(marker.exists(), "the bus ran the program for its service's name");
    std::fs::remove_file(marker).unwrap();
}

#[tokio::test]
async fn a_call_past_the_method_timeout_is_a_passed_deadline() {
    let bus = PrivateBus::start();
    let _service = serve(&bus, NAME, PATH, Echo { prefix: "" }).await;
    let client = bus.connect_within(Duration::from_secs(5)).await;
    // Paused only now: the connections above are made in real time, and from here the only
    // timer is the method timeout, which tokio fires as soon as the runtime is idle.
    tokio::time::pause();
    let error =
        client.call_method(Some(NAME), PATH, Some(INTERFACE), "Hang", &()).await.unwrap_err();
    assert_eq!(
        DbusError::from_zbus("the hanging call", &error),
        DbusError::DeadlineExceeded { call: "the hanging call" },
        "the connection's method timeout is a passed deadline, not an I/O error"
    );
}

#[tokio::test]
async fn a_bus_at_an_address_bounds_each_call_by_its_timeout() {
    let bus = PrivateBus::start();
    let _service = serve(&bus, NAME, PATH, Echo { prefix: "echo: " }).await;
    let nowhere = format!("unix:path={}", bus.dir().join("no-bus-here").display());
    assert_eq!(
        bus_at_within(&nowhere, "the test bus", Duration::from_secs(5)).await.unwrap_err(),
        DbusError::Unavailable { what: "the test bus" },
        "no bus listens there, and the error names what the caller said"
    );
    // Not METHOD_TIMEOUT, so the test tells the caller's timeout from the default.
    let timeout = Duration::from_secs(2);
    let client = bus_at_within(bus.address(), "the test bus", timeout).await.unwrap();
    let reply =
        client.call_method(Some(NAME), PATH, Some(INTERFACE), "Echo", &("hello",)).await.unwrap();
    let text: String = reply.body().deserialize().unwrap();
    assert_eq!(text, "echo: hello", "the connection reached the bus at the address");
    // Paused only now, as in the test above: from here the only timer is the method timeout.
    tokio::time::pause();
    let started = Instant::now();
    let error =
        client.call_method(Some(NAME), PATH, Some(INTERFACE), "Hang", &()).await.unwrap_err();
    assert_eq!(
        DbusError::from_zbus("the hanging call", &error),
        DbusError::DeadlineExceeded { call: "the hanging call" },
        "the method timeout bounds the call"
    );
    // tokio rounds a timer up to its next millisecond, so the paused clock reads 2.001 s.
    let waited = started.elapsed();
    assert!(
        waited >= timeout && waited < METHOD_TIMEOUT,
        "the timeout the caller gave, not the default: {waited:?}"
    );
}

#[tokio::test]
async fn an_address_that_is_not_a_unix_socket_is_refused_and_starts_nothing() {
    let bus = PrivateBus::start();
    let refused = DbusError::Invalid {
        what: "the test bus",
        detail: "not a unix socket's address".to_owned(),
    };
    // zbus would run `touch` for this address, and `touch` would leave the file behind.
    let started = bus.dir().join("started");
    let program = format!("unixexec:path=touch,argv1={}", started.display());
    let answer = bus_at_within(&program, "the test bus", METHOD_TIMEOUT).await;
    assert!(!started.exists(), "the unixexec: address started no program");
    assert_eq!(answer.unwrap_err(), refused, "unixexec: is refused");
    for address in [
        "ibus:",
        "tcp:host=127.0.0.1,port=9",
        "nonce-tcp:host=127.0.0.1,port=9,noncefile=/nonexistent",
        "unix:dir=/tmp",
        "not an address",
    ] {
        assert_eq!(
            bus_at_within(address, "the test bus", METHOD_TIMEOUT).await.unwrap_err(),
            refused,
            "{address} is refused before any connect"
        );
    }
}

#[tokio::test]
async fn dropping_the_bus_stops_its_daemon_and_removes_its_folder() {
    let bus = PrivateBus::start();
    let proc = std::path::PathBuf::from(format!("/proc/{}", bus.daemon_id()));
    let dir = bus.dir().to_owned();
    assert!(proc.exists() && dir.exists(), "the daemon runs in its folder");
    drop(bus);
    assert!(!proc.exists(), "the daemon is killed and reaped");
    assert!(!dir.exists(), "its folder is removed");
}

#[test]
fn a_silent_bus_removes_its_folder_when_it_drops() {
    let silent = SilentBus::start();
    let dir = silent.dir().to_owned();
    assert!(dir.join("silent").exists(), "its socket is in its folder");
    drop(silent);
    assert!(!dir.exists(), "its folder is removed");
}

#[tokio::test(start_paused = true)]
async fn a_connect_to_a_silent_bus_never_finishes() {
    let silent = SilentBus::start();
    let builder = zbus::connection::Builder::address(silent.address());
    // zbus connects the socket on tokio's reactor, and the kernel completes the connect. The
    // handshake then waits for an answer that never comes, and with nothing else to run, tokio
    // fires the timer at once.
    let connect = tokio::time::timeout(Duration::from_secs(60), builder.build()).await;
    assert!(connect.is_err(), "the handshake is still waiting a minute on: {connect:?}");
}

#[tokio::test]
async fn zbus_alone_waits_for_hello_past_the_method_timeout() {
    let no_hello = NoHelloBus::start();
    let builder = zbus::connection::Builder::address(no_hello.address());
    let connect = builder.method_timeout(CONNECT_TIMEOUT).build();
    // In real time: zbus reads the handshake's answers only as the runtime turns, and paused
    // time would pass the outer timeout before the client had read them.
    let connect = no_hello.answering(tokio::time::timeout(CONNECT_TIMEOUT * 3, connect)).await;
    assert!(connect.is_err(), "authenticated, it still waits for Hello's answer: {connect:?}");
    assert_eq!(no_hello.hung_up(), [true], "the one client, dropped with the timeout");
}

#[tokio::test(start_paused = true)]
async fn a_connect_to_a_silent_bus_ends_at_its_timeout_with_its_socket_closed() {
    let silent = SilentBus::start();
    let started = Instant::now();
    assert_eq!(
        bus_at_within(silent.address(), "the test bus", CONNECT_TIMEOUT).await.unwrap_err(),
        DbusError::DeadlineExceeded { call: "the test bus" },
        "a bus that is there and never answers its handshake is late, not absent"
    );
    // tokio rounds a timer up to its next millisecond, and fires it as soon as nothing else runs.
    let waited = started.elapsed();
    assert!(
        waited >= CONNECT_TIMEOUT && waited < CONNECT_TIMEOUT * 2,
        "the timeout given: {waited:?}"
    );
    assert_eq!(silent.hung_up(), [true], "the connect's socket closed by the time it answered");
}

#[tokio::test]
async fn a_connect_that_never_hears_hello_ends_at_its_timeout_with_its_socket_closed() {
    let no_hello = NoHelloBus::start();
    let started = Instant::now();
    let connect = bus_at_within(no_hello.address(), "the test bus", CONNECT_TIMEOUT);
    let answer = no_hello.answering(connect).await;
    let waited = started.elapsed();
    assert_eq!(
        answer.unwrap_err(),
        DbusError::DeadlineExceeded { call: "the test bus" },
        "authenticated, and Hello never answered"
    );
    assert!(
        waited >= CONNECT_TIMEOUT && waited < METHOD_TIMEOUT,
        "the timeout given, not the default: {waited:?}"
    );
    assert_eq!(no_hello.hung_up(), [true], "the connect's socket closed by the time it answered");
}

#[test]
fn a_connection_built_outside_a_tokio_runtime_is_unsupported() {
    let bus = PrivateBus::start();
    let connect = std::pin::pin!(zbus::connection::Builder::address(bus.address()).build());
    let built = connect.poll(&mut Context::from_waker(Waker::noop()));
    // zbus would run the connection on its own runtime, zruntime, with its `default-rt`
    // feature, which the workspace leaves off: only tokio's runtime serves a connection.
    assert!(
        matches!(built, Poll::Ready(Err(zbus::Error::Unsupported))),
        "refused at once, with no runtime to run on: {built:?}"
    );
}

#[test]
fn a_bounded_connect_outside_a_tokio_runtime_is_invalid_and_starts_no_timer() {
    let bus = PrivateBus::start();
    let connect = std::pin::pin!(bus_at_within(bus.address(), "the bus", METHOD_TIMEOUT));
    // A tokio timer would panic here, with no runtime to run it; zbus's refusal needs none.
    let built = connect.poll(&mut Context::from_waker(Waker::noop()));
    assert!(
        matches!(built, Poll::Ready(Err(DbusError::Invalid { what: "the bus", .. }))),
        "zbus's Unsupported, named, at once: {built:?}"
    );
}

#[tokio::test]
async fn after_a_round_trip_every_earlier_signal_is_ready_and_nothing_else() {
    let bus = PrivateBus::start();
    let service = serve(&bus, NAME, PATH, Echo { prefix: "" }).await;
    let client = bus.connect().await;
    let mut signals = signals(&client).await;
    for number in [1_u32, 2] {
        service.emit_signal(None::<()>, PATH, INTERFACE, "Tick", &(number,)).await.unwrap();
    }
    round_trip(&client, Some(NAME)).await;
    for number in [1_u32, 2] {
        let signal = ready_now(&mut signals).expect("ready").expect("a message");
        assert_eq!(signal.body().deserialize::<u32>().unwrap(), number, "in the order sent");
    }
    round_trip(&client, Some(NAME)).await;
    assert!(nothing_ready(&mut signals), "nothing more was sent");
}

#[tokio::test]
async fn next_ends_once_the_bus_has_gone() {
    let bus = PrivateBus::start();
    let service = serve(&bus, NAME, PATH, Echo { prefix: "" }).await;
    let client = bus.connect().await;
    let mut signals = signals(&client).await;
    service.emit_signal(None::<()>, PATH, INTERFACE, "Tick", &(7_u32,)).await.unwrap();
    let signal = next_message(&mut signals).await;
    assert_eq!(signal.body().deserialize::<u32>().unwrap(), 7, "the signal");
    drop(bus);
    assert!(next(&mut signals).await.is_none(), "the read error is passed over, then the end");
    // zbus marks the connection closed before it ends its streams, so a job that sees a watch end
    // finds the bus closed, and the bridge connects it anew.
    assert!(client.is_closed(), "closed by the time its streams end");
}
