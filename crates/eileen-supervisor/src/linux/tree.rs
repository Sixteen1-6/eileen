//! Ending what runs below a child, whatever session or process group it is in (docs/LINUX.md
//! section 5). The kill of a child's process group misses a descendant that leads a session of
//! its own, which is how the claude CLI starts each Bash command.
//!
//! [`kill`] walks down from the child. It stops a process with `SIGSTOP`, which none can catch,
//! waits until every thread of it has stopped, so it forks no more, and only then reads its
//! children from `/proc/<pid>/task/<tid>/children` and stops those. A list can miss a child
//! while others of it exit (`proc_tid_children(5)`), so the walk ends only once a look that
//! began with every process stopped finds none that is new: by then nothing below the child can
//! run or start. Then each is killed, the last found first. So no parent runs to see its child
//! die and start another, and the kernel, which wakes a stopped process group that a parent's
//! death orphans, wakes none that is not dying itself.
//!
//! A number read from a list can be another process's by the time it is used. So each process is
//! held by a pidfd, opened before its `stat` is read, and is taken for a child only when that
//! `stat` names the process whose list it was in, which has not exited since. Every signal goes
//! through a pidfd, so none reaches a process that was not found below the child.
//!
//! What it cannot find: a process whose parent has exited, since that one is no longer below the
//! child (a double fork, or what a finished command left in the background); one this user may
//! not signal, which is skipped with all it started; and any on a kernel without
//! `CONFIG_PROC_CHILDREN`, which keeps no lists. Nor does it take more than [`MOST`] processes,
//! the child among them, or one it has no descriptor left to hold or read: those run on, unless
//! they are in the child's group, and [`kill`] says so. And should Eileen itself be killed in the
//! middle of a walk, what it had stopped below the child stays stopped, since the parent-death
//! signal ends the child alone. Those are for the cgroup scope.

use std::fs::File;
use std::io::{self, Read as _};
use std::os::fd::{BorrowedFd, OwnedFd};
use std::time::Duration;

use eileen_stdx::clock::{self, Clock as _};
use eileen_trace::names;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::process::{PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

use crate::ipc::linux::stat::{self, Stat};

/// How long the walk waits, in all, for processes to stop. One that has not stopped by then (in
/// an uninterruptible sleep, waiting for a disk, say) is looked below as it stands, and the walk
/// ends with the first look that finds no more.
pub(crate) const WITHIN: Duration = Duration::from_millis(50);

/// How long the looks past the wait may take, so the walk holds its thread for [`WITHIN`] and
/// this at the very most. Looks are quick, but a process can have any number of threads, and the
/// thread of the walk itself can be kept from running until its wait has passed.
const LAST_LOOKS: Duration = Duration::from_millis(50);

/// The most processes the walk stops, each held by a descriptor until it is killed.
const MOST: usize = 256;

/// How long the walk waits, in `poll`, before it looks again at a process that has not stopped
/// yet, in nanoseconds: at first about what a process on a busy machine needs to stop, then
/// twice as long each time, up to 1 ms, so one that takes long costs few looks.
const FIRST_PAUSE: i64 = 100_000;
const LONGEST_PAUSE: i64 = 1_000_000;

/// The most of one `/proc` file it reads: a `stat` is a few hundred bytes, and a list of
/// children this long names far more than [`MOST`].
const FILE_MOST: u64 = 64 * 1024;

/// Kills `leader`, which must be unreaped and which `pidfd` holds, and every process below it,
/// waiting at most `within` for them to stop. Answers whether it saw all of them stopped, so
/// that none it can find (the module doc) runs on, and logs `deadline.passed` when it did not:
/// too little time, more than [`MOST`] of them, or too few descriptors to hold and read them. The
/// kill goes ahead then.
pub(crate) fn kill(leader: u32, pidfd: BorrowedFd<'_>, within: Duration) -> bool {
    let Ok(pidfd) = pidfd.try_clone_to_owned() else {
        log_not_whole(within);
        return false;
    };
    let mut tree = Tree::default();
    tree.stop(leader, pidfd);
    tree.end(within, LAST_LOOKS)
}

/// Logs that a walk with `within` to wait did not see everything below its child stopped.
fn log_not_whole(within: Duration) {
    let deadline_ms = u64::try_from(within.as_millis()).unwrap_or(u64::MAX);
    tracing::warn!(name: names::DEADLINE_PASSED, call = "child.tree", deadline_ms);
}

/// The moments that bound a walk, on the system's monotonic clock in nanoseconds.
pub(crate) struct Bound {
    /// The end of the wait for processes to stop.
    wait: u64,
    /// The end of the looks, and so of the walk.
    walk: u64,
}

impl Bound {
    /// A wait that ends `within` from now, and looks that end `looks` after it.
    pub(crate) fn new(within: Duration, looks: Duration) -> Self {
        let nanos = |time: Duration| u64::try_from(time.as_nanos()).unwrap_or(u64::MAX);
        let wait = now().saturating_add(nanos(within));
        Self { wait, walk: wait.saturating_add(nanos(looks)) }
    }

    fn passed(&self) -> bool {
        now() >= self.walk
    }
}

fn now() -> u64 {
    clock::system().mono().0
}

/// What the walk last saw of a process it sent `SIGSTOP`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// Not yet stopped.
    Moving,
    /// Stopped, or exited.
    Still,
    /// The same, with no child, so it never has one again.
    Childless,
}

