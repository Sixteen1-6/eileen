//! Tests of a child's session and group on macOS, against real processes: this test binary run
//! again as a helper. A helper that must stay alive blocks on `block.lock`, which the test holds.
//! Every wait has a bound, and nothing sleeps.

use std::path::Path;
use std::process::Stdio;

use rustix::process::{getpgid, getsid};
use tokio::time::timeout;

use super::{
    EXITS_WITHIN, TempDir, current_thread, helper, hold_block, lock_file, read_ready, say_ready,
};
use crate::spawn;

/// The helpers only these tests use.
pub(super) fn helper_entry(mode: &str, dir: &Path) {
    match mode {
        // Says its session, its process group and whether it could open a controlling terminal.
        "mac-session" => {
            let session = getsid(None).unwrap().as_raw_pid();
            let group = getpgid(None).unwrap().as_raw_pid();
            let tty = std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty");
            say_ready(&format!("{session} {group} {}", if tty.is_ok() { "tty" } else { "none" }));
        }
        // Starts a child the plain way, which stays in this one's group, says its id and waits.
        "mac-parent" => {
            let mut grandchild = crate::child::base_command(&helper("block", dir))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            say_ready(&grandchild.id().to_string());
            lock_file(dir).lock().unwrap();
            grandchild.wait().unwrap();
        }
        other => panic!("unknown macOS helper {other}"),
    }
}

/// Waits until no process has the id `pid`, which nothing announces to a process that is not
/// its parent. An exited process that is not reaped yet counts as gone.
async fn ends(pid: u32) {
    let polled = async {
        while crate::ffi::kin(pid).is_ok() {
            tokio::task::yield_now().await;
        }
    };
    timeout(EXITS_WITHIN, polled).await.unwrap_or_else(|_| panic!("{pid} still runs"));
}

#[test]
fn a_child_leads_a_session_of_its_own_with_no_terminal() {
    let dir = TempDir::new("mac-session");
    current_thread().block_on(async {
        let mut child = spawn(&helper("mac-session", &dir.0)).unwrap();
        let id = i32::try_from(child.id().unwrap()).unwrap();
        let (said, _stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let said: Vec<&str> = said.split_whitespace().collect();
        let mine = getsid(None).unwrap().as_raw_pid();
        assert_ne!(said[0], mine.to_string(), "it left the test's session");
        assert_eq!(said[0], id.to_string(), "it leads a session of its own");
        assert_eq!(said[1], id.to_string(), "and so leads its own process group");
        assert_eq!(said[2], "none", "and has no controlling terminal to type into");
        let status = timeout(EXITS_WITHIN, child.wait()).await.unwrap().unwrap();
        assert!(status.success(), "the helper ran to the end: {status:?}");
    });
}

#[test]
fn killing_a_child_ends_its_whole_group() {
    let dir = TempDir::new("mac-kill-group");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let mut child = spawn(&helper("mac-parent", &dir.0)).unwrap();
        let (said, _stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let grandchild: u32 = said.parse().unwrap();
        assert!(crate::ffi::kin(grandchild).is_ok(), "the grandchild runs, blocked on the lock");
        child.start_kill().unwrap();
        let status = timeout(EXITS_WITHIN, child.wait()).await.unwrap().unwrap();
        assert!(!status.success(), "the child was killed: {status:?}");
        ends(grandchild).await;
    });
    drop(block);
}

#[test]
fn dropping_a_child_ends_its_whole_group() {
    let dir = TempDir::new("mac-drop-group");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let mut child = spawn(&helper("mac-parent", &dir.0)).unwrap();
        let (said, stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let grandchild: u32 = said.parse().unwrap();
        drop(child);
        ends(grandchild).await;
        drop(stdout);
    });
    drop(block);
}
