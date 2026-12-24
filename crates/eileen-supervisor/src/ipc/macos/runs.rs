//! The mark each run of Eileen leaves on macOS, by which every other run tells what it started from
//! the user's own processes ([`super::lineage`]).
//!
//! macOS ends no child with its parent, and keeps nothing of a process that has ended. So a run
//! says which process it is itself, before it starts its first child: in an empty file, whose name
//! holds the id of this boot (`kern.bootsessionuuid`), the number of the name's form, and the
//! run's process id, number and coalition. The file is in a folder of its own beside the sockets,
//! checked as theirs is. Each run makes one file, at once or not at all, and writes to no other's,
//! so there is nothing to parse, to lock or to lose.
//!
//! A caller check reads the marks anew, so a run that started later counts too, and then the
//! caller's parents, so a run whose mark was gone by then cannot be one of them. No caller from
//! outside is let in when the marks cannot be read, when one of this boot has a form this version
//! does not know, or when this run's own is not among them, as in a process that never left one
//! and in a folder that was emptied.
//!
//! # Which marks go
//!
//! A mark gone too early lets in what its run left behind, so only these go, as a run starts:
//!
//! - One of another boot, with whatever else is in the folder. Nothing outlives a boot.
//! - One whose run has ended, once nothing the run started lives. The kernel counts the processes
//!   a coalition has had and those that have ended. When every process of the run's coalition is
//!   shown to be outside the run, and they are as many as live in it by that count, which did not
//!   move meanwhile, then none was missed in a fork or an exit, and none can come.
//! - One whose run has ended, while an earlier one of the same coalition stays. No chain of living
//!   parents goes through a process that has ended, so whoever is outside the earlier run is
//!   outside this one: older than both, of another coalition, or by a chain that meets neither.
//!   (Not so for a run that lives: a chain can go through it to a process older than both.) So
//!   there is one mark at most for each run that lives, and one for each coalition.
//!
//! One run at a time takes marks away, and none waits for it. Two at once could leave none: one
//! finds an earlier run's children by a parent that then ends, while the other takes that parent's
//! mark away because the earlier one stays.
//!
//! A run that ends in order starts no child from then on and takes its own mark away by the second
//! rule. After a crash the mark stays until the next run starts, and as long as anything lives that
//! could be the run's. Until then a process of the same coalition that started after that run and
//! has lost its parent, as a `tmux` server from the same terminal, is refused with what the run left.
//!
//! # Prior art
//!
//! Chromium's process singleton (`chrome/browser/process_singleton_posix.cc`, b184f317) keeps its
//! mark in a name too, but tells a dead owner by its process id and its program's name, which
//! another process can have; GitHub's Actions runner (`src/Runner.Worker/JobExtension.cs`, cf65f3ec)
//! finds what a job left by a variable in its environment, which a process can clear. The kernel's
//! number and chain of parents are neither given twice nor shed.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use rustix::fs::{AtFlags, Dir, FlockOperation, Mode, OFlags};
use rustix::io::Errno;

use super::apart::{from_now_on, the_last};
use super::lineage::{Darwin, Kernel, Line, Place, Run};
use super::{Folder, cache_dir, denied, os};
use crate::ffi;
use crate::ipc::IpcError;

/// The folder of the marks, beside the sockets, whose names have no dot.
const FOLDER: &str = "runs.d";

/// The form of the names, for a later one to change. Each form begins with the boot's id, so any
/// version tells the marks of this boot.
const FORM: &str = "1";

/// The most files that are read, far above the runs of one boot that leave something behind. With
/// more, no caller from outside is let in.
const MOST: usize = 256;

/// How often a coalition is looked through for what a run left, each time because one of its
/// processes started or ended meanwhile. Four in five looks at one with 200 processes stand.
const LOOKS: usize = 8;

/// The name of `run`'s mark, in the boot that has the id `boot`.
fn name(boot: &str, run: Run) -> String {
    format!("{boot}.{FORM}.{}.{}.{}", run.pid, run.number, run.coalition)
}

