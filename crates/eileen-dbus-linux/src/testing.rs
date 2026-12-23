//! Test support, behind the `private-bus` feature: a private D-Bus bus for one test, a fake
//! service on it, and the helpers that keep D-Bus tests deterministic.
//!
//! - [`PrivateBus`] runs a `dbus-daemon` of its own, with a minimal configuration and no service
//!   activation, so a fake service never meets a real one and the tests need no desktop session.
//!   One made with [`PrivateBus::start_activating`] starts one program, for the one name the test
//!   gives. The daemon is killed and its folder removed when the bus drops, a panicking test
//!   included.
//! - [`SilentBus`] listens and never answers, as a bus that has hung: a client's connect
//!   completes, and its handshake then waits for good. Its folder is removed when it drops.
//! - [`NoHelloBus`] answers a client's handshake and never its `Hello`, as a bus that has hung
//!   once it authenticated the client. Both tell whether each client has closed its socket.
//! - [`serve`] puts a fake service on the bus under a well-known name.
//! - [`round_trip`], [`nothing_ready`] and [`ready_now`] assert that nothing more arrived without a wall-clock
//!   window. The bus delivers each sender's messages in order, so after a round trip to the
//!   sender of the last expected signal (the fake, with `org.freedesktop.DBus.Peer.Ping`, or the
//!   bus itself for its own signals, with `GetId`), every signal sent before it is in the stream.
//! - [`next_message`] has no timer, so it works under tokio's paused time; nextest's slow-timeout
//!   ends a test that waits for good.
//! - [`Jobs`] runs a client as a bridge job, on a `LocalSet`, and then the tasks it started.
//!
//! These helpers panic with a clear message instead of returning errors: they are for tests.
#![expect(clippy::expect_used, reason = "test support fails the test with a clear message")]

use std::cell::RefCell;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::{Child, Command, Stdio};
use std::task::{Context, Waker};
use std::time::Duration;

use zbus::address::transport::{Transport, Unix, UnixSocket};

use crate::METHOD_TIMEOUT;
use crate::stream::Stream;

/// The configuration: a session-type bus that allows everything between the test's own
/// connections, listening in a fresh folder of the temporary directory (a Unix socket path must
/// stay under about 108 bytes, which Cargo's target folder can exceed). `SERVICES` stands for the
/// folder of the services it starts, or for nothing, which has it start none.
const CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir=SOCKET_DIR</listen>
  <auth>EXTERNAL</auth>
  SERVICES
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

/// What errors of the private bus's connections name.
const PRIVATE_BUS: &str = "the private bus";

/// What [`NoHelloBus`] answers a client's handshake with, as dbus-daemon answers zbus's: `OK`
/// with the bus's GUID to its `AUTH EXTERNAL`, and `AGREE_UNIX_FD` to its `NEGOTIATE_UNIX_FD`.
/// zbus sends both, its `BEGIN` and its `Hello` call at once, before it reads any answer.
const HANDSHAKE_ANSWERS: &[u8] = b"OK 0123456789abcdef0123456789abcdef\r\nAGREE_UNIX_FD\r\n";

/// A running private bus. Fields drop in order: the daemon is killed before its folder goes.
#[derive(Debug)]
pub struct PrivateBus {
    address: String,
    daemon: Daemon,
    dir: TempDir,
}

impl PrivateBus {
    /// Starts a bus. Panics with a clear message when `dbus-daemon` (the `dbus` package) is
    /// missing, so a CI image without it fails loudly instead of skipping the D-Bus tests.
    #[must_use]
    pub fn start() -> Self {
        Self::start_in(TempDir::new(), "")
    }

