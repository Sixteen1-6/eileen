//! [`AudioServer`]: a connection to the audio server, held by a named thread of its own.
//!
//! [`AudioServer::connect_to`] starts the thread, `eileen-pulse`, with a current-thread tokio
//! runtime, and waits for it within the caller's [`Deadline`] (BUILD.md section 2.1, rule 2) on a
//! channel of one place, so the wait is bounded whatever the thread does. There the client
//! connects the socket, then sends `AUTH` and `SET_CLIENT_NAME` as `PulseAudio`'s libpulse does
//! (`pulse/context.c`, 17.0), each tagged, and takes as its reply only the packet with its tag:
//! a reply to another tag, a command the server sends unasked and a stream's audio are dropped.
//! Past the deadline the caller answers [`AudioServerError::DeadlineExceeded`] and drops its half,
//! which stops the thread at its next await, and does not wait for it: the socket's connect looks
//! the path up synchronously, which a FUSE or network folder can hold as long as it likes, so a
//! late thread is left to end on its own, closing the socket, when that call returns.
//!
//! `AUTH` offers no shared memory, so audio comes on the socket and nothing is mapped, and sends a
//! cookie of zeros: the client never reads `~/.config/pulse/cookie`. A server that checks the
//! cookie lets a client in by its uid first (`pulsecore/protocol-native.c`), from the credentials
//! Linux attaches to a write when either end has `SO_PASSCRED` on, or before the server has
//! accepted the connection (`unix_maybe_add_creds` in `net/unix/af_unix.c`, 6.18). `PulseAudio`
//! turns it on for each connection only after accepting it, so an `AUTH` written in between would
//! carry no uid and be refused. libpulse sends `SCM_CREDENTIALS` with its `AUTH`; this client
//! turns `SO_PASSCRED` on for its own socket before its first write, so every write carries them.

use std::convert::Infallible;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, SyncSender};
use std::thread::JoinHandle;

use eileen_platform::Deadline;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::oneshot;

use crate::error::{AudioServerError, SERVER};
use crate::packet::{self, DESCRIPTOR, Frame, NO_TAG};
use crate::tagstruct::{Proplist, Reader, TagError, Value};

/// The protocol version the client speaks: `PulseAudio` 17.0's (`PA_PROTOCOL_VERSION`).
pub const PROTOCOL_VERSION: u32 = 35;

/// The oldest server the client accepts: version 13, the first whose `SET_CLIENT_NAME` takes a
/// property list and whose `AUTH` reply carries flags above the version.
pub const OLDEST_VERSION: u32 = 13;

/// The name the client gives itself, as `application.name`. It sets no `media.role`, so no
/// server policy ducks or corks other streams for Eileen's.
pub const APPLICATION_NAME: &str = "Eileen";

/// The version's bits in `AUTH`'s reply; the rest are flags (`PA_PROTOCOL_VERSION_MASK`).
const VERSION_MASK: u32 = 0x0000_FFFF;
/// The cookie's length (`PA_NATIVE_COOKIE_LENGTH`).
const COOKIE: usize = 256;
/// The thread's name, as logs and dumps show it.
const THREAD: &str = "eileen-pulse";
/// What a connect's deadline and the thread's own failures name.
const CONNECT: &str = "connecting to the audio server";
/// What the handshake's two calls name.
const AUTH_CALL: &str = "the audio server's AUTH";
const NAME_CALL: &str = "the audio server's SET_CLIENT_NAME";

