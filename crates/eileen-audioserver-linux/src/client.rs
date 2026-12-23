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
//!
//! After the handshake the thread serves its callers' requests ([`AudioServer::request`]): each
//! comes on a queue of [`QUEUE`] places, busy at once when it is full, with a channel of one place
//! for its reply, which the caller waits on within its deadline as it did for the connect. The
//! thread sends it with the next tag and hands the caller the reply with that tag, as libpulse's
//! `pdispatch.c` matches replies: the body of a `REPLY`, or the error an `ERROR`'s code means. A
//! reply to a caller that has stopped waiting is dropped, and so is one whose tag no request has.
//! At most [`IN_FLIGHT`] requests wait for their replies, so one that comes while that many do is
//! busy at once: a server that stops answering holds no more than that, and its connection stays
//! busy until it answers them. When the connection ends, every waiting caller hears so at once,
//! and [`AudioServer::is_closed`] says so from then on.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::ffi::OsStr;
use std::future::Future;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::thread::JoinHandle;

use eileen_platform::Deadline;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot};

use crate::error::{AudioServerError, SERVER};
use crate::packet::{self, DESCRIPTOR, Frame, Message, NO_TAG};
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
/// How many requests may wait for the thread to send them.
const QUEUE: usize = 16;
/// How many requests may wait for their replies, once sent.
const IN_FLIGHT: usize = 16;
/// Why a request that the thread cannot take now is refused.
const BUSY: &str = "busy";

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
/// blocks. Its requests may come from any thread, at once.
#[derive(Debug)]
pub struct AudioServer {
    hello: Hello,
    requests: mpsc::Sender<Request>,
    _thread: Worker,
}

/// A caller's request: what its errors name, its command and values, and where its reply goes.
#[derive(Debug)]
struct Request {
    what: &'static str,
    command: u32,
    values: Vec<Value>,
    reply: SyncSender<Result<Vec<u8>, AudioServerError>>,
}

/// What the handshake learnt.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Hello {
    /// The server's protocol version, flags masked off.
    pub(crate) version: u32,
    client: u32,
}

impl AudioServer {
    /// Connects to this session's audio server, at the socket [`socket_path`] finds from the
    /// environment, within `deadline`.
    pub fn connect(deadline: Deadline) -> Result<Self, AudioServerError> {
        Self::connect_to(&session_socket()?, deadline)
    }

    /// Connects to the audio server at `socket` and completes the handshake within `deadline`,
    /// the socket's connect included.
    pub fn connect_to(socket: &Path, deadline: Deadline) -> Result<Self, AudioServerError> {
        let (requests, queue) = mpsc::channel(QUEUE);
        let socket = socket.to_owned();
        let work = move |ready| async move { session(&socket, ready, queue).await };
        let (thread, hello) = Worker::start(THREAD, CONNECT, deadline, work)?;
        Ok(Self { hello, requests, _thread: thread })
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

    /// Whether the connection has ended: the server hung up, or its socket failed. It is `true`
    /// from the moment a request hears so, which tells that request's `Io` from one the server
    /// answered with a code [`AudioServerError::from_code`] does not narrow, on a connection that
    /// lives on.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.requests.is_closed()
    }

    /// Sends `command` with `values` and gives its reply's body, unread, within `deadline`. An
    /// error reply answers its code's error, named `what`, as the others are.
    pub(crate) fn request(
        &self,
        what: &'static str,
        command: u32,
        values: Vec<Value>,
        deadline: Deadline,
    ) -> Result<Vec<u8>, AudioServerError> {
        let (reply, answer) = std::sync::mpsc::sync_channel(1);
        let request = Request { what, command, values, reply };
        self.requests.try_send(request).map_err(refused(what, BUSY))?;
        wait(&answer, what, deadline)
    }
}

/// What a request answers when the thread's queue is full (`reason`) or gone.
pub(crate) fn refused<T>(
    what: &'static str,
    reason: &'static str,
) -> impl FnOnce(TrySendError<T>) -> AudioServerError {
    move |error| match error {
        TrySendError::Full(_) => AudioServerError::Refused { what, reason },
        TrySendError::Closed(_) => ended(what),
    }
}

/// Waits within `deadline` for the reply to `what` on `answer`, the channel of one place the
/// thread answers on. The thread drops a reply that comes late, if it ever does.
pub(crate) fn wait<T>(
    answer: &Receiver<Result<T, AudioServerError>>,
    what: &'static str,
    deadline: Deadline,
) -> Result<T, AudioServerError> {
    match answer.recv_timeout(deadline.budget()) {
        Ok(answer) => answer,
        Err(RecvTimeoutError::Timeout) => Err(AudioServerError::DeadlineExceeded { call: what }),
        Err(RecvTimeoutError::Disconnected) => Err(ended(what)),
    }
}

