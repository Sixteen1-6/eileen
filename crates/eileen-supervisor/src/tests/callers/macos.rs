//! Tests of the caller checks on macOS against real processes: this one, and this test binary
//! run again as a helper. Every wait has a bound, and nothing sleeps.

use std::fs;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::timeout;

use super::super::ipc::macos::add_acl;
use super::super::{
    EXITS_WITHIN, TempDir, current_thread, helper, hold_block, lock_file, read_ready, say_ready,
};
use crate::ipc::{
    IpcError, Moment, Peer, PipeConn, PipeServer, ServerFacts, file_grants_only_user,
    tcp_client_pid, write_user_only,
};
use crate::{ChildSpec, spawn};

/// The name the helper that runs another program connects to, in its test's folder.
const NAME: &str = "eileen-test";

/// The loopback client's variable for the port.
const PORT_ENV: &str = "EILEEN_SV_PORT";

/// The helpers only these tests use.
pub(in crate::tests) fn helper_entry(mode: &str, dir: &Path) {
    match mode {
        "peer-execs" => connect_then_run_another_program(dir),
        "tcp-client-macos" => tcp_client(),
        // Runs until it is killed, once it has said that it does.
        "peer-waits" => {
            say_ready("waiting");
            lock_file(dir).lock().unwrap();
        }
        other => panic!("unknown helper {other}"),
    }
}

/// Connects, and once the server says so runs `cat` in this process: the id, the start and the
/// parent stay, and the connection closes with the old program.
fn connect_then_run_another_program(dir: &Path) {
    current_thread().block_on(async {
        let mut conn = PipeConn::connect_in(dir, NAME).unwrap();
        timeout(EXITS_WITHIN, conn.read_exact(&mut [0; 1])).await.unwrap().unwrap();
        let mut cat = crate::child::base_command(&ChildSpec::new("test.cat", "/bin/cat"));
        panic!("cat did not start: {}", cat.exec());
    });
}

/// Connects to the loopback port its environment names, says its own end, and waits for the
/// test to close the connection.
fn tcp_client() {
    use std::io::Read as _;

    let port: u16 = std::env::var(PORT_ENV).unwrap().parse().unwrap();
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream.set_read_timeout(Some(EXITS_WITHIN)).unwrap();
    say_ready(&stream.local_addr().unwrap().to_string());
    let mut rest = Vec::new();
    let _closed = stream.read_to_end(&mut rest);
}

/// When process `pid` started, as a file time.
fn started(pid: u32) -> u64 {
    crate::ipc::macos::started(crate::ffi::owner(pid).unwrap().started)
}

fn is_gone<T>(pid: u32, result: &Result<T, IpcError>) -> bool {
    matches!(result, Err(IpcError::PeerGone { pid: p, .. }) if *p == pid)
}

#[test]
fn a_peer_names_its_executable() {
    let peer = Peer::open(std::process::id(), Moment::now()).unwrap();
    assert_eq!(peer.pid(), std::process::id(), "the peer is the process asked for");
    let image = peer.image().unwrap().unwrap();
    let exe = fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    assert_eq!(Path::new(&image), exe, "the image is this test binary, with no link in its path");
}

#[test]
fn a_process_created_after_the_connection_is_refused() {
    let dir = TempDir::new("peer-too-new");
    current_thread().block_on(async {
        let _hold = hold_block(&dir.0);
        let mut child = spawn(&helper("block", &dir.0)).unwrap();
        let pid = child.id().unwrap();
        // One microsecond on either side: the kernel stamps a start with the clock `now` reads.
        let created = started(pid);
        let before = Moment::from_filetime(created - 10);
        assert!(
            matches!(Peer::open(pid, before), Err(IpcError::PeerTooNew { pid: p }) if p == pid),
            "a process made after the moment cannot be the one that connected"
        );
        assert!(
            matches!(ServerFacts::look(pid, before), Err(IpcError::PeerTooNew { .. })),
            "nor the one that serves it"
        );
        let peer = Peer::open(pid, Moment::from_filetime(created)).unwrap();
        assert_eq!(peer.pid(), pid, "one made by the moment is opened");
        assert_eq!(ServerFacts::look(pid, Moment::now()).unwrap().pid, pid, "or before now");
        child.start_kill().unwrap();
        let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
    });
}

#[test]
fn a_process_that_cannot_be_opened_is_refused() {
    // The kernel's own process and launchd, which are root's, and an id no process has.
    for pid in [0, 1, u32::MAX] {
        assert!(is_gone(pid, &Peer::open(pid, Moment::now())), "process {pid} is not the user's");
    }
}