/// The run whose mark has the name `mark`: `None` for a file of another boot, or that is no mark,
/// and an error for one of this boot that [`name`] would not have given.
fn run(boot: &str, mark: &str) -> Option<Result<Run, IpcError>> {
    let rest = mark.strip_prefix(boot)?;
    let read = || {
        let mut fields = rest.strip_prefix('.')?.strip_prefix(FORM)?.strip_prefix('.')?.split('.');
        let pid = fields.next()?.parse().ok()?;
        let number = fields.next()?.parse().ok()?;
        let coalition = fields.next()?.parse().ok()?;
        Some(Run { number, coalition, pid }).filter(|&run| name(boot, run) == mark)
    };
    let unread = || denied("readdir", "a run of Eileen has left a mark this version cannot read");
    Some(read().ok_or_else(unread))
}

/// The folder of the marks, open, after the checks of [`Folder`].
struct Marks {
    folder: Folder,
    /// The id of this boot.
    boot: String,
}

impl Marks {
    /// Opens the folder in `cache_dir`, making it when `make` is set and it is missing.
    fn open(cache_dir: &Path, make: bool) -> Result<Self, IpcError> {
        let boot = ffi::boot_session()
            .map_err(|source| IpcError::Os { call: "kern.bootsessionuuid", source })?;
        let sockets = Folder::open(cache_dir, make)?;
        Ok(Self { folder: Folder::inside(&sockets.fd, FOLDER, make)?, boot })
    }

    /// The names in the folder, up to [`MOST`], and whether those are all.
    fn names(&self) -> Result<(Vec<String>, bool), IpcError> {
        let mut names = Vec::new();
        for entry in Dir::read_from(&self.folder.fd).map_err(os("opendir"))? {
            let entry = entry.map_err(os("readdir"))?;
            let name = entry.file_name().to_string_lossy();
            if matches!(&*name, "." | "..") {
                continue;
            }
            if names.len() == MOST {
                return Ok((names, false));
            }
            names.push(name.into_owned());
        }
        Ok((names, true))
    }

    /// Whether this process alone takes marks away now, for as long as the folder is open here.
    fn alone(&self) -> bool {
        rustix::fs::flock(&self.folder.fd, FlockOperation::NonBlockingLockExclusive).is_ok()
    }

    fn remove(&self, name: &str) {
        let _gone = rustix::fs::unlinkat(&self.folder.fd, name, AtFlags::empty());
    }

    /// Takes away the marks that may go. One that stays refuses more than it must, never less, so
    /// nothing here is an error.
    fn tidy(&self) {
        if !self.alone() {
            return;
        }
        let Ok((names, _all)) = self.names() else { return };
        let mut runs = Vec::new();
        for name in names {
            match run(&self.boot, &name) {
                Some(Ok(run)) => runs.push(run),
                // It may be the only mark of what still lives.
                Some(Err(_unread)) => {}
                None => self.remove(&name),
            }
        }
        for run in spent(&Darwin, runs) {
            self.remove(&name(&self.boot, run));
        }
    }
}

/// Leaves this run's mark, before its first child, and takes away those that may go.
pub(in crate::ipc) fn begins() -> Result<(), IpcError> {
    begins_in(&cache_dir()?)
}

/// [`begins`] in `cache_dir`.
pub(in crate::ipc) fn begins_in(cache_dir: &Path) -> Result<(), IpcError> {
    let marks = Marks::open(cache_dir, true)?;
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mark = name(&marks.boot, Run::this()?);
    match rustix::fs::openat(&marks.folder.fd, mark, flags, Mode::RUSR | Mode::WUSR) {
        // A name that is there is this process's own: it began before.
        Ok(_) | Err(Errno::EXIST) => {}
        Err(errno) => return Err(os("openat")(errno)),
    }
    from_now_on();
    marks.tidy();
    Ok(())
}

/// Ends this run: no child of this process starts from now on, and its mark goes when nothing it
/// started lives.
pub(in crate::ipc) fn ends() {
    if let Ok(cache_dir) = cache_dir() {
        ends_in(&cache_dir);
    }
}

/// [`ends`] in `cache_dir`.
pub(in crate::ipc) fn ends_in(cache_dir: &Path) {
    let forget = || -> Result<(), IpcError> {
        let (marks, us) = (Marks::open(cache_dir, false)?, Run::this()?);
        if marks.alone() && left_nothing(&Darwin, us) {
            marks.remove(&name(&marks.boot, us));
        }
        Ok(())
    };
    // Where this fails the mark stays, as after a crash.
    let _stays = the_last(|| Ok(forget()));
}