    /// Starts a bus as [`Self::start`] does that runs `command` when a call names `service` while
    /// nothing owns it, as a session's bus does for a service it has a service file for.
    /// `command` is the file's `Exec`, a program's absolute path with its arguments, a quoted one
    /// as a shell takes it. The call waits for `service`'s next owner, whoever that is: the
    /// program, or a fake the test serves once the program has told it of the call. A program
    /// that exits with an error fails the call at once.
    #[must_use]
    pub fn start_activating(service: &str, command: &str) -> Self {
        let dir = TempDir::new();
        let services = dir.path().join("services");
        std::fs::create_dir_all(&services).expect("the services' folder is made");
        let file = format!("[D-BUS Service]\nName={service}\nExec={command}\n");
        std::fs::write(services.join(format!("{service}.service")), file)
            .expect("the service file is written");
        Self::start_in(dir, &format!("<servicedir>{}</servicedir>", services.display()))
    }

    /// Starts a bus in `dir` whose configuration names the services' folder as `services` does.
    fn start_in(dir: TempDir, services: &str) -> Self {
        let config = dir.path().join("bus.conf");
        let socket_dir = dir.path().to_str().expect("the temporary folder's path is UTF-8");
        let text = CONFIG.replace("SOCKET_DIR", socket_dir).replace("SERVICES", services);
        std::fs::write(&config, text).expect("the bus configuration is written");
        #[expect(
            clippy::disallowed_methods,
            reason = "a test starts its own bus daemon; the supervisor rule is for product code"
        )]
        let spawned = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .arg("--nofork")
            .arg("--print-address=1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        // Guarded before anything else can panic, so the daemon never outlives the test.
        let mut daemon =
            Daemon(spawned.expect("the D-Bus tests need dbus-daemon, from the dbus package"));
        let stdout = daemon.0.stdout.take().expect("the daemon's output is piped");
        let mut address = String::new();
        BufReader::new(stdout).read_line(&mut address).expect("the daemon printed its address");
        let address = address.trim().to_owned();
        assert!(!address.is_empty(), "dbus-daemon printed no address");
        Self { address, daemon, dir }
    }

    /// The bus's address, for `zbus::connection::Builder::address`.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// A new connection to the bus, with no method timeout: tokio's paused time would fire one
    /// while the daemon, another process, answers. Use [`Self::connect_within`] to test one.
    pub async fn connect(&self) -> zbus::Connection {
        self.builder().build().await.expect("a connection to the private bus")
    }

    /// A new connection to the bus whose method calls are bounded by `timeout`, as
    /// [`crate::session_bus_within`]'s are. Its connect is bounded by [`METHOD_TIMEOUT`], or by
    /// `timeout` when longer, where `session_bus_within` bounds it by `timeout`: a test's short
    /// timeout is for its calls, and the daemon, another process, may be slow to run on a busy
    /// machine.
    pub async fn connect_within(&self, timeout: Duration) -> zbus::Connection {
        let builder = self.builder().method_timeout(timeout);
        crate::bus::connect_within(builder, PRIVATE_BUS, METHOD_TIMEOUT.max(timeout))
            .await
            .expect("a connection to the private bus")
    }

    /// A connection builder for the bus.
    fn builder(&self) -> zbus::connection::Builder<'static> {
        zbus::connection::Builder::address(self.address.as_str())
    }

    /// The daemon's process ID, for tests that look at the daemon or signal it.
    #[must_use]
    pub fn daemon_id(&self) -> u32 {
        self.daemon.0.id()
    }

    /// The bus's folder, for a test of the guard.
    #[must_use]
    pub fn dir(&self) -> &Path {
        self.dir.path()
    }
}

/// A bus that never answers: a Unix socket that listens and never accepts, until
/// [`Self::hung_up`] takes what waits. The kernel completes a client's connect, and the client's
/// SASL `AUTH` then waits for good, as on a bus that accepts and has hung. Fields drop in order:
/// the socket closes before its folder goes.
#[derive(Debug)]
pub struct SilentBus {
    address: String,
    /// Held for as long as the bus lives: closed, it would refuse a connect at once.
    listener: UnixListener,
    dir: TempDir,
}

impl SilentBus {
    /// Starts listening, in a fresh folder of the temporary directory.
    #[must_use]
    pub fn start() -> Self {
        let (dir, address, listener) = listen("silent");
        Self { address, listener, dir }
    }

