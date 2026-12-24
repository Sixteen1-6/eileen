//! Tests of the registry on macOS, where a child's job is what descends from it by living
//! parents (`crate::ipc::macos::lineage`), against real processes: this test binary run again.
//! Those that must stay alive block on `block.lock`, which the test holds, or on the stdin it
//! gave them, so the ones that leave the child's group end with the test too. Every wait has a
//! bound, and nothing sleeps.

use std::io::{BufRead as _, BufReader};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::Stdio;

use tokio::io::AsyncWriteExt as _;
use tokio::time::timeout;

use super::super::{
    EXITS_WITHIN, TempDir, current_thread, helper, hold_block, lock_file, read_ready, say_ready,
};
use super::SPEECH;
use crate::ffi::Kin;
use crate::ipc::macos::Leader;
use crate::ipc::{IpcError, JobKey, Jobs, Moment, Peer, PeerFacts};
use crate::{Child, ChildSpec, spawn};

mod runs;

const APPS: JobKey = JobKey::Sidecar(eileen_contracts::connectors::SidecarId::Apps);

/// The helpers only these tests use.
pub(in crate::tests) fn helper_entry(mode: &str, dir: &Path) {
    match mode {
        // A job's child with two descendants, whose ids it says: one that has left its session,
        // and one whose own parent has exited, which reads the job's stdin.
        "job-parent" => {
            let (left, _) = starts("job-leaves", dir, Stdio::null());
            let (mut between, orphan) = starts("job-orphans", dir, Stdio::inherit());
            between.wait().unwrap();
            say_ready(&format!("{} {orphan}", left.id()));
            lock_file(dir).lock().unwrap();
        }
        // Leaves its parent's session, and so its process group, and waits.
        "job-leaves" => {
            rustix::process::setsid().unwrap();
            say_ready("left");
            lock_file(dir).lock().unwrap();
        }
        // Starts a child, says its id and leaves it behind.
        "job-orphans" => {
            let (orphan, _) = starts("job-execs", dir, Stdio::inherit());
            say_ready(&orphan.id().to_string());
        }
        // Leaves its session, waits for a line, then runs `cat` in this process, which ends
        // with its stdin, as this does.
        "job-execs" => {
            rustix::process::setsid().unwrap();
            say_ready("waiting");
            std::io::stdin().read_line(&mut String::new()).unwrap();
            let cat = crate::child::base_command(&ChildSpec::new("test.cat", "/bin/cat")).exec();
            panic!("cat did not start: {cat}");
        }
        run => runs::helper_entry(run, dir),
    }
}

/// Starts this binary as helper `mode` with a plain spawn, and answers what it said once it was
/// ready.
fn starts(mode: &str, dir: &Path, stdin: Stdio) -> (std::process::Child, String) {
    let mut child = crate::child::base_command(&helper(mode, dir))
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.as_mut().unwrap()).lines().map(Result::unwrap);
    let said = lines.find_map(|line| line.strip_prefix("ready ").map(ToOwned::to_owned));
    (child, said.expect("the helper ended without ready"))
}

/// The facts of process `pid`, with the runs' marks in `dir`.
fn facts(dir: &Path, pid: u32, jobs: &Jobs) -> Result<PeerFacts, IpcError> {
    Peer::open(pid, Moment::now()).unwrap().facts_in(dir, jobs)
}

/// Whether the check could not say which job process `pid` is in, or that it is in none.
fn is_unknown(dir: &Path, pid: u32, jobs: &Jobs) -> bool {
    matches!(facts(dir, pid, jobs), Err(IpcError::Os { call: "proc_pidinfo", .. }))
}

/// Starts helper `mode` in a job of its own, under `key`.
fn job(mode: &str, dir: &TempDir, jobs: &Jobs, key: Option<JobKey>) -> Child {
    let spec = ChildSpec { jobs: Some(jobs.clone()), job_key: key, ..helper(mode, &dir.0) };
    spawn(&spec).unwrap()
}

#[test]
fn a_caller_check_finds_a_child_in_its_own_job_alone() {
    let dir = TempDir::new("facts-macos");
    let _block = hold_block(&dir.0);
    current_thread().block_on(async {
        let jobs = Jobs::new();
        let speech = job("block", &dir, &jobs, Some(SPEECH));
        let apps = job("block", &dir, &jobs, Some(APPS));
        let tool = job("block", &dir, &jobs, None);
        for (child, key) in [(&speech, SPEECH), (&apps, APPS)] {
            let found = facts(&dir.0, child.id().unwrap(), &jobs).unwrap();
            assert_eq!(found.jobs, [key], "the child is in its own job, under its key");
            assert!(found.in_any_job, "and so in one of the registry's jobs");
        }
        let found = facts(&dir.0, tool.id().unwrap(), &jobs).unwrap();
        assert!(found.jobs.is_empty() && found.in_any_job, "a tool run has a job, no key");
        let me = facts(&dir.0, std::process::id(), &jobs).unwrap();
        assert!(!me.in_any_job && me.jobs.is_empty(), "the test itself is in none of them");
        assert!(me.image.is_some(), "the facts carry the image");

        let pid = speech.id().unwrap();
        assert!(
            is_unknown(&dir.0, pid, &Jobs::new()),
            "a child of ours no registry holds is not outside"
        );
        drop(speech);
        assert_eq!(jobs.count(SPEECH), 0, "a dropped child leaves the registry");
    });
}

