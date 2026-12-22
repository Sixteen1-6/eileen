//! Tests of the kill of what runs below a child (`crate::linux::tree`): this test binary run
//! again as a child with a chain of processes below it, each in a session of its own, as the
//! claude CLI starts each Bash command. They are started with a plain spawn, never through
//! [`spawn`], whose parent-death signal would end each with its parent whatever the kill
//! reached, and they leave their parent's session themselves. Each blocks on `block.lock`, so
//! one that a failing test leaves behind ends once the test lets go of it, and the guards kill
//! those whose ids the test was told.

use std::io::{BufRead as _, BufReader};
use std::os::fd::AsRawFd as _;
use std::os::unix::process::ExitStatusExt as _;
use std::process::ChildStdout;
use std::sync::mpsc::sync_channel;

use eileen_trace::{names, test_support};
use rustix::process::{Resource, Rlimit, getpgid, getrlimit, setrlimit};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

use super::*;
use crate::ipc::linux::stat::{self, Stat};
use crate::linux::tree::{self, Bound, Tree};

/// The variable that says how many processes a `tree` helper has below it.
const DEPTH_ENV: &str = "EILEEN_SV_DEPTH";

/// How many threads of the `tree-forks-below` helper start processes at once, and how many each
/// starts: fewer in all than the walk stops at most, and an end to them should it miss any.
const FORKERS: usize = 4;
const FORKS_EACH: usize = 40;

/// The helpers only these tests use.
pub(super) fn helper_entry(mode: &str, dir: &Path) {
    match mode {
        "tree" => say_ready(&chain(dir)),
        // One link of the chain, which leaves its parent's session itself.
        "tree-below" => {
            rustix::process::setsid().unwrap();
            say_ready(&chain(dir));
        }
        // A child whose own child has exited and is not reaped.
        "tree-unreaped" => {
            let (exited, _) = plain(&helper("session", dir), Stdio::null());
            let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
            waitid(WaitId::Pid(pid(exited)), options).unwrap();
            say_ready(&exited.to_string());
        }
        // A child with a process in its group that is not below it: the one that started it, the
        // child's own, has exited.
        "tree-left-in-group" => {
            let (exits, out) = plain(&helper("parent-exits", dir), Stdio::piped());
            let left = heard_ready(out.unwrap());
            waitid(WaitId::Pid(pid(exits)), WaitIdOptions::EXITED).unwrap();
            say_ready(left.trim());
        }
        // A child with a process below it, in a session of its own, that keeps starting others.
        "tree-forks" => {
            let (_below, _) = plain(&helper("tree-forks-below", dir), Stdio::inherit());
        }
        "tree-forks-below" => {
            rustix::process::setsid().unwrap();
            keep_forking(dir);
        }
        other => panic!("unknown helper {other}"),
    }
    lock_file(dir).lock().unwrap();
}

/// Starts `spec` with a plain spawn, its stdout `out` and its stderr this process's, and answers
/// its process id and its end of the pipe when `out` is one.
#[expect(clippy::zombie_processes, reason = "the helper that starts it lives as long as it does")]
fn plain(spec: &ChildSpec, out: Stdio) -> (u32, Option<ChildStdout>) {
    let mut command = crate::child::base_command(spec);
    command.stdin(Stdio::null()).stdout(out).stderr(Stdio::inherit());
    let mut started = command.spawn().unwrap();
    (started.id(), started.stdout.take())
}

/// A `mode` helper with `depth` processes below it, one under the other.
fn deep(mode: &str, depth: usize, dir: &Path) -> ChildSpec {
    helper(mode, dir).envs([(DEPTH_ENV, depth.to_string())])
}

/// Starts the rest of this helper's chain, as deep as its environment says, and answers the
/// process ids of all below this one, the nearest first, once every one of them runs.
fn chain(dir: &Path) -> String {
    let depth: usize = std::env::var(DEPTH_ENV).unwrap().parse().unwrap();
    let Some(rest) = depth.checked_sub(1) else { return String::new() };
    let (id, out) = plain(&deep("tree-below", rest, dir), Stdio::piped());
    format!("{id}{}", heard_ready(out.unwrap()))
}

/// What a helper says after `ready` on its stdout `out`.
fn heard_ready(out: ChildStdout) -> String {
    let mut lines = BufReader::new(out).lines();
    loop {
        let line = lines.next().expect("the process below ended without ready").unwrap();
        if let Some(said) = line.trim_end().strip_prefix("ready") {
            return said.to_owned();
        }
    }
}

