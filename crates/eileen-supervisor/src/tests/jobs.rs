//! Tests of each child's own Job Object and the registry it enters (decision D86); on Linux, in
//! `linux`, of the session each child leads in its place, and on macOS, in `macos`, of what
//! descends from each child. The helpers are this test binary run
//! again; a helper that must stay alive blocks on `block.lock`, which the test holds. Every
//! wait has a bound, and nothing sleeps.

use eileen_contracts::connectors::SidecarId;

use super::{TempDir, current_thread, helper};
use crate::ipc::JobKey;
use crate::spawn;

const SPEECH: JobKey = JobKey::Sidecar(SidecarId::Speech);

#[test]
fn a_key_with_no_registry_is_refused() {
    let dir = TempDir::new("key-no-registry");
    current_thread().block_on(async {
        let spec = crate::ChildSpec { job_key: Some(SPEECH), ..helper("block", &dir.0) };
        assert!(
            matches!(spawn(&spec), Err(crate::SupervisorError::Spawn { .. })),
            "a key that enters nothing would hide the child from every caller check"
        );
    });
}

#[test]
fn the_registry_prints_none_of_its_entries() {
    let dir = TempDir::new("registry-debug");
    current_thread().block_on(async {
        let jobs = crate::ipc::Jobs::new();
        let spec = crate::ChildSpec {
            jobs: Some(jobs.clone()),
            job_key: Some(SPEECH),
            ..helper("block", &dir.0)
        };
        let child = spawn(&spec).unwrap();
        assert_eq!(jobs.count(SPEECH), 1, "the entry lives with its child");
        assert_eq!(format!("{jobs:?}"), "Jobs { .. }", "no key and no handle");
        drop(child);
    });
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
#[test]
fn a_dropped_child_leaves_the_registry_and_a_restarted_key_holds_both() {
    let dir = TempDir::new("registry");
    let block = super::hold_block(&dir.0);
    current_thread().block_on(async {
        let jobs = crate::ipc::Jobs::new();
        let spec = crate::ChildSpec {
            jobs: Some(jobs.clone()),
            job_key: Some(SPEECH),
            ..helper("block", &dir.0)
        };
        let first = spawn(&spec).unwrap();
        assert_eq!(jobs.count(SPEECH), 1, "the child entered under its key");
        let second = spawn(&spec).unwrap();
        assert_eq!(jobs.count(SPEECH), 2, "a restart before the old child drops holds both");
        let tool = spawn(&crate::ChildSpec { jobs: Some(jobs.clone()), ..helper("block", &dir.0) })
            .unwrap();
        assert_eq!((jobs.len(), jobs.count(SPEECH)), (3, 2), "a tool run enters with no key");
        drop(first);
        assert_eq!(jobs.count(SPEECH), 1, "dropping a child removes only its own entry");
        drop(second);
        drop(tool);
        assert!(jobs.is_empty(), "and every child that dropped has left");
    });
    drop(block);
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
pub(super) mod macos;

#[cfg(windows)]
pub(super) mod win {
    use tokio::time::timeout;

    use super::super::{EXITS_WITHIN, TempDir, current_thread, helper, hold_block, read_ready};
    use super::SPEECH;
    use crate::ffi::process::{alive, open_for_wait, terminate, wait_exit};
    use crate::ipc::{Jobs, Moment, Peer};
    use crate::spawn;

    /// Asks to commit far more memory than a test's job allows, which the job refuses, and
    /// exits with code 3 rather than aborting, so no crash report holds the process open.
    pub(in crate::tests) fn helper_allocate() {
        let mut big: Vec<u8> = Vec::new();
        if big.try_reserve_exact(512 * 1024 * 1024).is_err() {
            crate::ffi::process::exit_now(3);
        }
        std::hint::black_box(&big);
    }

    #[test]
    fn a_caller_check_finds_a_child_in_its_job_and_its_job_dies_with_it() {
        let dir = TempDir::new("facts");
        let block = hold_block(&dir.0);
        current_thread().block_on(async {
            let jobs = Jobs::new();
            let keyed = crate::ChildSpec {
                jobs: Some(jobs.clone()),
                job_key: Some(SPEECH),
                ..helper("block", &dir.0)
            };
            let child = spawn(&keyed).unwrap();
            let pid = child.id().unwrap();
            let tool =
                spawn(&crate::ChildSpec { jobs: Some(jobs.clone()), ..helper("block", &dir.0) })
                    .unwrap();
            let tool_pid = tool.id().unwrap();

            let facts = Peer::open(pid, Moment::now()).unwrap().facts(&jobs).unwrap();
            assert_eq!(facts.jobs, [SPEECH], "the child is in its own job, under its key");
            assert!(facts.in_any_job, "and so in one of the registry's jobs");
            let facts = Peer::open(tool_pid, Moment::now()).unwrap().facts(&jobs).unwrap();
            assert!(facts.jobs.is_empty() && facts.in_any_job, "a tool run has a job, no key");
            let me = Peer::open(std::process::id(), Moment::now()).unwrap().facts(&jobs).unwrap();
            assert!(!me.in_any_job && me.jobs.is_empty(), "the test itself is in none of them");
            assert_eq!(
                me.image.map(std::path::PathBuf::from).map(|p| std::fs::canonicalize(p).unwrap()),
                Some(std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap()),
                "the facts carry the image"
            );

            let handle = open_for_wait(pid).unwrap();
            drop(child);
            assert!(wait_exit(&handle, EXITS_WITHIN), "dropping the child killed its job");
            assert_eq!(jobs.count(SPEECH), 0, "and its entry left the registry");
            drop(tool);
        });
        drop(block);
    }

    /// Under the build guard the test itself runs in a job that allows no breakaway. The
    /// grandchild then leaves the child's job but stays in the guard's, which still lets it
    /// outlive the child's job, which is what this test is about.
    #[test]
    fn a_job_that_allows_breakaway_lets_a_grandchild_go() {
        let dir = TempDir::new("breakaway");
        let block = hold_block(&dir.0);
        current_thread().block_on(async {
            let spec = crate::ChildSpec { breakaway_ok: true, ..helper("grandparent", &dir.0) };
            let mut child = spawn(&spec).unwrap();
            let (ready, stdout) = read_ready(&mut child).await;
            let said: Vec<&str> = ready.split_whitespace().collect();
            let grandchild: u32 = said[0].parse().unwrap();
            assert_eq!(said[1], "true", "the job let the grandchild break away");
            child.start_kill().unwrap();
            let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap().unwrap();
            assert!(alive(grandchild), "so killing the job left the grandchild running");
            assert!(terminate(grandchild), "which the test then stops");
            drop(stdout);
        });
        drop(block);
    }

    #[test]
    fn a_job_at_its_memory_limit_says_so() {
        let dir = TempDir::new("memory-limit");
        current_thread().block_on(async {
            let spec =
                crate::ChildSpec { job_memory_limit_mb: Some(64), ..helper("allocate", &dir.0) };
            let mut child = spawn(&spec).unwrap();
            let hit = child.memory_limit_hit();
            timeout(EXITS_WITHIN, hit).await.expect("the job reported its memory limit");
            let status = timeout(EXITS_WITHIN, child.wait()).await.unwrap().unwrap();
            assert_eq!(status.code(), Some(3), "the allocation was refused: {status:?}");
        });
    }

    #[test]
    fn a_child_with_no_limit_never_reports_one() {
        let dir = TempDir::new("no-limit");
        current_thread().block_on(async {
            let mut child = spawn(&helper("stderr", &dir.0)).unwrap();
            let hit = child.memory_limit_hit();
            let status = timeout(EXITS_WITHIN, child.wait()).await.unwrap().unwrap();
            assert!(!status.success(), "the helper exits on purpose");
            let mut hit = std::pin::pin!(hit);
            let polled =
                std::future::poll_fn(|cx| std::task::Poll::Ready(hit.as_mut().poll(cx))).await;
            assert!(polled.is_pending(), "and no limit was reported");
        });
    }
}
