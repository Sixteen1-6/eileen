//! The registry of the Job Objects [`crate::spawn`] made, and the facts a caller check reads
//! from it (BUILD.md section 3.1, decision D86). On Linux a child's job is the session it leads
//! (LINUX.md section 5): its entry holds the session's id and a pidfd of the child. On macOS it
//! is the child and every process that descends from it by living parents (MACOS.md section 5):
//! its entry holds the child's unique number.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use eileen_contracts::connectors::SidecarId;
use eileen_contracts::ids::WorkerSessionId;

/// Whose job an entry is: a Claude session's or a sidecar's. A tool run enters with none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JobKey {
    /// A Claude session: a brain instance, the librarian, a worker or a dev session.
    Session(WorkerSessionId),
    /// A sidecar.
    Sidecar(SidecarId),
}

/// What a caller check knows of the process at the other end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerFacts {
    /// The full path of its executable, or `None` when the path is not valid Unicode. On Linux
    /// also `None` when the process has no executable to name, or its file was removed or
    /// replaced since it started.
    pub image: Option<String>,
    /// The keys of the registry's jobs it is in, in key order, each once. On Linux a job is
    /// its child's session, which a member can leave with `setsid`, though none can join one. On
    /// macOS a job is its child and what descends from it, which a member cannot leave alone while
    /// the Eileen that started it lives: once its parent has exited it is in none that can be
    /// shown, so its facts are an error. To the next Eileen it is a process older than its own
    /// jobs, in none of them, as the user's own processes are.
    pub jobs: Vec<JobKey>,
    /// Whether it is in any job the registry holds, keyed or not.
    pub in_any_job: bool,
}

/// One child's job in the registry.
#[derive(Debug)]
struct Entry {
    key: Option<JobKey>,
    #[cfg(windows)]
    job: Arc<std::os::windows::io::OwnedHandle>,
    #[cfg(target_os = "linux")]
    leader: Arc<Leader>,
    #[cfg(target_os = "macos")]
    leader: super::macos::Leader,
}

/// A Linux child's job: the session it leads, whose id is the child's own process id, and a
/// pidfd of the child, which says whether the child is still unreaped.
#[cfg(target_os = "linux")]
#[derive(Debug)]
pub(crate) struct Leader {
    session: u32,
    pidfd: std::os::fd::OwnedFd,
}

#[cfg(target_os = "linux")]
impl Leader {
    /// The leader `session`, which is the process `pidfd` refers to.
    pub(crate) const fn new(session: u32, pidfd: std::os::fd::OwnedFd) -> Self {
        Self { session, pidfd }
    }

    /// Whether a process whose session is `session`, read before this call, is in this job.
    /// The kernel frees a number only once no process holds it as its id, its group's or its
    /// session's, so while the leader is unreaped (running, or a zombie) the number is its
    /// session's. Once it is reaped, a new process can take the number and lead a session of
    /// its own with it, so a reaped leader's job matches no session. The pidfd is the
    /// supervisor's own child's, so `waitid` with `WNOWAIT` reads that without reaping it.
    pub(crate) fn holds_session(&self, session: u32) -> bool {
        use rustix::process::{WaitId, WaitIdOptions, waitid};

        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        session == self.session
            && waitid(WaitId::PidFd(std::os::fd::AsFd::as_fd(&self.pidfd)), options).is_ok()
    }
}

#[derive(Debug, Default)]
struct Inner {
    next: u64,
    entries: BTreeMap<u64, Entry>,
}

/// The registry of the Job Objects the supervisor made: a value the runtime makes once and
/// hands to every component that spawns, never a process-wide static. Each child spawned with
/// it enters under its own entry for as long as its [`crate::Child`] lives, so a key restarted
/// before its old child drops holds both jobs until it does. Clones share one registry.
#[derive(Clone, Default)]
pub struct Jobs {
    inner: Arc<Mutex<Inner>>,
}

/// Prints none of the registry's entries: a config, a session's files or a [`crate::Child`]
/// that holds it would otherwise print every other session's id and its job's handle. It takes
/// no lock, so printing it never waits on a caller check.
impl std::fmt::Debug for Jobs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Jobs").finish_non_exhaustive()
    }
}

/// Two registries are equal when they are the same registry, so specs that share one compare
/// equal.
impl PartialEq for Jobs {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for Jobs {}

impl Jobs {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many jobs the registry holds now, keyed or not.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().entries.len()
    }

    /// Whether the registry holds no job.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many live jobs `key` holds.
    #[must_use]
    pub fn count(&self, key: JobKey) -> usize {
        self.lock().entries.values().filter(|e| e.key == Some(key)).count()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // An entry is inserted or removed whole, so a panic elsewhere leaves the map sound.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Enters a child's `job` under `key`, until the returned entry drops: on Linux its
    /// session's `leader`, on macOS the `leader` its descendants have in common. Where the OS has
    /// none of these, the entry holds only the key, so the counts still follow the children.
    pub(crate) fn enter(
        &self,
        key: Option<JobKey>,
        #[cfg(windows)] job: Arc<std::os::windows::io::OwnedHandle>,
        #[cfg(target_os = "linux")] leader: Leader,
        #[cfg(target_os = "macos")] leader: super::macos::Leader,
    ) -> JobEntry {
        let entry = Entry {
            key,
            #[cfg(windows)]
            job,
            #[cfg(target_os = "linux")]
            leader: Arc::new(leader),
            #[cfg(target_os = "macos")]
            leader,
        };
        let id = {
            let mut inner = self.lock();
            let id = inner.next;
            inner.next = inner.next.saturating_add(1);
            inner.entries.insert(id, entry);
            id
        };
        JobEntry { jobs: self.clone(), id }
    }

    /// Each entry's key and job, taken under the lock and read after it.
    #[cfg(windows)]
    pub(crate) fn snapshot(&self) -> Vec<(Option<JobKey>, Arc<std::os::windows::io::OwnedHandle>)> {
        self.lock().entries.values().map(|e| (e.key, Arc::clone(&e.job))).collect()
    }

    /// Each entry's key and session leader, taken under the lock and read after it.
    #[cfg(target_os = "linux")]
    pub(crate) fn snapshot(&self) -> Vec<(Option<JobKey>, Arc<Leader>)> {
        self.lock().entries.values().map(|e| (e.key, Arc::clone(&e.leader))).collect()
    }

    /// Each entry's key and leader.
    #[cfg(target_os = "macos")]
    pub(crate) fn snapshot(&self) -> Vec<(Option<JobKey>, super::macos::Leader)> {
        self.lock().entries.values().map(|e| (e.key, e.leader)).collect()
    }
}

/// A child's place in the registry, removed when it drops: before the [`crate::Child`] that
/// holds it closes the job's last handle.
#[derive(Debug)]
pub(crate) struct JobEntry {
    jobs: Jobs,
    id: u64,
}

impl Drop for JobEntry {
    fn drop(&mut self) {
        let _gone = self.jobs.lock().entries.remove(&self.id);
    }
}
