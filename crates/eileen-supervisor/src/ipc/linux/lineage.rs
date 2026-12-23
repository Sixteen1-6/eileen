//! Which of Eileen's jobs a process is in on Linux, which has no Job Objects: the process of its
//! own that a child of [`crate::spawn`] descends from, by a chain of parents proven link by link
//! (docs/LINUX.md section 5). macOS has the same rule (docs/MACOS.md section 1).
//!
//! The kernel gives a process a new parent only when its parent exits, before that parent is a
//! zombie (`forget_original_parent` in Linux 6.8's `kernel/exit.c`). So a link is proven when,
//! with the parent's `/proc/<pid>` folder open, the child's `stat` still names that parent: it
//! had not exited when its folder was opened, so the folder is that process's and no later one's.
//! The parent must also have started no later than the child. A job's leader is a registry entry's
//! child while it is unreaped ([`Leader::holds_id`]), so its number is its own.
//!
//! - In a job: the chain reaches a job's leader.
//! - Outside every job: the chain leaves the run, at a process older than this one, since
//!   everything in a job was started after it, at PID 1, or at a process with no parent in this
//!   PID namespace, and the process is in this one's own PID namespace. This process itself is
//!   outside too.
//! - Anything else is unknown, and refused: this process's own child that no registry holds, or
//!   not yet, a link that is not proven, a chain past [`MOST_PARENTS`], and a process in another
//!   PID namespace, as a container's, that the chain does not place in a job.
//!
//! # What a descendant can and cannot do
//!
//! Leaving its session or its process group (`setsid`, `setpgid`) changes no parent, and a child
//! it gives its own parent (`clone` with `CLONE_PARENT`) is that one's: in the job, or, when the
//! leader does it, this process's child that no registry holds. An orphan goes to the nearest
//! ancestor that adopts orphans, else to PID 1, where it would pass for a process outside. So this
//! process adopts them ([`adopt_orphans`]), and a job's orphan is its child that no registry
//! holds: unknown, never outside. Where that is not set, nothing whose chain leaves the run is
//! shown to be outside, so a process that forgets the call refuses such callers and admits none.
//!
//! The kernel looks for that ancestor only in the PID namespace of the parent that exits, and else
//! takes the namespace's own PID 1 (`find_new_reaper` in `kernel/exit.c`). So a member that enters
//! a PID namespace made outside the job (`nsenter` into the user's rootless container) could orphan
//! a process there to a parent outside. That process is in another PID namespace than this one,
//! which a process never leaves for one above it, so it is unknown, as is every process a container
//! holds. A member in a PID namespace made inside its job, as a sandbox's, is in the job by its
//! chain.
//!
//! It can have a process outside the job start something for it: the user's service manager
//! (`systemd-run --user`), D-Bus activation, or a `tmux` or `ssh` server already running. What
//! that starts is that process's child, and outside, as with Windows' Job Objects (the Task
//! Scheduler, WMI, the shell). Only what a worker may run closes it.
//!
//! # Whose files are read
//!
//! Any user may read a `stat`, so the chain goes through another user's processes (`sudo`, `sshd`,
//! `login`) and through one that is not dumpable, whose files are root's. Only the peer itself must
//! be the user's own ([`Peer::open`]). Where `/proc` hides other users' processes (`hidepid`), a
//! chain through one is unknown.

use std::io;
use std::sync::Arc;

use rustix::process::{Pid, child_subreaper, set_child_subreaper};

use super::callers::Peer;
use super::stat::Stat;
use super::{in_runtime, os};
use crate::ipc::{IpcError, Leader};

/// The most processes a chain is followed through, far above any real one: a longer one is
/// unknown.
const MOST_PARENTS: usize = 256;

/// PID 1, which started before every other process and adopts what no nearer one does.
const INIT: u32 = 1;