    /// The bus's address, for `zbus::connection::Builder::address` or
    /// [`Bridge::on_addresses`](crate::Bridge::on_addresses).
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The bus's folder, for a test of the guard.
    #[must_use]
    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// Whether each client that has connected since the last call has closed its socket, in the
    /// order they connected: each connection waiting in the backlog is taken now and read to its
    /// end without waiting, and then closed.
    #[must_use]
    pub fn hung_up(&self) -> Vec<bool> {
        std::iter::from_fn(|| take_waiting(&self.listener))
            .map(|mut client| peer_closed(&mut client))
            .collect()
    }
}

/// A bus that answers a client's SASL handshake and never its `Hello`, as a bus that has hung
/// once it authenticated the client: it accepts each connection, answers what zbus sends with
/// [`HANDSHAKE_ANSWERS`], and says nothing more. zbus reads the answer to its `Hello` inside its
/// connect, so the client's connect waits for good. Each connection stays open until the bus
/// drops. Fields drop in order: the connections and the socket close before their folder goes.
#[derive(Debug)]
pub struct NoHelloBus {
    address: String,
    listener: UnixListener,
    clients: RefCell<Vec<UnixStream>>,
    /// Held for as long as the bus lives, and removed when it drops.
    _dir: TempDir,
}

impl NoHelloBus {
    /// Starts listening, in a fresh folder of the temporary directory.
    #[must_use]
    pub fn start() -> Self {
        let (dir, address, listener) = listen("no-hello");
        Self { address, listener, clients: RefCell::new(Vec::new()), _dir: dir }
    }

    /// The bus's address, for `zbus::connection::Builder::address`.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Runs `connect`, a connect to this bus, and answers the handshake of each client whose
    /// socket has connected right after the poll that connected it, before the runtime waits
    /// again: the answers are on the socket before the client first reads it.
    pub async fn answering<F: Future>(&self, connect: F) -> F::Output {
        let mut connect = std::pin::pin!(connect);
        std::future::poll_fn(|cx| {
            let polled = connect.as_mut().poll(cx);
            while let Some(mut client) = take_waiting(&self.listener) {
                client.write_all(HANDSHAKE_ANSWERS).expect("the handshake's answers are sent");
                self.clients.borrow_mut().push(client);
            }
            polled
        })
        .await
    }

    /// Whether each client answered so far has closed its socket, in the order they connected,
    /// read to its end without waiting.
    #[must_use]
    pub fn hung_up(&self) -> Vec<bool> {
        self.clients.borrow_mut().iter_mut().map(peer_closed).collect()
    }
}

/// A Unix socket listening in a fresh folder of the temporary directory under `name`, whose
/// accepts never wait, with its folder and its address, which escapes what the folder's path
/// holds, as a D-Bus address must.
fn listen(name: &str) -> (TempDir, String, UnixListener) {
    let dir = TempDir::new();
    let path = dir.path().join(name);
    let listener = UnixListener::bind(&path).expect("the fake bus's socket");
    listener.set_nonblocking(true).expect("the fake bus's accepts never wait");
    let address = zbus::Address::from(Transport::Unix(Unix::new(UnixSocket::File(path))));
    (dir, address.to_string(), listener)
}

/// The next connection waiting in `listener`'s backlog, taken without waiting; `None` when none
/// waits.
fn take_waiting(listener: &UnixListener) -> Option<UnixStream> {
    match listener.accept() {
        Ok((client, _address)) => Some(client),
        Err(error) => {
            assert_eq!(error.kind(), ErrorKind::WouldBlock, "the fake bus's accept: {error}");
            None
        }
    }
}

/// Whether the client at the other end of `client` has closed its socket: what it sent is read
/// to its end without waiting, and a read that would wait means it is still open.
fn peer_closed(client: &mut UnixStream) -> bool {
    client.set_nonblocking(true).expect("the client's socket reads without waiting");
    let mut sent = [0_u8; 512];
    loop {
        match client.read(&mut sent) {
            Ok(0) => return true,
            Ok(_more) => {}
            Err(error) => {
                assert_eq!(error.kind(), ErrorKind::WouldBlock, "a read of the client: {error}");
                return false;
            }
        }
    }
}

