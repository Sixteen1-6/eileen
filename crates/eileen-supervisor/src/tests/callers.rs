//! Tests of the `ipc` module's caller checks. On Windows, on Linux in `linux` and on macOS in
//! `macos`, they open real processes: this one, and this test binary run again as a helper, which
//! is the client of a loopback connection. Every wait has a bound, and nothing sleeps.

#[cfg(target_os = "linux")]
pub(super) mod linux;
#[cfg(target_os = "macos")]
pub(super) mod macos;

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
#[test]
fn every_caller_check_answers_unsupported_off_windows_and_linux() {
    use std::net::{Ipv4Addr, SocketAddrV4};

    use crate::ipc::{IpcError, Moment, Peer, tcp_client_pid, write_user_only};

    let here = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1);
    assert!(
        matches!(Peer::open(std::process::id(), Moment::now()), Err(IpcError::Unsupported)),
        "no process is passed as checked where it cannot be"
    );
    assert!(matches!(tcp_client_pid(here, here), Err(IpcError::Unsupported)), "nor named");
    assert!(
        matches!(write_user_only(std::path::Path::new("token"), b"x"), Err(IpcError::Unsupported)),
        "and no token is written where its access cannot be set"
    );
}

#[test]
fn a_moment_counts_from_1601_in_100_ns_steps() {
    // 2026-01-01 as a file time; any clock this runs on is later.
    let year_2026 = 134_115_840_000_000_000;
    let now = crate::ipc::Moment::now();
    assert!(now.as_filetime() > year_2026, "the epoch and unit are Windows' on every OS");
    assert!(crate::ipc::Moment::now() >= now, "and the clock does not run back between reads");
}

#[cfg(windows)]
pub(super) mod win {
    use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
    use std::path::Path;

    use tokio::time::timeout;

    use super::super::{EXITS_WITHIN, TempDir, current_thread, helper};
    use crate::ipc::{
        IpcError, Moment, Peer, ServerFacts, file_grants_only_user, tcp_client_pid, write_user_only,
    };
    use crate::spawn;

    /// The helper's variable for the port it connects to.
    const PORT_ENV: &str = "EILEEN_SV_PORT";

    /// Connects to the loopback port its environment names, says its own end, and waits for
    /// the test to close the connection.
    pub(in crate::tests) fn helper_tcp_client() {
        use std::io::{Read as _, Write as _};

        let port: u16 = std::env::var(PORT_ENV).unwrap().parse().unwrap();
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.set_read_timeout(Some(EXITS_WITHIN)).unwrap();
        let mine = stream.local_addr().unwrap();
        println!("ready {mine}");
        std::io::stdout().flush().unwrap();
        let mut rest = Vec::new();
        let _closed = stream.read_to_end(&mut rest);
    }

    #[test]
    fn a_peer_names_its_executable() {
        let peer = Peer::open(std::process::id(), Moment::now()).unwrap();
        assert_eq!(peer.pid(), std::process::id(), "the peer is the process asked for");
        let image = peer.image().unwrap().unwrap();
        let exe = std::env::current_exe().unwrap();
        // Both through the same canonical form, since a mapped drive, a link or a short name
        // can spell one file two ways.
        assert_eq!(
            std::fs::canonicalize(&image).unwrap(),
            std::fs::canonicalize(&exe).unwrap(),
            "the image is this test binary: {image} against {}",
            exe.display()
        );
    }

    #[test]
    fn a_process_created_after_the_connection_is_refused() {
        let dir = TempDir::new("peer-too-new");
        current_thread().block_on(async {
            let _hold = super::super::hold_block(&dir.0);
            let mut child = spawn(&helper("block", &dir.0)).unwrap();
            let pid = child.id().unwrap();
            // The child's own creation time, so the test does not depend on how often the
            // clock that stamps it moves.
            let process = crate::ffi::peer::open_process(pid).unwrap();
            let created =
                crate::ffi::peer::created(std::os::windows::io::AsHandle::as_handle(&process))
                    .unwrap();
            let before = Moment::from_filetime(created - 1);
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
            let peer = Peer::open(pid, Moment::from_filetime(created)).unwrap();
            assert_eq!(peer.pid(), pid, "one made at the moment is opened");
            let peer = Peer::open(pid, Moment::now()).unwrap();
            assert_eq!(peer.pid(), pid, "and so is one made before it");
            child.start_kill().unwrap();
            let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
        });
    }

    #[test]
    fn a_process_that_cannot_be_opened_is_refused() {
        // Process id 0 is the idle process, which no process of the user may open.
        assert!(
            matches!(Peer::open(0, Moment::now()), Err(IpcError::PeerGone { pid: 0, .. })),
            "a process that cannot be checked is refused"
        );
    }

    #[test]
    fn the_owner_of_a_loopback_connection_is_named() {
        let dir = TempDir::new("tcp-owner");
        current_thread().block_on(async {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let std::net::SocketAddr::V4(local) = listener.local_addr().unwrap() else {
                panic!("an IPv4 listener has an IPv4 address")
            };
            let spec = helper("tcp-client", &dir.0).envs([(PORT_ENV, local.port().to_string())]);
            let mut child = spawn(&spec).unwrap();
            let child_pid = child.id().unwrap();
            let accepted = timeout(EXITS_WITHIN, listener.accept()).await.unwrap().unwrap();
            let (stream, std::net::SocketAddr::V4(peer)) = accepted else {
                panic!("an IPv4 listener accepts IPv4 clients")
            };
            // The helper's stdout starts with the test harness's own lines.
            let (said, _lines) =
                timeout(EXITS_WITHIN, super::super::read_ready(&mut child)).await.unwrap();
            assert_eq!(said, peer.to_string(), "the client's end is the one accepted");

            assert_eq!(
                tcp_client_pid(local, peer).unwrap(),
                Some(child_pid),
                "the client end is the helper's, not this process's server end"
            );
            let elsewhere = SocketAddrV4::new(Ipv4Addr::LOCALHOST, peer.port().wrapping_add(1));
            assert_eq!(tcp_client_pid(local, elsewhere).unwrap(), None, "no such connection");

            drop(stream);
            let status = timeout(EXITS_WITHIN, child.wait()).await.unwrap().unwrap();
            assert!(status.success(), "the helper saw the close and left: {status:?}");
        });
    }

    #[test]
    fn a_token_file_is_replaced_by_one_only_the_user_can_open() {
        let dir = TempDir::new("user-only");
        let token = dir.0.join("hooks.token");
        std::fs::write(&token, b"old").unwrap();
        assert!(!file_grants_only_user(&token).unwrap(), "a plain file inherits its folder's ACL");

        write_user_only(&token, b"new token").unwrap();
        assert_eq!(std::fs::read(&token).unwrap(), b"new token", "the bytes are in place");
        assert!(file_grants_only_user(&token).unwrap(), "and only the user can open the file");
        write_user_only(&token, b"newer").unwrap();
        assert_eq!(std::fs::read(&token).unwrap(), b"newer", "a second write replaces the first");
        assert!(file_grants_only_user(&token).unwrap(), "keeping the DACL");
        let names: Vec<_> =
            std::fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["hooks.token"], "no temporary file is left beside it");
    }

    #[test]
    fn a_path_with_no_folder_is_refused() {
        assert!(
            matches!(write_user_only(Path::new(r"C:\"), b"x"), Err(IpcError::Os { .. })),
            "a root names no file"
        );
    }
}
