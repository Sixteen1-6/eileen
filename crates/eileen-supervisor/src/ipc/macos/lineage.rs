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
//! - Outside a run of Eileen, and so every job of it: the process, or one the chain reaches, is
//!   older than the run, since everything the run started was started after it. Or, when the
//!   chain is broken, the process is in another coalition than the run: launchd puts each app and
//!   service in a coalition, every descendant is born into its parent's, and only launchd and
//!   programs Apple entitles can start one in another (XNU's `kern_exec.c`), so nothing in a job
//!   is ever in another.
//! - Outside every job: outside this run and every other one that has left its mark.
//! - Anything else is unknown, and refused: a parent that has exited, or that ran another
//!   program since, and a child of this process that no registry holds.
//!
//! # What another run started
//!
//! macOS kills no child with its parent, so a session can outlive a core that crashed, and a
//! second Eileen can run beside this one. What either of them started is in no job of this one's,
//! and must not pass for the user's own. So each run leaves a mark with its number and its
//! coalition before its first child ([`super::runs`]), and one chain is held against them all: a
//! process that another marked run started, or may have, is refused. That run itself is not: like
//! this one, it is the user's own process.
//!
//! # What a descendant can and cannot do
//!
//! It cannot pass for a process outside its job, or in another, by itself, while the core that
//! started it lives or after. Leaving its session or its process group (`setsid`, `setpgid`) and
//! disclaiming its responsible process change nothing here. Orphaning itself makes it unknown.
//! An orphan that runs another program is recorded as launchd's own child, number and all, but
//! keeps the version of its first parent, which is not launchd's; the same version catches a
//! process a debugger adopted and gave back to whoever has its dead parent's id.
//!
//! It can have a process outside the job start something for it: launchd (`launchctl`, `open`),
//! a terminal or another app told to by Apple events, a `tmux` or `ssh` server already running.
//! What that starts is that process's child, and outside. Windows' Job Objects have the same
//! limit (the Task Scheduler, WMI, the shell). It can also take away a run's mark, a file of the
//! user's own. Only what a worker may run closes either. A file it adds beside the marks lets
//! nothing in, but can refuse every caller from outside until the next boot.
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

use super::denied;
use crate::ffi::{self, Kin};
use crate::ipc::IpcError;

/// The most processes a chain is followed through, far above any real one (8 in the measurement
/// above); a longer one is unknown, unless the coalition check finds it outside.
const MOST_PARENTS: usize = 256;

/// The leader of a job: the number of the child it was made for, which no other process gets,
/// so it stays true after the child has exited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Leader(pub(super) u64);

impl Leader {
    /// The leader `child`, just spawned and not yet reaped.
    pub(crate) fn of(child: u32) -> io::Result<Self> {
        ffi::unreaped_kin(child).map(|kin| Self(kin.unique))
    }
}

/// One run of Eileen, by the process of its core. Of two, the one that started first is less.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Run {
    /// Its number, which no other process gets, so everything it starts has a higher one.
    pub(super) number: u64,
    /// The coalition it was started in, and everything it starts.
    pub(super) coalition: u64,
    /// Its process id, which another process can get once it has ended.
    pub(super) pid: u32,
}

impl Run {
    /// The run that this process is.
    pub(super) fn this() -> Result<Self, IpcError> {
        Self::of(&Darwin, std::process::id())
            .map_err(|source| IpcError::Os { call: "proc_pidinfo", source })
    }

    /// The run whose core is process `pid`.
    pub(super) fn of(kernel: &impl Kernel, pid: u32) -> io::Result<Self> {
        Ok(Self { number: kernel.kin(pid)?.unique, coalition: kernel.coalition(pid)?, pid })
    }
}

