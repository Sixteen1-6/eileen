//! Tests of the registry on Linux, where a child's job is what descends from it by living
//! parents (`crate::ipc::linux`'s `lineage`), against real processes: this test binary run again
//! (`tests::callers::linux`). Those that must stay alive block on `block.lock`, which the test
//! holds, and those that leave the child's group are killed by a guard when the test ends, each
//! through a pidfd opened before its parent is checked. A test that has this process adopt
//! orphans says so: the setting is the whole process's, and nextest gives each test one of its
//! own. Every wait has a bound, and nothing sleeps.

use rustix::process::{Pid, PidfdFlags, pidfd_open};
use tokio::io::AsyncWriteExt as _;
use tokio::time::timeout;

use super::super::linux::Watched;
use super::super::{EXITS_WITHIN, TempDir, current_thread, helper, hold_block, read_ready};
use super::SPEECH;
use crate::ipc::{IpcError, Jobs, Leader, Moment, Peer, PeerFacts, adopt_orphans};
use crate::{Child, ChildSpec, spawn};

/// The facts of process `pid` against `jobs`.
fn facts(pid: u32, jobs: &Jobs) -> Result<PeerFacts, IpcError> {
    Peer::open(pid, Moment::now()).unwrap().facts(jobs)
}

/// Whether the check could not say which job process `pid` is in, or that it is in none.
fn is_unknown(pid: u32, jobs: &Jobs) -> bool {
    matches!(facts(pid, jobs), Err(IpcError::Os { call: "/proc/<pid>/stat", .. }))
}

/// Starts helper `mode` in a job of its own in `jobs`, under [`SPEECH`].
fn job(mode: &str, dir: &TempDir, jobs: &Jobs) -> Child {
    let spec =
        ChildSpec { jobs: Some(jobs.clone()), job_key: Some(SPEECH), ..helper(mode, &dir.0) };
    spawn(&spec).unwrap()
}

#[test]
fn a_caller_check_finds_a_child_in_its_job_and_its_job_dies_with_it() {
    let dir = TempDir::new("facts-linux");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let jobs = Jobs::new();
        let child = job("block", &dir, &jobs);
        let pid = child.id().unwrap();
        let tool =
            spawn(&ChildSpec { jobs: Some(jobs.clone()), ..helper("block", &dir.0) }).unwrap();
        let tool_pid = tool.id().unwrap();

        let found = facts(pid, &jobs).unwrap();
        assert_eq!(found.jobs, [SPEECH], "the child is in its own job, under its key");
        assert!(found.in_any_job, "and so in one of the registry's jobs");
        let found = facts(tool_pid, &jobs).unwrap();
        assert!(found.jobs.is_empty() && found.in_any_job, "a tool run has a job, no key");
        let me = facts(std::process::id(), &jobs).unwrap();
        assert!(!me.in_any_job && me.jobs.is_empty(), "the test itself is in none of them");
        assert_eq!(
            me.image.map(std::path::PathBuf::from),
            Some(std::env::current_exe().unwrap()),
            "the facts carry the image"
        );
        assert!(is_unknown(pid, &Jobs::new()), "a child of ours no registry holds is not outside");

        let watched = Watched::open(pid);
        drop(child);
        assert!(watched.ends().await, "dropping the child killed its job's leader");
        assert_eq!(jobs.count(SPEECH), 0, "and its entry left the registry");
        drop(tool);
    });
    drop(block);
}

#[test]
fn a_descendant_that_leaves_its_session_is_still_in_its_job() {
    let dir = TempDir::new("session-member");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let jobs = Jobs::new();
        let mut child = job("peer-parent", &dir, &jobs);
        let (said, stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let ids: Vec<u32> = said.split_whitespace().map(|id| id.parse().unwrap()).collect();
        let (stays, left) = (ids[0], ids[1]);
        let left_guard = Watched::child_of(child.id().unwrap(), left);
        let found = facts(stays, &jobs).unwrap();
        assert_eq!(found.jobs, [SPEECH], "a grandchild in the child's session is in its job");
        let found = facts(left, &jobs).unwrap();
        assert_eq!(found.jobs, [SPEECH], "and so is one that left the session with setsid");
        assert!(found.in_any_job, "so it is not outside every job, as each Bash command was");
        drop(child);
        drop(left_guard);
        drop(stdout);
    });
    drop(block);
}