/// Waits until `done` says so of what process `pid` is now, which nothing announces to a
/// process that is not its parent.
async fn until(pid: u32, what: &str, done: impl Fn(Option<Kin>) -> bool) {
    let polled = async {
        while !done(crate::ffi::kin(pid).ok()) {
            tokio::task::yield_now().await;
        }
    };
    timeout(EXITS_WITHIN, polled).await.unwrap_or_else(|_| panic!("{pid} {what}"));
}

/// A descendant that leaves its session stays in the job, which Linux's cannot say. One whose
/// parent has exited is not shown to be outside, nor once it runs another program, when the
/// kernel records it as launchd's own child.
#[test]
fn a_descendant_cannot_leave_its_job_unseen() {
    let dir = TempDir::new("lineage");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let jobs = Jobs::new();
        let mut child = job("job-parent", &dir, &jobs, Some(SPEECH));
        let mut stdin = child.take_stdin().unwrap();
        let (said, _stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let ids: Vec<u32> = said.split_whitespace().map(|id| id.parse().unwrap()).collect();
        let (left, orphan) = (ids[0], ids[1]);
        let found = facts(&dir.0, left, &jobs).unwrap();
        assert_eq!(found.jobs, [SPEECH], "one that left its session and group is in its job");
        assert!(is_unknown(&dir.0, orphan, &jobs), "an orphan is not shown to be outside");

        let before = crate::ffi::kin(orphan).unwrap();
        stdin.write_all(b"go\n").await.unwrap();
        until(orphan, "runs another program", |now| now.unwrap().version != before.version).await;
        let (after, launchd) = (crate::ffi::kin(orphan).unwrap(), crate::ffi::kin(1).unwrap());
        assert_eq!(
            (after.unique, after.parent),
            (before.unique, launchd.unique),
            "as if launchd's"
        );
        assert!(is_unknown(&dir.0, orphan, &jobs), "and still it is not shown to be outside");

        let left_kin = crate::ffi::kin(left).unwrap();
        drop(stdin);
        drop(block);
        for (pid, kin) in [(orphan, before), (left, left_kin)] {
            until(pid, "ends", |now| now.is_none_or(|now| now.unique != kin.unique)).await;
        }
        let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
    });
}

/// The registry keeps the child's number, not its id, so what has the id next is not in its job,
/// and nor, once it is reaped, is what it left behind.
#[test]
fn what_a_reaped_child_left_behind_is_unknown() {
    let dir = TempDir::new("lineage-reaped");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let jobs = Jobs::new();
        let mut child = job("job-parent", &dir, &jobs, Some(SPEECH));
        let stdin = child.take_stdin().unwrap();
        let (said, _stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let left: u32 = said.split_whitespace().next().unwrap().parse().unwrap();
        assert_eq!(
            facts(&dir.0, left, &jobs).unwrap().jobs,
            [SPEECH],
            "in the job while its child runs"
        );
        child.start_kill().unwrap();
        let _status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
        assert_eq!(jobs.count(SPEECH), 1, "the entry stays while the child is held");
        assert!(
            is_unknown(&dir.0, left, &jobs),
            "but nothing shows whose the one it left behind is"
        );
        let kin = crate::ffi::kin(left).unwrap();
        drop(stdin);
        drop(block);
        until(left, "ends", |now| now.is_none_or(|now| now.unique != kin.unique)).await;
    });
}

#[test]
fn a_child_that_exits_at_once_still_leads_its_job() {
    current_thread().block_on(async {
        let spec = ChildSpec::new("test.true", "/usr/bin/true");
        let mut child = crate::child::base_command(&spec).spawn().unwrap();
        let leader = Leader::of(child.id()).unwrap();
        until(child.id(), "exits", |now| now.is_none()).await;
        assert_eq!(Leader::of(child.id()).unwrap(), leader, "exited, and not reaped yet");
        let status = child.wait().unwrap();
        assert!(status.success(), "{status:?}");
        assert_ne!(Leader::of(child.id()).ok(), Some(leader), "reaped, nothing leads by its id");
    });
}