/// What the kernel answers about processes: itself, or a test's table.
pub(super) trait Kernel {
    /// Which process has the id `pid` now. `ESRCH` when none has.
    fn kin(&self, pid: u32) -> io::Result<Kin>;
    /// The id of `pid`'s parent now.
    fn parent(&self, pid: u32) -> io::Result<u32>;
    /// The coalition `pid` was started in.
    fn coalition(&self, pid: u32) -> io::Result<u64>;
    /// The ids of every process.
    fn pids(&self) -> io::Result<Vec<u32>>;
    /// How many processes `coalition` has had, and how many of them have ended.
    fn had_and_ended(&self, coalition: u64) -> io::Result<(u64, u64)>;
}

/// The running kernel.
pub(super) struct Darwin;

impl Kernel for Darwin {
    fn kin(&self, pid: u32) -> io::Result<Kin> {
        ffi::kin(pid)
    }

    fn parent(&self, pid: u32) -> io::Result<u32> {
        ffi::parent(pid)
    }

    fn coalition(&self, pid: u32) -> io::Result<u64> {
        ffi::coalition(pid)
    }

    fn pids(&self) -> io::Result<Vec<u32>> {
        ffi::pids()
    }

    fn had_and_ended(&self, coalition: u64) -> io::Result<(u64, u64)> {
        ffi::had_and_ended(coalition)
    }
}

/// Where a process stands among the jobs.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// In the job of this leader.
    In(Leader),
    /// In none of them.
    Outside,
    /// Neither can be shown.
    Unknown,
    /// Outside this run, and not shown to be outside another.
    OfAnotherRun,
}

/// The leader among `leaders`, the children of the run `us`, whose job process `pid`, pinned as
/// `peer`, is in, or `None` when it is outside every one of them and outside every run that
/// `marked` gives. An error when neither can be shown, and for any process outside the jobs but
/// this run's own when `marked` gives one.
///
/// `marked` reads the marks, and is called before the process's parents are read: a mark that has
/// gone by then is no loss, since its run had ended, and no chain of living parents read after
/// goes through it. Nor is one that went because this process was the last its run had left, and
/// ended: a process is outside only if it still lives after that.
pub(super) fn leader_of(
    kernel: &impl Kernel,
    us: Run,
    leaders: &[Leader],
    marked: impl FnOnce() -> Result<Vec<Run>, IpcError>,
    pid: u32,
    peer: Kin,
) -> Result<Option<Leader>, IpcError> {
    let marked = marked();
    match place(kernel, us, leaders, marked.as_deref().unwrap_or_default(), pid, peer) {
        Place::In(leader) => Ok(Some(leader)),
        Place::Outside if peer.unique == us.number => Ok(None),
        Place::Outside => {
            marked?;
            still(kernel, pid, peer).map(|()| None)
        }
        Place::Unknown => {
            let why = "whether the process is in one of Eileen's jobs cannot be shown";
            Err(denied("proc_pidinfo", why))
        }
        Place::OfAnotherRun => {
            Err(denied("proc_pidinfo", "another run of Eileen started the process, or may have"))
        }
    }
}

/// [`IpcError::PeerGone`] unless process `pid`, pinned as `peer`, still runs the program it ran
/// then.
pub(super) fn still(kernel: &impl Kernel, pid: u32, peer: Kin) -> Result<(), IpcError> {
    let gone = |source| IpcError::PeerGone { pid, source };
    if kernel.kin(pid).map_err(gone)? == peer {
        return Ok(());
    }
    let why = "the process ended or ran another program while it was checked";
    Err(gone(io::Error::new(io::ErrorKind::NotFound, why)))
}

/// Where process `pid`, pinned as `peer`, stands among the jobs of `leaders`, which the run `us`
/// started, and among what the runs in `marked` started.
pub(super) fn place(
    kernel: &impl Kernel,
    us: Run,
    leaders: &[Leader],
    marked: &[Run],
    pid: u32,
    peer: Kin,
) -> Place {
    let oldest = marked.iter().fold(us.number, |oldest, run| oldest.min(run.number));
    let line = Line::of(kernel, pid, peer, oldest);
    let place = line.place(us, leaders);
    let outside = |&run: &Run| line.place(run, &[]) == Place::Outside;
    if place == Place::Outside && !marked.iter().all(outside) {
        return Place::OfAnotherRun;
    }
    place
}

