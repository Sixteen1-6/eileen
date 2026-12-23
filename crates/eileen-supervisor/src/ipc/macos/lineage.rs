//! Which of Eileen's jobs a process is in on macOS, which has no Job Objects: the process of
//! its own that a child of [`crate::spawn`] descends from, by a chain of parents the kernel
//! vouches for.
//!
//! The kernel numbers every process once and never again ([`Kin::unique`]), and gives each id a
//! version that every fork and exec changes ([`Kin::version`]). Each process carries its
//! parent's number and the version its parent's id had at the fork. So a link of the chain is
//! proven when the process at the parent's id has both: it is the process that forked this one,
//! still running the program it ran then. A job is its leader's number, taken at the spawn.
//!
//! - In a job: the chain of living parents reaches the job's leader.
//! - Outside every job: the process, or one the chain reaches, is older than this one, since
//!   everything in a job of this one's was started after it. Or, when the chain is broken, the
//!   process is in another coalition than this one: launchd puts each app and service in a
//!   coalition, every descendant is born into its parent's, and only launchd and programs Apple
//!   entitles can start one in another (XNU's `kern_exec.c`), so nothing in a job is ever in
//!   another.
//! - Anything else is unknown, and refused: a parent that has exited, or that ran another
//!   program since, and a child of this process that no registry holds.
//!
//! # What a descendant can and cannot do
//!
//! While the core that started it lives, it cannot pass for a process outside its job, or in
//! another, by itself. Leaving its session or its process group (`setsid`, `setpgid`) and
//! disclaiming its responsible process change nothing here. Orphaning itself makes it unknown.
//! An orphan that runs another program is recorded as launchd's own child, number and all, but
//! keeps the version of its first parent, which is not launchd's; the same version catches a
//! process a debugger adopted and gave back to whoever has its dead parent's id.
//!
//! It can have a process outside the job start something for it: launchd (`launchctl`, `open`),
//! a terminal or another app told to by Apple events, a `tmux` or `ssh` server already running.
//! What that starts is that process's child, and outside. Windows' Job Objects have the same
//! limit (the Task Scheduler, WMI, the shell), and only what a worker may run closes it.
//!
//! If it outlives that core, it is outside every job of the next one, and so is all it starts
//! from then on: it is older than that core, as the user's own processes are, and nothing here
//! tells the two apart (`a_survivor_of_an_earlier_core_is_taken_for_the_users_own`). A crash
//! leaves such survivors, since macOS kills no child with its parent. docs/wp/WP13-macos.md has
//! the rule that will refuse them; until then "outside" must not give the user's own authority.
//!
//! # What was measured
//!
//! On macOS 27.2.1 (26B8132, arm64), 2026-12-21, over the 1203 processes of a signed-in user:
//! 1196 chains reach launchd whole, `login` and other root processes among their links, since
//! any process may read these numbers; the 7 broken ones were crash reporters that orphan
//! themselves. A session id, a process group and the responsible process each changed at the
//! child's own request. The coalition did not, but a job cannot be given one of its own without
//! Apple's entitlement, and the audit session is the whole login's, so neither names a job.
//!
//! The parent's version is in the record from macOS 15.4 (xnu-11417.101.15; 15.0 to 15.3 keep
//! the field at 0). Before that every link is unproven, so only a job's leader is in it, and
//! only a process of another coalition or older than this one is outside.
//!
//! # Prior art
//!
//! Santa's process tree (`Source/common/processtree/process_tree_macos.mm`, 5d9cfbfb) names a
//! process by its id and version too, but takes the tree it starts from by parent id alone,
//! which reads an orphan as launchd's child; it then follows forks as they happen through
//! Endpoint Security, which needs Apple's entitlement and root.

use std::io;

use crate::ffi::{self, Kin};
use crate::ipc::IpcError;

/// The most parents a chain is followed through, far above any real one (8 in the measurement
/// above); a longer one is unknown, unless the coalition check finds it outside.
const MOST_PARENTS: usize = 256;

/// The leader of a job: the number of the child it was made for, which no other process gets,
/// so it stays true after the child has exited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Leader(u64);

impl Leader {
    /// The leader `child`, just spawned and not yet reaped.
    pub(crate) fn of(child: u32) -> io::Result<Self> {
        ffi::unreaped_kin(child).map(|kin| Self(kin.unique))
    }
}