/// What the kernel answers about processes: itself, or a test's table.
trait Kernel {
    /// A process held open, which names that process for good.
    type Process;
    /// What a registry entry keeps of its child.
    type Leader;
    /// Opens the process that has the id `pid` now.
    fn open(&self, pid: u32) -> Option<Self::Process>;
    /// Its parent's id now and its start, or `None` once it is reaped.
    fn stat(&self, process: &Self::Process) -> Option<Stat>;
    /// Whether the process that has the id `pid` is `leader`'s child, still unreaped.
    fn leads(&self, leader: &Self::Leader, pid: u32) -> bool;
    /// Whether it is in this process's own PID namespace, and not in one below it.
    fn shares_namespace(&self, process: &Self::Process) -> bool;
    /// Whether this process adopts what its descendants orphan.
    fn adopts_orphans(&self) -> bool;
}

/// The running kernel.
struct Linux;

impl Kernel for Linux {
    type Process = Peer;
    type Leader = Arc<Leader>;

    fn open(&self, pid: u32) -> Option<Peer> {
        Peer::hold(pid).ok()
    }

    fn stat(&self, process: &Peer) -> Option<Stat> {
        process.stat().ok()
    }

    fn leads(&self, leader: &Arc<Leader>, pid: u32) -> bool {
        leader.holds_id(pid)
    }

    fn shares_namespace(&self, process: &Peer) -> bool {
        process.shares_pid_namespace()
    }

    fn adopts_orphans(&self) -> bool {
        child_subreaper().is_ok_and(|set| set.is_some())
    }
}

/// Where a process stands among the jobs.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// In the job of the leader at this index.
    In(usize),
    /// In none of them.
    Outside,
    /// Neither can be shown.
    Unknown,
}

/// Has this process adopt what its descendants orphan, from now on, and reap it on a task of the
/// current runtime (`crate::linux::orphans`), which listens before the first orphan can come.
pub(in crate::ipc) fn adopt_orphans() -> Result<(), IpcError> {
    in_runtime()?;
    crate::linux::orphans::start().map_err(|source| IpcError::Os { call: "sigaction", source })?;
    // Any id sets it: the kernel keeps only that it is set.
    set_child_subreaper(Some(Pid::INIT)).map_err(os("prctl"))
}

/// The index in `leaders` of the one whose job `peer` is in, or `None` when it is in none of
/// them. An error when neither can be shown. `leaders` are read from the registry before the
/// call: a leader that was there then, and is unreaped once a process with its number was read,
/// is that process.
pub(super) fn leader_of(peer: &Peer, leaders: &[Arc<Leader>]) -> Result<Option<usize>, IpcError> {
    match place(&Linux, std::process::id(), peer.pid(), peer, leaders) {
        Place::In(leader) => Ok(Some(leader)),
        Place::Outside => Ok(None),
        Place::Unknown => Err(IpcError::Os {
            call: "/proc/<pid>/stat",
            source: io::Error::new(
                io::ErrorKind::PermissionDenied,
                "whether the process is in one of Eileen's jobs cannot be shown",
            ),
        }),
    }
}

