//! Tests of the `ipc` module's Linux forms against real Unix sockets. Each test serves from a
//! runtime folder of its own, a temporary folder in place of `$XDG_RUNTIME_DIR`, so no test
//! depends on the session it runs in or meets another test's socket. The helper children, this
//! test binary run again, get that folder as `XDG_RUNTIME_DIR` and use the public calls; one
//! that would fall back to `/run/user/<euid>` only names the folder and connects there, so no
//! test makes anything there. Every wait has a bound, and nothing sleeps.

use std::fs;
use std::os::fd::{AsFd as _, AsRawFd as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use rustix::fs::{FlockOperation, flock};
use rustix::io::Errno;
use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::time::timeout;

use super::super::{
    EXITS_WITHIN, TempDir, current_thread, helper, hold_block, read_ready, say_ready,
};
use crate::ipc::{IpcError, MAX_PIPE_NAME, Moment, PipeConn, PipeServer};
use crate::{ChildSpec, spawn};

/// The helpers' variable for the socket's name.
const PIPE_ENV: &str = "EILEEN_SV_PIPE";

/// The name a test serves when it needs only one.
const NAME: &str = "eileen-test";

/// 10 ms in 100 ns steps: the unit of a process's start in `/proc/<pid>/stat`, whose clock
/// ticks (`USER_HZ`) are 100 a second on every architecture.
const CENTISECOND: u64 = 100_000;

/// 1601-01-01 to 1970-01-01, in 100 ns steps.
const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;

/// The folder `bind` makes in a runtime folder.
fn folder(runtime: &TempDir) -> PathBuf {
    runtime.0.join("eileen")
}

/// Makes the folder as `bind` would, for a test that puts a file in it first.
fn make_folder(runtime: &TempDir) -> PathBuf {
    fs::DirBuilder::new().mode(0o700).create(folder(runtime)).unwrap();
    folder(runtime)
}

/// Awaits `future`, failing the test when it takes longer than any socket call should.
async fn soon<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(EXITS_WITHIN, future).await.unwrap_or_else(|_| panic!("{what} did not finish"))
}

/// Sends `text` from `from` and reads it at `to`.
async fn carries(from: &mut PipeConn, to: &mut PipeConn, text: &str) {
    from.write_all(text.as_bytes()).await.unwrap();
    let mut got = vec![0_u8; text.len()];
    soon("the read", to.read_exact(&mut got)).await.unwrap();
    assert_eq!(got, text.as_bytes(), "the bytes arrive unchanged");
}

/// What a call answered, in one word a helper can say on its line.
fn outcome<T>(result: &Result<T, IpcError>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(IpcError::NextInstance { .. }) => "next-instance".to_owned(),
        Err(IpcError::NoServer { .. }) => "no-server".to_owned(),
        Err(IpcError::Os { call, .. }) => (*call).to_owned(),
        Err(other) => format!("{other:?}"),
    }
}

/// The helper children of these tests.
pub(in crate::tests) fn helper_entry(mode: &str, dir: &Path) {
    let name = std::env::var(PIPE_ENV).unwrap_or_else(|_| NAME.to_owned());
    current_thread().block_on(async {
        match mode {
            "pipe-client" => helper_client(&name).await,
            // Binds and connects through `XDG_RUNTIME_DIR`, and says what each answered.
            "pipe-env" => {
                let server = PipeServer::bind(&name);
                let client = PipeConn::connect(&name);
                say_ready(&format!("{} {}", outcome(&server), outcome(&client)));
            }
            // Says which runtime folder `bind` and `connect` would use and what a connect to a
            // name of its own answers there. It binds nothing, and a connect makes nothing, so
            // no test makes anything in the real `/run/user`.
            "pipe-folder" => {
                let folder = crate::ipc::linux::runtime_dir();
                let own =
                    format!("fallback-{}-{}", std::process::id(), Moment::now().as_filetime());
                let client = PipeConn::connect(&own);
                say_ready(&format!("{} {}", folder.display(), outcome(&client)));
            }
            "pipe-out-of-fds" => helper_out_of_fds(dir).await,
            other => panic!("unknown helper {other}"),
        }
    });
}