/// What the kernel answers about processes, by their ids: itself, or a test's table.
trait Kernel {
    /// Which process has the id `pid` now.
    fn kin(&self, pid: u32) -> Option<Kin>;
    /// The id of `pid`'s parent now.
    fn parent(&self, pid: u32) -> Option<u32>;
    /// The coalition `pid` was started in.
    fn coalition(&self, pid: u32) -> Option<u64>;
}

/// The running kernel.
struct Darwin;

impl Kernel for Darwin {
    fn kin(&self, pid: u32) -> Option<Kin> {
        ffi::kin(pid).ok()
    }

    fn parent(&self, pid: u32) -> Option<u32> {
        ffi::parent(pid).ok()
    }

    fn coalition(&self, pid: u32) -> Option<u64> {
        ffi::coalition(pid).ok()
    }
}

/// Where a process stands among the jobs.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// In the job of this leader.
    In(Leader),
    /// In none of them.
    Outside,
    /// Neither can be shown.
    Unknown,
}

/// The leader among `leaders` whose job process `pid`, pinned as `peer`, is in, or `None` when
/// it is in none of them. An error when neither can be shown.
pub(super) fn leader_of(
    pid: u32,
    peer: Kin,
    leaders: &[Leader],
) -> Result<Option<Leader>, IpcError> {
    match place(&Darwin, std::process::id(), pid, peer, leaders) {
        Place::In(leader) => Ok(Some(leader)),
        Place::Outside => Ok(None),
        Place::Unknown => Err(super::denied(
            "proc_pidinfo",
            "whether the process is in one of Eileen's jobs cannot be shown",
        )),
    }
}

/// Where process `pid`, pinned as `peer`, stands among the jobs of `leaders`, which process
/// `core` started.
fn place(kernel: &impl Kernel, core: u32, pid: u32, peer: Kin, leaders: &[Leader]) -> Place {
    let Some(us) = kernel.kin(core) else { return Place::Unknown };
    if peer.unique <= us.unique {
        return Place::Outside;
    }
    let (mut at, mut child) = (pid, peer);
    for _ in 0..MOST_PARENTS {
        let leader = Leader(child.unique);
        if leaders.contains(&leader) {
            return Place::In(leader);
        }
        let parent = kernel.parent(at).and_then(|id| Some((id, kernel.kin(id)?)));
        let Some((id, parent)) = parent.filter(|(_, parent)| parent.forked(child)) else {
            break;
        };
        if parent.unique == us.unique {
            // A child of ours that is in no registry, or not yet: it may be about to enter one.
            return Place::Unknown;
        }
        if parent.unique < us.unique {
            return Place::Outside;
        }
        (at, child) = (id, parent);
    }
    // The coalition is read by the id alone, so it is the peer's only while the pin holds.
    match (kernel.coalition(pid), kernel.coalition(core)) {
        (Some(theirs), Some(ours)) if theirs != ours && kernel.kin(pid) == Some(peer) => {
            Place::Outside
        }
        _ => Place::Unknown,
    }
}

impl Kin {
    /// Whether this process forked `child` and has run one program since.
    const fn forked(self, child: Self) -> bool {
        self.unique == child.parent && self.version == child.parent_version
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Kernel, Kin, Leader, Place, place};

    /// The core's id and number in every table, and launchd's.
    const CORE: u32 = 500;
    const LAUNCHD: u32 = 1;
    /// The coalitions of the core and of another app.
    const OURS: u64 = 70;
    const THEIRS: u64 = 80;

    /// One process: its pin, its parent's id now, and its coalition.
    #[derive(Clone, Copy)]
    struct Process {
        kin: Kin,
        parent: u32,
        coalition: u64,
    }

    /// Processes by id. Each fork gives the next number and version, as the kernel does.
    struct Table {
        processes: BTreeMap<u32, Process>,
        next: u64,
    }

    impl Kernel for Table {
        fn kin(&self, pid: u32) -> Option<Kin> {
            self.processes.get(&pid).map(|p| p.kin)
        }

        fn parent(&self, pid: u32) -> Option<u32> {
            self.processes.get(&pid).map(|p| p.parent)
        }

