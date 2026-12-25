//! Tests of the `ipc` module's macOS forms against real Unix sockets. Each test serves from a
//! folder of its own in place of the user's cache folder, except the one that shows where the
//! public calls look, which serves a name of this process's own there. The helpers are this
//! test binary run again. Every wait has a bound, and nothing sleeps.

use std::fs;
use std::future::poll_fn;
use std::os::fd::{AsFd as _, AsRawFd as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use rustix::fs::{FlockOperation, flock};
use rustix::io::{Errno, FdFlags, fcntl_setfd};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::time::timeout;

use super::super::{
    EXITS_WITHIN, TempDir, current_thread, helper, hold_block, read_ready, say_ready,
};
use crate::ipc::macos::{ASKED, TURN, accept, alone};
use crate::ipc::{IpcError, MAX_PIPE_NAME, Moment, PipeConn, PipeServer};
use crate::{SupervisorError, spawn, spawn_detached};

mod turns;

/// The helpers' variable for the socket's name.
const PIPE_ENV: &str = "EILEEN_SV_PIPE";

/// The name a test serves when it needs only one.
const NAME: &str = "eileen-test";

/// The folder `bind` makes in a cache folder.
fn folder(cache: &TempDir) -> PathBuf {
    cache.0.join("eileen")
}

/// Makes the folder as `bind` would, for a test that puts a file in it first.
fn make_folder(cache: &TempDir) -> PathBuf {
    fs::DirBuilder::new().mode(0o700).create(folder(cache)).unwrap();
    folder(cache)
}

/// `path` by its folder's device and inode, for the plain calls a test makes: a folder of a
/// test's own is often too deep for a socket's address.
fn short(path: &Path) -> PathBuf {
    let folder = fs::metadata(path.parent().unwrap()).unwrap();
    let folder = format!("/.vol/{}/{}", folder.dev(), folder.ino());
    Path::new(&folder).join(path.file_name().unwrap())
}

/// Adds `entry` to the access control list of `path`, as a user or an installer can.
pub(in crate::tests) fn add_acl(path: &Path, entry: &str) {
    let spec = crate::ChildSpec::new("test.chmod", "/bin/chmod").args([
        "+a".as_ref(),
        entry.as_ref(),
        path.as_os_str(),
    ]);
    let status = crate::child::base_command(&spec).status().unwrap();
    assert!(status.success(), "chmod +a {entry}: {status:?}");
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

/// The helper children of these tests.
pub(in crate::tests) fn helper_entry(mode: &str, dir: &Path) {
    current_thread().block_on(async {
        match mode {
            "pipe-client" => helper_client().await,
            "pipe-out-of-fds" => helper_out_of_fds(dir).await,
            "pipe-moved" => helper_moved(),
            other => panic!("unknown helper {other}"),
        }
    });
}

/// Connects to the socket its environment names, writes the process ids it reads from its end,
/// and stays until the server closes the connection.
async fn helper_client() {
    let mut conn = PipeConn::connect(&std::env::var(PIPE_ENV).unwrap()).unwrap();
    let line = format!("{} {}\n", conn.server_pid().unwrap(), conn.client_pid().unwrap());
    conn.write_all(line.as_bytes()).await.unwrap();
    let mut rest = Vec::new();
    let _closed = soon("the server's close", conn.read_to_end(&mut rest)).await;
}

/// Says whether the public calls refuse the user's cache folder, in the helper's environment.
fn helper_moved() {
    let name = format!("eileen-test-moved-{}", std::process::id());
    let calls = [PipeServer::bind(&name).map(drop), PipeConn::connect(&name).map(drop)];
    let refused = calls.map(|call| matches!(call, Err(IpcError::Os { call: "confstr", .. })));
    say_ready(&format!("{refused:?}"));
}

/// Accepts twice while this process can open no descriptor, then once more after it can, and
/// says what became of each client: a helper does this, since the limit is the whole process's.
async fn helper_out_of_fds(dir: &Path) {
    let mut server = PipeServer::bind_in(dir, NAME, None).unwrap();
    let mut clients = [NAME; 2].map(|name| PipeConn::connect_in(dir, name).unwrap());
    let mut said = Vec::new();
    {
        let _full = DescriptorLimit::reached();
        for client in &mut clients {
            let refused = soon("a refused accept", server.accept()).await;
            assert!(matches!(refused, Err(IpcError::NextInstance { .. })), "{refused:?}");
            let told = soon("the refused client's read", client.read(&mut [0; 1])).await;
            said.push(if matches!(told, Ok(0) | Err(_)) { "closed" } else { "open" });
        }
    }
    let mut next = PipeConn::connect_in(dir, NAME).unwrap();
    let mut accepted = soon("the accept that follows", server.accept()).await.unwrap();
    carries(&mut next, &mut accepted, "served").await;
    said.push("served");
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

#[test]
fn bind_refuses_a_name_that_exists() {
    let cache = TempDir::new("ipc-taken");
    current_thread().block_on(async {
        let taken = |name| {
            matches!(PipeServer::bind_in(&cache.0, name, None), Err(IpcError::NameTaken { .. }))
        };
        let _first = PipeServer::bind_in(&cache.0, NAME, None).unwrap();
        assert!(taken(NAME), "our own server holds the name");

        let _plain = UnixListener::bind(short(&folder(&cache).join("plain"))).unwrap();
        assert!(taken("plain"), "and so does a socket another program squats on");
        assert!(!folder(&cache).join("plain.lock").exists(), "and the refused bind's lock goes");

        // macOS refuses a connect to a full backlog as it does one to a socket nothing listens
        // on, so only the lock tells our own busy server from a stale socket.
        let _full = PipeServer::bind_in(&cache.0, "full", Some(1)).unwrap();
        let mut waiting = Vec::new();
        while let Ok(client) = UnixStream::connect(short(&folder(&cache).join("full"))) {
            waiting.push(client);
            assert!(waiting.len() < 64, "a backlog of one fills");
        }
        let bound = fs::symlink_metadata(folder(&cache).join("full")).unwrap().ino();
        assert!(taken("full"), "our server whose backlog is full holds the name by its lock");
        let left = fs::symlink_metadata(folder(&cache).join("full")).unwrap().ino();
        assert_eq!(left, bound, "and its socket is kept");

        let file = folder(&cache).join("file");
        fs::write(&file, "kept").unwrap();
        assert!(taken("file"), "a plain file holds the name");
        assert_eq!(fs::read_to_string(&file).unwrap(), "kept", "and is left as it was");

        // A connect follows the link, and is refused as at a stale socket.
        drop(UnixListener::bind(short(&cache.0.join("stale"))).unwrap());
        let link = folder(&cache).join("link");
        std::os::unix::fs::symlink(cache.0.join("stale"), &link).unwrap();
        assert!(taken("link"), "and so does a link, even to a socket nothing listens on");
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink(), "which is left too");
    });
}

#[test]
fn a_stale_socket_from_a_crash_is_replaced() {
    let cache = TempDir::new("ipc-stale");
    current_thread().block_on(async {
        // A server that crashed leaves its socket's file, which nothing listens on.
        let path = make_folder(&cache).join(NAME);
        drop(UnixListener::bind(short(&path)).unwrap());
        assert!(path.exists(), "the file outlives its listener");

        let mut server = PipeServer::bind_in(&cache.0, NAME, None).unwrap();
        let mut client = PipeConn::connect_in(&cache.0, NAME).unwrap();
        let mut accepted = soon("the accept", server.accept()).await.unwrap();
        carries(&mut client, &mut accepted, "served in its place").await;
    });
}

#[test]
fn a_server_between_its_bind_and_its_listen_holds_the_name() {
    let cache = TempDir::new("ipc-lock");
    current_thread().block_on(async {
        // Another server mid-bind: it holds the name's lock, and its socket does not listen yet.
        let path = make_folder(&cache).join(NAME);
        let lock_path = folder(&cache).join(format!("{NAME}.lock"));
        let lock = fs::File::create(&lock_path).unwrap();
        flock(&lock, FlockOperation::NonBlockingLockExclusive).unwrap();
        let socket = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None).unwrap();
        rustix::net::bind(&socket, &SocketAddrUnix::new(path.as_path()).unwrap()).unwrap();
        let bound = fs::symlink_metadata(&path).unwrap().ino();
        assert!(
            matches!(PipeServer::bind_in(&cache.0, NAME, None), Err(IpcError::NameTaken { .. })),
            "a connect to it is refused, yet the lock says a server holds the name"
        );
        assert_eq!(fs::symlink_metadata(&path).unwrap().ino(), bound, "and its socket is kept");

        // A server that left without listening, as one that crashed mid-bind, holds nothing.
        drop((socket, lock));
        let server = PipeServer::bind_in(&cache.0, NAME, None).unwrap();
        assert_ne!(fs::symlink_metadata(&path).unwrap().ino(), bound, "its socket is replaced");
        let opened = fs::File::open(&lock_path).unwrap();
        let try_lock = || flock(&opened, FlockOperation::NonBlockingLockExclusive);
        assert_eq!(try_lock(), Err(Errno::WOULDBLOCK), "the new server holds the lock");
        drop(server);
        assert!(!lock_path.exists(), "a server removes its lock file as it goes");
        assert_eq!(try_lock(), Ok(()), "and its lock goes with it");
    });
}

#[test]
fn a_child_started_while_a_server_lives_does_not_hold_its_name() {
    let cache = TempDir::new("ipc-inherit");
    current_thread().block_on(async {
        let block = hold_block(&cache.0);
        let server = PipeServer::bind_in(&cache.0, NAME, None).unwrap();
        // The child waits on `block` until the end, so it runs through every check below.
        let mut child = spawn(&helper("block", &cache.0)).unwrap();
        // A copy of the socket in the child would keep it listening after its server went.
        let path = folder(&cache).join(NAME);
        fs::hard_link(&path, cache.0.join("second-name")).unwrap();
        // And a copy of the lock's descriptor would keep the lock, whatever became of its file.
        let lock = cache.0.join("second-lock");
        fs::hard_link(folder(&cache).join(format!("{NAME}.lock")), &lock).unwrap();
        drop(server);
        assert!(!path.exists(), "a server removes its socket's file as it goes");
        assert!(
            UnixStream::connect(short(&cache.0.join("second-name"))).is_err(),
            "nothing listens on it, though the child runs"
        );
        let lock = fs::File::open(&lock).unwrap();
        let free = flock(&lock, FlockOperation::NonBlockingLockExclusive);
        assert_eq!(free, Ok(()), "and nothing holds its lock");
        assert!(
            PipeServer::bind_in(&cache.0, NAME, None).is_ok(),
            "and the name is free for the next server"
        );
        drop(block);
        let status = soon("the child's exit", child.wait()).await.unwrap();
        assert!(status.success(), "{status:?}");
    });
}

#[test]
fn bind_and_connect_outside_a_runtime_are_errors() {
    let cache = TempDir::new("ipc-no-runtime");
    let tokio = current_thread();
    let _server = tokio.block_on(async { PipeServer::bind_in(&cache.0, NAME, None).unwrap() });
    assert!(
        matches!(PipeServer::bind_in(&cache.0, "second", None), Err(IpcError::NoRuntime)),
        "a server outside a runtime is an error, not a panic"
    );
    assert!(!folder(&cache).join("second").exists(), "and leaves no socket's file behind");
    assert!(
        matches!(PipeConn::connect_in(&cache.0, NAME), Err(IpcError::NoRuntime)),
        "and so is a client of a socket that exists"
    );
}

#[test]
fn a_client_is_told_who_serves_it() {
    let cache = TempDir::new("ipc-facts");
    current_thread().block_on(async {
        let mut server = PipeServer::bind_in(&cache.0, NAME, None).unwrap();
        let client = PipeConn::connect_in(&cache.0, NAME).unwrap();
        super::assert_names_this_process(&client);
        let _served = soon("accept", server.accept()).await.unwrap();
        super::assert_names_this_process(&client);
    });
}

/// The public calls, in the user's own cache folder. The helper gets an environment that would
/// move a folder found through one, and still reaches this server.
#[test]
fn a_connection_names_the_process_at_each_end() {
    let dir = TempDir::new("ipc-pids");
    current_thread().block_on(async {
        let name = format!("eileen-test-pids-{}", std::process::id());
        let mut server = PipeServer::bind(&name).unwrap();
        let moved = ["XDG_RUNTIME_DIR", "TMPDIR", "HOME"].map(|var| (var, dir.0.as_os_str()));
        let spec = helper("pipe-client", &dir.0).envs(moved).envs([(PIPE_ENV, &name)]);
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

/// The one variable that moves the folder `confstr` names, whatever it is set to: two servers of
/// one name in two folders would both hold it.
#[test]
fn a_cache_folder_moved_by_its_variable_is_refused() {
    let dir = TempDir::new("ipc-moved");
    current_thread().block_on(async {
        for (suffix, refused) in [("eileen-test", true), ("C", true), ("", false)] {
            let spec = helper("pipe-moved", &dir.0).envs([("DIRHELPER_USER_DIR_SUFFIX", suffix)]);
            let mut child = spawn(&spec).unwrap();
            let (said, _lines) = soon("the helper's report", read_ready(&mut child)).await;
            assert_eq!(said, format!("{:?}", [refused; 2]), "bind and connect with {suffix:?}");
            let _status = soon("the helper's exit", child.wait()).await.unwrap();
        }
    });
}

/// Runs `act` on another thread while this one stands inside an accept, between the accept and
/// the mark that closes the connection on exec, and answers what it gave once that is over. It
/// must ask for its turn, and wait: an `act` that does not ask ends.
fn beside_an_accept<T: Send + 'static>(what: &str, act: impl FnOnce() -> T + Send + 'static) -> T {
    let (mut client, accepted) = UnixStream::pair().unwrap();
    // `act` can be back a moment before the child's exec has closed the last of its copies, so the
    // client waits for that. macOS takes a limit only while the other end is open.
    client.set_read_timeout(Some(EXITS_WITHIN)).unwrap();
    let accepting = TURN.lock().unwrap();
    let asked = ASKED.load(Ordering::Relaxed);
    fcntl_setfd(&accepted, FdFlags::empty()).unwrap();
    let runtime = tokio::runtime::Handle::current();
    let acts = eileen_stdx::thread::spawn_named("test.act", move || {
        let _runtime = runtime.enter();
        act()
    });
    let acts = acts.unwrap();
    while !acts.is_finished() && ASKED.load(Ordering::Relaxed) == asked {
        std::thread::yield_now();
    }
    assert!(!acts.is_finished(), "{what} does not wait for the accept");
    fcntl_setfd(&accepted, FdFlags::CLOEXEC).unwrap();
    drop(accepting);
    let done = acts.join().unwrap();
    drop(accepted);
    let read = std::io::Read::read(&mut client, &mut [0; 1]);
    assert_eq!(read.unwrap(), 0, "{what} left no copy of the connection, so its client is told");
    done
}

#[test]
fn a_child_starts_only_once_no_socket_is_half_made() {
    let cache = TempDir::new("ipc-window");
    let block = hold_block(&cache.0);
    current_thread().block_on(async {
        let blocks = [helper("block", &cache.0), helper("block", &cache.0)];
        let [supervised, detached] = blocks;
        let mut child = beside_an_accept("a child", move || spawn(&supervised)).unwrap();
        beside_an_accept("a detached child", move || spawn_detached(&detached)).unwrap();
        // A socket is made and marked as an accept's is, so it keeps out what an accept does.
        let dir = cache.0.clone();
        let bind = move || PipeServer::bind_in(&dir, NAME, None);
        let _server = beside_an_accept("a server's socket", bind).unwrap();
        let dir = cache.0.clone();
        beside_an_accept("a client's", move || PipeConn::connect_in(&dir, NAME)).unwrap();
        drop(block);
        let status = soon("the child's exit", child.wait()).await.unwrap();
        assert!(status.success(), "{status:?}");
    });
}

#[test]
fn an_accept_keeps_a_child_from_starting_only_while_it_polls() {
    current_thread().block_on(async {
        let may_start = || TURN.try_lock().is_ok();
        let mut polls = 0;
        let accepted = accept(|_cx| {
            assert!(!may_start(), "no child starts while a connection may be half accepted");
            polls += 1;
            if polls == 1 { Poll::Pending } else { Poll::Ready(()) }
        });
        let mut accepted = std::pin::pin!(accepted);
        let first = poll_fn(|cx| Poll::Ready(accepted.as_mut().poll(cx).is_pending())).await;
        assert!(first && may_start(), "one does while the accept waits for a client");
        accepted.await;
    });
}

/// A waker that only records that it was woken.
struct Woken(AtomicBool);

impl Wake for Woken {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// A start that hangs, as one of a program on a file system that has stopped answering does.
#[test]
fn a_start_that_hangs_holds_no_other_thread_for_good() {
    let cache = TempDir::new("ipc-hangs");
    current_thread().block_on(async {
        let mut server = PipeServer::bind_in(&cache.0, NAME, None).unwrap();
        let _client = PipeConn::connect_in(&cache.0, NAME).unwrap();
        let (begins, begun) = sync_channel(1);
        let (end, ends) = sync_channel::<()>(1);
        let hangs = move || {
            alone(|| {
                begins.send(()).unwrap();
                Ok(ends.recv_timeout(EXITS_WITHIN))
            })
        };
        let hangs = eileen_stdx::thread::spawn_named("test.hangs", hangs).unwrap();
        begun.recv_timeout(EXITS_WITHIN).unwrap();

        let mut accepted = std::pin::pin!(server.accept());
        for _ in 0..2 {
            let moment = timeout(Duration::from_millis(1), accepted.as_mut()).await;
            assert!(moment.is_err(), "it waits, though a client is there, and a deadline counts");
        }
        assert_eq!(
            TURN.lock().unwrap().kept_out.len(),
            1,
            "it is told once, however often it polled"
        );
        let refused = spawn(&helper("block", &cache.0));
        assert!(
            matches!(&refused, Err(SupervisorError::Spawn { source, .. })
                if source.kind() == std::io::ErrorKind::TimedOut),
            "another start gives up: {refused:?}"
        );
        assert!(!hangs.is_finished(), "all while the first still hangs");
        let woken = Arc::new(Woken(AtomicBool::new(false)));
        let waker = Waker::from(Arc::clone(&woken));
        let pending = accepted.as_mut().poll(&mut Context::from_waker(&waker)).is_pending();
        assert!(pending, "and still waits for it");
        end.send(()).unwrap();
        hangs.join().unwrap().unwrap().unwrap();
        assert!(woken.0.load(Ordering::Relaxed), "the start's end wakes the accept it kept out");
        soon("the accept", accepted).await.unwrap();
    });
}

/// Children started without a pause would shut out an accept that only tried in between.
#[test]
fn a_start_gives_way_to_an_accept_that_an_earlier_one_kept_out() {
    let mut accepted = Box::pin(accept(|_cx| Poll::Ready(())));
    let mut cx = Context::from_waker(Waker::noop());
    let kept_out = alone(|| Ok(accepted.as_mut().poll(&mut cx).is_pending())).unwrap();
    assert!(kept_out, "no accept while a child starts");
    let asked = Moment::now().as_filetime();
    let gave_way = alone(|| Ok(Moment::now().as_filetime() - asked)).unwrap();
    assert!(gave_way >= 50_000, "it had 5 ms to go first, not {gave_way}00 ns");
    drop(accepted);
    assert!(TURN.lock().unwrap().kept_out.is_empty(), "one that was dropped is waited for no more");
}

/// The checker's measure, with the turn held in place of a start that hangs: on a runtime of two
/// workers one task hangs in a start and another waits for its turn, and a third still runs, its
/// timer fires and its accept waits, while the second still waits.
#[test]
fn a_start_that_hangs_on_a_worker_leaves_the_runtime_running() {
    let runtime =
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let _entered = runtime.enter();
    let (begins, begun) = sync_channel(1);
    let (end, ends) = sync_channel::<()>(1);
    let asked = ASKED.load(Ordering::Relaxed);
    let hangs = eileen_rt::task::spawn("test.hangs", async move {
        alone(|| {
            begins.send(()).unwrap();
            Ok(ends.recv_timeout(EXITS_WITHIN))
        })
    });
    begun.recv_timeout(EXITS_WITHIN).unwrap();
    let (waited, waits) = sync_channel(1);
    let next = eileen_rt::task::spawn("test.next", async move {
        waited.send(alone(|| Ok(()))).unwrap();
    });
    while ASKED.load(Ordering::Relaxed) < asked + 2 {
        std::thread::yield_now();
    }
    let (ran, runs) = sync_channel(1);
    let other = eileen_rt::task::spawn("test.other", async move {
        let kept_out = timeout(Duration::from_millis(1), accept(|_cx| Poll::Ready(()))).await;
        ran.send(kept_out.is_err()).unwrap();
    });
    let kept_out = runs.recv_timeout(EXITS_WITHIN).unwrap();
    assert!(kept_out, "the accept waits for the start, and its deadline still counts");
    assert!(waits.try_recv().is_err(), "another task runs while a start still waits for its turn");
    end.send(()).unwrap();
    let waited = waits.recv_timeout(EXITS_WITHIN).unwrap();
    assert!(waited.is_ok(), "the start that waited goes next: {waited:?}");
    runtime.block_on(async {
        hangs.await.unwrap().unwrap().unwrap();
        next.await.unwrap();
        other.await.unwrap();
    });
}

#[test]
fn the_socket_listens_while_connections_are_open() {
    let cache = TempDir::new("ipc-listens");
    current_thread().block_on(async {
        let mut server = PipeServer::bind_in(&cache.0, NAME, None).unwrap();
        let before = Moment::now().as_filetime();

        let mut first_client = PipeConn::connect_in(&cache.0, NAME).unwrap();
        let mut first_served = soon("the first accept", server.accept()).await.unwrap();
        // The first connection is still open, and the next client is served by the same socket.
        let mut second_client = PipeConn::connect_in(&cache.0, NAME).unwrap();
        let mut second_served = soon("the second accept", server.accept()).await.unwrap();
        let after = Moment::now().as_filetime();

        carries(&mut first_client, &mut first_served, "one, to the server").await;
        carries(&mut first_served, &mut first_client, "one, to the client").await;
        carries(&mut second_client, &mut second_served, "two, to the server").await;
        carries(&mut second_served, &mut second_client, "two, to the client").await;

        let at = |conn: &PipeConn| conn.since().as_filetime();
        assert!(before <= at(&first_client), "connected after the test began");
        assert!(at(&first_client) <= at(&first_served), "accepted after it connected");
        assert!(at(&first_served) <= at(&second_served), "the second was accepted later");
        assert!(at(&second_served) <= after, "and before the test read the clock again");
    });
}

#[test]
fn an_accept_out_of_descriptors_is_an_error_and_ends_that_connection_alone() {
    let cache = TempDir::new("ipc-fds");
    current_thread().block_on(async {
        let mut child = spawn(&helper("pipe-out-of-fds", &cache.0)).unwrap();
        let (said, _lines) = soon("the helper's report", read_ready(&mut child)).await;
        assert_eq!(
            said, "closed closed served",
            "with no descriptor free each accept says so and its client is told, then all is well"
        );
        let status = soon("the helper's exit", child.wait()).await.unwrap();
        assert!(status.success(), "the helper served the client that came after: {status:?}");
    });
}

#[test]
fn connect_says_when_no_server_can_be_reached() {
    let cache = TempDir::new("ipc-missing");
    current_thread().block_on(async {
        let missing =
            |name| matches!(PipeConn::connect_in(&cache.0, name), Err(IpcError::NoServer { .. }));
        assert!(missing(NAME), "no server has made the folder");
        assert!(!folder(&cache).exists(), "and a client makes none");
        let path = make_folder(&cache).join(NAME);
        assert!(missing(NAME), "the folder holds no socket of that name");
        drop(UnixListener::bind(short(&path)).unwrap());
        assert!(missing(NAME), "a socket nothing listens on, as a crash leaves it");
        fs::remove_file(&path).unwrap();

        drop(PipeServer::bind_in(&cache.0, NAME, None).unwrap());
        assert!(!path.exists(), "a server that is dropped removes its socket's file");
        assert!(missing(NAME), "so its clients find no server");
    });
}

#[test]
fn a_dropped_server_leaves_a_socket_another_process_put_at_its_name() {
    let cache = TempDir::new("ipc-replaced");
    current_thread().block_on(async {
        let server = PipeServer::bind_in(&cache.0, NAME, None).unwrap();
        let path = folder(&cache).join(NAME);
        fs::remove_file(&path).unwrap();
        let _other = UnixListener::bind(short(&path)).unwrap();
        drop(server);
        assert!(path.exists(), "the drop removes only the file its server made");
        assert!(UnixStream::connect(short(&path)).is_ok(), "and the other socket still listens");
    });
}

#[test]
fn the_folder_is_the_users_alone() {
    let cache = TempDir::new("ipc-folder");
    current_thread().block_on(async {
        let _server = PipeServer::bind_in(&cache.0, NAME, None).unwrap();
        let made = fs::symlink_metadata(folder(&cache)).unwrap();
        assert!(made.is_dir(), "bind makes a folder");
        assert_eq!(made.mode() & 0o777, 0o700, "with mode 0700");
        assert_eq!(made.uid(), rustix::process::geteuid().as_raw(), "owned by the user");
        let lock = fs::symlink_metadata(folder(&cache).join(format!("{NAME}.lock"))).unwrap();
        assert!(lock.is_file(), "and the lock that holds the name is a plain file");
        assert_eq!(lock.mode() & 0o777, 0o600, "with mode 0600");

        // A folder that grants anyone else anything is refused, never repaired: by its mode, or
        // by an access control list, which macOS reads before the mode and which mode 0700 hides.
        let refuses = |cache: &TempDir, call: &str, why: &str| {
            let denied = |result: Result<(), IpcError>| {
                matches!(result, Err(IpcError::Os { call: c, source })
                    if c == call && source.kind() == std::io::ErrorKind::PermissionDenied)
            };
            assert!(denied(PipeServer::bind_in(&cache.0, NAME, None).map(drop)), "bind: {why}");
            assert!(!folder(cache).join(NAME).exists(), "and binds no socket there: {why}");
            assert!(denied(PipeConn::connect_in(&cache.0, NAME).map(drop)), "a client: {why}");
        };
        let open = TempDir::new("ipc-folder-open");
        make_folder(&open);
        for (mode, why) in [(0o755, "others may list it"), (0o701, "others may enter it")] {
            fs::set_permissions(folder(&open), fs::Permissions::from_mode(mode)).unwrap();
            refuses(&open, "fstat", why);
            let left = fs::metadata(folder(&open)).unwrap().mode() & 0o777;
            assert_eq!(left, mode, "and the folder is left as it was");
        }

        let listed = TempDir::new("ipc-folder-acl");
        make_folder(&listed);
        add_acl(&folder(&listed), "everyone allow list,search,add_file");
        assert_eq!(fs::metadata(folder(&listed)).unwrap().mode() & 0o777, 0o700, "mode 0700");
        refuses(&listed, "acl_get_fd_np", "everyone may add a file");
    });
}

#[test]
fn a_link_in_place_of_the_folder_or_a_lock_file_is_not_followed() {
    let cache = TempDir::new("ipc-links");
    current_thread().block_on(async {
        let _server = PipeServer::bind_in(&cache.0, NAME, None).unwrap();
        let refused = |result: Result<(), IpcError>| {
            matches!(result, Err(IpcError::Os { call: "openat", .. }))
        };
        // Even to a folder of the user's own.
        let linked = TempDir::new("ipc-folder-link");
        std::os::unix::fs::symlink(folder(&cache), folder(&linked)).unwrap();
        assert!(refused(PipeServer::bind_in(&linked.0, "linked", None).map(drop)), "bind");
        assert!(refused(PipeConn::connect_in(&linked.0, NAME).map(drop)), "and a client");

        let target = cache.0.join("made-through-a-link");
        std::os::unix::fs::symlink(&target, folder(&cache).join("pointed.lock")).unwrap();
        assert!(refused(PipeServer::bind_in(&cache.0, "pointed", None).map(drop)), "a lock file");
        assert!(!target.exists(), "and makes nothing where it points");
        assert!(!folder(&cache).join("pointed").exists(), "nor a socket at the name");
    });
}

#[test]
fn a_client_that_left_before_the_accept_does_not_stop_the_server() {
    let cache = TempDir::new("ipc-left");
    current_thread().block_on(async {
        let mut server = PipeServer::bind_in(&cache.0, NAME, None).unwrap();
        drop(UnixStream::connect(short(&folder(&cache).join(NAME))).unwrap());

        // The kernel hands over a client that left, and it carries nothing either way.
        let mut left = soon("the accept of the client that left", server.accept())
            .await
            .expect("a client that left is no error for the caller");
        assert!(left.client_pid().is_err(), "no process is named for it");
        let mut got = [0_u8; 1];
        let read = soon("the read of the client that left", left.read(&mut got)).await;
        assert_eq!(read.unwrap(), 0, "the client that left sends nothing");
        assert!(left.write_all(b"lost").await.is_err(), "and nothing reaches it");

        let mut client = PipeConn::connect_in(&cache.0, NAME).unwrap();
        let mut accepted = soon("the accept after it", server.accept()).await.unwrap();
        carries(&mut client, &mut accepted, "still serving").await;
    });
}

#[test]
fn a_name_fits_however_deep_the_folder_is_and_one_too_long_is_refused() {
    let cache = TempDir::new("ipc-long");
    current_thread().block_on(async {
        let mut deep = cache.0.clone();
        while deep.as_os_str().len() < 300 {
            deep.push("a-folder-deeper-than-an-address-holds");
        }
        fs::create_dir_all(&deep).unwrap();
        // The longest name in use, a session's dispatcher, is 47 bytes.
        let fits = "a".repeat(64);
        let _server = PipeServer::bind_in(&deep, &fits, None).unwrap();
        assert!(PipeConn::connect_in(&deep, &fits).is_ok(), "64 bytes fit, wherever it is");
        let longest = "b".repeat(MAX_PIPE_NAME);
        let too_long = |result: Result<(), IpcError>, call: &str| {
            matches!(result, Err(IpcError::Os { call: c, source }) if c == call
                && source.raw_os_error() == Some(Errno::NAMETOOLONG.raw_os_error()))
        };
        let bound = PipeServer::bind_in(&deep, &longest, None).map(drop);
        assert!(too_long(bound, "bind"), "a longer name is refused, never cut");
        let connected = PipeConn::connect_in(&deep, &longest).map(drop);
        assert!(too_long(connected, "connect"), "and a client of it is refused too");
    });
}