/// Connects to the socket its environment names, writes the process ids it reads from its end,
/// and stays until the server closes the connection.
async fn helper_client(name: &str) {
    let mut conn = PipeConn::connect(name).unwrap();
    let line = format!("{} {}\n", conn.server_pid().unwrap(), conn.client_pid().unwrap());
    conn.write_all(line.as_bytes()).await.unwrap();
    let mut rest = Vec::new();
    let _closed = soon("the server's close", conn.read_to_end(&mut rest)).await;
}

/// Accepts twice while this process can open no descriptor, then once more after it can, and
/// says what each accept answered: a helper does this, since the limit is the whole process's.
async fn helper_out_of_fds(dir: &Path) {
    let mut server = PipeServer::bind_in(dir, NAME, None).unwrap();
    let mut client = PipeConn::connect_in(dir, NAME).unwrap();
    let mut said = Vec::new();
    {
        let _full = DescriptorLimit::reached();
        for _ in 0..2 {
            said.push(outcome(&soon("a refused accept", server.accept()).await));
        }
    }
    let mut accepted = soon("the accept that follows", server.accept()).await.unwrap();
    let kept = accepted.client_pid().unwrap() == std::process::id();
    said.push(if kept { "kept" } else { "another-client" }.to_owned());
    carries(&mut client, &mut accepted, "kept").await;
    say_ready(&said.join(" "));
}

/// Holds this process's soft descriptor limit at its lowest free descriptor, so no other can be
/// opened, until it is dropped.
struct DescriptorLimit(Rlimit);

impl DescriptorLimit {
    fn reached() -> Self {
        let before = getrlimit(Resource::Nofile);
        let lowest_free = std::io::stdin().as_fd().try_clone_to_owned().unwrap();
        let limit = u64::try_from(lowest_free.as_raw_fd()).unwrap();
        drop(lowest_free);
        let full = Rlimit { current: Some(limit), maximum: before.maximum };
        setrlimit(Resource::Nofile, full).unwrap();
        Self(before)
    }
}

impl Drop for DescriptorLimit {
    fn drop(&mut self) {
        let _restored = setrlimit(Resource::Nofile, self.0);
    }
}

/// When this process started, in Windows' file time units: the wall time of the boot (`btime` in
/// `/proc/stat`, whole seconds) and field 22 of `/proc/self/stat`, the start in clock ticks since
/// boot. Both are cut down, so it is never after the start.
fn this_process_started() -> u64 {
    let system = fs::read_to_string("/proc/stat").unwrap();
    let boot = system.lines().find_map(|line| line.strip_prefix("btime ")).unwrap();
    let boot = boot.trim().parse::<u64>().unwrap();
    let stat = fs::read_to_string("/proc/self/stat").unwrap();
    let (_name, fields) = stat.rsplit_once(')').unwrap();
    let ticks = fields.split_whitespace().nth(19).unwrap().parse::<u64>().unwrap();
    UNIX_EPOCH_AS_FILETIME + boot * 10_000_000 + ticks * CENTISECOND
}