/// A process and the parents the kernel vouches for, however long ago each link was read: it
/// says what happened at a fork, which nothing changes after.
pub(super) struct Line {
    /// Their numbers, the process's own first. A parent's is lower than its child's.
    numbers: Vec<u64>,
    /// The coalition the process is in, when it can be read.
    pub(super) coalition: Option<u64>,
}

impl Line {
    /// The line of process `pid`, pinned as `peer`, up to the first that is as old as the process
    /// numbered `oldest`.
    pub(super) fn of(kernel: &impl Kernel, pid: u32, peer: Kin, oldest: u64) -> Self {
        let mut numbers = vec![peer.unique];
        let (mut at, mut child) = (pid, peer);
        while child.unique > oldest && numbers.len() < MOST_PARENTS {
            let parent = kernel.parent(at).and_then(|id| Ok((id, kernel.kin(id)?)));
            let Some((id, parent)) = parent.ok().filter(|(_, parent)| parent.forked(child)) else {
                break;
            };
            numbers.push(parent.unique);
            (at, child) = (id, parent);
        }
        // The coalition is read by the id alone, so it is the peer's only while the pin holds.
        let coalition = kernel.coalition(pid).ok();
        let pinned = kernel.kin(pid).is_ok_and(|now| now == peer);
        Self { numbers, coalition: coalition.filter(|_| pinned) }
    }

    /// Where the process stands among the jobs of `leaders`, which `run` started.
    pub(super) fn place(&self, run: Run, leaders: &[Leader]) -> Place {
        for (above, &number) in self.numbers.iter().enumerate() {
            let leader = Leader(number);
            if leaders.contains(&leader) {
                return Place::In(leader);
            }
            if number < run.number || (number == run.number && above == 0) {
                return Place::Outside;
            }
            if number == run.number {
                // A child of the run's that is in no registry, or not yet: it may be about to
                // enter one.
                return Place::Unknown;
            }
        }
        if self.coalition.is_some_and(|coalition| coalition != run.coalition) {
            Place::Outside
        } else {
            Place::Unknown
        }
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
    use super::super::runs::spent;
    use super::super::table::{CORE, Changes as _, Changing, LAUNCHD, OURS, THEIRS, Table};
    use super::{IpcError, Kernel as _, Place, Run, leader_of, place};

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
        table.exits(CORE);
        table.marks.clear();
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

    #[test]
    fn what_outlived_an_earlier_core_is_refused_and_so_is_what_it_starts() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        table.forks(600, 601);
        table.forks(400, 410);
        assert_eq!(table.place(601, &[leader]), Place::In(leader));
        table.exits(600);
        table.exits(CORE);
        assert!(table.starts(CORE, LAUNCHD, OURS) != leader, "the next core");
        table.marks(CORE);
        table.forks(601, 602);
        table.forks(410, 411);
        for pid in [601, 602] {
            assert_eq!(table.place(pid, &[]), Place::OfAnotherRun, "process {pid}");
            assert_eq!(table.place(pid, &[leader]), Place::OfAnotherRun, "its leader known or not");
        }
        for pid in [CORE, 400, 410, 411] {
            assert_eq!(table.place(pid, &[]), Place::Outside, "the user's own process {pid}");
        }
        table.marks.remove(0);
        assert_eq!(table.place(601, &[]), Place::Outside, "only the mark tells it");
    }

    #[test]
    fn what_a_run_beside_this_one_started_is_refused_and_the_run_is_not() {
        let mut table = Table::new();
        // A server that orphaned itself from the terminal before the other run, and one after.
        for (pid, run) in [(420, false), (430, true)] {
            if run {
                table.forks(400, 800);
                table.marks(800);
            }
            table.forks(400, pid);
            table.forks(pid, pid + 1);
            table.exits(pid);
        }
        table.forks(800, 801);
        table.forks(801, 802);
        table.forks(400, 410);
        for pid in [801, 802] {
            assert_eq!(table.place(pid, &[]), Place::OfAnotherRun, "process {pid} of the other");
        }
        for pid in [800, 400, 410, 421] {
            assert_eq!(table.place(pid, &[]), Place::Outside, "the user's own process {pid}");
        }
        assert_eq!(table.place(431, &[]), Place::OfAnotherRun, "that run may have started it");
        table.execs(801);
        assert_eq!(table.place(802, &[]), Place::OfAnotherRun, "nor is a broken chain outside");
    }