/// Where process `pid`, held as `peer`, stands among the jobs of `leaders`, which process `core`
/// started.
fn place<K: Kernel>(
    kernel: &K,
    core: u32,
    pid: u32,
    peer: &K::Process,
    leaders: &[K::Leader],
) -> Place {
    if pid == core {
        return Place::Outside;
    }
    let us = kernel.open(core).and_then(|us| kernel.stat(&us));
    let (Some(us), Some(mut child)) = (us, kernel.stat(peer)) else { return Place::Unknown };
    // The process the chain has come to: its id, and it held open once it is not the peer.
    let (mut at, mut held) = (pid, None);
    for _ in 0..MOST_PARENTS {
        if let Some(leader) = leaders.iter().position(|leader| kernel.leads(leader, at)) {
            return Place::In(leader);
        }
        let id = child.parent;
        if id == core {
            // A child of ours in no registry: one about to enter it, or a job's orphan.
            return Place::Unknown;
        }
        if child.start < us.start || id <= INIT {
            // Without the adoption a job's orphan would come here too, and with it one orphaned in
            // another PID namespace.
            let shown = kernel.adopts_orphans() && kernel.shares_namespace(peer);
            return if shown { Place::Outside } else { Place::Unknown };
        }
        let Some(parent) = kernel.open(id) else { return Place::Unknown };
        // Read again now that the parent is open: if it had exited, another would be named.
        let still = kernel.stat(held.as_ref().unwrap_or(peer)).is_some_and(|now| now.parent == id);
        let Some(above) = kernel.stat(&parent).filter(|above| still && above.start <= child.start)
        else {
            return Place::Unknown;
        };
        (at, child, held) = (id, above, Some(parent));
    }
    Place::Unknown
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::BTreeMap;

    use super::{INIT, Kernel, Place, Stat, place};

    /// The core's id in every table, and that of a terminal that was open before it.
    const CORE: u32 = 500;
    const TERMINAL: u32 = 400;

    /// One process: the number no other gets, its parent's id now, its start, and the PID
    /// namespace it is in, by the id of that namespace's own PID 1 ([`INIT`] for the core's).
    #[derive(Clone, Copy)]
    struct Process {
        number: u64,
        parent: u32,
        start: u64,
        namespace: u32,
    }

    /// Processes by id. Each fork is a tick after the one before.
    #[derive(Clone)]
    struct Table {
        processes: BTreeMap<u32, Process>,
        next: u64,
        /// Whether the core adopts orphans.
        adopts: bool,
    }

    /// A job's leader, by its number.
    #[derive(Clone, Copy)]
    struct Leader(u64);

    impl Kernel for Table {
        type Process = u64;
        type Leader = Leader;

        fn open(&self, pid: u32) -> Option<u64> {
            self.processes.get(&pid).map(|process| process.number)
        }

        fn stat(&self, process: &u64) -> Option<Stat> {
            let found = self.processes.values().find(|p| p.number == *process)?;
            // The walk reads neither the state nor the session.
            Some(Stat { state: b'S', parent: found.parent, session: 0, start: found.start })
        }

        fn leads(&self, leader: &Leader, pid: u32) -> bool {
            self.open(pid) == Some(leader.0)
        }

        fn shares_namespace(&self, process: &u64) -> bool {
            self.processes.values().any(|p| p.number == *process && p.namespace == INIT)
        }

        fn adopts_orphans(&self) -> bool {
            self.adopts
        }
    }

    impl Table {
        /// PID 1, a terminal it started, and the core, which adopts orphans.
        fn new() -> Self {
            let init = Process { number: 1, parent: 0, start: 1, namespace: INIT };
            let mut table =
                Self { processes: BTreeMap::from([(INIT, init)]), next: 100, adopts: true };
            table.forks(INIT, TERMINAL);
            table.forks(TERMINAL, CORE);
            table
        }

        /// `parent` forks `pid`, in its own PID namespace.
        fn forks(&mut self, parent: u32, pid: u32) -> Leader {
            let namespace = self.processes.get(&parent).map_or(INIT, |p| p.namespace);
            self.forks_into(namespace, parent, pid)
        }

        /// `parent` forks `pid` into the PID namespace whose PID 1 is `namespace`, which is `pid`
        /// for a new one.
        fn forks_into(&mut self, namespace: u32, parent: u32, pid: u32) -> Leader {
            self.next += 1;
            let process = Process { number: self.next, parent, start: self.next, namespace };
            self.processes.insert(pid, process);
            Leader(process.number)
        }

        /// `pid` exits and is reaped. Its children go to its PID namespace's own PID 1 when it is
        /// not in the core's, and else to the core when it adopts orphans and `pid` descends from
        /// it, or to PID 1.
        fn exits(&mut self, pid: u32) {
            let Process { parent: mut above, namespace, .. } = self.processes.remove(&pid).unwrap();
            while ![0, INIT, CORE].contains(&above) {
                above = self.processes[&above].parent;
            }
            let adopted = namespace == INIT && above == CORE && self.adopts;
            let reaper = if adopted { CORE } else { namespace };
            for process in self.processes.values_mut().filter(|p| p.parent == pid) {
                process.parent = reaper;
            }
        }

        fn place(&self, pid: u32, leaders: &[Leader]) -> Place {
            place(self, CORE, pid, &self.open(pid).unwrap(), leaders)
        }
    }

    #[test]
    fn a_process_is_in_the_job_whose_leader_it_descends_from() {
        let mut table = Table::new();
        let (first, second) = (table.forks(CORE, 600), table.forks(CORE, 700));
        table.forks(600, 601);
        table.forks(601, 602);
        table.forks(700, 701);
        let leaders = [first, second];
        for (pid, leader) in [(600, 0), (601, 0), (602, 0), (700, 1), (701, 1)] {
            assert_eq!(table.place(pid, &leaders), Place::In(leader), "process {pid}");
        }
        assert_eq!(table.place(601, &[second]), Place::Unknown, "a child no registry holds");
        assert_eq!(table.place(600, &[]), Place::Unknown, "nor one that has not entered yet");
    }

    #[test]
    fn a_process_older_than_the_core_or_started_by_one_is_outside() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(TERMINAL, 410);
        table.forks(410, 411);
        table.forks(INIT, 420);
        for pid in [CORE, TERMINAL, 410, 411, 420] {
            assert_eq!(table.place(pid, &[leader]), Place::Outside, "process {pid}");
        }
        // One whose parent is in no PID namespace the core sees, as `docker exec` starts it.
        table.forks(0, 430);
        table.forks(430, 431);
        assert_eq!(table.place(431, &[leader]), Place::Outside, "started from outside a container");
        table.exits(410);
        assert_eq!(table.place(411, &[leader]), Place::Outside, "an orphan of the terminal's");
        // Where `/proc` hides other users' processes, they are named and cannot be opened: PID 1,
        // and the `login` that started the terminal.
        table.processes.remove(&INIT);
        table.processes.get_mut(&TERMINAL).unwrap().parent = 300;
        table.forks(TERMINAL, 440);
        for pid in [420, TERMINAL, 440] {
            assert_eq!(table.place(pid, &[leader]), Place::Outside, "process {pid}, below them");
        }
    }

    #[test]
    fn a_process_of_the_cores_own_tick_is_not_older_than_the_core() {
        let mut table = Table::new();
        table.forks(CORE, 600);
        table.forks(600, 601);
        let start = table.processes[&CORE].start;
        for pid in [600, 601] {
            table.processes.get_mut(&pid).unwrap().start = start;
        }
        assert_eq!(table.place(601, &[]), Place::Unknown, "it is below a child of the core's");
    }

    #[test]
    fn nothing_but_the_core_is_outside_where_it_adopts_no_orphans() {
        let mut table = Table::new();
        table.adopts = false;
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        table.forks(601, 602);
        table.forks(TERMINAL, 410);
        assert_eq!(table.place(601, &[leader]), Place::In(0), "a job's member is still in it");
        table.exits(601);
        assert_eq!(table.processes[&602].parent, INIT, "its orphan went to PID 1");
        assert_eq!(table.place(602, &[leader]), Place::Unknown, "which does not show it outside");
        for pid in [TERMINAL, 410] {
            assert_eq!(table.place(pid, &[leader]), Place::Unknown, "nor process {pid}");
        }
        assert_eq!(table.place(CORE, &[leader]), Place::Outside, "the core is in no job of its");
    }

    #[test]
    fn a_member_that_orphans_itself_is_unknown() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        table.forks(601, 602);
        table.exits(601);
        assert_eq!(table.place(602, &[leader]), Place::Unknown, "its parent is gone");
        table.forks(602, 603);
        assert_eq!(table.place(603, &[leader]), Place::Unknown, "nor is its child outside");
        table.forks(600, 604);
        table.exits(600);
        assert_eq!(table.place(602, &[leader]), Place::Unknown, "nor when its leader is gone");
        assert_eq!(table.place(604, &[leader]), Place::Unknown, "nor what the leader left behind");
    }

    #[test]
    fn a_member_that_orphans_itself_in_a_container_is_unknown() {
        let mut table = Table::new();
        // A container's PID 1, started by the terminal before the core.
        table.forks_into(450, TERMINAL, 450);
        table.processes.get_mut(&450).unwrap().start = table.processes[&TERMINAL].start;
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        table.forks_into(450, 601, 602);
        table.forks(602, 603);
        assert_eq!(table.place(603, &[leader]), Place::In(0), "its chain is still the job's");
        table.exits(602);
        assert_eq!(table.processes[&603].parent, 450, "the core does not adopt it from there");
        for pid in [603, 450] {
            assert_eq!(table.place(pid, &[leader]), Place::Unknown, "process {pid}");
        }
        // A sandbox with a PID namespace of its own, inside the job.
        table.forks_into(610, 601, 610);
        table.forks(610, 611);
        assert_eq!(table.place(611, &[leader]), Place::In(0), "a sandboxed command is in its job");
        table.forks(611, 612);
        table.exits(611);
        assert_eq!(table.place(612, &[leader]), Place::In(0), "and so is what it orphans there");
    }

    #[test]
    fn a_process_that_took_a_reaped_leaders_id_is_not_in_its_job() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.exits(600);
        // The entry stays in the registry for as long as its `Child` lives.
        table.forks(TERMINAL, 600);
        table.forks(600, 601);
        for pid in [600, 601] {
            assert_eq!(table.place(pid, &[leader]), Place::Outside, "process {pid}");
        }
    }

    /// A table until a process is opened by id `at`, and another from then on.
    struct Racing {
        before: Table,
        after: Table,
        at: u32,
        opened: Cell<bool>,
    }

    impl Racing {
        fn now(&self) -> &Table {
            if self.opened.get() { &self.after } else { &self.before }
        }
    }

    impl Kernel for Racing {
        type Process = u64;
        type Leader = Leader;

        fn open(&self, pid: u32) -> Option<u64> {
            self.opened.set(self.opened.get() || pid == self.at);
            self.now().open(pid)
        }

        fn stat(&self, process: &u64) -> Option<Stat> {
            self.now().stat(process)
        }

        fn leads(&self, leader: &Leader, pid: u32) -> bool {
            self.now().leads(leader, pid)
        }

        fn shares_namespace(&self, process: &u64) -> bool {
            self.now().shares_namespace(process)
        }

        fn adopts_orphans(&self) -> bool {
            self.now().adopts
        }
    }

    #[test]
    fn a_process_that_took_a_dead_parents_id_is_not_the_parent() {
        let mut before = Table::new();
        let leader = before.forks(CORE, 600);
        before.forks(600, 601);
        before.forks(601, 602);
        before.forks(602, 603);
        let mut after = before.clone();
        // The parent exits once the child was read, and the terminal starts a process that gets
        // its id, in the tick the child started in, which the starts do not tell apart.
        after.exits(601);
        after.forks(TERMINAL, 601);
        after.processes.get_mut(&601).unwrap().start = before.processes[&602].start;
        for pid in [602, 603] {
            let peer = before.open(pid).unwrap();
            let (before, after) = (before.clone(), after.clone());
            let kernel = Racing { before, after, at: 601, opened: Cell::new(false) };
            assert_eq!(place(&kernel, CORE, pid, &peer, &[leader]), Place::Unknown, "from {pid}");
        }
    }

    #[test]
    fn a_parent_that_started_after_its_child_is_not_the_parent() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        table.forks(601, 602);
        // The kernel shows no such pair, since a child's parent is named anew when it exits.
        table.forks(TERMINAL, 601);
        assert_eq!(table.place(602, &[leader]), Place::Unknown, "a later process has the id");
        let start = table.processes[&602].start;
        table.forks(600, 601);
        table.processes.get_mut(&601).unwrap().start = start;
        assert_eq!(table.place(602, &[leader]), Place::In(0), "one of the child's own tick can be");
    }

    #[test]
    fn a_caller_whose_id_another_process_took_is_unknown() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        let caller = table.open(601).unwrap();
        table.exits(601);
        table.forks(TERMINAL, 601);
        assert_eq!(table.place(601, &[leader]), Place::Outside, "the one that took it");
        assert_eq!(place(&table, CORE, 601, &caller, &[leader]), Place::Unknown, "the caller");
    }

    #[test]
    fn a_chain_longer_than_any_real_one_is_unknown() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 1_000);
        for pid in 1_001..1_300 {
            table.forks(pid - 1, pid);
        }
        assert_eq!(table.place(1_255, &[leader]), Place::In(0), "256 processes");
        assert_eq!(table.place(1_256, &[leader]), Place::Unknown, "and one more");
    }
}
