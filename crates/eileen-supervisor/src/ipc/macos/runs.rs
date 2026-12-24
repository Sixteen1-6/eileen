//! The mark each run of Eileen leaves on macOS, by which every other run tells what it started from
//! the user's own processes ([`super::lineage`]).
//!
//! macOS ends no child with its parent, and keeps nothing of a process that has ended. So each run
//! says which process it is before it starts its first child: in an empty file whose name holds the
//! id of this boot (`kern.bootsessionuuid`), the number of the name's form, and the run's process
//! id, number and coalition. The file is in a folder of its own beside the sockets, checked as
//! theirs is. A name is there or it is not, so no mark is found half written, and each run makes
//! only its own, so none is lost to another's.
//!
//! A caller check reads the marks anew, so a run that started later counts too, and then the
//! caller's parents, so a run whose mark was gone by then cannot be one of them. Last it sees that
//! the caller still lives, since the mark of the run that left it can go once it has ended. No
//! caller from outside is let in when the marks cannot be read, when one of this boot has a form
//! this version does not know, or when this run's own is not among them, as in a process that never
//! left one and in a folder that was emptied.
//!
//! # Which marks go
//!
//! A mark gone too early lets in what its run left behind, so only these go, as a run starts:
//!
//! - One of another boot, with whatever else is in the folder. Nothing outlives a boot.
//! - One whose run has ended, once nothing the run started lives. The kernel counts the processes
//!   a coalition has had and those that have ended. When the processes that are shown to be in the
//!   run's coalition and outside the run are as many as live in it by that count, read after them,
//!   then none was missed in a fork or an exit, and none can come.
//! - One whose run has ended, while an earlier one of the same coalition stays. No chain of living
//!   parents goes through a process that has ended, so whoever is outside the earlier run is
//!   outside this one: older than both, of another coalition, or by a chain that meets neither.
//!   (Not so for a run that lives: a chain can go through it to a process older than both.) So
//!   there is one mark at most for each run that lives, and one for each coalition.
//!
//! One run at a time takes marks away. Two at once could leave none: one finds an earlier run's
//! children by a parent that then ends, while the other takes that parent's mark away because the
//! earlier one stays. A run that starts does not wait for another that is at them.
//!
//! A run that ends in order starts no child from then on and takes its own mark away by the second
//! rule. After a crash the mark stays until the next run starts, and as long as anything lives that
//! could be the run's. Until then a process of the same coalition that started after that run and
//! has lost its parent, as a `tmux` server from the same terminal, is refused with what it left,
//! and so is all that such a server starts.
//!
//! The kernel counts a process until it is torn down, some time after its number can no longer be
//! read, so while processes of the coalition end at every moment, as in a large build, nothing can
//! be shown. So a run that ends tries for a moment, or a mark that nothing needs would stay until
//! the next run starts, and longer if such a server started meanwhile.
//!
//! # Prior art
//!
//! Chromium's process singleton (`process_singleton_posix.cc`, b184f317) has a mark that is a name
//! too. Better here: no process can get its number, as it can an id and a program's name, or shed
//! its parents, as it can the variable GitHub's runner looks for (`JobExtension.cs`, cf65f3ec).

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use eileen_stdx::clock::{self, Clock as _};
use eileen_stdx::num;
use eileen_stdx::thread::sleep;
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
/// processes started or ended meanwhile. The looks after the first take half a millisecond each.
/// While one process after another started in it, 750 a second, these always sufficed.
const LOOKS: usize = 32;

/// How long a run that ends tries to take its mark away, its wait for a turn in [`the_last`]
/// included; after a longer wait it tries once. The slowest of 24 needed 284 ms, amid the tests of
/// two crates.
const ENDS_WITHIN: Duration = Duration::from_millis(500);

/// How long it leaves the marks to others between two tries.
const AGAIN_AFTER: Duration = Duration::from_millis(5);

/// How often a run that ends has tried, by which a test tells that it waits.
#[cfg(test)]
pub(crate) static TRIED: AtomicU64 = AtomicU64::new(0);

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

    /// The folder for this process alone to take marks away from; `None` while another does.
    fn alone(self) -> Option<Alone> {
        let taken = rustix::fs::flock(&self.folder.fd, FlockOperation::NonBlockingLockExclusive);
        taken.is_ok().then_some(Alone(self))
    }
}

/// The folder of the marks, from which no other process takes one away while it is open here.
struct Alone(Marks);

impl Alone {
    fn remove(&self, name: &str) {
        let _gone = rustix::fs::unlinkat(&self.0.folder.fd, name, AtFlags::empty());
    }