#[test]
fn bind_refuses_a_name_that_exists() {
    let runtime = TempDir::new("ipc-taken");
    current_thread().block_on(async {
        let taken = |name| {
            matches!(PipeServer::bind_in(&runtime.0, name, None), Err(IpcError::NameTaken { .. }))
        };
        let _first = PipeServer::bind_in(&runtime.0, NAME, None).unwrap();
        assert!(taken(NAME), "our own server holds the name");

        let _plain = UnixListener::bind(folder(&runtime).join("plain")).unwrap();
        assert!(taken("plain"), "and so does a socket another process listens on");
        assert!(!folder(&runtime).join("plain.lock").exists(), "and the refused bind's lock goes");

        // Our own server whose backlog is full holds the name by its lock.
        let _full = PipeServer::bind_in(&runtime.0, "full", Some(0)).unwrap();
        let _waiting = PipeConn::connect_in(&runtime.0, "full").unwrap();
        assert!(taken("full"), "and so does our listener whose backlog is full");

        // A connect to a full backlog answers EAGAIN, which says something listens, though the
        // program that listens takes no lock.
        let crowded = folder(&runtime).join("crowded");
        let socket = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None).unwrap();
        rustix::net::bind(&socket, &SocketAddrUnix::new(crowded.as_path()).unwrap()).unwrap();
        rustix::net::listen(&socket, 0).unwrap();
        let _crowding = UnixStream::connect(&crowded).unwrap();
        let bound = fs::symlink_metadata(&crowded).unwrap().ino();
        assert!(taken("crowded"), "and so does another program's listener whose backlog is full");
        assert_eq!(fs::symlink_metadata(&crowded).unwrap().ino(), bound, "whose socket is kept");
        assert!(
            !folder(&runtime).join("crowded.lock").exists(),
            "and the refused bind's lock goes"
        );

        // A connect to a file that is not a socket is refused as one to a stale socket is.
        let file = folder(&runtime).join("file");
        fs::write(&file, "kept").unwrap();
        let refused = UnixStream::connect(&file).unwrap_err().raw_os_error();
        assert_eq!(refused, Some(Errno::CONNREFUSED.raw_os_error()), "refused like a stale socket");
        assert!(taken("file"), "but a plain file holds the name");
        assert_eq!(fs::read_to_string(&file).unwrap(), "kept", "and is left as it was");
        assert!(!folder(&runtime).join("file.lock").exists(), "and the refused bind's lock goes");
    });
}

#[test]
fn a_stale_socket_from_a_crash_is_replaced() {
    let runtime = TempDir::new("ipc-stale");
    current_thread().block_on(async {
        // A server that crashed leaves its socket's file, which nothing listens on.
        let path = make_folder(&runtime).join(NAME);
        drop(UnixListener::bind(&path).unwrap());
        assert!(path.exists(), "the file outlives its listener");

        let mut server = PipeServer::bind_in(&runtime.0, NAME, None).unwrap();
        let mut client = PipeConn::connect_in(&runtime.0, NAME).unwrap();
        let mut accepted = soon("the accept", server.accept()).await.unwrap();
        carries(&mut client, &mut accepted, "served in its place").await;
    });
}

#[test]
fn a_server_between_its_bind_and_its_listen_holds_the_name() {
    let runtime = TempDir::new("ipc-lock");
    current_thread().block_on(async {
        // Another server mid-bind: it holds the name's lock, and its socket does not listen yet.
        let path = make_folder(&runtime).join(NAME);
        let lock = fs::File::create(folder(&runtime).join(format!("{NAME}.lock"))).unwrap();
        flock(&lock, FlockOperation::NonBlockingLockExclusive).unwrap();
        let socket = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None).unwrap();
        rustix::net::bind(&socket, &SocketAddrUnix::new(path.as_path()).unwrap()).unwrap();
        let bound = fs::symlink_metadata(&path).unwrap().ino();
        // A second name for the socket's file, outside the folder, keeps its inode in use once
        // the file at the name is removed, so a new file at the name never gets its number.
        fs::hard_link(&path, runtime.0.join("first-socket")).unwrap();

        assert!(
            matches!(PipeServer::bind_in(&runtime.0, NAME, None), Err(IpcError::NameTaken { .. })),
            "a connect to it is refused, yet the lock says a server holds the name"
        );
        assert_eq!(fs::symlink_metadata(&path).unwrap().ino(), bound, "and its socket is kept");
        rustix::net::listen(&socket, 1).unwrap();
        assert!(UnixStream::connect(&path).is_ok(), "so it listens once its bind is done");

        // A server that left without listening, as one that crashed mid-bind, holds nothing.
        drop((socket, lock));
        let server = PipeServer::bind_in(&runtime.0, NAME, None).unwrap();
        assert_ne!(fs::symlink_metadata(&path).unwrap().ino(), bound, "its socket is replaced");
        let lock_path = folder(&runtime).join(format!("{NAME}.lock"));
        let opened = fs::File::open(&lock_path).unwrap();
        let try_lock = || flock(&opened, FlockOperation::NonBlockingLockExclusive);
        assert_eq!(try_lock(), Err(Errno::WOULDBLOCK), "the new server holds the lock");
        drop(server);
        assert!(!lock_path.exists(), "a server removes its lock file as it goes");
        assert_eq!(try_lock(), Ok(()), "and its lock goes with it");
        let next = PipeServer::bind_in(&runtime.0, NAME, None).unwrap();
        assert!(lock_path.exists(), "so the name is free, and the next server makes a new one");
        drop(next);
    });
}