/// The audio server's socket: the first entry of `pulse_server` (`$PULSE_SERVER`, servers
/// separated by spaces) that names a local socket, as `unix:<path>` or an absolute path, else
/// `pulse/native` in `runtime_dir` (`$XDG_RUNTIME_DIR`), where `pipewire-pulse` and `PulseAudio`
/// listen. A `pulse_server` with entries but no local socket among them (`tcp:` servers, or a
/// socket bound to a machine id) gives `None`, as libpulse then tries those alone, and so does a
/// runtime folder that is unset or relative.
#[must_use]
pub fn socket_path(pulse_server: Option<&OsStr>, runtime_dir: Option<&OsStr>) -> Option<PathBuf> {
    let servers = pulse_server.map(OsStrExt::as_bytes).unwrap_or_default();
    let mut entries =
        servers.split(u8::is_ascii_whitespace).filter(|entry| !entry.is_empty()).peekable();
    if entries.peek().is_some() {
        return entries.find_map(|entry| {
            let path = Path::new(OsStr::from_bytes(entry.strip_prefix(b"unix:").unwrap_or(entry)));
            path.is_absolute().then(|| path.to_owned())
        });
    }
    let runtime = Path::new(runtime_dir?);
    runtime.is_absolute().then(|| runtime.join("pulse/native"))
}

/// A connection to the audio server, which a thread of its own holds. Dropping it closes the
/// connection and waits for the thread, a short wait, since past the handshake nothing there
/// blocks.
#[derive(Debug)]
pub struct AudioServer {
    hello: Hello,
    stop: Option<oneshot::Sender<Infallible>>,
    thread: Option<JoinHandle<()>>,
}

/// What the handshake learnt.
#[derive(Debug, Clone, Copy, Default)]
struct Hello {
    version: u32,
    client: u32,
}

impl AudioServer {
    /// Connects to this session's audio server, at the socket [`socket_path`] finds from the
    /// environment, within `deadline`.
    pub fn connect(deadline: Deadline) -> Result<Self, AudioServerError> {
        let pulse_server = std::env::var_os("PULSE_SERVER");
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR");
        let socket = socket_path(pulse_server.as_deref(), runtime_dir.as_deref())
            .ok_or(AudioServerError::Unavailable { what: SERVER })?;
        Self::connect_to(&socket, deadline)
    }

    /// Connects to the audio server at `socket` and completes the handshake within `deadline`,
    /// the socket's connect included.
    pub fn connect_to(socket: &Path, deadline: Deadline) -> Result<Self, AudioServerError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()
            .map_err(AudioServerError::io(CONNECT))?;
        let (ready, answer) = std::sync::mpsc::sync_channel(1);
        let (stop, stopped) = oneshot::channel();
        let socket = socket.to_owned();
        let thread = eileen_stdx::thread::spawn_named(THREAD, move || {
            runtime.block_on(serve(&socket, ready, stopped));
        })
        .map_err(AudioServerError::io(CONNECT))?;
        // Dropped on every error below, which stops the thread and joins it, except past the
        // deadline.
        let mut server = Self { hello: Hello::default(), stop: Some(stop), thread: Some(thread) };
        server.hello = match answer.recv_timeout(deadline.budget()) {
            Ok(hello) => hello?,
            Err(RecvTimeoutError::Timeout) => {
                // Not joined: the thread may be in the socket's connect (the module's doc).
                drop(server.thread.take());
                return Err(AudioServerError::DeadlineExceeded { call: CONNECT });
            }
            // Joined: the thread's work has ended, so only its runtime is left to drop.
            Err(RecvTimeoutError::Disconnected) => {
                let detail = "its thread ended without answering".to_owned();
                return Err(AudioServerError::Io { what: CONNECT, detail });
            }
        };
        Ok(server)
    }

    /// The protocol version the server answered `AUTH` with, at least [`OLDEST_VERSION`]. A
    /// version past [`PROTOCOL_VERSION`] is spoken as this one.
    #[must_use]
    pub const fn version(&self) -> u32 {
        self.hello.version
    }

    /// The index the server gave this client, as its client list shows it.
    #[must_use]
    pub const fn client_index(&self) -> u32 {
        self.hello.client
    }
}