struct Process {
    pid: u32,
    pidfd: OwnedFd,
    seen: Seen,
}

/// The processes stopped so far, each after the one whose child it is. Dropping it kills them,
/// so none is left stopped however the walk ends.
#[derive(Default)]
pub(crate) struct Tree {
    found: Vec<Process>,
    /// Whether the last look left out a process, or a list, that it could not open or read.
    missed: bool,
}

impl Drop for Tree {
    fn drop(&mut self) {
        for process in self.found.iter().rev() {
            // An error says it is gone already.
            let _gone = pidfd_send_signal(&process.pidfd, Signal::KILL);
        }
    }
}

impl Tree {
    /// Stops everything below the processes it holds, then kills them all ([`kill`]), with
    /// `looks` for the looks past the wait.
    pub(crate) fn end(mut self, within: Duration, looks: Duration) -> bool {
        let whole = self.stop_all(&Bound::new(within, looks));
        drop(self);
        if !whole {
            log_not_whole(within);
        }
        whole
    }

    /// Stops and adds everything below the processes it holds, and answers whether a look that
    /// began with all of them stopped found no more and missed none.
    fn stop_all(&mut self, bound: &Bound) -> bool {
        let mut pause = FIRST_PAUSE;
        loop {
            let waiting = now() < bound.wait;
            let still = self.settle(bound);
            let before = self.found.len();
            self.look_below(!waiting, bound);
            let grew = self.found.len() > before;
            if bound.passed() || self.found.len() >= MOST {
                return false;
            }
            if grew {
                pause = FIRST_PAUSE;
            } else if still || !waiting {
                return still && !self.missed;
            } else {
                self.wait(pause);
                pause = pause.saturating_mul(2).min(LONGEST_PAUSE);
            }
        }
    }

    /// Looks again at each process that had not stopped, and answers whether all have now.
    pub(crate) fn settle(&mut self, bound: &Bound) -> bool {
        let moving = self.found.iter_mut().filter(|process| process.seen == Seen::Moving);
        let mut all = true;
        for process in moving {
            if process.is_still(bound) {
                process.seen = Seen::Still;
            } else {
                all = false;
            }
        }
        all
    }

    /// Stops and adds the children of each process that has stopped, and with `moving` those of
    /// the others too, down to the last. The others wait their turn because one of them can be in
    /// `vfork`, where it stops only once its child has started its program, which a child
    /// stopped before that never does.
    pub(crate) fn look_below(&mut self, moving: bool, bound: &Bound) {
        self.missed = false;
        let mut at = 0;
        while let Some(process) = self.found.get(at)
            && !bound.passed()
        {
            let (parent, seen) = (process.pid, process.seen);
            if seen == Seen::Still || (seen == Seen::Moving && moving) {
                let (children, all) = children(parent, bound);
                self.missed |= !all;
                for &child in &children {
                    self.stop_child(at, child);
                }
                if seen == Seen::Still
                    && all
                    && children.is_empty()
                    && let Some(process) = self.found.get_mut(at)
                {
                    process.seen = Seen::Childless;
                }
            }
            at += 1;
        }
    }

    /// Stops and adds process `pid`, read from the list of the one at `parent`, unless it is
    /// here already or is no child of that one's any more. One that is there and cannot be held
    /// or read, for want of a descriptor say, is `missed`.
    pub(crate) fn stop_child(&mut self, parent: usize, pid: u32) {
        if self.found.len() >= MOST || self.found.iter().any(|process| process.pid == pid) {
            return;
        }
        let Some(parent) = self.found.get(parent) else { return };
        let held = super::pid(pid).and_then(|pid| Ok(pidfd_open(pid, PidfdFlags::empty())?));
        let read = held.and_then(|pidfd| Ok((pidfd, read_stat(&format!("/proc/{pid}/stat"))?)));
        match read {
            // A parent that has exited may have been reaped, and its number may be another's.
            Ok((pidfd, stat)) if stat.parent == parent.pid && !has_exited(&parent.pidfd) => {
                self.stop(pid, pidfd);
            }
            Ok(_no_child_of_its) => {}
            Err(error) => self.missed |= !is_gone(&error),
        }
    }