#[test]
fn a_peer_that_ends_is_refused_whoever_has_its_id() {
    let dir = TempDir::new("peer-ends");
    current_thread().block_on(async {
        let _hold = hold_block(&dir.0);
        let mut child = spawn(&helper("block", &dir.0)).unwrap();
        let pid = child.id().unwrap();
        let peer = Peer::open(pid, Moment::now()).unwrap();
        assert!(peer.image().unwrap().is_some(), "the image of a running process");
        child.start_kill().unwrap();
        let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
        assert!(is_gone(pid, &peer.image()), "an ended process has no image");
        assert!(is_gone(pid, &Peer::open(pid, Moment::now())), "and cannot be opened");
    });
}

#[test]
fn a_caller_that_runs_another_program_after_it_connected_is_refused() {
    let dir = TempDir::new("peer-execs");
    current_thread().block_on(async {
        let mut server = PipeServer::bind_in(&dir.0, NAME, None).unwrap();
        // Its stdin is a pipe this test holds, so `cat` waits on it until it is killed.
        let mut child = spawn(&helper("peer-execs", &dir.0)).unwrap();
        let mut conn = timeout(EXITS_WITHIN, server.accept()).await.unwrap().unwrap();
        let (pid, since) = (conn.client_pid().unwrap(), conn.since());
        assert_eq!(Some(pid), child.id(), "the helper connected");
        let peer = Peer::open(pid, since).unwrap();
        assert_ne!(peer.image().unwrap().as_deref(), Some("/bin/cat"), "it is this binary");

        conn.write_all(b"g").await.unwrap();
        let ended = timeout(EXITS_WITHIN, conn.read(&mut [0; 1])).await.unwrap();
        assert!(matches!(ended, Ok(0) | Err(_)), "the exec closed the connection: {ended:?}");

        assert!(is_gone(pid, &peer.image()), "the program that was opened no longer runs");
        assert!(is_gone(pid, &Peer::open(pid, since)), "nor does the one that connected");
        // Only the program changed: the id, the start and the user are the same.
        let now = Peer::open(pid, Moment::now()).unwrap();
        assert_eq!(now.image().unwrap().as_deref(), Some("/bin/cat"), "which is what runs now");
        child.start_kill().unwrap();
        let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
    });
}

#[test]
fn an_image_removed_or_replaced_since_the_start_is_not_named() {
    let dir = TempDir::new("peer-image");
    let program = fs::canonicalize(&dir.0).unwrap().join("eileen-test-cat");
    // A copy of this test binary, signed as it was built.
    fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    current_thread().block_on(async {
        let _hold = hold_block(&dir.0);
        let spec = ChildSpec { program: program.clone(), ..helper("peer-waits", &dir.0) };
        let mut child = spawn(&spec).unwrap();
        // macOS kills a program whose file goes before it has checked it, as it starts.
        let _ready = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let peer = Peer::open(child.id().unwrap(), Moment::now()).unwrap();
        let image = || peer.image().unwrap().map(PathBuf::from);
        assert_eq!(image(), Some(program.clone()), "the file it runs, where it was started");
        fs::remove_file(&program).unwrap();
        assert_eq!(image(), None, "a file removed since it started is not named");
        fs::copy("/bin/cat", &program).unwrap();
        assert_eq!(image(), None, "nor is another file at its path");
        child.start_kill().unwrap();
        let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
    });
}

#[test]
fn a_token_file_is_replaced_by_one_only_the_user_can_open() {
    let dir = TempDir::new("user-only");
    let token = dir.0.join("hooks.token");
    fs::write(&token, b"old").unwrap();
    fs::set_permissions(&token, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!file_grants_only_user(&token).unwrap(), "a file others can read");

    write_user_only(&token, b"new token").unwrap();
    assert_eq!(fs::read(&token).unwrap(), b"new token", "the bytes are in place");
    assert!(file_grants_only_user(&token).unwrap(), "and only the user can open the file");
    assert_eq!(fs::symlink_metadata(&token).unwrap().mode() & 0o7777, 0o600, "mode 0600");

    // A link planted at the name is replaced, and the file it points at is left alone.
    let outside = dir.0.join("outside");
    fs::write(&outside, b"theirs").unwrap();
    fs::remove_file(&token).unwrap();
    symlink(&outside, &token).unwrap();
    write_user_only(&token, b"newest").unwrap();
    assert!(fs::symlink_metadata(&token).unwrap().is_file(), "the link became the token file");
    assert_eq!(fs::read(&outside).unwrap(), b"theirs", "and its target was not written");
    fs::remove_file(&outside).unwrap();

    // A folder whose access list every new file in it takes: the token takes none of it.
    add_acl(&dir.0, "everyone allow read,file_inherit");
    let plain = dir.0.join("plain");
    fs::write(&plain, b"x").unwrap();
    fs::set_permissions(&plain, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(!file_grants_only_user(&plain).unwrap(), "a plain file is everyone's to read");
    fs::remove_file(&plain).unwrap();
    write_user_only(&token, b"private").unwrap();
    assert!(file_grants_only_user(&token).unwrap(), "the token is still the user's alone");

    // A write that fails at its last step, over a folder, leaves nothing of the token behind.
    fs::create_dir_all(dir.0.join("folder")).unwrap();
    assert!(write_user_only(&dir.0.join("folder"), b"secret").is_err(), "a folder is no token");
    fs::remove_dir(dir.0.join("folder")).unwrap();
    let names: Vec<_> = fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, ["hooks.token"], "no temporary file is left beside it");
}

