//! Tests of the reaper of what this process adopts (`crate::linux::orphans`), against real
//! processes: short shell scripts and this test binary run again. The setting and the children
//! are the whole process's, and nextest gives each test one of its own. The tests that sweep by
//! hand never start the reaper's task, so nothing else reaps behind them; the others make the
//! run's own call, [`adopt_orphans`]. Every wait has a bound, and nothing sleeps.

use std::io::ErrorKind;
use std::os::unix::process::CommandExt as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::sync_channel;

use eileen_stdx::clock::{self, Clock as _};
use process_wrap::tokio::CommandWrap;
use rustix::process::{getpid, kill_process, set_child_subreaper};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::runtime::Builder;
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::timeout;

use super::super::EXITS_WITHIN;
use super::*;
use crate::ipc::adopt_orphans;
use crate::linux::orphans::{
    REST, Supervised, listed, scanned, supervise, supervised, sweep, sweep_at,
};
use crate::{Child, SupervisorError};

/// How many rounds the test of the children's statuses runs, and how many children of each kind a
/// round has running at once.
const ROUNDS: u8 = 60;
const AT_ONCE: u8 = 4;

/// Looks whether a child has exited, and leaves it to be reaped.
fn peek(child: WaitId<'_>) -> rustix::io::Result<bool> {
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    Ok(waitid(child, options)?.is_some())
}

/// Whether the process `watched` holds is a child of this one that nothing has reaped.
fn is_unreaped(watched: &Watched) -> bool {
    peek(WaitId::PidFd(watched.0.as_fd())) != Err(Errno::CHILD)
}

/// Waits on the calling thread, so that the runtime runs nothing else, until child `id` has
/// exited, and leaves it to be reaped.
fn has_exited(id: u32) {
    waitid(WaitId::Pid(pid(id)), WaitIdOptions::EXITED | WaitIdOptions::NOWAIT).unwrap();
}

/// Waits for `done`, letting the runtime run in between, and answers whether it came.
async fn comes(done: impl Fn() -> bool) -> bool {
    let waiting = async {
        while !done() {
            tokio::task::yield_now().await;
        }
    };
    timeout(EXITS_WITHIN, waiting).await.is_ok()
}

/// Whether this process has no child, running or a zombie.
fn no_child_is_left() -> bool {
    peek(WaitId::All) == Err(Errno::CHILD)
}

/// A child that leaves `left` running with no parent, in a session of its own, and exits with
/// `code`.
fn leaves(left: &str, code: u8) -> ChildSpec {
    let script = format!("(setsid {left} &); exit {code}");
    ChildSpec::new("test.sh", "/bin/sh").args(["-c", &script])
}

#[test]
fn a_sweep_reaps_an_orphan_and_leaves_a_supervised_child_its_status() {
    set_child_subreaper(Some(getpid())).unwrap();
    current_thread().block_on(async {
        // The orphan says its process id and exits.
        let mut child = spawn(&leaves("sh -c 'echo $$'", 7)).unwrap();
        let mut lines = BufReader::new(child.take_stdout().unwrap()).lines();
        let said = timeout(EXITS_WITHIN, lines.next_line()).await.unwrap().unwrap();
        let orphan: u32 = said.expect("the orphan said its id").parse().unwrap();
        // Its shell waits for the orphan's own parent, so by then the orphan is this process's.
        has_exited(child.id().unwrap());
        has_exited(orphan);
        let orphan = Watched::open(orphan);

        assert_eq!(sweep(), 1, "of the two zombies one was adopted");
        assert!(!is_unreaped(&orphan), "and that one is reaped");
        let status = child.wait().await.expect("nothing else took the child's status");
        assert_eq!(status.code(), Some(7), "its own status");
        assert_eq!(sweep(), 0, "nothing is left to reap");
        assert!(no_child_is_left(), "and there is no zombie");
    });
}