    /// Takes away the marks that may go. One that stays refuses more than it must, never less, so
    /// nothing here is an error.
    fn tidy(&self) {
        let Ok((names, _all)) = self.0.names() else { return };
        let mut runs = Vec::new();
        for name in names {
            match run(&self.0.boot, &name) {
                Some(Ok(run)) => runs.push(run),
                // It may be the only mark of what still lives.
                Some(Err(_unread)) => {}
                None => self.remove(&name),
            }
        }
        for run in spent(&Darwin, runs) {
            self.remove(&name(&self.0.boot, run));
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
    if let Some(marks) = marks.alone() {
        marks.tidy();
    }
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
    let now = || clock::system().mono().0;
    let by = now().saturating_add(num::saturating_u64_from_u128(ENDS_WITHIN.as_nanos()));
    // Where this fails the mark stays, as after a crash.
    let _stays = the_last(|| {
        while matches!(forgets(cache_dir), Ok(false)) && now() < by {
            sleep(AGAIN_AFTER);
        }
        Ok(())
    });
}

/// Takes the mark of this run, which is over, away from `cache_dir` if nothing it started lives,
/// and says whether it has. Not while another run is at the marks.
fn forgets(cache_dir: &Path) -> Result<bool, IpcError> {
    #[cfg(test)]
    TRIED.fetch_add(1, Ordering::Relaxed);
    let (marks, us) = (Marks::open(cache_dir, false)?, Run::this()?);
    let mark = name(&marks.boot, us);
    let Some(marks) = marks.alone() else { return Ok(false) };
    let nothing = left_nothing(&Darwin, us);
    if nothing {
        marks.remove(&mark);
    }
    Ok(nothing)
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
    let mut judged = BTreeMap::new();
    (0..LOOKS).any(|_| finds_nothing(kernel, run, &mut judged).unwrap_or(false))
}

/// One look at every process: whether as many of `run`'s coalition as live are shown to be outside
/// the run. `judged` holds what [`shown_outside`] said of each id, asked once, so a later look is
/// short. Where another process has the id since, the one it was asked about has ended.
///
/// The kernel's count is read after them, so each that lives after it did as the kernel counted.
/// When they are as many as it says, no other lived then, and all that starts later is theirs or
/// launchd's.
fn finds_nothing(
    kernel: &impl Kernel,
    run: Run,
    judged: &mut BTreeMap<u32, Option<u64>>,
) -> io::Result<bool> {
    for pid in kernel.pids()? {
        judged.entry(pid).or_insert_with(|| shown_outside(kernel, run, pid));
    }
    let (had, ended) = kernel.had_and_ended(run.coalition)?;
    let outside = judged.iter().filter_map(|(&pid, &number)| Some((pid, number?)));
    let live =
        outside.filter(|&(pid, number)| kernel.kin(pid).is_ok_and(|now| now.unique == number));
    Ok(u64::try_from(live.count()).ok() == had.checked_sub(ended))
}

/// The number of the process with the id `pid`, when it is in `run`'s coalition and shown to be
/// outside the run.
fn shown_outside(kernel: &impl Kernel, run: Run, pid: u32) -> Option<u64> {
    let peer = kernel.kin(pid).ok()?;
    let line = Line::of(kernel, pid, peer, run.number);
    let outside = line.place(run, &[]) == Place::Outside;
    (outside && line.coalition == Some(run.coalition)).then_some(peer.unique)
}

#[cfg(test)]
mod tests {
    use super::super::table::{CORE, Changing, LAUNCHD, OURS, THEIRS, Table};
    use super::{IpcError, Place, Run, name, run, spent};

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

    /// Whether 601 is in the list or missing from it, and whatever happens at whatever moment of
    /// the look, those shown to be outside the run stay fewer than live.
    #[test]
    fn what_a_look_missed_keeps_the_mark() {
        let changes: [fn(&mut Table); 4] = [
            |_table| {},
            // 601 leaves a child behind, and another process gets its id.
            |table| {
                table.forks(601, 602);
                table.exits(601);
                table.forks(420, 601);
            },
            |table| table.exits(420),
            // One of another coalition gets the id of one that has ended.
            |table| {
                table.exits(420);
                table.starts(420, LAUNCHD, THEIRS);
            },
        ];
        for (at, change) in changes.into_iter().enumerate() {
            for (answers, unlisted) in (0..60).flat_map(|n| [(n, None), (n, Some(601))]) {
                let (mut table, run) = crashed();
                table.unlisted = unlisted;
                let table = Changing::new(table, answers, change);
                let said = format!("change {at} after {answers} answers, {unlisted:?} not listed");
                assert_eq!(spent(&table, vec![run]), [], "{said}");
            }
        }
    }

    #[test]
    fn a_look_that_something_disturbs_is_made_again() {
        let (mut table, run) = crashed();
        table.exits(601);
        let starts = |table: &mut Table| {
            table.forks(420, 421);
        };
        // Once its run was seen to have ended and the processes were listed.
        let table = Changing::new(table, 2, starts);
        assert_eq!(spent(&table, vec![run]), [run], "nothing of the run lives");
    }

    /// The kernel refuses the list or the count from the first look on, for one look or for all.
    #[test]
    fn a_list_or_a_count_that_is_refused_keeps_the_mark() {
        for (no_list, no_count) in [(true, false), (false, true)] {
            for answers in 0..60 {
                let (mut table, run) = crashed();
                (table.no_list, table.no_count) = (no_list, no_count);
                let gives_in = |table: &mut Table| (table.no_list, table.no_count) = (false, false);
                let table = Changing::new(table, answers, gives_in);
                let said = format!("refused for {answers} answers: {no_list}, {no_count}");
                assert_eq!(spent(&table, vec![run]), [], "601 lives, {said}");
            }
        }
    }

    #[test]
    fn a_run_whose_process_cannot_be_read_counts_as_living() {
        let (mut table, first) = crashed();
        let second = table.marks(CORE);
        table.untold = Some(CORE);
        assert_eq!(spent(&table, vec![first, second]), [], "the first one's mark stays for 601");
    }
}
