//! The registry of the Job Objects [`crate::spawn`] made, and the facts a caller check reads
//! from it (BUILD.md section 3.1, decision D86).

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
    /// The full path of its executable, or `None` when the path is not valid Unicode.
    pub image: Option<String>,
    /// The keys of the registry's jobs it is in, in key order, each once.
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
#[derive(Debug, Clone, Default)]
pub struct Jobs {
    inner: Arc<Mutex<Inner>>,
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

    /// Enters a child's `job` under `key`, until the returned entry drops. Where the OS has no
    /// Job Objects the entry holds only the key, so the counts still follow the children.
    pub(crate) fn enter(
        &self,
        key: Option<JobKey>,
        #[cfg(windows)] job: Arc<std::os::windows::io::OwnedHandle>,
    ) -> JobEntry {
        let entry = Entry {
            key,
            #[cfg(windows)]
            job,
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