#[test]
fn a_child_started_while_a_server_lives_does_not_hold_its_name() {
    let runtime = TempDir::new("ipc-inherit");
    current_thread().block_on(async {
        let block = hold_block(&runtime.0);
        let server = PipeServer::bind_in(&runtime.0, NAME, None).unwrap();
        let lock_path = folder(&runtime).join(format!("{NAME}.lock"));
        let opened = fs::File::open(&lock_path).unwrap();
        // The supervisor's spawn closes no descriptor in the child, so a lock that did not close
        // on exec would stay held by every child the server's process started.
        // The child waits on `block` until the end, so it runs through every check below.
        let mut child = spawn(&helper("block", &runtime.0)).unwrap();
        drop(server);
        assert_eq!(
            flock(&opened, FlockOperation::NonBlockingLockExclusive),
            Ok(()),
            "the lock goes with its server while the child runs"
        );
        drop(opened);
        assert!(
            PipeServer::bind_in(&runtime.0, NAME, None).is_ok(),
            "so the name is free for the next server"
        );
        drop(block);
        let status = soon("the child's exit", child.wait()).await.unwrap();
        assert!(status.success(), "{status:?}");
    });
}

#[test]
fn bind_and_connect_outside_a_runtime_are_errors() {
    let runtime = TempDir::new("ipc-no-runtime");
    let tokio = current_thread();
    let _server = tokio.block_on(async { PipeServer::bind_in(&runtime.0, NAME, None).unwrap() });
    assert!(
        matches!(PipeServer::bind_in(&runtime.0, "second", None), Err(IpcError::NoRuntime)),
        "a server outside a runtime is an error, not a panic"
    );
    assert!(!folder(&runtime).join("second").exists(), "and leaves no socket's file behind");
    assert!(
        matches!(PipeConn::connect_in(&runtime.0, NAME), Err(IpcError::NoRuntime)),
        "and so is a client of a socket that exists"
    );
}

#[test]
fn a_client_is_told_who_serves_it() {
    let runtime = TempDir::new("ipc-facts");
    current_thread().block_on(async {
        let mut server = PipeServer::bind_in(&runtime.0, NAME, None).unwrap();
        let client = PipeConn::connect_in(&runtime.0, NAME).unwrap();
        let _served = soon("accept", server.accept()).await.unwrap();
        super::assert_names_this_process(&client);
    });
}

#[test]
fn a_connection_names_the_process_at_each_end() {
    let runtime = TempDir::new("ipc-pids");
    current_thread().block_on(async {
        let mut server = PipeServer::bind_in(&runtime.0, NAME, None).unwrap();
        let spec = helper("pipe-client", &runtime.0)
            .envs([("XDG_RUNTIME_DIR", runtime.0.as_os_str())])
            .envs([(PIPE_ENV, NAME)]);
        let mut child = spawn(&spec).unwrap();
        let child_pid = child.id().unwrap();
        let me = std::process::id();

        let conn = soon("accept", server.accept()).await.unwrap();
        assert_eq!(conn.client_pid().unwrap(), child_pid, "the client end is the child");
        assert_eq!(conn.server_pid().unwrap(), me, "the server end is this process");

        let mut lines = BufReader::new(conn).lines();
        let line = soon("the child's line", lines.next_line()).await.unwrap().unwrap();
        assert_eq!(line, format!("{me} {child_pid}"), "the client reads the same two ids");

        drop(lines);
        let status = soon("the child's exit", child.wait()).await.unwrap();
        assert!(status.success(), "the helper saw the close and left: {status:?}");
    });
}