        fn coalition(&self, pid: u32) -> Option<u64> {
            self.processes.get(&pid).map(|p| p.coalition)
        }
    }

    impl Table {
        /// launchd, a terminal it started, and the core.
        fn new() -> Self {
            let root = Kin { unique: 1, version: 9, parent: 0, parent_version: 0 };
            let launchd = Process { kin: root, parent: 0, coalition: 1 };
            let mut table = Self { processes: BTreeMap::from([(LAUNCHD, launchd)]), next: 100 };
            table.starts(400, LAUNCHD, THEIRS);
            table.starts(CORE, LAUNCHD, OURS);
            table
        }

        fn version(&mut self) -> u32 {
            self.next += 1;
            u32::try_from(self.next).unwrap()
        }

        /// `parent` forks `pid`, which stays in its coalition.
        fn forks(&mut self, parent: u32, pid: u32) -> Leader {
            let coalition = self.processes[&parent].coalition;
            self.starts(pid, parent, coalition)
        }

        fn starts(&mut self, pid: u32, parent: u32, coalition: u64) -> Leader {
            let version = self.version();
            let forker = self.processes[&parent].kin;
            let kin = Kin {
                unique: self.next,
                version,
                parent: forker.unique,
                parent_version: forker.version,
            };
            self.processes.insert(pid, Process { kin, parent, coalition });
            Leader(kin.unique)
        }

        /// `pid` runs another program: its version changes, and its recorded parent becomes the
        /// one it has now, but not that parent's version.
        fn execs(&mut self, pid: u32) {
            let version = self.version();
            let parent = self.processes[&pid].parent;
            let number = self.processes[&parent].kin.unique;
            let process = self.processes.get_mut(&pid).unwrap();
            process.kin.version = version;
            process.kin.parent = number;
        }

        /// `pid` exits, and its children become launchd's.
        fn exits(&mut self, pid: u32) {
            self.processes.remove(&pid);
            self.gives(pid, LAUNCHD);
        }

        /// Every child of `from` becomes `to`'s.
        fn gives(&mut self, from: u32, to: u32) {
            for process in self.processes.values_mut().filter(|p| p.parent == from) {
                process.parent = to;
            }
        }

        fn place(&self, pid: u32, leaders: &[Leader]) -> Place {
            place(self, CORE, pid, self.processes[&pid].kin, leaders)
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
        for (pid, leader) in
            [(600, first), (601, first), (602, first), (700, second), (701, second)]
        {
            assert_eq!(table.place(pid, &leaders), Place::In(leader), "process {pid}");
        }
        assert_eq!(table.place(601, &[second]), Place::Unknown, "a child no registry holds");
        assert_eq!(table.place(600, &[]), Place::Unknown, "nor one that has not entered yet");
    }

    #[test]
    fn a_process_older_than_the_core_or_started_by_one_is_outside() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(400, 410);
        table.forks(410, 411);
        table.starts(420, LAUNCHD, OURS);
        for pid in [CORE, 400, 410, 411, 420] {
            assert_eq!(table.place(pid, &[leader]), Place::Outside, "process {pid}");
        }
        // One whose parent has exited is still older, in whatever coalition.
        let mut table = Table::new();
        table.processes.remove(&CORE);
        table.starts(420, LAUNCHD, OURS);
        table.forks(420, 421);
        table.exits(420);
        table.starts(CORE, LAUNCHD, OURS);
        assert_eq!(table.place(421, &[]), Place::Outside, "an orphan older than the core");
    }