    /// The second of two earlier runs ends at any moment of a check of what it started, and its
    /// mark goes at once, since the mark of the first, which left 701 behind, stays.
    #[test]
    fn a_run_that_ends_during_a_check_hides_nothing_it_started() {
        for answers in 0..12 {
            let mut table = Table::booted();
            table.starts(700, LAUNCHD, OURS);
            table.marks(700);
            table.forks(700, 701);
            table.exits(700);
            table.starts(710, LAUNCHD, OURS);
            let second = table.marks(710);
            table.forks(710, 711);
            table.starts(CORE, LAUNCHD, OURS);
            let (us, peer) = (table.marks(CORE), table.kin(711).unwrap());
            let ends = |table: &mut Table| {
                table.exits(710);
                table.marks.retain(|&run| run != second);
            };
            let table = Changing::new(table, answers, ends);
            let marked = || Ok(table.answers(|table| table.marks.clone()));
            let found = leader_of(&table, us, &[], marked, 711, peer);
            assert!(found.is_err(), "it ends after {answers} answers: {found:?}");
        }
    }

    /// What an earlier core left behind calls and ends, or runs another program, before the marks
    /// are read. A run that starts then finds nothing left of that core and takes its mark away.
    #[test]
    fn a_caller_that_has_ended_once_the_marks_are_read_is_refused() {
        let ends: [fn(&mut Table); 4] = [
            |table| table.exits(601),
            // Another process has its id by then.
            |table| {
                table.exits(601);
                table.starts(601, LAUNCHD, THEIRS);
            },
            |table| table.execs(601),
            |_table| {},
        ];
        for (at, end) in ends.into_iter().enumerate() {
            let mut table = Table::new();
            table.forks(CORE, 600);
            table.forks(600, 601);
            table.exits(600);
            table.exits(CORE);
            table.starts(CORE, LAUNCHD, OURS);
            let (us, peer) = (table.marks(CORE), table.kin(601).unwrap());
            let tidied = |table: &mut Table| {
                end(table);
                let go = spent(table, table.marks.clone());
                table.marks.retain(|run| !go.contains(run));
            };
            let table = Changing::new(table, 0, tidied);
            let marked = || Ok(table.answers(|table| table.marks.clone()));
            let found = leader_of(&table, us, &[], marked, 601, peer);
            let left = table.answers(|table| table.marks.len());
            assert_eq!(left, if at < 2 { 1 } else { 2 }, "the mark goes with the last one alive");
            let gone = matches!(found, Err(IpcError::PeerGone { pid: 601, .. }));
            assert!(gone || (at >= 2 && found.is_err()), "end {at}: {found:?}");
        }
    }

    #[test]
    fn marks_that_cannot_be_read_refuse_all_from_outside_but_the_run_itself() {
        let mut table = Table::new();
        let leader = table.forks(CORE, 600);
        let us = Run::of(&table, CORE).unwrap();
        let asks = |pid| {
            let unread = || Err(IpcError::Unsupported);
            leader_of(&table, us, &[leader], unread, pid, table.kin(pid).unwrap())
        };
        assert!(matches!(asks(400), Err(IpcError::Unsupported)), "the user's terminal");
        assert_eq!(asks(CORE).unwrap(), None, "this process started no other run's");
        assert_eq!(asks(600).unwrap(), Some(leader), "nor does a job need the marks");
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
        let us = Run::of(&table, CORE).unwrap();
        assert_eq!(place(&table, us, &[leader], &[us], 601, caller), Place::Unknown, "the caller");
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