#[test]
fn the_socket_listens_while_connections_are_open() {
    let runtime = TempDir::new("ipc-listens");
    current_thread().block_on(async {
        let mut server = PipeServer::bind_in(&runtime.0, NAME, None).unwrap();
        let before = Moment::now();

        let mut first_client = PipeConn::connect_in(&runtime.0, NAME).unwrap();
        let mut first_served = soon("the first accept", server.accept()).await.unwrap();
        // The first connection is still open, and the next client is served by the same socket.
        let mut second_client = PipeConn::connect_in(&runtime.0, NAME).unwrap();
        let mut second_served = soon("the second accept", server.accept()).await.unwrap();
        let after = Moment::now();

        carries(&mut first_client, &mut first_served, "one, to the server").await;
        carries(&mut first_served, &mut first_client, "one, to the client").await;
        carries(&mut second_client, &mut second_served, "two, to the server").await;
        carries(&mut second_served, &mut second_client, "two, to the client").await;

        assert!(before <= first_client.since(), "connected after the test began");
        assert!(first_client.since() <= first_served.since(), "accepted after it connected");
        assert!(first_served.since() <= second_served.since(), "the second was accepted later");
        assert!(second_served.since() <= after, "and before the test read the clock again");
        // The unit and epoch of a process's creation time on Windows, as on every OS, so the two
        // can be compared: this process began before the test and less than an hour earlier.
        let started = this_process_started();
        assert!(started <= before.as_filetime(), "a file time, after this process began");
        assert!(before.as_filetime().abs_diff(started) < 36_000_000_000, "and not long after");
    });
}

#[test]
fn an_accept_out_of_descriptors_is_an_error_and_keeps_the_connection() {
    let runtime = TempDir::new("ipc-fds");
    current_thread().block_on(async {
        let mut child = spawn(&helper("pipe-out-of-fds", &runtime.0)).unwrap();
        let (said, _lines) = soon("the helper's report", read_ready(&mut child)).await;
        assert_eq!(
            said, "next-instance next-instance kept",
            "with no descriptor free each accept says so, and the client waits to be handed over"
        );
        let status = soon("the helper's exit", child.wait()).await.unwrap();
        assert!(status.success(), "the helper served the client it kept: {status:?}");
    });
}

#[test]
fn connect_tells_a_missing_server_from_a_busy_one() {
    let runtime = TempDir::new("ipc-missing");
    current_thread().block_on(async {
        let missing =
            |name| matches!(PipeConn::connect_in(&runtime.0, name), Err(IpcError::NoServer { .. }));
        assert!(missing(NAME), "no server has made the folder");
        // A runtime folder that does not exist can hold no server, as at `bind`, so the client
        // hears of it as an error, not as a core that has not started yet.
        let gone = runtime.0.join("gone");
        assert!(
            matches!(PipeConn::connect_in(&gone, NAME), Err(IpcError::Os { call: "open", .. })),
            "a missing runtime folder"
        );
        let path = make_folder(&runtime).join(NAME);
        assert!(missing(NAME), "the folder holds no socket of that name");
        drop(UnixListener::bind(&path).unwrap());
        assert!(missing(NAME), "a socket nothing listens on, as a crash leaves it");
        fs::remove_file(&path).unwrap();

        drop(PipeServer::bind_in(&runtime.0, NAME, None).unwrap());
        assert!(!path.exists(), "a server that is dropped removes its socket's file");
        assert!(missing(NAME), "so its clients find no server");

        let _server = PipeServer::bind_in(&runtime.0, "busy", Some(0)).unwrap();
        let _waiting = PipeConn::connect_in(&runtime.0, "busy").unwrap();
        assert!(
            matches!(PipeConn::connect_in(&runtime.0, "busy"), Err(IpcError::Busy { .. })),
            "its backlog already holds a client"
        );
    });
}