#[test]
fn a_path_with_no_folder_is_refused() {
    for path in ["/", "/no/such/folder/token"] {
        let refused = write_user_only(Path::new(path), b"x");
        assert!(matches!(refused, Err(IpcError::Os { .. })), "{path}: {refused:?}");
    }
}

/// The IPv4 address of a loopback socket.
fn v4(address: SocketAddr) -> SocketAddrV4 {
    let SocketAddr::V4(address) = address else { panic!("{address} is not IPv4") };
    address
}

/// A listener on a loopback port, with its own end.
fn listener() -> (TcpListener, SocketAddrV4) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let local = v4(listener.local_addr().unwrap());
    (listener, local)
}

#[test]
fn the_owner_of_a_loopback_connection_is_named() {
    let dir = TempDir::new("tcp-owner");
    let (listener, local) = listener();
    current_thread().block_on(async {
        let spec = helper("tcp-client-macos", &dir.0).envs([(PORT_ENV, local.port().to_string())]);
        let mut child = spawn(&spec).unwrap();
        let (end, _lines) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        // The client said that it is connected, so this does not wait.
        let (stream, peer) = listener.accept().unwrap();
        assert_eq!(end, peer.to_string(), "the client's end is the one accepted");
        assert_eq!(
            tcp_client_pid(local, v4(peer)).unwrap(),
            child.id(),
            "the client end is the helper's, not this process's server end"
        );
        assert_eq!(
            tcp_client_pid(v4(peer), local).unwrap(),
            Some(std::process::id()),
            "which is named when asked from the other side"
        );
        drop(stream);
        let status = timeout(EXITS_WITHIN, child.wait()).await.unwrap().unwrap();
        assert!(status.success(), "the helper saw the close and left: {status:?}");
        assert_eq!(tcp_client_pid(local, v4(peer)).unwrap(), None, "nobody holds it any more");
    });
}

/// Either of two processes that hold the client's end may have sent what the server read.
#[test]
fn a_loopback_client_two_processes_hold_is_not_named() {
    let dir = TempDir::new("tcp-shared");
    let _hold = hold_block(&dir.0);
    let (listener, local) = listener();
    let client = TcpStream::connect(local).unwrap();
    let (_server_end, peer) = listener.accept().unwrap();
    assert_eq!(tcp_client_pid(local, v4(peer)).unwrap(), Some(std::process::id()));
    let again = client.try_clone().unwrap();
    let named = tcp_client_pid(local, v4(peer)).unwrap();
    assert_eq!(named, Some(std::process::id()), "two descriptors of one process are one holder");
    // The helper's stdin is a copy of the client's socket.
    let mut child = crate::child::base_command(&helper("block", &dir.0))
        .stdin(std::os::fd::OwnedFd::from(again))
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let shared = tcp_client_pid(local, v4(peer));
    child.kill().unwrap();
    let _status = child.wait().unwrap();
    assert_eq!(shared.unwrap(), None, "a socket two processes hold");
    let named = tcp_client_pid(local, v4(peer)).unwrap();
    assert_eq!(named, Some(std::process::id()), "and one again");
}

#[test]
fn a_dual_stack_client_is_named_and_a_listener_is_no_client() {
    let (listener, local) = listener();
    let client = TcpStream::connect((Ipv4Addr::LOCALHOST.to_ipv6_mapped(), local.port())).unwrap();
    let (_server_end, peer) = listener.accept().unwrap();
    assert!(client.local_addr().unwrap().is_ipv6(), "the client's socket is IPv6");
    assert_eq!(
        tcp_client_pid(local, v4(peer)).unwrap(),
        Some(std::process::id()),
        "an IPv6 client that connected through ::ffff:127.0.0.1 is named"
    );
    let (_other, listening) = self::listener();
    assert_eq!(tcp_client_pid(local, listening).unwrap(), None, "a listener is no client");
}

/// The kernel cuts a list short without saying so, so a long one is read again: a client
/// behind more descriptors than the first read holds is still found.
#[test]
fn a_client_behind_many_descriptors_is_named() {
    let limit = getrlimit(Resource::Nofile);
    let many = Rlimit { current: Some(4096), maximum: limit.maximum };
    setrlimit(Resource::Nofile, many).unwrap();
    let files: Vec<_> = (0..2000).map(|_| fs::File::open("/dev/null").unwrap()).collect();
    let (listener, local) = listener();
    let _client = TcpStream::connect(local).unwrap();
    let (_server_end, peer) = listener.accept().unwrap();
    assert_eq!(tcp_client_pid(local, v4(peer)).unwrap(), Some(std::process::id()));
    drop(files);
}
