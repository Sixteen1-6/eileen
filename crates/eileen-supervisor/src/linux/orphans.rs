//! Reaping what this process adopts (docs/LINUX.md section 5). It adopts what its descendants
//! orphan once it has called [`crate::ipc::adopt_orphans`]: a process below a child whose own
//! parent exits becomes this one's child, and when it exits too it stays a zombie, holding its
//! number, until this process waits for it.
//!
//! [`start`]'s task, `supervisor.orphans`, does that. At each `SIGCHLD`, and after [`TICK`]
//! without one, since a list of children read while others exit can miss one
//! (`proc_tid_children(5)`), it has the blocking pool look at every child of this process
//! ([`sweep`]) and reap each that it adopted and that has exited, through a pidfd. Between two
//! sweeps it waits [`REST`], so children that exit without end cannot keep it running.
//!
//! What another part waits for it leaves. Nothing in this process waits for just any child: tokio
//! waits for each of its own by its number, a dropped one too, which its orphan queue looks at on
//! `SIGCHLD`; this crate looks through a child's pidfd and reaps none; and the thread that reaps
//! the guard (`crate::detached`) waits for that one number. Each would lose the exit status, or
//! wait for another process that took the number, were its child reaped here. So two kinds of
//! child are never touched:
//!
//! - One the supervisor forked, from before its fork ([`supervise`]) until tokio has reaped it,
//!   in a registry or not, its `Child` held or dropped. The fork holds the set's lock until its
//!   child is in, and the reaper asks the set after it found the child, so it never takes one that
//!   the set does not hold yet.
//! - One in this process's own session: the guard's, or one a library forks for itself. No job's
//!   orphan is, since every supervised child leads a session of its own.

use std::collections::BTreeMap;
use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use process_wrap::tokio::ChildWrapper;
use rustix::io::Errno;
use rustix::process::{PidfdFlags, WaitId, WaitIdOptions, pidfd_open, waitid};
use tokio::signal::unix::{Signal, SignalKind, signal};
use tokio::time::{sleep, timeout};

use super::tree::{self, Bound, read_stat};

/// How long with no `SIGCHLD` before the next sweep comes without one.
const TICK: Duration = Duration::from_secs(5);

/// The least time between two sweeps.
pub(crate) const REST: Duration = Duration::from_millis(20);

/// How long listing this process's children may take, far more than it does. What a list cut
/// short leaves out is for the next sweep.
const LISTED_WITHIN: Duration = Duration::from_secs(1);

/// Starts reaping what this process adopts, on a task of the current runtime, which must have
/// I/O and time, until that runtime ends. An error outside a runtime, where tokio would panic.
pub(crate) fn start() -> io::Result<()> {
    let _here = tokio::runtime::Handle::try_current().map_err(io::Error::other)?;
    let exits = signal(SignalKind::child())?;
    let _runs_on = eileen_rt::task::spawn("supervisor.orphans", sweep_at(exits, TICK, sweep));
    Ok(())
}

/// Runs `sweep` on the blocking pool after each of `exits`, and once `tick` has passed with none,
/// one at a time and [`REST`] apart. The signals that come meanwhile are one.
pub(crate) async fn sweep_at(mut exits: Signal, tick: Duration, sweep: fn() -> usize) {
    while !matches!(timeout(tick, exits.recv()).await, Ok(None)) {
        // A sweep that panics is logged where it ran, and the next one starts afresh.
        let _swept = eileen_rt::task::spawn_blocking("supervisor.orphans", sweep).await;
        sleep(REST).await;
    }
}

/// Every child the supervisor forked that is not known to be reaped, by its process id, with a
/// pidfd of it, or `None` where none could be opened. A child that takes the number of one here
/// shows that one was reaped, and replaces it.
#[derive(Debug, Default)]
pub(crate) struct Supervised(BTreeMap<u32, Option<OwnedFd>>);

/// This process's set. A process-wide static, as its children are the whole process's.
static SUPERVISED: Mutex<Supervised> = Mutex::new(Supervised(BTreeMap::new()));

/// The set, locked. A panic elsewhere leaves it sound: an entry goes in or out whole.
pub(crate) fn supervised() -> MutexGuard<'static, Supervised> {
    SUPERVISED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `fork`, which starts a supervised child, and holds that child in the set until it is