/// Starts processes that block from [`FORKERS`] threads at once, and says ready once the first
/// few run.
fn keep_forking(dir: &Path) {
    let (started, first) = sync_channel(FORKERS);
    let forkers: Vec<_> = (0..FORKERS)
        .map(|_| {
            let (dir, started) = (dir.to_path_buf(), started.clone());
            let forks = move || {
                for _ in 0..FORKS_EACH {
                    let (_blocked, _) = plain(&helper("block", &dir), Stdio::null());
                    let _full = started.try_send(());
                }
            };
            eileen_stdx::thread::spawn_named("test.forks", forks).unwrap()
        })
        .collect();
    for _ in 0..FORKERS {
        first.recv().unwrap();
    }
    say_ready("forking");
    for forker in forkers {
        forker.join().unwrap();
    }
}

fn stat_of(id: u32) -> Stat {
    stat::parse(&std::fs::read(format!("/proc/{id}/stat")).unwrap()).unwrap()
}

/// Watches the processes below a `tree` helper, whose ids it said while every one of them runs,
/// blocked on the lock. Checks first that each is the child of the one before it and leads a
/// session of its own, which the kill of the child's process group does not reach.
fn watch_below(child: u32, said: &str) -> Vec<(u32, Watched)> {
    let mut parent = child;
    let mut below = Vec::new();
    for id in said.split_whitespace().map(|id| id.parse().unwrap()) {
        let watched = Watched::open(id);
        let Stat { parent: its_parent, session, .. } = stat_of(id);
        assert_eq!((its_parent, session), (parent, id), "below the last, in its own session");
        below.push((id, watched));
        parent = id;
    }
    below
}

/// A child with two processes below it, the second under the first, and the walk's own hold on
/// it: its id and a pidfd.
struct Deep {
    child: crate::Child,
    leader: u32,
    pidfd: OwnedFd,
    below: Vec<(u32, Watched)>,
    _stdout: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
}

impl Deep {
    async fn start(dir: &TempDir) -> Self {
        let mut child = spawn(&deep("tree", 2, &dir.0)).unwrap();
        let (said, stdout) = timeout(KILL_LANDS, read_ready(&mut child)).await.unwrap();
        let leader = child.id().unwrap();
        let below = watch_below(leader, &said);
        assert_eq!(below.len(), 2, "a grandchild and its child");
        let pidfd = pidfd_open(pid(leader), PidfdFlags::empty()).unwrap();
        Self { child, leader, pidfd, below, _stdout: stdout }
    }
}

/// Leaves this process `free` descriptors to open until the guard drops. The limit is on their
/// numbers, and the lowest free ones are taken first, so it goes just above the last of `free`
/// opened now and closed again. nextest runs each test in a process of its own.
struct FewDescriptors(Rlimit);

impl FewDescriptors {
    fn leave(free: usize) -> Self {
        let before = getrlimit(Resource::Nofile);
        // One more than are to be free: its number is the first that is refused.
        let taken: Vec<_> = (0..=free).map(|_| std::fs::File::open("/dev/null").unwrap()).collect();
        let first_refused = u64::try_from(taken[free].as_raw_fd()).unwrap();
        setrlimit(Resource::Nofile, Rlimit { current: Some(first_refused), ..before }).unwrap();
        Self(before)
    }
}

impl Drop for FewDescriptors {
    fn drop(&mut self) {
        let _ignored = setrlimit(Resource::Nofile, self.0);
    }
}

#[test]
fn dropping_the_child_ends_what_runs_below_it_in_other_sessions() {
    let dir = TempDir::new("drop-tree");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let Deep { child, below, .. } = Deep::start(&dir).await;
        drop(child);
        assert!(below[0].1.ends().await, "the drop ended the grandchild");
        assert!(below[1].1.ends().await, "and its child");
    });
    drop(block);
}

#[test]
fn a_kill_ends_what_runs_below_the_child_in_other_sessions() {
    let dir = TempDir::new("kill-tree");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let Deep { mut child, below, .. } = Deep::start(&dir).await;
        child.start_kill().unwrap();
        assert!(below[0].1.ends().await, "the kill ended the grandchild");
        assert!(below[1].1.ends().await, "and its child");
        let status = timeout(KILL_LANDS, child.wait()).await.expect("killed").unwrap();
        assert_eq!(status.signal(), Some(9), "and the child, by SIGKILL: {status:?}");
    });
    drop(block);
}

/// The walk does not find this one, whose parent has exited, so only the kill of the group that
/// follows the walk ends it.
#[test]
fn a_kill_ends_what_an_exited_parent_left_in_the_childs_group() {
    let dir = TempDir::new("kill-left");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let mut child = spawn(&helper("tree-left-in-group", &dir.0)).unwrap();
        let (said, _stdout) = timeout(KILL_LANDS, read_ready(&mut child)).await.unwrap();
        let (leader, left) = (child.id().unwrap(), said.parse().unwrap());
        let watched = Watched::open(left);
        assert_ne!(stat_of(left).parent, leader, "it is not below the child");
        assert_eq!(getpgid(Some(pid(left))).unwrap(), pid(leader), "but in the child's group");
        child.start_kill().unwrap();
        assert!(watched.ends().await, "the kill of the group ended it");
    });
    drop(block);
}