/// Tokio reaps a dropped child later, by its number, from the queue it puts it in, unless the
/// child was gone by the drop. So this drops children until one is in the queue, which tokio does
/// not look at before the runtime runs again.
#[test]
fn a_sweep_leaves_a_dropped_child_to_tokio() {
    current_thread().block_on(async {
        let queued = (0..1000).find_map(|_| {
            let child = spawn(&ChildSpec::new("test.sleep", "/bin/sleep").args(["600"])).unwrap();
            let id = child.id().unwrap();
            let watched = Watched::open(id);
            assert!(supervised().holds(id), "held from its fork, in no registry");
            drop(child);
            is_unreaped(&watched).then_some((id, watched))
        });
        let (id, watched) = queued.expect("tokio reaped every child as it was dropped");
        has_exited(id);
        assert_eq!(sweep(), 0, "a dropped child is still the supervisor's");
        assert!(is_unreaped(&watched) && supervised().holds(id), "so tokio can wait for it");
        assert!(comes(no_child_is_left).await, "and tokio does");
        assert!(!supervised().holds(id), "after which the set lets go of it");
    });
}

#[test]
fn a_sweep_leaves_a_child_in_this_processs_own_session() {
    // The guard is one, in a process group of its own, and so is a child some library forks.
    let mut child = crate::child::base_command(&ChildSpec::new("test.sh", "/bin/sh"))
        .args(["-c", "exit 5"])
        .process_group(0)
        .spawn()
        .unwrap();
    has_exited(child.id());
    assert_eq!(sweep(), 0, "whoever started it waits for it");
    assert_eq!(child.wait().unwrap().code(), Some(5), "and gets its status");
}

#[test]
fn a_child_held_by_its_number_alone_is_held_until_it_is_reaped() {
    let mut set = Supervised::default();
    let mut child =
        crate::child::base_command(&ChildSpec::new("test.true", "/bin/true")).spawn().unwrap();
    let id = child.id();
    set.enter(id, None);
    has_exited(id);
    set.forget_reaped();
    assert!(set.holds(id), "a zombie is not reaped");
    child.wait().unwrap();
    assert!(!set.holds(id), "and now it is");
}

#[test]
fn both_ways_to_find_this_processs_children_find_each_threads() {
    let dir = TempDir::new("children");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        // The fork thread's child, and this one's.
        let supervised = spawn(&helper("block", &dir.0)).unwrap();
        let mut own = start_in_my_group(&dir.0);
        let mut expected = [supervised.id().unwrap(), own.id()];
        expected.sort_unstable();
        for mut found in [listed(), scanned()] {
            found.sort_unstable();
            assert_eq!(found, expected);
        }
        drop(block);
        own.wait().unwrap();
        drop(supervised);
    });
}

#[test]
fn what_this_process_adopts_is_reaped_once_it_exits() {
    let dir = TempDir::new("adopted");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        adopt_orphans().unwrap();
        let mut child = spawn(&helper("peer-orphans", &dir.0)).unwrap();
        let (said, _stdout) = timeout(EXITS_WITHIN, read_ready(&mut child)).await.unwrap();
        let orphan = Watched::child_of(std::process::id(), said.parse().unwrap());
        assert!(is_unreaped(&orphan), "it runs on without its parent, as this process's child");
        drop(block);
        assert!(orphan.ends().await, "it exits once released");
        assert!(comes(|| !is_unreaped(&orphan)).await, "and leaves no zombie");
        let status = timeout(EXITS_WITHIN, child.wait()).await.unwrap();
        assert!(status.unwrap().success(), "its job's child ends with a status of its own");
    });
}

/// Runs what `eileen run` has going on at once, over and over: children that end with a status
/// their caller waits for and leave an orphan each, some that are dropped, and some whose program
/// is not there, whose fork the standard library waits for itself.
#[test]
fn every_status_reaches_its_waiter_while_orphans_are_reaped() {
    Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap().block_on(async {
        adopt_orphans().unwrap();
        for round in 0..ROUNDS {
            let ends = |n: u8| round.wrapping_mul(AT_ONCE).wrapping_add(n);
            let waited: Vec<(u8, Child)> =
                (0..AT_ONCE).map(|n| (ends(n), spawn(&leaves("true", ends(n))).unwrap())).collect();
            for _ in 0..AT_ONCE {
                drop(spawn(&leaves("true", 0)).unwrap());
                let missing = spawn(&ChildSpec::new("test.missing", "/nonexistent/program"));
                let Err(SupervisorError::Spawn { source, .. }) = missing else {
                    panic!("round {round}: a program that is not there started")
                };
                assert_eq!(source.kind(), ErrorKind::NotFound, "round {round}: {source}");
            }
            for (code, mut child) in waited {
                let ended = timeout(EXITS_WITHIN, child.wait()).await.expect("a child hung");
                let status = ended.unwrap_or_else(|error| panic!("round {round}: {error}"));
                assert_eq!(status.code(), Some(i32::from(code)), "round {round}");
            }
        }
        assert!(comes(no_child_is_left).await, "no zombie is left of any of them");
    });
}