/// Every run of this boot that has left its mark in `cache_dir`, `us` among them. An error when
/// they cannot all be read, and when `us` is not.
pub(super) fn marked(cache_dir: &Path, us: Run) -> Result<Vec<Run>, IpcError> {
    let unmarked = || denied("readdir", "this run of Eileen has left no mark, or its mark is gone");
    let marks = match Marks::open(cache_dir, false) {
        Err(IpcError::Os { call: "openat", source })
            if source.kind() == io::ErrorKind::NotFound =>
        {
            return Err(unmarked());
        }
        other => other?,
    };
    let (names, all) = marks.names()?;
    if !all {
        return Err(denied("readdir", "more runs of Eileen have left a mark than are read"));
    }
    let runs = names.iter().filter_map(|name| run(&marks.boot, name));
    let runs = runs.collect::<Result<Vec<Run>, IpcError>>()?;
    if runs.contains(&us) { Ok(runs) } else { Err(unmarked()) }
}

/// Which of `runs` need no mark any more, by the rules above.
pub(super) fn spent(kernel: &impl Kernel, mut runs: Vec<Run>) -> Vec<Run> {
    runs.sort_unstable();
    let (mut stay, mut go) = (Vec::<Run>::new(), Vec::new());
    for run in runs {
        let earlier = || stay.iter().any(|earlier| earlier.coalition == run.coalition);
        if has_ended(kernel, run) && (earlier() || left_nothing(kernel, run)) {
            go.push(run);
        } else {
            stay.push(run);
        }
    }
    go
}

/// Whether `run` has ended: no process has its id, or another one does. Not when the kernel does
/// not say.
pub(super) fn has_ended(kernel: &impl Kernel, run: Run) -> bool {
    match kernel.kin(run.pid) {
        Ok(now) => now.unique != run.number,
        Err(error) => ffi::is_gone(&error),
    }
}

/// Whether nothing that `run` started lives, for a run that starts nothing more.
pub(super) fn left_nothing(kernel: &impl Kernel, run: Run) -> bool {
    (0..LOOKS).any(|_| finds_nothing(kernel, run).unwrap_or(false))
}