#[test]
fn a_child_with_nothing_below_it_is_killed_as_before() {
    let dir = TempDir::new("kill-alone");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let mut child = spawn(&ChildSpec { piped: false, ..helper("block", &dir.0) }).unwrap();
        child.start_kill().unwrap();
        let status = timeout(KILL_LANDS, child.wait()).await.expect("killed").unwrap();
        assert_eq!(status.signal(), Some(9), "by SIGKILL: {status:?}");
        child.start_kill().expect("a reaped child is not signalled");
    });
    drop(block);
}

/// The walk's bound here is the longest the test waits, so a walk that waited for an exited
/// process to stop would spend it whole and answer that it had not seen everything stopped.
#[test]
fn an_exited_process_counts_as_stopped() {
    let dir = TempDir::new("kill-exited");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let mut above = spawn(&helper("tree-unreaped", &dir.0)).unwrap();
        let (said, _stdout) = timeout(KILL_LANDS, read_ready(&mut above)).await.unwrap();
        let exited: u32 = said.parse().unwrap();
        let leader = above.id().unwrap();
        assert_eq!((stat_of(exited).state, stat_of(exited).parent), (b'Z', leader), "unreaped");
        let pidfd = pidfd_open(pid(leader), PidfdFlags::empty()).unwrap();
        assert!(tree::kill(leader, pidfd.as_fd(), KILL_LANDS), "one below the child");

        // The child itself: it is dropped once it has exited and before anything reaps it.
        let child = spawn(&ChildSpec { piped: false, ..helper("session", &dir.0) }).unwrap();
        let id = child.id().unwrap();
        waitid(WaitId::Pid(pid(id)), WaitIdOptions::EXITED | WaitIdOptions::NOWAIT).unwrap();
        let pidfd = pidfd_open(pid(id), PidfdFlags::empty()).unwrap();
        assert!(tree::kill(id, pidfd.as_fd(), KILL_LANDS), "the child itself");
        drop(child);
    });
    drop(block);
}

/// Waits until each process `tree` holds has stopped.
async fn settled(tree: &mut Tree, bound: &Bound) {
    let stops = async {
        while !tree.settle(bound) {
            tokio::task::yield_now().await;
        }
    };
    timeout(KILL_LANDS, stops).await.expect("what the walk holds stops");
}

#[test]
fn a_passed_bound_leaves_nothing_stopped() {
    let dir = TempDir::new("kill-cut");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        // A wait that has passed before the first look: what the looks find then is ended. They
        // get the longest the test waits, so a slow machine does not cut them short.
        let mut cut = Deep::start(&dir).await;
        let mut tree = Tree::default();
        tree.stop(cut.leader, cut.pidfd);
        let _whole = tree.end(Duration::ZERO, KILL_LANDS);
        timeout(KILL_LANDS, cut.child.wait()).await.expect("the child is killed").unwrap();
        assert!(cut.below[0].1.ends().await, "and the grandchild");
        assert!(cut.below[1].1.ends().await, "and its child");

        // A walk that ends once it has stopped the first process below the child.
        let mut cut = Deep::start(&dir).await;
        let mut tree = Tree::default();
        tree.stop(cut.leader, cut.pidfd);
        let bound = Bound::new(KILL_LANDS, KILL_LANDS);
        settled(&mut tree, &bound).await;
        tree.look_below(false, &bound);
        drop(tree);
        timeout(KILL_LANDS, cut.child.wait()).await.expect("the child is killed").unwrap();
        assert!(cut.below[0].1.ends().await, "and the process it had stopped below it");
        assert_ne!(stat_of(cut.below[1].0).state, b'T', "the one it had not reached runs on");
    });
    drop(block);
}

/// Holds the child without stopping it, as when it is in an uninterruptible sleep for longer
/// than the walk waits: the walk goes on below it then.
#[test]
fn what_runs_below_a_process_that_does_not_stop_is_ended() {
    let dir = TempDir::new("kill-unstopped");
    let block = hold_block(&dir.0);
    let ((), captured) = test_support::capture(|| {
        current_thread().block_on(async {
            let Deep { child, leader, pidfd, below, .. } = Deep::start(&dir).await;
            let mut tree = Tree::default();
            tree.hold(leader, pidfd);
            let whole = tree.end(Duration::from_millis(100), KILL_LANDS);
            assert!(!whole, "it says that the child never stopped");
            assert!(below[0].1.ends().await, "the grandchild is killed all the same");
            assert!(below[1].1.ends().await, "as is its child");
            drop(child);
        });
    });
    let passed = captured.events_named(names::DEADLINE_PASSED);
    let logged =
        passed.iter().find(|event| event.fields["deadline_ms"] == 100).expect("the bound passed");
    assert_eq!(logged.fields["call"], "child.tree", "and the log says of what");
    drop(block);
}