/// Makes a fork last until its child has exited, as when its program cannot be started, and a
/// sweep come before it ends. The wait in it only gives a sweep that did not wait for the fork the
/// time to find the child: whatever the time is, one that waits never takes it.
#[test]
fn a_sweep_during_a_fork_leaves_its_child() {
    let (done, swept) = sync_channel(1);
    current_thread().block_on(async {
        // In a session of its own, as every supervised child is, or the sweep would skip it for
        // that. It leads no group yet, so setsid(1) forks no other process.
        let command = crate::child::base_command(
            &ChildSpec::new("test.setsid", "/usr/bin/setsid").args(["/bin/sh", "-c", "exit 9"]),
        );
        let mut wrap = CommandWrap::from(tokio::process::Command::from(command));
        let fork = || {
            let child = wrap.spawn()?;
            has_exited(child.id().unwrap());
            eileen_stdx::thread::spawn_named("test.sweep", move || done.send(sweep()).unwrap())?;
            let _none_yet = swept.recv_timeout(Duration::from_millis(200));
            Ok(child)
        };
        let mut child = supervise(fork).unwrap();
        let status = child.wait().await.expect("the sweep left the child its status");
        assert_eq!(status.code(), Some(9), "its own status");
    });
}

/// A fork ends only once the child's program has started, which a file system that does not answer
/// holds up. A sweep that comes meanwhile waits for it, on a thread of the blocking pool.
#[test]
fn a_sweep_that_waits_for_a_fork_holds_no_runtime_thread() {
    let (held, is_held) = sync_channel(1);
    let (let_go, told) = sync_channel::<()>(1);
    let forking = eileen_stdx::thread::spawn_named("test.forking", move || {
        let set = supervised();
        held.send(()).unwrap();
        let told_in_time = told.recv_timeout(EXITS_WITHIN).is_ok();
        drop(set);
        told_in_time
    });
    is_held.recv().unwrap();
    current_thread().block_on(async {
        adopt_orphans().unwrap();
        kill_process(getpid(), Signal::CHILD).unwrap();
        let sweeps = || eileen_rt::task::dump().contains("] blocking for");
        assert!(comes(sweeps).await, "a sweep began");
        let_go.send(()).unwrap();
    });
    assert!(forking.unwrap().join().unwrap(), "this thread ran on while the sweep waited");
}

/// How many times [`counted`] ran.
static SWEEPS: AtomicUsize = AtomicUsize::new(0);

/// Stands in for a sweep.
fn counted() -> usize {
    SWEEPS.fetch_add(1, Ordering::Relaxed)
}

/// Stands in for a sweep while children keep exiting: another signal has come by its end.
fn exits_again() -> usize {
    kill_process(getpid(), Signal::CHILD).unwrap();
    counted()
}

/// A sweep can miss a child that exits while it lists them, whose signal has then come already.
#[test]
fn a_sweep_comes_without_a_signal_too() {
    current_thread().block_on(async {
        let exits = signal(SignalKind::child()).unwrap();
        let tick = Duration::from_millis(1);
        let sweeping = eileen_rt::task::spawn("test.sweeps", sweep_at(exits, tick, counted));
        assert!(comes(|| SWEEPS.load(Ordering::Relaxed) >= 2).await, "one after each tick");
        sweeping.abort();
    });
}

#[test]
fn children_that_keep_exiting_do_not_keep_the_reaper_running() {
    const SOME: usize = 10;
    current_thread().block_on(async {
        let exits = signal(SignalKind::child()).unwrap();
        let start = clock::system().mono().0;
        kill_process(getpid(), Signal::CHILD).unwrap();
        let sweeps = sweep_at(exits, EXITS_WITHIN, exits_again);
        let sweeping = eileen_rt::task::spawn("test.sweeps", sweeps);
        assert!(comes(|| SWEEPS.load(Ordering::Relaxed) >= SOME).await, "each signal is heard");
        let took = Duration::from_nanos(clock::system().mono().0 - start);
        sweeping.abort();
        let rests = REST * u32::try_from(SOME - 1).unwrap();
        assert!(took >= rests, "{SOME} sweeps in {took:?}, with no rest between them");
    });
}
