//! Tests of the caller checks on Linux against real processes: this one, and this test binary
//! run again as a helper, which blocks on `block.lock` while the test checks it, or is the
//! client of a loopback connection. Every wait has a bound, and nothing sleeps.

use std::fs;
use std::io::{BufRead as _, BufReader};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::Path;
use std::process::Stdio;

use rustix::process::{DumpableBehavior, PidfdFlags, PidfdGetfdFlags, pidfd_getfd, pidfd_open};
use tokio::time::timeout;

use super::super::linux::Watched;
use super::super::{
    EXITS_WITHIN, TempDir, current_thread, helper, hold_block, lock_file, read_ready, say_ready,
};
use crate::ipc::{
    IpcError, Moment, Peer, ServerFacts, file_grants_only_user, tcp_client_pid, write_user_only,
};
use crate::spawn;

/// The helper's variable for the port it connects to.
const PORT_ENV: &str = "EILEEN_SV_PORT";

/// 10 ms, one clock tick of `/proc/<pid>/stat`, in 100 ns steps.
const TICK: u64 = 100_000;

/// The helpers only these tests use.
pub(in crate::tests) fn helper_entry(mode: &str, dir: &Path) {
    match mode {
        // Gives up being dumpable, as a set-user-ID program is not, and waits.
        "peer-undumpable" => {
            rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable).unwrap();
            say_ready("undumpable");
            lock_file(dir).lock().unwrap();
        }
        // Leaves its parent's session, or its parent's process group, and waits.
        "peer-own-session" => {
            rustix::process::setsid().unwrap();
            say_ready("own-session");
            lock_file(dir).lock().unwrap();
        }
        "peer-own-group" => {
            rustix::process::setpgid(None, None).unwrap();
            say_ready("own-group");
            lock_file(dir).lock().unwrap();
        }
        // A job's child with two grandchildren, one still in its session and one that left it.
        "peer-parent" => {
            let (stays, _) = grandchild("block", dir, false);
            let (left, _) = grandchild("peer-own-session", dir, true);
            say_ready(&format!("{} {}", stays.id(), left.id()));
            lock_file(dir).lock().unwrap();
        }
        // A job's child below which a process runs whose own parent has exited.
        "peer-orphans" => {
            let (mut between, orphan) = grandchild("peer-parent-exits", dir, true);
            between.wait().unwrap();
            say_ready(&orphan);
            lock_file(dir).lock().unwrap();
        }
        // A job's child that stops being dumpable once it has started a grandchild.
        "peer-parent-undumpable" => {
            let (below, _) = grandchild("block", dir, false);
            rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable).unwrap();
            say_ready(&below.id().to_string());
            lock_file(dir).lock().unwrap();
        }
        // A job's child whose grandchild leaves its group, not its session, and which exits
        // once a line comes on stdin or it ends, leaving the grandchild behind.
        "peer-parent-exits" => {
            let (left, _) = grandchild("peer-own-group", dir, true);
            say_ready(&left.id().to_string());
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).unwrap();
        }
        "tcp-client-linux" => tcp_client(),
        other => panic!("unknown helper {other}"),
    }
}

/// Starts this binary as helper `mode` with a plain spawn, so it stays in this process's group
/// and session until it leaves them itself; with `ready`, waits for its `ready` line and answers
/// what that said. Nothing waits for it: it ends with its group, once the test lets go of
/// `block.lock`, or when the test's guard kills it.
fn grandchild(mode: &str, dir: &Path, ready: bool) -> (std::process::Child, String) {
    let mut child = crate::child::base_command(&helper(mode, dir))
        .stdin(Stdio::null())
        .stdout(if ready { Stdio::piped() } else { Stdio::null() })
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let Some(out) = child.stdout.as_mut() else { return (child, String::new()) };
    let mut lines = BufReader::new(out).lines().map(Result::unwrap);
    let said = lines.find_map(|line| line.strip_prefix("ready ").map(ToOwned::to_owned));
    (child, said.expect("the grandchild ended without ready"))
}

/// Connects to the loopback port its environment names, says its own end and the descriptor
/// that holds it, and waits for the test to close the connection.
fn tcp_client() {
    use std::io::Read as _;

    let port: u16 = std::env::var(PORT_ENV).unwrap().parse().unwrap();
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream.set_read_timeout(Some(EXITS_WITHIN)).unwrap();
    say_ready(&format!("{} {}", stream.local_addr().unwrap(), stream.as_raw_fd()));
    let mut rest = Vec::new();
    let _closed = stream.read_to_end(&mut rest);
}