/// One look at every process of `run`'s coalition: whether all that live in it are shown to be
/// outside the run, and none started or ended meanwhile.
fn finds_nothing(kernel: &impl Kernel, run: Run) -> io::Result<bool> {
    let (had, ended) = kernel.had_and_ended(run.coalition)?;
    let mut outside = BTreeSet::new();
    for pid in kernel.pids()? {
        // One that has gone, or that cannot be read, is missing from the count.
        let Ok(peer) = kernel.kin(pid) else { continue };
        let line = Line::of(kernel, pid, peer, run.number);
        if line.coalition != Some(run.coalition) {
            continue;
        }
        if line.place(run, &[]) != Place::Outside {
            return Ok(false);
        }
        outside.insert(peer.unique);
    }
    let still = kernel.had_and_ended(run.coalition)? == (had, ended);
    Ok(still && u64::try_from(outside.len()).ok() == had.checked_sub(ended))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::super::table::{CORE, LAUNCHD, OURS, THEIRS, Table};
    use super::{IpcError, Kernel, Place, Run, io, name, run, spent};
    use crate::ffi::Kin;

    const BOOT: &str = "01234567-89AB-CDEF-0123-456789ABCDEF";

    #[test]
    fn a_name_is_read_as_it_was_written_and_in_no_other_way() {
        let left = Run { number: 73_401, coalition: 70, pid: 500 };
        let mark = name(BOOT, left);
        assert_eq!(mark, format!("{BOOT}.1.500.73401.70"));
        assert_eq!(run(BOOT, &mark).unwrap().unwrap(), left);
        for other in ["", "a file", "89ABCDEF.1.500.73401.70", &BOOT.to_lowercase()] {
            assert!(run(BOOT, other).is_none(), "{other} is of no run of this boot");
        }
        for unread in
            ["", ".1.500.73401", ".2.500.73401.70", ".1.500.73401.70.1", ".1.500.073401.70"]
        {
            let unread = format!("{BOOT}{unread}");
            let refused = matches!(run(BOOT, &unread), Some(Err(IpcError::Os { .. })));
            assert!(refused, "{unread} is of this boot, and this version cannot read it");
        }
    }

    /// The core's run ends, leaving 601 and what it starts, and another core takes its place.
    fn crashed() -> (Table, Run) {
        let mut table = Table::new();
        let run = table.marks[0];
        table.starts(420, LAUNCHD, OURS);
        table.forks(CORE, 600);
        table.forks(600, 601);
        table.exits(600);
        table.exits(CORE);
        table.starts(CORE, LAUNCHD, OURS);
        (table, run)
    }

    #[test]
    fn a_mark_goes_once_nothing_that_its_run_started_lives() {
        let (mut table, run) = crashed();
        assert_eq!(spent(&table, vec![run]), [], "the run left 601");
        table.forks(601, 602);
        table.exits(601);
        assert_eq!(spent(&table, vec![run]), [], "and then 602");
        table.exits(602);
        assert_eq!(spent(&table, vec![run]), [run], "now nothing of it lives");
        // A server that orphaned itself in the run's own coalition could be the run's.
        table.starts(430, LAUNCHD, OURS);
        table.forks(430, 431);
        table.exits(430);
        assert_eq!(spent(&table, vec![run]), [], "so it keeps the mark");
        table.exits(431);
        table.starts(430, LAUNCHD, THEIRS);
        table.forks(430, 431);
        table.exits(430);
        assert_eq!(spent(&table, vec![run]), [run], "one in another coalition cannot");
    }

    #[test]
    fn a_run_that_lives_keeps_its_mark_with_nothing_started() {
        let mut table = Table::new();
        let run = table.marks[0];
        assert_eq!(spent(&table, vec![run]), [], "it can start a child at any time");
        table.exits(CORE);
        table.forks(400, CORE);
        assert_eq!(spent(&table, vec![run]), [run], "another process has its id now");
    }

    /// Two runs of one coalition crash, and each leaves a process behind.
    #[test]
    fn an_earlier_mark_of_the_same_coalition_stands_for_a_later_one_that_has_ended() {
        let (mut table, first) = crashed();
        let second = table.marks(CORE);
        table.forks(CORE, 700);
        table.forks(700, 701);
        assert_eq!(spent(&table, vec![second, first]), [], "the second lives");
        table.exits(700);
        table.exits(CORE);
        assert_eq!(spent(&table, vec![second, first]), [second], "whatever order they are read in");
        table.starts(CORE, LAUNCHD, OURS);
        table.marks.retain(|&run| run != second);
        table.marks(CORE);
        for pid in [601, 701] {
            assert_eq!(table.place(pid, &[]), Place::OfAnotherRun, "{pid} is refused by the first");
        }
        let elsewhere = Run::of(&table, 400).unwrap();
        assert_eq!(spent(&table, vec![elsewhere, second]), [], "one of another coalition does not");
    }

    /// A table whose list of processes misses one, or in which something happens after it.
    struct Listed<F: Fn(&mut Table)> {
        table: RefCell<Table>,
        missing: Option<u32>,
        then: F,
    }

    impl<F: Fn(&mut Table)> Kernel for Listed<F> {
        fn kin(&self, pid: u32) -> io::Result<Kin> {
            self.table.borrow().kin(pid)
        }

        fn parent(&self, pid: u32) -> io::Result<u32> {
            self.table.borrow().parent(pid)
        }

        fn coalition(&self, pid: u32) -> io::Result<u64> {
            self.table.borrow().coalition(pid)
        }

        fn pids(&self) -> io::Result<Vec<u32>> {
            let mut pids = self.table.borrow().pids()?;
            pids.retain(|&pid| Some(pid) != self.missing);
            (self.then)(&mut self.table.borrow_mut());
            Ok(pids)
        }

        fn had_and_ended(&self, coalition: u64) -> io::Result<(u64, u64)> {
            self.table.borrow().had_and_ended(coalition)
        }
    }

    #[test]
    fn what_a_look_missed_keeps_the_mark() {
        let (table, run) = crashed();
        let half_made = Listed { table: RefCell::new(table), missing: Some(601), then: |_| {} };
        assert_eq!(spent(&half_made, vec![run]), [], "601 is counted, and not in the list");

        // 601 leaves a child behind, and another process has its id when it is read.
        let (table, run) = crashed();
        let hands_over = |table: &mut Table| {
            if table.kin(602).is_err() {
                table.forks(601, 602);
                table.exits(601);
                table.forks(420, 601);
            }
        };
        let reused = Listed { table: RefCell::new(table), missing: None, then: hands_over };
        assert_eq!(spent(&reused, vec![run]), [], "as many as before, and one of them not seen");
    }
}