impl Drop for AudioServer {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let ended = thread.join();
            // Not while a panic unwinds: a second one would abort the process.
            if !std::thread::panicking() {
                eileen_stdx::never!(ended.is_err(), "the audio server client's thread panicked");
            }
        }
    }
}

/// The thread's work: the session, until it ends or the caller drops its half.
async fn serve(
    socket: &Path,
    ready: SyncSender<Result<Hello, AudioServerError>>,
    stopped: oneshot::Receiver<Infallible>,
) {
    tokio::select! {
        biased;
        _stopped = stopped => {}
        () = session(socket, ready) => {}
    }
}

/// Connects, shakes hands and tells the caller how it went, then holds the connection.
async fn session(socket: &Path, ready: SyncSender<Result<Hello, AudioServerError>>) {
    let mut connection = match handshake(socket).await {
        Ok((connection, hello)) => {
            // A caller that has stopped waiting gets nothing, and the connection closes.
            if ready.try_send(Ok(hello)).is_err() {
                return;
            }
            connection
        }
        Err(error) => {
            let _ignored = ready.try_send(Err(error));
            return;
        }
    };
    // No request follows the handshake yet: what the server sends answers none, and is dropped.
    while connection.next_frame(SERVER).await.is_ok() {}
}

/// Connects to `socket`, then sends `AUTH` and `SET_CLIENT_NAME`.
async fn handshake(socket: &Path) -> Result<(Connection, Hello), AudioServerError> {
    let stream = connecting(socket).await?;
    let mut connection = Connection { stream, next_tag: 0 };
    let auth = [Value::U32(PROTOCOL_VERSION), Value::Arbitrary(vec![0; COOKIE])];
    let version = connection.call(AUTH_CALL, packet::AUTH, &auth, read_u32).await?;
    let version = version & VERSION_MASK;
    if version < OLDEST_VERSION {
        let reason = "the server's protocol is older than version 13";
        return Err(AudioServerError::Refused { what: AUTH_CALL, reason });
    }
    let mut properties = Proplist::new();
    properties.set_text("application.name", APPLICATION_NAME);
    let name = [Value::Proplist(properties)];
    let client = connection.call(NAME_CALL, packet::SET_CLIENT_NAME, &name, read_u32).await?;
    Ok((connection, Hello { version, client }))
}

/// Connects to `socket` and turns `SO_PASSCRED` on before anything is written, so the kernel
/// attaches the client's uid to every write, `AUTH` included (the module's doc says why).
async fn connecting(socket: &Path) -> Result<UnixStream, AudioServerError> {
    let stream =
        UnixStream::connect(socket).await.map_err(|error| AudioServerError::connecting(&error))?;
    rustix::net::sockopt::set_socket_passcred(&stream, true)
        .map_err(|errno| AudioServerError::io(SERVER)(errno.into()))?;
    Ok(stream)
}

/// The body of both handshake replies: one `u32`.
fn read_u32(reply: &mut Reader<'_>) -> Result<u32, TagError> {
    reply.u32()
}

/// The socket, and the tag the next request takes.
struct Connection {
    stream: UnixStream,
    next_tag: u32,
}