/// When process `pid` started, as a file time: field 22 of its `stat` on the boot clock, read
/// against the wall clock now, as the module reads it.
fn started(pid: u32) -> u64 {
    let wall = Moment::now().as_filetime();
    let boot = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    let boot = u64::try_from(boot.tv_sec).unwrap() * 10_000_000
        + u64::try_from(boot.tv_nsec).unwrap() / 100;
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let (_name, fields) = stat.rsplit_once(')').unwrap();
    let ticks: u64 = fields.split_whitespace().nth(19).unwrap().parse().unwrap();
    assert_eq!(rustix::param::clock_ticks_per_second(), 100, "a tick is 10 ms here");
    wall - (boot - ticks * TICK)
}

#[test]
fn a_peer_names_its_executable() {
    let peer = Peer::open(std::process::id(), Moment::now()).unwrap();
    assert_eq!(peer.pid(), std::process::id(), "the peer is the process asked for");
    let image = peer.image().unwrap().unwrap();
    let exe = std::env::current_exe().unwrap();
    assert_eq!(Path::new(&image), exe, "the image is this test binary, as /proc names it");
}

#[test]
fn a_process_created_after_the_connection_is_refused() {
    let dir = TempDir::new("peer-too-new-linux");
    current_thread().block_on(async {
        let _hold = hold_block(&dir.0);
        let mut child = spawn(&helper("block", &dir.0)).unwrap();
        let pid = child.id().unwrap();
        let created = started(pid);
        // A tick on either side, beyond the time between two reads of the clocks.
        let before = Moment::from_filetime(created - TICK);
        assert!(
            matches!(Peer::open(pid, before), Err(IpcError::PeerTooNew { pid: p }) if p == pid),
            "a process made after the moment cannot be the one that connected"
        );
        assert!(
            matches!(ServerFacts::look(pid, before), Err(IpcError::PeerTooNew { .. })),
            "nor the one that serves it"
        );
        assert_eq!(
            ServerFacts::look(pid, Moment::now()).unwrap().pid,
            pid,
            "but any before it can be"
        );
        let peer = Peer::open(pid, Moment::from_filetime(created + TICK)).unwrap();
        assert_eq!(peer.pid(), pid, "one made before the moment is opened");
        let peer = Peer::open(pid, Moment::now()).unwrap();
        assert_eq!(peer.pid(), pid, "and so is one made before now");
        child.start_kill().unwrap();
        let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
    });
}