/// The kernel gives a process whose parent exits to the nearest ancestor that adopts orphans,
/// which would be the user's service manager, outside, had this process not asked to.
#[test]
fn a_process_whose_parent_exited_is_unknown_while_its_job_runs() {
    let dir = TempDir::new("job-orphan");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        adopt_orphans().unwrap();
        let jobs = Jobs::new();
        let mut child = job("peer-orphans", &dir, &jobs);
        let (said, _stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let orphan: u32 = said.parse().unwrap();
        let _orphan_guard = Watched::child_of(std::process::id(), orphan);
        assert!(is_unknown(orphan, &jobs), "an orphan of a job is not shown to be outside");
        let leader = facts(child.id().unwrap(), &jobs).unwrap();
        assert_eq!(leader.jobs, [SPEECH], "though its job runs on");
        drop(child);
    });
    drop(block);
}

#[test]
fn what_a_reaped_child_left_behind_is_unknown() {
    let dir = TempDir::new("session-reaped");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        adopt_orphans().unwrap();
        let jobs = Jobs::new();
        let mut child = job("peer-parent-exits", &dir, &jobs);
        let mut stdin = child.take_stdin().unwrap();
        let (said, _stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let member: u32 = said.parse().unwrap();
        let _member_guard = Watched::child_of(child.id().unwrap(), member);
        assert_eq!(facts(member, &jobs).unwrap().jobs, [SPEECH], "in the job while its child runs");

        stdin.write_all(b"go\n").await.unwrap();
        let status = timeout(EXITS_WITHIN, child.wait()).await.unwrap().unwrap();
        assert!(status.success(), "the child exited by itself: {status:?}");
        assert_eq!(jobs.count(SPEECH), 1, "its entry stays while the child is held");
        assert!(is_unknown(member, &jobs), "but nothing shows whose the one it left behind is");
        drop(child);
    });
    drop(block);
}

#[test]
fn nothing_else_is_outside_until_this_process_adopts_orphans() {
    let jobs = Jobs::new();
    let parent = std::os::unix::process::parent_id();
    let me = facts(std::process::id(), &jobs).unwrap();
    assert!(!me.in_any_job, "this process itself is in none of its jobs, whatever it adopts");
    assert!(is_unknown(parent, &jobs), "what started it could be a job's orphan, for all it knows");
    let nowhere = adopt_orphans();
    assert!(matches!(nowhere, Err(IpcError::NoRuntime)), "no runtime to reap on: {nowhere:?}");
    assert!(is_unknown(parent, &jobs), "so nothing is adopted either");
    current_thread().block_on(async { adopt_orphans() }).unwrap();
    let found = facts(parent, &jobs).unwrap();
    assert!(!found.in_any_job && found.jobs.is_empty(), "and now it is outside");
}

/// A process that is not dumpable stands in for root's own, `sudo` or `sshd` among a caller's
/// parents: the kernel gives the files of both to root.
#[test]
fn a_chain_through_a_process_whose_files_are_roots_is_followed() {
    let dir = TempDir::new("undumpable-parent");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let jobs = Jobs::new();
        let mut child = job("peer-parent-undumpable", &dir, &jobs);
        let (said, _stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let below: u32 = said.parse().unwrap();
        let leader = child.id().unwrap();
        assert!(
            matches!(Peer::open(leader, Moment::now()), Err(IpcError::PeerGone { .. })),
            "as a caller it is refused, since it cannot be checked"
        );
        assert_eq!(facts(below, &jobs).unwrap().jobs, [SPEECH], "but its child is in its job");
        drop(child);
    });
    drop(block);
}

#[test]
fn a_child_that_exits_at_once_leads_its_job_until_it_is_reaped() {
    current_thread().block_on(async {
        let mut child =
            crate::child::base_command(&ChildSpec::new("test.true", "/bin/true")).spawn().unwrap();
        let id = child.id();
        let pid = Pid::from_raw(i32::try_from(id).unwrap()).unwrap();
        let leader = Leader::new(id, pidfd_open(pid, PidfdFlags::empty()).unwrap());
        assert!(Watched::open(id).ends().await, "it exits by itself");
        assert!(leader.holds_id(id), "exited, and not reaped yet");
        assert!(!leader.holds_id(std::process::id()), "no other id is the leader's");
        assert!(child.wait().unwrap().success(), "it did nothing");
        assert!(!leader.holds_id(id), "once it is reaped, another process can have the id");
    });
}