/// reaped. The set is locked from before the fork, which also covers a child whose program
/// cannot be started: the standard library waits for that one before `fork` returns.
pub(crate) fn supervise(
    fork: impl FnOnce() -> io::Result<Box<dyn ChildWrapper>>,
) -> io::Result<Box<dyn ChildWrapper>> {
    let mut supervised = supervised();
    supervised.forget_reaped();
    let child = fork()?;
    if let Some(id) = child.id() {
        let pidfd = super::pid(id).and_then(|pid| Ok(pidfd_open(pid, PidfdFlags::empty())?));
        supervised.enter(id, pidfd.ok());
    }
    drop(supervised);
    Ok(child)
}

impl Supervised {
    /// Holds child `id`, with a pidfd of it when there is one.
    pub(crate) fn enter(&mut self, id: u32, pidfd: Option<OwnedFd>) {
        self.0.insert(id, pidfd);
    }

    /// Whether process `id`, a child of this one, is a supervised one.
    pub(crate) fn holds(&self, id: u32) -> bool {
        self.0.get(&id).is_some_and(|pidfd| is_unreaped(id, pidfd.as_ref()))
    }

    /// Lets go of every child that is reaped.
    pub(crate) fn forget_reaped(&mut self) {
        self.0.retain(|id, pidfd| is_unreaped(*id, pidfd.as_ref()));
    }
}

/// Whether the supervised child `id`, which `pidfd` holds, is not yet reaped: it runs, or is a
/// zombie. With no pidfd the number is asked for: right while the child is unreaped, and after
/// that only a later child of this process with the same number is taken for it.
fn is_unreaped(id: u32, pidfd: Option<&OwnedFd>) -> bool {
    let child = match (pidfd, super::pid(id)) {
        (Some(pidfd), _) => WaitId::PidFd(pidfd.as_fd()),
        (None, Ok(pid)) => WaitId::Pid(pid),
        (None, Err(_)) => return false,
    };
    let peek = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    !matches!(waitid(child, peek), Err(Errno::CHILD))
}

/// Reaps every child this process adopted that has exited, and answers how many. It reads `/proc`
/// and can wait for a fork to end, so it runs off the runtime's threads.
pub(crate) fn sweep() -> usize {
    supervised().forget_reaped();
    let Ok(us) = read_stat("/proc/self/stat") else { return 0 };
    children().into_iter().filter(|&child| reaped(child, us.session)).count()
}

/// Reaps `child`, from a list of this process's children, when it was adopted and has exited, and
/// answers whether it did. The pidfd comes first, so what is read of the number after it is either
/// of the process it holds, or that one is reaped already and the wait finds no child. The set
/// comes last: its lock waits for a fork that is under way, whose child may be this one.
fn reaped(child: u32, our_session: u32) -> bool {
    let pidfd = super::pid(child).and_then(|pid| Ok(pidfd_open(pid, PidfdFlags::empty())?));
    let (Ok(pidfd), Ok(stat)) = (pidfd, read_stat(&format!("/proc/{child}/stat"))) else {
        return false;
    };
    if stat.session == our_session || supervised().holds(child) {
        return false;
    }
    let exited = WaitIdOptions::EXITED | WaitIdOptions::NOHANG;
    matches!(waitid(WaitId::PidFd(pidfd.as_fd()), exited), Ok(Some(_)))
}

/// The process ids of this process's children: each thread's own, since the kernel gives an
/// orphan to any one of them. From the kernel's lists, or where it keeps none (no
/// `CONFIG_PROC_CHILDREN`), from every process's `stat`.
fn children() -> Vec<u32> {
    if Path::new("/proc/thread-self/children").exists() { listed() } else { scanned() }
}

/// [`children`] from the kernel's lists.
pub(crate) fn listed() -> Vec<u32> {
    tree::children(std::process::id(), &Bound::new(Duration::ZERO, LISTED_WITHIN)).0
}

/// [`children`] from every process's `stat`.
pub(crate) fn scanned() -> Vec<u32> {
    let Ok(processes) = std::fs::read_dir("/proc") else { return Vec::new() };
    let ids = processes.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok());
    let is_ours = |id: &u32| {
        read_stat(&format!("/proc/{id}/stat")).is_ok_and(|stat| stat.parent == std::process::id())
    };
    ids.filter(is_ours).collect()
}