/// The socket [`socket_path`] finds from this session's environment.
pub(crate) fn session_socket() -> Result<PathBuf, AudioServerError> {
    let pulse_server = std::env::var_os("PULSE_SERVER");
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR");
    socket_path(pulse_server.as_deref(), runtime_dir.as_deref())
        .ok_or(AudioServerError::Unavailable { what: SERVER })
}

/// What a request answers once the connection has ended.
pub(crate) fn ended(what: &'static str) -> AudioServerError {
    AudioServerError::Io { what, detail: "the connection to the audio server ended".to_owned() }
}

/// A connection's named thread, with a current-thread runtime, and the caller's half of it.
/// Dropping it stops the thread at its next await and waits for it to end.
#[derive(Debug)]
pub(crate) struct Worker {
    stop: Option<oneshot::Sender<Infallible>>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Starts the thread `name` on `work` and waits within `deadline` for the first answer
    /// `work` sends on the channel it is given, as the module's doc says; `what` names the wait.
    pub(crate) fn start<T, W>(
        name: &'static str,
        what: &'static str,
        deadline: Deadline,
        work: impl FnOnce(SyncSender<Result<T, AudioServerError>>) -> W + Send + 'static,
    ) -> Result<(Self, T), AudioServerError>
    where
        T: Send + 'static,
        W: Future<Output = ()>,
    {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(AudioServerError::io(what))?;
        let (ready, answer) = std::sync::mpsc::sync_channel(1);
        let (stop, stopped) = oneshot::channel();
        let thread = eileen_stdx::thread::spawn_named(name, move || {
            runtime.block_on(async move {
                tokio::select! {
                    biased;
                    _stopped = stopped => {}
                    () = work(ready) => {}
                }
            });
        })
        .map_err(AudioServerError::io(what))?;
        // Dropped on every error below, which stops the thread and joins it, except past the
        // deadline.
        let mut worker = Self { stop: Some(stop), thread: Some(thread) };
        match answer.recv_timeout(deadline.budget()) {
            Ok(answer) => answer.map(|value| (worker, value)),
            Err(RecvTimeoutError::Timeout) => {
                // Not joined: the thread may be in the socket's connect (the module's doc).
                drop(worker.thread.take());
                Err(AudioServerError::DeadlineExceeded { call: what })
            }
            // Joined: the thread's work has ended, so only its runtime is left to drop.
            Err(RecvTimeoutError::Disconnected) => {
                let detail = "its thread ended without answering".to_owned();
                Err(AudioServerError::Io { what, detail })
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let ended = thread.join();
            // Not while a panic unwinds: a second one would abort the process.
            if !std::thread::panicking() {
                eileen_stdx::never!(ended.is_err(), "an audio server connection's thread panicked");
            }
        }
    }
}

/// Connects, shakes hands and tells the caller how it went, then serves its requests.
async fn session(
    socket: &Path,
    ready: SyncSender<Result<Hello, AudioServerError>>,
    queue: mpsc::Receiver<Request>,
) {
    let connection = match handshake(socket).await {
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
    connection.serve(queue).await;
}

/// Connects to `socket`, then sends `AUTH` and `SET_CLIENT_NAME`: the handshake of every
/// connection, the requests' and each stream's.
pub(crate) async fn handshake(socket: &Path) -> Result<(Connection, Hello), AudioServerError> {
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

/// The body of both handshake replies: one `u32`, and nothing after it.
fn read_u32(reply: &mut Reader<'_>) -> Result<u32, TagError> {
    let value = reply.u32()?;
    reply.end()?;
    Ok(value)
}

/// The socket, and the tag the next request takes.
pub(crate) struct Connection {
    pub(crate) stream: UnixStream,
    pub(crate) next_tag: u32,
}

/// The tag after `tag`: every tag but [`NO_TAG`], in turn.
pub(crate) const fn after(tag: u32) -> u32 {
    (tag + 1) % NO_TAG
}

impl Connection {
    /// Sends `command` with `values` and reads frames until the reply with its tag comes, whose
    /// body `parse` reads as far as it needs. An error reply answers its code's error.
    pub(crate) async fn call<T>(
        &mut self,
        what: &'static str,
        command: u32,
        values: &[Value],
        parse: impl Fn(&mut Reader<'_>) -> Result<T, TagError>,
    ) -> Result<T, AudioServerError> {
        self.call_hearing(what, command, values, parse, |_other| {}).await
    }

    /// Calls as [`Connection::call`] does, and hands `hear` each other packet that comes before
    /// the reply, such as an event.
    pub(crate) async fn call_hearing<T>(
        &mut self,
        what: &'static str,
        command: u32,
        values: &[Value],
        parse: impl Fn(&mut Reader<'_>) -> Result<T, TagError>,
        mut hear: impl FnMut(Message<'_>),
    ) -> Result<T, AudioServerError> {
        let tag = self.next_tag;
        self.next_tag = after(tag);
        let request = packet::command(command, tag, values);
        let request = request.map_err(AudioServerError::invalid(what))?;
        self.stream.write_all(&request).await.map_err(AudioServerError::io(what))?;
        loop {
            let (frame, payload) = next_frame(&mut self.stream, what).await?;
            if !matches!(frame, Frame::Packet { .. }) {
                continue;
            }
            let message = packet::message(&payload).map_err(AudioServerError::invalid(what))?;
            if message.tag == tag {
                let mut body = outcome(what, message)?;
                return parse(&mut body).map_err(AudioServerError::invalid(what));
            }
            hear(message);
        }
    }

    /// Serves the callers' requests until every caller's half is dropped or the server's frames
    /// stop. Sending and reading run side by side on the socket's two halves, and share the
    /// requests that wait for their replies, by tag.
    async fn serve(self, mut queue: mpsc::Receiver<Request>) {
        let Self { mut stream, mut next_tag } = self;
        let (mut reading, mut writing) = stream.split();
        let unanswered = RefCell::new(BTreeMap::new());
        let send = async {
            while let Some(request) = queue.recv().await {
                let what = request.what;
                if unanswered.borrow().len() >= IN_FLIGHT {
                    let _ignored = request
                        .reply
                        .try_send(Err(AudioServerError::Refused { what, reason: BUSY }));
                    continue;
                }
                let tag = next_tag;
                next_tag = after(tag);
                match packet::command(request.command, tag, &request.values) {
                    Ok(bytes) => {
                        unanswered.borrow_mut().insert(tag, request);
                        if writing.write_all(&bytes).await.is_err() {
                            return;
                        }
                    }
                    Err(error) => {
                        let _ignored =
                            request.reply.try_send(Err(AudioServerError::invalid(what)(error)));
                    }
                }
            }
        };
        let receive = async {
            while let Ok((frame, payload)) = next_frame(&mut reading, SERVER).await {
                if matches!(frame, Frame::Packet { .. }) {
                    answer(&unanswered, &payload);
                }
            }
        };
        tokio::select! {
            () = send => {}
            () = receive => {}
        }
        // Closed before the waiting callers hear the connection has ended, so each that hears it
        // finds `is_closed` true.
        queue.close();
        drop(unanswered);
    }
}

/// Hands the packet `payload` to the caller whose request has its tag, as [`outcome`] reads it.
/// A packet whose tag no unanswered request has is dropped.
fn answer(unanswered: &RefCell<BTreeMap<u32, Request>>, payload: &[u8]) {
    let Ok(message) = packet::message(payload) else { return };
    let Some(request) = unanswered.borrow_mut().remove(&message.tag) else { return };
    let answer = outcome(request.what, message).map(|body| body.rest().to_vec());
    // A caller past its deadline has dropped its half, and the reply goes with it.
    let _ignored = request.reply.try_send(answer);
}

/// What `message`, the packet with a request's tag, answers the request `what`: a `REPLY`'s body,
/// unread, or the error an `ERROR`'s code means, as libpulse's `pdispatch.c` reads them.
pub(crate) fn outcome<'a>(
    what: &'static str,
    mut message: Message<'a>,
) -> Result<Reader<'a>, AudioServerError> {
    match message.command {
        packet::REPLY => Ok(message.body),
        packet::ERROR => match message.body.u32() {
            Ok(code) => Err(AudioServerError::from_code(what, code)),
            Err(error) => Err(AudioServerError::invalid(what)(error)),
        },
        other => {
            let detail = format!("a packet of command {other} has the request's tag");
            Err(AudioServerError::Invalid { what, detail })
        }
    }
}

/// The next frame and its bytes from `stream`, or why its descriptor is refused
/// ([`packet::descriptor`]): a refused frame's bytes are never read, so the connection ends with
/// it.
pub(crate) async fn next_frame(
    stream: &mut (impl AsyncRead + Unpin),
    what: &'static str,
) -> Result<(Frame, Vec<u8>), AudioServerError> {
    let mut head = [0; DESCRIPTOR];
    stream.read_exact(&mut head).await.map_err(AudioServerError::io(what))?;
    let frame = packet::descriptor(head).map_err(AudioServerError::invalid(what))?;
    let mut payload = vec![0; usize::try_from(frame.length()).unwrap_or_default()];
    stream.read_exact(&mut payload).await.map_err(AudioServerError::io(what))?;
    Ok((frame, payload))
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
