use std::sync::Arc;

use eileen_contracts::ids::{JobId, MonoTime, WorkerSessionId};
use eileen_contracts::jobs::{CallOrigin, ObservedSource, Route};
use eileen_contracts::learn::SkillRef;
use eileen_contracts::tools::desktop::SnapshotId;
use eileen_platform::{ElementHandle, ElementTree};

use super::{MAX_KEPT, MAX_PER_CALLER, MAX_TYPED, Read, SnapshotError, Snapshots};

const JOBS: [&str; 2] = ["job_01K80000000000000000000001", "job_01K80000000000000000000002"];
const SESSIONS: [&str; 2] = ["ws_01K80000000000000000000001", "ws_01K80000000000000000000002"];

fn job(at: usize) -> JobId {
    JOBS[at].parse().unwrap()
}

fn worker(job_at: usize, session: usize) -> CallOrigin {
    let session: WorkerSessionId = SESSIONS[session].parse().unwrap();
    CallOrigin::Worker { job: job(job_at), session, route: Route::CLAUDE }
}

fn read(source: ObservedSource) -> Read {
    Read::new(Arc::new(ElementTree { nodes: Vec::new(), truncated: false }), source, MonoTime(0))
}

fn replay(job_at: usize) -> CallOrigin {
    let id = "export-stills".parse().unwrap();
    CallOrigin::Replay { job: job(job_at), skill: SkillRef { id, version: 1 } }
}

#[test]
fn a_read_is_known_only_to_the_caller_it_was_made_for() {
    let mut snapshots = Snapshots::new(900);
    let (first, second) = (read(ObservedSource::Web), read(ObservedSource::Tree));
    let of_first = snapshots.keep(&worker(0, 0), 7, first.clone());
    let of_second = snapshots.keep(&worker(1, 1), 8, second.clone());
    assert_eq!((of_first, of_second), (SnapshotId(900), SnapshotId(901)));
    assert_eq!(snapshots.get(&worker(0, 0), 7, of_first), Ok(&first));
    assert_eq!(snapshots.get(&worker(1, 1), 8, of_second), Ok(&second));
    // Another job, another session on the same job, and a replay learn nothing about it.
    for other in [worker(1, 1), worker(1, 0), worker(0, 1), replay(0), CallOrigin::Core] {
        let answer = snapshots.get(&other, 7, of_first);
        assert_eq!(answer, Err(SnapshotError::Unknown(of_first)), "{other:?}");
    }
    let never = SnapshotId(902);
    assert_eq!(snapshots.get(&worker(0, 0), 7, never), Err(SnapshotError::Unknown(never)));
    let other_window = SnapshotError::OtherWindow { id: of_first, hwnd: 7 };
    assert_eq!(snapshots.get(&worker(0, 0), 8, of_first), Err(other_window));
}

#[test]
fn a_caller_keeps_its_newest_reads_and_so_does_everyone_together() {
    let mut snapshots = Snapshots::new(u32::MAX);
    let steady = snapshots.keep(&worker(1, 1), 8, read(ObservedSource::Tree));
    assert_eq!(steady, SnapshotId(u32::MAX));
    let busy: Vec<_> = (0..=MAX_PER_CALLER)
        .map(|_| snapshots.keep(&worker(0, 0), 7, read(ObservedSource::Tree)))
        .collect();
    let is_kept = |snapshots: &Snapshots, id| snapshots.get(&worker(0, 0), 7, id).is_ok();
    assert_eq!(busy[0], SnapshotId(0), "the ids go on from zero");
    assert!(!is_kept(&snapshots, busy[0]));
    assert!(busy[1..].iter().all(|id| is_kept(&snapshots, *id)));
    assert!(snapshots.get(&worker(1, 1), 8, steady).is_ok(), "another caller's read stays");
    // Each turn is a caller of its own, so only the limit for all of them holds these back.
    let turns: Vec<_> = (0..MAX_KEPT)
        .map(|at| {
            let turn = format!("turn_01K8{at:022}").parse().unwrap();
            let caller = CallOrigin::FastPath { turn };
            (snapshots.keep(&caller, 9, read(ObservedSource::Tree)), caller)
        })
        .collect();
    assert!(snapshots.get(&worker(1, 1), 8, steady).is_err(), "the oldest of all went first");
    assert!(turns.iter().all(|(id, caller)| snapshots.get(caller, 9, *id).is_ok()));
    snapshots.keep(&worker(1, 1), 8, read(ObservedSource::Tree));
    let (oldest, caller) = &turns[0];
    assert!(snapshots.get(caller, 9, *oldest).is_err());
}

#[test]
fn a_jobs_reads_go_when_it_ends() {
    let mut snapshots = Snapshots::new(1);
    let callers =
        [worker(0, 0), worker(0, 1), replay(0), worker(1, 0), replay(1), CallOrigin::Session];
    let ids =
        callers.map(|caller| (snapshots.keep(&caller, 7, read(ObservedSource::Tree)), caller));
    snapshots.forget_job(job(0));
    let kept = ids.map(|(id, caller)| snapshots.get(&caller, 7, id).is_ok());
    assert_eq!(kept, [false, false, false, true, true, true]);
}

#[test]
fn a_caller_s_own_writing_is_kept_with_the_read_it_was_done_by() {
    let field = |at: i32| ElementHandle { hwnd: 7, runtime_id: vec![at] };
    let mut snapshots = Snapshots::new(1);
    let [first, second] =
        [(), ()].map(|()| snapshots.keep(&worker(0, 0), 7, read(ObservedSource::Tree)));
    let typed = |snapshots: &Snapshots, id| {
        let read = snapshots.get(&worker(0, 0), 7, id).unwrap();
        read.typed.iter().map(|handle| handle.runtime_id[0]).collect::<Vec<_>>()
    };
    // The field in the read and the one that its app has made of it since.
    snapshots.typed(&worker(0, 0), first, [field(1), field(2)]);
    snapshots.typed(&worker(0, 0), first, [field(1), field(1), field(3)]);
    assert_eq!((typed(&snapshots, first), typed(&snapshots, second)), (vec![1, 2, 3], vec![]));
    // Nobody can note anything with somebody else's read, or with one that is not kept.
    snapshots.typed(&worker(1, 1), first, [field(4)]);
    snapshots.typed(&worker(0, 0), SnapshotId(900), [field(4)]);
    assert_eq!((typed(&snapshots, first), typed(&snapshots, second)), (vec![1, 2, 3], vec![]));
    // The fields written into first are the ones forgotten first.
    let many = i32::try_from(MAX_TYPED).unwrap();
    snapshots.typed(&worker(0, 0), first, (10..8 + many).map(field));
    let kept = typed(&snapshots, first);
    assert_eq!((kept.len(), &kept[..3]), (MAX_TYPED, &[2, 3, 10][..]));
}