/// By the time a number is read from a list it can be another process's: here it is that of a
/// child of this test's own, which must go on.
#[test]
fn a_process_that_is_not_the_child_of_the_one_it_was_listed_under_is_left_alone() {
    let dir = TempDir::new("kill-other");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let mut other = spawn(&helper("echo", &dir.0)).unwrap();
        let Deep { mut child, leader, pidfd, .. } = Deep::start(&dir).await;
        let mut tree = Tree::default();
        tree.stop(leader, pidfd);
        tree.stop_child(0, other.id().unwrap());
        drop(tree);
        timeout(KILL_LANDS, child.wait()).await.expect("the child is killed").unwrap();
        other.take_stdin().unwrap().write_all(b"ping\n").await.unwrap();
        let (said, _stdout) = timeout(KILL_LANDS, read_ready(&mut other)).await.expect("it runs");
        assert_eq!(said, "ping", "the other one was neither stopped nor killed");
    });
    drop(block);
}

/// Every process the helper starts holds the child's stderr pipe, which ends only once all of
/// them have. The walk gets the longest the test waits, so a slow machine does not cut it short.
#[test]
fn a_process_started_while_the_walk_runs_does_not_escape() {
    let dir = TempDir::new("kill-forks");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        for round in 1..=5 {
            let spec = ChildSpec { raw_stderr: true, ..helper("tree-forks", &dir.0) };
            let mut child = spawn(&spec).unwrap();
            let mut held = child.take_stderr().unwrap();
            let (_forking, _stdout) = timeout(KILL_LANDS, read_ready(&mut child)).await.unwrap();
            let leader = child.id().unwrap();
            let pidfd = pidfd_open(pid(leader), PidfdFlags::empty()).unwrap();
            let whole = tree::kill(leader, pidfd.as_fd(), KILL_LANDS);
            assert!(whole, "round {round}: everything below the child was stopped");
            drop(child);
            let mut said = Vec::new();
            let ended = timeout(KILL_LANDS, held.read_to_end(&mut said)).await;
            assert!(ended.is_ok(), "round {round}: a process outlived the kill");
        }
    });
    drop(block);
}

/// The walk holds one descriptor for each process and reads with one more, so with four left it
/// ends the child and the two below it, and with fewer it says and logs that it did not see all
/// of them. It never waits for its bound here, the longest the test waits: what it holds stops.
#[test]
fn a_walk_short_of_descriptors_says_that_it_missed_some() {
    let dir = TempDir::new("kill-few-fds");
    let block = hold_block(&dir.0);
    for (free, sees_all) in [(0, false), (2, false), (3, false), (4, true)] {
        let ((), captured) = test_support::capture(|| {
            current_thread().block_on(async {
                let Deep { child, leader, pidfd, below, .. } = Deep::start(&dir).await;
                let few = FewDescriptors::leave(free);
                let whole = tree::kill(leader, pidfd.as_fd(), KILL_LANDS);
                drop(few);
                assert_eq!(whole, sees_all, "with {free} descriptors left");
                let (last, watched) = &below[1];
                if sees_all {
                    assert!(watched.ends().await, "with {free} left the last one is killed");
                } else {
                    assert_ne!(stat_of(*last).state, b'Z', "with {free} left the last runs on");
                }
                drop(child);
            });
        });
        // The drop of the child walks too, with a wait of its own.
        let within = u64::try_from(KILL_LANDS.as_millis()).unwrap();
        let passed = captured.events_named(names::DEADLINE_PASSED);
        let logged = passed.iter().filter(|event| event.fields["deadline_ms"] == within).count();
        assert_eq!(logged, usize::from(!sees_all), "logged with {free} descriptors left");
    }
    drop(block);
}

/// A look that could read no list does not take the child for one with nothing below it, so the
/// next one, with descriptors to spare, finds all.
#[test]
fn what_a_look_could_not_read_is_found_by_the_next() {
    let dir = TempDir::new("kill-unread");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let Deep { child, leader, pidfd, below, .. } = Deep::start(&dir).await;
        let mut tree = Tree::default();
        tree.stop(leader, pidfd);
        let bound = Bound::new(KILL_LANDS, KILL_LANDS);
        settled(&mut tree, &bound).await;
        let few = FewDescriptors::leave(0);
        tree.look_below(false, &bound);
        drop(few);
        assert!(tree.end(KILL_LANDS, KILL_LANDS), "the next looks missed nothing");
        assert!(below[0].1.ends().await, "the grandchild is killed");
        assert!(below[1].1.ends().await, "and its child");
        drop(child);
    });
    drop(block);
}