impl Connection {
    /// Sends `command` with `values` and reads frames until the reply with its tag comes, whose
    /// body `parse` reads in full. An error reply answers its code's error.
    async fn call<T>(
        &mut self,
        what: &'static str,
        command: u32,
        values: &[Value],
        parse: impl Fn(&mut Reader<'_>) -> Result<T, TagError>,
    ) -> Result<T, AudioServerError> {
        let tag = self.next_tag;
        self.next_tag = (tag + 1) % NO_TAG;
        let request = packet::command(command, tag, values);
        let request = request.map_err(AudioServerError::invalid(what))?;
        self.stream.write_all(&request).await.map_err(AudioServerError::io(what))?;
        loop {
            let (frame, payload) = self.next_frame(what).await?;
            if !matches!(frame, Frame::Packet { .. }) {
                continue;
            }
            let mut message = packet::message(&payload).map_err(AudioServerError::invalid(what))?;
            if message.tag != tag {
                continue;
            }
            return match message.command {
                packet::REPLY => {
                    let value =
                        parse(&mut message.body).map_err(AudioServerError::invalid(what))?;
                    message.body.end().map_err(AudioServerError::invalid(what))?;
                    Ok(value)
                }
                packet::ERROR => {
                    let code = message.body.u32().map_err(AudioServerError::invalid(what))?;
                    Err(AudioServerError::from_code(what, code))
                }
                other => {
                    let detail = format!("a packet of command {other} has the request's tag");
                    Err(AudioServerError::Invalid { what, detail })
                }
            };
        }
    }

    /// The next frame and its bytes, or why its descriptor is refused ([`packet::descriptor`]):
    /// a refused frame's bytes are never read, so the connection ends with it.
    async fn next_frame(
        &mut self,
        what: &'static str,
    ) -> Result<(Frame, Vec<u8>), AudioServerError> {
        let mut head = [0; DESCRIPTOR];
        self.stream.read_exact(&mut head).await.map_err(AudioServerError::io(what))?;
        let frame = packet::descriptor(head).map_err(AudioServerError::invalid(what))?;
        let mut payload = vec![0; usize::try_from(frame.length()).unwrap_or_default()];
        self.stream.read_exact(&mut payload).await.map_err(AudioServerError::io(what))?;
        Ok((frame, payload))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(pulse_server: Option<&str>, runtime_dir: Option<&str>) -> Option<PathBuf> {
        socket_path(pulse_server.map(OsStr::new), runtime_dir.map(OsStr::new))
    }

    #[test]
    fn the_socket_comes_from_pulse_server_or_the_runtime_folder() {
        let native = Some("/run/user/1000/pulse/native");
        let table = [
            (None, None, None, "nothing set"),
            (None, Some("/run/user/1000"), native, "the runtime folder"),
            (None, Some("run/user/1000"), None, "a relative runtime folder"),
            (Some(""), Some("/run/user/1000"), native, "an empty PULSE_SERVER"),
            (Some("  "), Some("/run/user/1000"), native, "a blank PULSE_SERVER"),
            (
                Some("unix:/mnt/wslg/PulseServer"),
                Some("/run/user/1000"),
                Some("/mnt/wslg/PulseServer"),
                "WSLg's unix: entry wins over the runtime folder",
            ),
            (Some("/tmp/pulse"), None, Some("/tmp/pulse"), "a bare absolute path"),
            (Some("tcp:host unix:/a /b"), None, Some("/a"), "the first local entry"),
            (Some("tcp:host:4713"), Some("/run/user/1000"), None, "only a TCP server"),
            (
                Some("{0123abcd}unix:/run/user/1000/pulse/native"),
                Some("/run/user/1000"),
                None,
                "an entry bound to a machine",
            ),
            (Some("unix:pulse/native"), Some("/run/user/1000"), None, "a relative unix: entry"),
        ];
        for (pulse_server, runtime_dir, expected, case) in table {
            assert_eq!(path(pulse_server, runtime_dir), expected.map(PathBuf::from), "{case}");
        }
    }

    /// A folder of the test's own under the temporary folder, removed when the guard drops.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ignored = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_socket_has_so_passcred_on_once_connected() {
        let dir = Scratch(std::env::temp_dir().join(format!("eileen-cred-{}", std::process::id())));
        std::fs::create_dir_all(&dir.0).unwrap();
        let socket = dir.0.join("native");
        // Never accepted: the connect completes in the listener's backlog, as before a server's
        // accept, and the option must be on then already.
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_io().build().unwrap();
        let stream = runtime.block_on(connecting(&socket)).unwrap();
        assert!(
            rustix::net::sockopt::socket_passcred(&stream).unwrap(),
            "the kernel attaches the client's uid to every write, whenever the server accepts"
        );
    }
}