#[test]
fn a_process_that_cannot_be_opened_is_refused() {
    assert!(
        matches!(Peer::open(0, Moment::now()), Err(IpcError::PeerGone { pid: 0, .. })),
        "no process has id 0 in /proc, so it cannot be checked"
    );
    let first = fs::metadata("/proc/1").unwrap().uid();
    if first != rustix::process::geteuid().as_raw() {
        assert!(
            matches!(Peer::open(1, Moment::now()), Err(IpcError::PeerGone { pid: 1, .. })),
            "nor can another user's process"
        );
    }
    let dir = TempDir::new("peer-undumpable");
    current_thread().block_on(async {
        let _hold = hold_block(&dir.0);
        let mut child = spawn(&helper("peer-undumpable", &dir.0)).unwrap();
        let pid = child.id().unwrap();
        let (_said, _stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        assert!(
            matches!(Peer::open(pid, Moment::now()), Err(IpcError::PeerGone { pid: p, .. }) if p == pid),
            "the user's own process that is not dumpable gives no facts"
        );
        child.start_kill().unwrap();
        let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
    });
}

#[test]
fn a_peer_that_ends_is_gone_from_its_descriptor() {
    use rustix::process::{WaitId, WaitIdOptions, waitid};

    let dir = TempDir::new("peer-ends");
    current_thread().block_on(async {
        let _hold = hold_block(&dir.0);
        let jobs = crate::ipc::Jobs::new();
        let spec = crate::ChildSpec { jobs: Some(jobs.clone()), ..helper("block", &dir.0) };
        let mut child = spawn(&spec).unwrap();
        let pid = child.id().unwrap();
        let peer = Peer::open(pid, Moment::now()).unwrap();
        assert!(peer.facts(&jobs).unwrap().image.is_some(), "the facts of a running process");
        let watched = Watched::open(pid);
        child.start_kill().unwrap();
        // Waits for the exit, within a bound, without reaping it: a zombie still holds its id.
        assert!(watched.ends().await, "the kill landed");
        let zombie = rustix::process::Pid::from_raw(i32::try_from(pid).unwrap()).unwrap();
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        assert!(waitid(WaitId::Pid(zombie), options).unwrap().is_some(), "it is a zombie");
        let facts = peer.facts(&jobs).unwrap();
        assert_eq!(facts.image, None, "a zombie has no executable to name, but is still there");
        assert!(facts.in_any_job, "and leads its job until it is reaped");
        assert!(
            matches!(Peer::open(pid, Moment::now()), Err(IpcError::PeerGone { pid: p, .. }) if p == pid),
            "a zombie cannot be opened afresh: the kernel gives its files to root"
        );
        let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
        assert!(
            matches!(peer.facts(&jobs), Err(IpcError::PeerGone { pid: p, .. }) if p == pid),
            "once it is reaped its descriptor reads nothing, whoever has its id"
        );
        assert!(matches!(peer.image(), Err(IpcError::PeerGone { .. })), "not even its image");
    });
}

#[test]
fn an_image_removed_or_replaced_since_the_start_is_not_named() {
    let dir = TempDir::new("peer-image");
    let program = dir.0.join("eileen-test-cat");
    fs::copy("/bin/cat", &program).unwrap();
    let program = fs::canonicalize(&program).unwrap();
    current_thread().block_on(async {
        // `cat` waits on its stdin, a pipe this test holds, until it is killed.
        let mut child = spawn(&crate::ChildSpec::new("test.cat", &program)).unwrap();
        let peer = Peer::open(child.id().unwrap(), Moment::now()).unwrap();
        assert_eq!(
            peer.image().unwrap().map(std::path::PathBuf::from),
            Some(program.clone()),
            "the file it runs, at the path it was started from"
        );
        fs::remove_file(&program).unwrap();
        assert_eq!(peer.image().unwrap(), None, "a file removed since it started is not named");
        fs::copy("/bin/cat", &program).unwrap();
        assert_eq!(peer.image().unwrap(), None, "nor is another file at its path");
        child.start_kill().unwrap();
        let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
    });
}

#[test]
fn the_owner_of_a_loopback_connection_is_named() {
    let dir = TempDir::new("tcp-owner-linux");
    current_thread().block_on(async {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let std::net::SocketAddr::V4(local) = listener.local_addr().unwrap() else {
            panic!("an IPv4 listener has an IPv4 address")
        };
        let spec = helper("tcp-client-linux", &dir.0).envs([(PORT_ENV, local.port().to_string())]);
        let mut child = spawn(&spec).unwrap();
        let child_pid = child.id().unwrap();
        let accepted = timeout(EXITS_WITHIN, listener.accept()).await.unwrap().unwrap();
        let (stream, std::net::SocketAddr::V4(peer)) = accepted else {
            panic!("an IPv4 listener accepts IPv4 clients")
        };
        let (said, _lines) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let (end, fd) = said.split_once(' ').unwrap();
        assert_eq!(end, peer.to_string(), "the client's end is the one accepted");

        assert_eq!(
            tcp_client_pid(local, peer).unwrap(),
            Some(child_pid),
            "the client end is the helper's, not this process's server end"
        );

        // A copy of the helper's socket in this process: two processes hold it now.
        let pid = rustix::process::Pid::from_raw(i32::try_from(child_pid).unwrap()).unwrap();
        let pidfd = pidfd_open(pid, PidfdFlags::empty()).unwrap();
        let copy = pidfd_getfd(&pidfd, fd.parse().unwrap(), PidfdGetfdFlags::empty()).unwrap();
        assert_eq!(tcp_client_pid(local, peer).unwrap(), None, "a socket two processes hold");
        drop(copy);
        assert_eq!(tcp_client_pid(local, peer).unwrap(), Some(child_pid), "and one again");

        drop(stream);
        let status = timeout(EXITS_WITHIN, child.wait()).await.unwrap().unwrap();
        assert!(status.success(), "the helper saw the close and left: {status:?}");
    });
}

/// The IPv4 address of a loopback socket.
fn v4(address: std::net::SocketAddr) -> SocketAddrV4 {
    let std::net::SocketAddr::V4(address) = address else { panic!("{address} is not IPv4") };
    address
}

#[test]
fn a_listener_or_a_closed_client_is_no_connection() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let local = v4(listener.local_addr().unwrap());
    // With no connection of these ends, the kernel answers with a listener at the client end.
    let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let listening = v4(other.local_addr().unwrap());
    assert_eq!(tcp_client_pid(local, listening).unwrap(), None, "a listener is no client");

    // A client of this test's own: once closed, its port stays its own, in TIME_WAIT.
    let client = TcpStream::connect(local).unwrap();
    let (server_end, _peer) = listener.accept().unwrap();
    let end = v4(client.local_addr().unwrap());
    assert_eq!(tcp_client_pid(local, end).unwrap(), Some(std::process::id()), "while it is open");
    drop(client);
    drop(server_end);
    assert_eq!(tcp_client_pid(local, end).unwrap(), None, "no such connection once it closed");
}