#[test]
fn a_dropped_server_leaves_a_socket_another_process_put_at_its_name() {
    let runtime = TempDir::new("ipc-replaced");
    current_thread().block_on(async {
        let server = PipeServer::bind_in(&runtime.0, NAME, None).unwrap();
        let path = folder(&runtime).join(NAME);
        fs::remove_file(&path).unwrap();
        let _other = UnixListener::bind(&path).unwrap();
        drop(server);
        assert!(path.exists(), "the drop removes only the file its server made");
        assert!(UnixStream::connect(&path).is_ok(), "and the other socket still listens");
    });
}

#[test]
fn the_folder_is_the_users_alone() {
    let runtime = TempDir::new("ipc-folder");
    current_thread().block_on(async {
        let _server = PipeServer::bind_in(&runtime.0, NAME, None).unwrap();
        let made = fs::symlink_metadata(folder(&runtime)).unwrap();
        assert!(made.is_dir(), "bind makes a folder");
        assert_eq!(made.mode() & 0o777, 0o700, "with mode 0700");
        let user = fs::metadata(&runtime.0).unwrap().uid();
        assert_eq!(made.uid(), user, "owned by the user");
        let lock = fs::symlink_metadata(folder(&runtime).join(format!("{NAME}.lock"))).unwrap();
        assert!(lock.is_file(), "and the lock that holds the name is a plain file");
        assert_eq!(lock.mode() & 0o777, 0o600, "with mode 0600");

        // A folder that grants group or others anything is refused, never repaired.
        let open = TempDir::new("ipc-folder-open");
        make_folder(&open);
        fs::set_permissions(folder(&open), fs::Permissions::from_mode(0o755)).unwrap();
        let refused = |result: Result<(), IpcError>| {
            matches!(result, Err(IpcError::Os { call: "fstat", source })
                if source.kind() == std::io::ErrorKind::PermissionDenied)
        };
        assert!(refused(PipeServer::bind_in(&open.0, NAME, None).map(drop)), "bind refuses it");
        assert!(!folder(&open).join(NAME).exists(), "and binds no socket there");
        assert!(refused(PipeConn::connect_in(&open.0, NAME).map(drop)), "so does a client");
        let left = fs::metadata(folder(&open)).unwrap().mode() & 0o777;
        assert_eq!(left, 0o755, "and the folder is left as it was");

        // A link in the folder's place is not followed, even to a folder of the user's.
        let linked = TempDir::new("ipc-folder-link");
        std::os::unix::fs::symlink(folder(&runtime), folder(&linked)).unwrap();
        assert!(
            matches!(
                PipeServer::bind_in(&linked.0, "linked", None),
                Err(IpcError::Os { call: "openat", .. })
            ),
            "bind refuses a link"
        );
        assert!(
            matches!(
                PipeConn::connect_in(&linked.0, NAME),
                Err(IpcError::Os { call: "openat", .. })
            ),
            "and so does a client"
        );

        // Nor is a link in the place of a name's lock file, which bind would otherwise make.
        let target = runtime.0.join("made-through-a-link");
        std::os::unix::fs::symlink(&target, folder(&runtime).join("pointed.lock")).unwrap();
        assert!(
            matches!(
                PipeServer::bind_in(&runtime.0, "pointed", None),
                Err(IpcError::Os { call: "openat", .. })
            ),
            "bind refuses a link at the lock file"
        );
        assert!(!target.exists(), "and makes nothing where it points");
        assert!(!folder(&runtime).join("pointed").exists(), "nor a socket at the name");
    });
}