    /// Sends `SIGSTOP` to process `pid`, which `pidfd` holds, and adds it. One that cannot be
    /// signalled is left out: it is gone, or not this user's to stop.
    pub(crate) fn stop(&mut self, pid: u32, pidfd: OwnedFd) {
        if pidfd_send_signal(&pidfd, Signal::STOP).is_ok() {
            self.hold(pid, pidfd);
        }
    }

    /// Adds process `pid`, which `pidfd` holds, as one not seen to stop yet.
    pub(crate) fn hold(&mut self, pid: u32, pidfd: OwnedFd) {
        self.found.push(Process { pid, pidfd, seen: Seen::Moving });
    }

    /// Waits for a process that has not stopped, in `poll`, so it holds no processor: until it
    /// exits, or for `pause` nanoseconds, since nothing tells when a process stops that is not
    /// this one's child.
    fn wait(&self, pause: i64) {
        if let Some(process) = self.found.iter().find(|process| process.seen == Seen::Moving) {
            let _looked_again = polled(&process.pidfd, pause);
        }
    }
}

impl Process {
    /// Whether no thread of it runs: each has stopped (`T`, or `t` for a traced one) or exited
    /// (`Z`, `X`), and the same ones are there when they are listed again, so none was missed
    /// that a last running one started. A process that is reaped counts as well.
    fn is_still(&self, bound: &Bound) -> bool {
        let Ok(listed) = threads(self.pid) else { return has_exited(&self.pidfd) };
        let still = |tid: &u32| {
            !bound.passed()
                && read_stat(&format!("/proc/{}/task/{tid}/stat", self.pid))
                    .is_ok_and(|stat| matches!(stat.state, b'T' | b't' | b'Z' | b'X'))
        };
        listed.iter().all(still)
            && threads(self.pid).map_or_else(|_| has_exited(&self.pidfd), |again| again == listed)
    }
}

/// Whether the process `pidfd` holds has exited, reaped or not.
fn has_exited(pidfd: &OwnedFd) -> bool {
    polled(pidfd, 0)
}

/// Waits up to `nanos` nanoseconds for `pidfd` to turn readable, which it is once its process
/// has exited, and answers whether it is.
fn polled(pidfd: &OwnedFd, nanos: i64) -> bool {
    let wait = Timespec { tv_sec: 0, tv_nsec: nanos };
    poll(&mut [PollFd::new(pidfd, PollFlags::IN)], Some(&wait)).is_ok_and(|ready| ready > 0)
}

/// Whether `error`, from opening or reading a process, a thread or one of its files, says that
/// it is gone, and not that this process could not look.
fn is_gone(error: &io::Error) -> bool {
    matches!(Errno::from_io_error(error), Some(Errno::NOENT | Errno::SRCH))
}

/// The thread ids of process `pid`.
fn threads(pid: u32) -> io::Result<Vec<u32>> {
    let mut threads = Vec::new();
    for entry in std::fs::read_dir(format!("/proc/{pid}/task"))? {
        threads.extend(entry?.file_name().to_str().and_then(|tid| tid.parse::<u32>().ok()));
    }
    Ok(threads)
}

/// The process ids the lists of children of `pid`'s threads hold, and whether it read them all,
/// apart from those of a process or a thread that is gone.
pub(super) fn children(pid: u32, bound: &Bound) -> (Vec<u32>, bool) {
    let mut children = Vec::new();
    let threads = match threads(pid) {
        Ok(threads) => threads,
        Err(error) => return (children, is_gone(&error)),
    };
    let mut all = true;
    for tid in threads {
        if bound.passed() {
            return (children, false);
        }
        match read(&format!("/proc/{pid}/task/{tid}/children")) {
            Ok(list) => {
                let ids = list.split(u8::is_ascii_whitespace);
                let ids = ids.filter_map(|id| std::str::from_utf8(id).ok());
                children.extend(ids.filter_map(|id| id.parse::<u32>().ok()));
            }
            Err(error) => all &= is_gone(&error),
        }
    }
    (children, all)
}

pub(super) fn read_stat(path: &str) -> io::Result<Stat> {
    stat::parse(&read(path)?).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn read(path: &str) -> io::Result<Vec<u8>> {
    let mut text = Vec::new();
    File::open(path)?.take(FILE_MOST).read_to_end(&mut text)?;
    Ok(text)
}
