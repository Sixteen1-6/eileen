//! Tests of the registry on Linux, where a child's job is the session it leads: a process is in
//! a job while it is in the session of a child that is not yet reaped. The helpers are this test
//! binary run again (`tests::callers::linux`); those that must stay alive block on `block.lock`,
//! which the test holds, and those that leave the child's group are killed by a guard when the
//! test ends. Every wait has a bound, and nothing sleeps.

use tokio::io::AsyncWriteExt as _;
use tokio::time::timeout;

use super::super::linux::Watched;
use super::super::{EXITS_WITHIN, TempDir, current_thread, helper, hold_block, read_ready};
use super::SPEECH;
use crate::ipc::{Jobs, Moment, Peer, PeerFacts};
use crate::spawn;

/// The facts of process `pid` against `jobs`.
fn facts(pid: u32, jobs: &Jobs) -> PeerFacts {
    Peer::open(pid, Moment::now()).unwrap().facts(jobs).unwrap()
}

#[test]
fn a_caller_check_finds_a_child_in_its_job_and_its_job_dies_with_it() {
    let dir = TempDir::new("facts-linux");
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
        let tool = spawn(&crate::ChildSpec { jobs: Some(jobs.clone()), ..helper("block", &dir.0) })
            .unwrap();
        let tool_pid = tool.id().unwrap();

        let found = facts(pid, &jobs);
        assert_eq!(found.jobs, [SPEECH], "the child is in its own job, under its key");
        assert!(found.in_any_job, "and so in one of the registry's jobs");
        let found = facts(tool_pid, &jobs);
        assert!(found.jobs.is_empty() && found.in_any_job, "a tool run has a job, no key");
        let me = facts(std::process::id(), &jobs);
        assert!(!me.in_any_job && me.jobs.is_empty(), "the test itself is in none of them");
        assert_eq!(
            me.image.map(std::path::PathBuf::from),
            Some(std::env::current_exe().unwrap()),
            "the facts carry the image"
        );

        let watched = Watched::open(pid);
        drop(child);
        assert!(watched.ends().await, "dropping the child killed its session's leader");
        assert_eq!(jobs.count(SPEECH), 0, "and its entry left the registry");
        drop(tool);
    });
    drop(block);
}

#[test]
fn a_grandchild_is_in_its_job_until_it_leaves_the_session() {
    let dir = TempDir::new("session-member");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let jobs = Jobs::new();
        let spec = crate::ChildSpec {
            jobs: Some(jobs.clone()),
            job_key: Some(SPEECH),
            ..helper("peer-parent", &dir.0)
        };
        let mut child = spawn(&spec).unwrap();
        let (said, stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let ids: Vec<u32> = said.split_whitespace().map(|id| id.parse().unwrap()).collect();
        let (stays, left) = (ids[0], ids[1]);
        let left_guard = Watched::open(left);
        let found = facts(stays, &jobs);
        assert_eq!(found.jobs, [SPEECH], "a grandchild in the child's session is in its job");
        let found = facts(left, &jobs);
        assert!(
            found.jobs.is_empty() && !found.in_any_job,
            "one that left the session with setsid is in no job, which a Job Object forbids"
        );
        drop(child);
        drop(left_guard);
        drop(stdout);
    });
    drop(block);
}

#[test]
fn a_session_whose_leader_is_reaped_matches_no_job() {
    let dir = TempDir::new("session-reaped");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let jobs = Jobs::new();
        let spec = crate::ChildSpec {
            jobs: Some(jobs.clone()),
            job_key: Some(SPEECH),
            ..helper("peer-parent-exits", &dir.0)
        };
        let mut child = spawn(&spec).unwrap();
        let (said, _stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let member: u32 = said.parse().unwrap();
        let _member_guard = Watched::open(member);
        assert_eq!(facts(member, &jobs).jobs, [SPEECH], "in the session while its leader runs");

        child.take_stdin().unwrap().write_all(b"go\n").await.unwrap();
        let status = timeout(EXITS_WITHIN, child.wait()).await.unwrap().unwrap();
        assert!(status.success(), "the leader exited by itself: {status:?}");
        assert_eq!(jobs.count(SPEECH), 1, "its entry stays while the child is held");
        let found = facts(member, &jobs);
        assert!(
            found.jobs.is_empty() && !found.in_any_job,
            "a reaped leader's session number may be a new session's, so it matches no job"
        );
        drop(child);
    });
    drop(block);
}