#[test]
fn a_client_that_left_before_the_accept_does_not_stop_the_server() {
    let runtime = TempDir::new("ipc-left");
    current_thread().block_on(async {
        let mut server = PipeServer::bind_in(&runtime.0, NAME, None).unwrap();
        drop(UnixStream::connect(folder(&runtime).join(NAME)).unwrap());

        // The kernel hands over a client that left, and it carries nothing either way.
        let mut left = soon("the accept of the client that left", server.accept())
            .await
            .expect("a client that left is no error for the caller");
        let mut got = [0_u8; 1];
        let read = soon("the read of the client that left", left.read(&mut got)).await;
        assert_eq!(read.unwrap(), 0, "the client that left sends nothing");
        assert!(left.write_all(b"lost").await.is_err(), "and nothing reaches it");

        let mut client = PipeConn::connect_in(&runtime.0, NAME).unwrap();
        let mut accepted = soon("the accept after it", server.accept()).await.unwrap();
        carries(&mut client, &mut accepted, "still serving").await;
    });
}

/// Runs the helper `spec` and answers what it said, once it has exited with success.
async fn helper_says(spec: &ChildSpec) -> String {
    let mut child = spawn(spec).unwrap();
    let (said, _lines) = soon("the helper's report", read_ready(&mut child)).await;
    let status = soon("the helper's exit", child.wait()).await.unwrap();
    assert!(status.success(), "{status:?}");
    said
}

#[test]
fn bind_and_connect_find_the_folder_through_xdg_runtime_dir() {
    let runtime = TempDir::new("ipc-env");
    let own = format!("/run/user/{}", rustix::process::geteuid().as_raw());
    // A connect there to a name no core serves finds no server where the folder exists, as in
    // a logind session, and answers a missing folder as an error, as on WSL without systemd.
    let answer = if Path::new(&own).is_dir() { "no-server" } else { "open" };
    let fallback = format!("{own} {answer}");
    current_thread().block_on(async {
        let spec = helper("pipe-env", &runtime.0).envs([("XDG_RUNTIME_DIR", &runtime.0)]);
        assert_eq!(helper_says(&spec).await, "ok ok", "a server and a client in that folder");
        assert!(folder(&runtime).is_dir(), "the helper served from the folder the variable named");
        assert!(!folder(&runtime).join(NAME).exists(), "and removed its socket's file as it left");

        let named = helper("pipe-folder", &runtime.0).envs([("XDG_RUNTIME_DIR", &runtime.0)]);
        let said = helper_says(&named).await;
        assert_eq!(said, format!("{} no-server", runtime.0.display()), "the one it names");
        // Without an absolute path the folder is the user's own under /run/user, where these
        // helpers make nothing, and `connect` looks there too.
        for value in ["", "relative/run"] {
            let spec = helper("pipe-folder", &runtime.0).envs([("XDG_RUNTIME_DIR", value)]);
            assert_eq!(helper_says(&spec).await, fallback, "with XDG_RUNTIME_DIR set to {value:?}");
        }
        // An environment that holds only the helper's own variables, as a session given no
        // XDG_RUNTIME_DIR has.
        let mut unset = helper("pipe-folder", &runtime.0);
        unset.env_clear = true;
        assert_eq!(helper_says(&unset).await, fallback, "with no XDG_RUNTIME_DIR at all");
    });
}

#[test]
fn a_name_too_long_for_a_socket_address_fails_at_bind() {
    let runtime = TempDir::new("ipc-long");
    current_thread().block_on(async {
        let fits = "a".repeat(85);
        assert!(PipeServer::bind_in(&runtime.0, &fits, None).is_ok(), "85 bytes fit");
        let longest = "b".repeat(MAX_PIPE_NAME);
        let refused = PipeServer::bind_in(&runtime.0, &longest, None);
        assert!(
            matches!(&refused, Err(IpcError::Os { call: "bind", source })
                if source.raw_os_error() == Some(Errno::NAMETOOLONG.raw_os_error())),
            "a longer name is refused, never cut: {refused:?}"
        );
        assert!(
            matches!(
                PipeConn::connect_in(&runtime.0, &longest),
                Err(IpcError::Os { call: "connect", .. })
            ),
            "and a client of it is refused too"
        );
    });
}