#[test]
fn a_dual_stack_client_is_named() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let local = v4(listener.local_addr().unwrap());
    let client = TcpStream::connect((Ipv4Addr::LOCALHOST.to_ipv6_mapped(), local.port())).unwrap();
    let (_server_end, peer) = listener.accept().unwrap();
    assert!(client.local_addr().unwrap().is_ipv6(), "the client's socket is IPv6");
    assert_eq!(
        tcp_client_pid(local, v4(peer)).unwrap(),
        Some(std::process::id()),
        "an IPv6 client that connected through ::ffff:127.0.0.1 is named"
    );
}

#[test]
fn a_holder_that_is_not_dumpable_is_not_counted() {
    use tokio::io::AsyncBufReadExt as _;

    let dir = TempDir::new("tcp-undumpable");
    current_thread().block_on(async {
        let _hold = hold_block(&dir.0);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let local = v4(listener.local_addr().unwrap());
        let client = TcpStream::connect(local).unwrap();
        let (_server_end, peer) = listener.accept().unwrap();
        // The helper gets a copy of the client's socket as its stdin, then stops being dumpable.
        let copy = std::os::fd::OwnedFd::from(client.try_clone().unwrap());
        let helper = crate::child::base_command(&helper("peer-undumpable", &dir.0));
        let mut command = tokio::process::Command::from(helper);
        command.stdin(copy).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        let mut child = command.spawn().unwrap();
        drop(command);
        let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let ready = async {
            while !lines
                .next_line()
                .await
                .unwrap()
                .expect("the helper said ready")
                .starts_with("ready")
            {}
        };
        timeout(EXITS_WITHIN, ready).await.unwrap();

        let fds = fs::read_dir(format!("/proc/{}/fd", child.id().unwrap())).unwrap_err();
        assert_eq!(fds.kind(), std::io::ErrorKind::PermissionDenied, "its descriptors are hidden");
        assert_eq!(
            tcp_client_pid(local, v4(peer)).unwrap(),
            Some(std::process::id()),
            "so this process is named alone, though the helper holds the socket too"
        );
        child.start_kill().unwrap();
        let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
    });
}

#[test]
fn a_token_file_is_replaced_by_one_only_the_user_can_open() {
    let dir = TempDir::new("user-only-linux");
    let token = dir.0.join("hooks.token");
    fs::write(&token, b"old").unwrap();
    fs::set_permissions(&token, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!file_grants_only_user(&token).unwrap(), "a file others can read");

    write_user_only(&token, b"new token").unwrap();
    assert_eq!(fs::read(&token).unwrap(), b"new token", "the bytes are in place");
    assert!(file_grants_only_user(&token).unwrap(), "and only the user can open the file");
    let mode = fs::symlink_metadata(&token).unwrap().mode();
    assert_eq!(mode & 0o7777, 0o1600, "mode 0600, with the sticky bit the runtime folder asks");
    write_user_only(&token, b"newer").unwrap();
    assert_eq!(fs::read(&token).unwrap(), b"newer", "a second write replaces the first");
    assert!(file_grants_only_user(&token).unwrap(), "keeping the mode");

    // A link planted at the name is replaced, and the file it points at is left alone.
    let outside = dir.0.join("outside");
    fs::write(&outside, b"theirs").unwrap();
    fs::remove_file(&token).unwrap();
    symlink(&outside, &token).unwrap();
    write_user_only(&token, b"newest").unwrap();
    assert!(fs::symlink_metadata(&token).unwrap().is_file(), "the link became the token file");
    assert_eq!(fs::read(&outside).unwrap(), b"theirs", "and its target was not written");
    fs::remove_file(&outside).unwrap();

    let names: Vec<_> = fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, ["hooks.token"], "no temporary file is left beside it");
}

#[test]
fn a_path_with_no_folder_is_refused() {
    assert!(
        matches!(write_user_only(Path::new("/"), b"x"), Err(IpcError::Os { .. })),
        "a root names no file"
    );
    assert!(
        matches!(
            write_user_only(Path::new("/no/such/folder/token"), b"x"),
            Err(IpcError::Os { .. })
        ),
        "and a missing folder holds none"
    );
}
