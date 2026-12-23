//! A fake audio server: a Unix socket in a folder of the test's own under the temporary folder,
//! which a guard removes, a failing test included, and a named thread that accepts one client
//! and runs the test's script on it with blocking reads and writes, each read bounded.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_audioserver_linux::packet::{self, DESCRIPTOR, ERROR, Frame, REPLY};
use eileen_audioserver_linux::tagstruct::{Value, Writer};

/// How long a script's read waits for the client, at most, so a client that neither writes nor
/// closes fails the script rather than hanging the test.
const READ_WAIT: Duration = Duration::from_secs(10);

/// A folder of one test's own, removed with everything in it when the guard drops. Under the
/// temporary folder rather than Cargo's, which is too deep for a socket's path (108 bytes).
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("eileen-pulse-{}-{n}", std::process::id()));
        let _ignored = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a leftover folder in the temporary folder is harmless.
        let _ignored = std::fs::remove_dir_all(&self.0);
    }
}

/// The fake server. The script's panic, if any, fails the test at [`FakeServer::finish`].
pub(super) struct FakeServer<T> {
    socket: PathBuf,
    thread: JoinHandle<T>,
    _dir: Scratch,
}

impl<T: Send + 'static> FakeServer<T> {
    /// Listens at `native` in a fresh folder, and runs `script` on the first client.
    pub(super) fn start(script: impl FnOnce(&mut Client) -> T + Send + 'static) -> Self {
        let dir = Scratch::new();
        let socket = dir.0.join("native");
        let listener = UnixListener::bind(&socket).unwrap();
        let thread = eileen_stdx::thread::spawn_named("fake-pulse", move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(READ_WAIT)).unwrap();
            script(&mut Client(stream))
        })
        .unwrap();
        Self { socket, thread, _dir: dir }
    }

    /// The socket the client connects to.
    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }

    /// Waits for the script to end and gives what it returned.
    pub(super) fn finish(self) -> T {
        self.thread.join().unwrap()
    }
}

/// A socket file that nothing listens at, as a server that has died leaves behind.
pub(super) struct Stale {
    socket: PathBuf,
    _dir: Scratch,
}

impl Stale {
    /// Binds `native` in a fresh folder and closes the listener, which leaves the file.
    pub(super) fn new() -> Self {
        let dir = Scratch::new();
        let socket = dir.0.join("native");
        drop(UnixListener::bind(&socket).unwrap());
        Self { socket, _dir: dir }
    }

    /// The socket file.
    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }
}

/// The client's end, as the script sees it.
pub(super) struct Client(UnixStream);

impl Client {
    /// The next packet the client sent: its command, tag and values.
    pub(super) fn read(&mut self) -> (u32, u32, Vec<Value>) {
        let mut head = [0; DESCRIPTOR];
        self.0.read_exact(&mut head).unwrap();
        let frame = packet::descriptor(head).unwrap();
        assert!(matches!(frame, Frame::Packet { .. }), "the client sends packets: {frame:?}");
        let mut payload = vec![0; usize::try_from(frame.length()).unwrap()];
        self.0.read_exact(&mut payload).unwrap();
        let mut message = packet::message(&payload).unwrap();
        let values = std::iter::from_fn(|| {
            (!message.body.rest().is_empty()).then(|| message.body.value().unwrap())
        })
        .collect();
        (message.command, message.tag, values)
    }

    /// Sends `bytes` as they are.
    pub(super) fn send(&mut self, bytes: &[u8]) {
        self.0.write_all(bytes).unwrap();
    }

    /// Replies to `tag` with `values`.
    pub(super) fn reply(&mut self, tag: u32, values: &[Value]) {
        self.send(&packet::command(REPLY, tag, values).unwrap());
    }

    /// Replies to `tag` with `values`, then the bytes `tail`, as a newer server's reply has
    /// fields after those a client reads, some of whose tags this codec does not know.
    pub(super) fn reply_then(&mut self, tag: u32, values: &[Value], tail: &[u8]) {
        let mut payload = Writer::new();
        payload.put(&Value::U32(REPLY)).put(&Value::U32(tag));
        for value in values {
            payload.put(value);
        }
        let mut payload = payload.into_bytes();
        payload.extend(tail);
        self.send(&packet::frame(&payload).unwrap());
    }

    /// Answers `tag` with the error `code`.
    pub(super) fn error(&mut self, tag: u32, code: u32) {
        self.send(&packet::command(ERROR, tag, &[Value::U32(code)]).unwrap());
    }

    /// Whether the client closes its end, sending nothing more, within [`READ_WAIT`]. A client
    /// that closes with bytes of the script's still unread resets the connection instead.
    pub(super) fn hung_up(&mut self) -> bool {
        let mut byte = [0];
        match self.0.read(&mut byte) {
            Ok(0) => true,
            Ok(_) => false,
            Err(error) => error.kind() == ErrorKind::ConnectionReset,
        }
    }
}