/// The daemon, killed and reaped when it drops.
#[derive(Debug)]
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        // Best effort: the daemon may already be gone.
        let _ignored = self.0.kill();
        let _ignored = self.0.wait();
    }
}

/// A fresh, short folder under the system's temporary directory, unique to this process and
/// call, removed when it drops.
#[derive(Debug)]
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("eileen-bus-{}-{n}", std::process::id()));
        let _ignored = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temporary folder for the bus");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Best effort: a leftover folder is harmless.
        let _ignored = std::fs::remove_dir_all(&self.0);
    }
}

/// A fake service on `bus`: a connection that owns `name` and serves `iface` at `path`. Hold it
/// for as long as the service should run; dropping it takes the service off the bus.
pub async fn serve<I: zbus::object_server::Interface>(
    bus: &PrivateBus,
    name: &str,
    path: &str,
    iface: I,
) -> zbus::Connection {
    bus.builder()
        .name(name)
        .serve_at(path, iface)
        .build()
        .await
        .expect("the fake service is on the bus, at a valid name and path")
}

/// A `LocalSet` whose futures run as the bridge's jobs do, so that a client's work past its
/// caller's deadline, such as the close of a portal request whose call ran out of time
/// ([`crate::Request::call`]), runs as a local task of the set rather than at once. The set's
/// tasks run only while it is polled: in [`Self::run`], and in [`Self::finish`].
#[derive(Debug, Default)]
pub struct Jobs(tokio::task::LocalSet);

impl Jobs {
    /// A set with no jobs yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `job` as the bridge runs one, to its end.
    pub async fn run<F: Future>(&self, job: F) -> F::Output {
        self.0.run_until(crate::bridge::as_job(job)).await
    }

    /// Runs the tasks the jobs started until every one has ended.
    pub async fn finish(self) {
        self.0.await;
    }
}

/// The next message `stream` brings. Panics when the stream ends or brings a read error.
pub async fn next_message(stream: &mut zbus::MessageStream) -> zbus::Message {
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx))
        .await
        .expect("the stream stays open")
        .expect("a message, not a read error")
}

/// A round trip from `conn` to `peer`, a fake service's name, with
/// `org.freedesktop.DBus.Peer.Ping`, which zbus answers for every connection; with `None`, to
/// the bus itself, with `GetId`. When it returns, every signal `peer` (or the bus) sent before
/// it has reached `conn`'s streams.
pub async fn round_trip(conn: &zbus::Connection, peer: Option<&str>) {
    let (destination, interface, member) = match peer {
        Some(peer) => (peer, "org.freedesktop.DBus.Peer", "Ping"),
        None => ("org.freedesktop.DBus", "org.freedesktop.DBus", "GetId"),
    };
    let _reply = conn
        .call_method(Some(destination), "/org/freedesktop/DBus", Some(interface), member, &())
        .await
        .expect("the round trip");
}

/// Whether `stream` has nothing ready now, polled once without waiting: neither an item nor
/// its end. After a [`round_trip`], `true` means nothing more was sent. An item that is ready is
/// taken, so assert on [`ready_now`] to look at it.
pub fn nothing_ready<S: Stream + Unpin>(stream: &mut S) -> bool {
    let mut cx = Context::from_waker(Waker::noop());
    Pin::new(stream).poll_next(&mut cx).is_pending()
}

/// The item `stream` has ready now, polled once without waiting; `None` when it has none or has
/// ended. After a [`round_trip`], every item sent before it is ready.
pub fn ready_now<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    let mut cx = Context::from_waker(Waker::noop());
    match Pin::new(stream).poll_next(&mut cx) {
        std::task::Poll::Ready(item) => item,
        std::task::Poll::Pending => None,
    }
}