    #[test]
    fn a_member_that_orphans_itself_is_unknown_even_once_it_runs_another_program() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        table.forks(601, 602);
        table.exits(601);
        assert_eq!(table.place(602, &[leader]), Place::Unknown, "its parent is gone");
        table.execs(602);
        let (orphan, launchd) = (table.kin(602).unwrap(), table.kin(LAUNCHD).unwrap());
        assert_eq!(orphan.parent, launchd.unique, "it is recorded as launchd's own child now");
        assert_eq!(table.place(602, &[leader]), Place::Unknown, "but launchd did not fork it");
        table.forks(602, 603);
        assert_eq!(table.place(603, &[leader]), Place::Unknown, "nor is its child outside");
        table.exits(600);
        assert_eq!(table.place(602, &[leader]), Place::Unknown, "nor when its leader is gone");
    }

    /// FIXME(survivor of a core): both must be refused. docs/wp/WP13-macos.md has the rule, which
    /// needs a record of each earlier core of this boot.
    #[test]
    fn a_survivor_of_an_earlier_core_is_taken_for_the_users_own() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        assert_eq!(table.place(601, &[leader]), Place::In(leader));
        table.exits(600);
        table.exits(CORE);
        assert!(table.starts(CORE, LAUNCHD, OURS) != leader, "the next core");
        table.forks(601, 602);
        for pid in [601, 602] {
            assert_eq!(table.place(pid, &[]), Place::Outside, "process {pid}");
            assert_eq!(table.place(pid, &[leader]), Place::Outside, "its leader known or not");
        }
    }

    #[test]
    fn a_process_that_took_a_dead_parents_id_is_not_the_parent() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        table.forks(601, 602);
        // A debugger keeps 602 through its parent's exit and gives it back to that id, which a
        // process outside the job has by then.
        table.processes.remove(&601);
        table.forks(400, 601);
        assert_eq!(table.place(602, &[leader]), Place::Unknown, "by the number");
        table.execs(602);
        assert_eq!(table.kin(602).unwrap().parent, table.kin(601).unwrap().unique, "adopted");
        assert_eq!(table.place(602, &[leader]), Place::Unknown, "and then by the version");
    }

    #[test]
    fn a_version_that_came_round_again_is_not_the_parent() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        let version = table.kin(600).unwrap().version;
        // The version is 32 bits wide, so it can repeat in time. The number is 64 and cannot.
        table.forks(400, 600);
        table.processes.get_mut(&600).unwrap().kin.version = version;
        assert_eq!(table.place(601, &[leader]), Place::Unknown);
    }

    #[test]
    fn a_caller_whose_id_another_app_took_is_unknown() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        let caller = table.kin(601).unwrap();
        table.exits(601);
        table.starts(601, LAUNCHD, THEIRS);
        assert_eq!(table.place(601, &[leader]), Place::Outside, "the one that took it");
        assert_eq!(place(&table, CORE, 601, caller, &[leader]), Place::Unknown, "the caller");
    }

    #[test]
    fn a_parent_that_ran_another_program_since_proves_nothing() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        table.execs(600);
        assert_eq!(table.place(600, &[leader]), Place::In(leader), "the leader is still itself");
        assert_eq!(table.place(601, &[leader]), Place::Unknown, "its earlier child is not shown");
        table.forks(600, 602);
        assert_eq!(table.place(602, &[leader]), Place::In(leader), "a later one is");
    }

    #[test]
    fn a_broken_chain_is_outside_only_in_another_coalition() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        // A server that orphaned itself from a terminal the user opened after Eileen, as tmux
        // does, and one from a terminal in the coalition Eileen itself was started in.
        for (pid, coalition, expected) in
            [(800, THEIRS, Place::Outside), (900, OURS, Place::Unknown)]
        {
            table.starts(pid, LAUNCHD, coalition);
            table.forks(pid, pid + 1);
            table.exits(pid);
            table.forks(pid + 1, pid + 2);
            assert_eq!(table.place(pid + 1, &[leader]), expected, "process {}", pid + 1);
            assert_eq!(table.place(pid + 2, &[leader]), expected, "and its child");
        }
    }

    #[test]
    fn a_kernel_that_records_no_parent_version_proves_no_chain() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        table.forks(400, 410);
        for process in table.processes.values_mut() {
            process.kin.parent_version = 0;
        }
        assert_eq!(table.place(600, &[leader]), Place::In(leader), "a leader needs no chain");
        assert_eq!(table.place(601, &[leader]), Place::Unknown, "its child is refused");
        assert_eq!(table.place(410, &[leader]), Place::Outside, "another coalition still shows");
    }

    #[test]
    fn a_chain_longer_than_any_real_one_is_unknown() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 1_000);
        for pid in 1_001..1_300 {
            table.forks(pid - 1, pid);
        }
        assert_eq!(table.place(1_255, &[leader]), Place::In(leader), "256 processes");
        assert_eq!(table.place(1_256, &[leader]), Place::Unknown, "and one more");
    }
}
