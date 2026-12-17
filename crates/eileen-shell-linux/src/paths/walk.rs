//! The walk behind `final_path` and `link_names`: from `/`, one component at a time, each opened
//! with `openat2` (`O_PATH`, `O_NOFOLLOW`, `RESOLVE_NO_SYMLINKS` and `RESOLVE_NO_MAGICLINKS`) in
//! the folder reached, so no FIFO waits, no socket connects and no device opens; each one's
//! mount found by `statx`'s mount id and checked (`mounts`) before anything below it is opened;
//! each symbolic link's target read raw with `readlinkat` and walked the same way, at most 40;
//! `..` applied in the folder reached; and the part that does not exist read as a tool that
//! creates folders reads it (docs/LINUX.md section 5). Each open and each link's read runs in
//! its turn on its mount (`walks`), the folder's for an open and the link's for its target.
//!
//! # Traps
//!
//! - The kernel reads `..` after the link before it, Node's `path.resolve` by name, and the two
//!   can differ only where a `..` of the path as written removes a symbolic link by name, so each
//!   such `..` is refused, whether or not the two reach one file. A `..` inside a link's target
//!   is the kernel's alone.
//! - `statx` runs with `AT_STATX_DONT_SYNC`, so a FUSE mount's root is refused without a request
//!   to its daemon, and with `AT_NO_AUTOMOUNT`, so an automount point is refused unmounted.
//! - A component the mount table lists as an `autofs` mount point is refused before it is
//!   opened, mounted over or not: the open that crosses into it can wait for a mount another
//!   process started, and that wait would hold the folder's mount, `/` most often (`walks`).
//! - A path in a process's folder of `/proc` is answered unopened, as the root and its components
//!   all missing, though they may exist: the classifier classes it by the path alone.

use std::cell::OnceCell;
use std::collections::VecDeque;
use std::os::fd::{AsRawFd, OwnedFd};

use eileen_platform::PlatformError;
use rustix::fs::{
    AtFlags, CWD, FileType, Mode, OFlags, ResolveFlags, Statx, StatxAttributes, StatxFlags,
};
use rustix::io::Errno;

use super::mounts;
use super::walks::Walking;
use crate::SysRoot;
use crate::disk::{Mount, parse_mountinfo};

/// The kernel's limit on symbolic links in one resolution (`path_resolution(7)`).
const MAX_LINKS: usize = 40;
/// The folders at the root whose names reach processes, kernel objects and devices.
const KERNEL_FOLDERS: [&str; 3] = ["proc", "sys", "dev"];
/// The mount table, under the probe's root.
const MOUNTINFO: &str = "proc/self/mountinfo";
/// This machine's name, under the probe's root.
pub(super) const HOSTNAME: &str = "proc/sys/kernel/hostname";

pub(super) const NOT_ABSOLUTE: &str = "not an absolute path";
pub(super) const HOLDS_NUL: &str = "holds a NUL";
pub(super) const KERNEL_FOLDER: &str = "in /proc, /sys or /dev";
pub(super) const UP_FROM_PROCESS: &str = "a `..` after a process's folder in /proc";
pub(super) const TOO_MANY_LINKS: &str = "more than 40 symbolic links";
pub(super) const LINK_REMOVED: &str = "a `..` removes a symbolic link by name";
pub(super) const EMPTY_LINK: &str = "a symbolic link names nothing";
pub(super) const NOT_UTF8: &str = "not UTF-8";
pub(super) const UNLISTED: &str = "its mount is not in mountinfo";
pub(super) const NO_MOUNT_ID: &str = "statx gives no mount id";
pub(super) const CHANGED: &str = "it changed while it was walked";

/// A refusal of the path, for `reason`.
pub(super) const fn refused(reason: &'static str) -> PlatformError {
    PlatformError::Refused { what: "path", reason }
}

/// A failed system call, by its errno.
fn os(call: &'static str, errno: Errno) -> PlatformError {
    PlatformError::Os { call, code: i64::from(errno.raw_os_error()) }
}

/// Passes an absolute path with no NUL, the only kind the probe takes.
pub(super) fn absolute(path: &str) -> Result<(), PlatformError> {
    if !path.starts_with('/') {
        Err(refused(NOT_ABSOLUTE))
    } else if path.contains('\0') {
        Err(refused(HOLDS_NUL))
    } else {
        Ok(())
    }
}

/// The components of `path`, with empty ones and `.` left out.
pub(super) fn components(path: &str) -> impl DoubleEndedIterator<Item = &str> {
    path.split('/').filter(|name| !name.is_empty() && *name != ".")
}

/// `names` as a path from the root: `/` and nothing else when there are none.
pub(super) fn rooted<'n>(names: impl Iterator<Item = &'n str>) -> String {
    let mut path = String::new();
    for name in names {
        path.push('/');
        path.push_str(name);
    }
    if path.is_empty() { "/".to_owned() } else { path }
}

/// What the walk found.
#[derive(Debug)]
pub(super) enum Walked {
    /// It opened the deepest part that exists.
    Opened {
        /// Its descriptor (`O_PATH`).
        fd: OwnedFd,
        /// Its final path, the kernel's own name for `fd`.
        name: String,
        /// The id of its mount.
        mount: u64,
        /// The parts after it that do not exist.
        missing: Vec<String>,
    },
    /// A path in a process's folder of `/proc`, as its components, unopened.
    Process(Vec<String>),
}

/// What the walk reads besides the path: the mount table, and this machine's name when a
/// network mount needs it, both under the probe's root.
#[derive(Debug)]
pub(super) struct Tables {
    root: SysRoot,
    mounts: Vec<Mount>,
    /// The mounts whose line is not UTF-8: a path on one is refused, and no file on their
    /// device has names that can be told.
    unnamed: Vec<Mount>,
    own_name: OnceCell<Option<String>>,
}

impl Tables {
    /// Reads the mount table under `root`.
    pub(super) fn read(root: &SysRoot) -> Result<Self, PlatformError> {
        let bytes = std::fs::read(root.path(MOUNTINFO)).map_err(|error| PlatformError::Io {
            what: "/proc/self/mountinfo",
            detail: error.kind().to_string(),
        })?;
        let (mut named, mut unnamed) = (String::new(), String::new());
        for line in bytes.split(|byte| *byte == b'\n') {
            let (table, text) = match std::str::from_utf8(line) {
                Ok(text) => (&mut named, text.into()),
                Err(_) => (&mut unnamed, String::from_utf8_lossy(line)),
            };
            table.push_str(&text);
            table.push('\n');
        }
        Ok(Self {
            root: root.clone(),
            mounts: parse_mountinfo(&named),
            unnamed: parse_mountinfo(&unnamed),
            own_name: OnceCell::new(),
        })
    }

    /// The mount with `id`.
    pub(super) fn mount(&self, id: u64) -> Result<&Mount, PlatformError> {
        if self.unnamed.iter().any(|mount| mount.id == id) {
            return Err(refused(NOT_UTF8));
        }
        self.mounts.iter().find(|mount| mount.id == id).ok_or(refused(UNLISTED))
    }

    /// Every name of the file at `path`, on the mount with `id`, across the mounts of its file
    /// system (`mounts::names`).
    pub(super) fn names(&self, id: u64, path: &str) -> Result<Vec<String>, PlatformError> {
        let mount = self.mount(id)?;
        if self.unnamed.iter().any(|other| other.device == mount.device) {
            return Err(refused(NOT_UTF8));
        }
        mounts::names(&self.mounts, mount, path).ok_or(refused(CHANGED))
    }

    /// Refuses the component at `path`, before it is opened, when the table lists an automount
    /// point there: crossing into one waits for a mount another process started (`autofs`'s
    /// `d_manage`), and that wait would be charged to the folder's mount (`walks`' traps).
    fn unopened(&self, path: &str) -> Result<(), PlatformError> {
        let mut mounts = self.mounts.iter().chain(&self.unnamed);
        if mounts.any(|mount| mount.fstype == "autofs" && mount.point == path) {
            return Err(refused(mounts::AUTOMOUNT));
        }
        Ok(())
    }

    /// Refuses a component whose `statx` shows an automount point or whose mount is refused.
    fn check(&self, stat: &Statx) -> Result<(), PlatformError> {
        if stat.stx_attributes.contains(StatxAttributes::AUTOMOUNT) {
            return Err(refused(mounts::AUTOMOUNT));
        }
        let own_name = || self.own_name.get_or_init(|| self.root.read_trimmed(HOSTNAME)).clone();
        match mounts::refusal(self.mount(stat.stx_mnt_id)?, own_name) {
            Some(reason) => Err(refused(reason)),
            None => Ok(()),
        }
    }
}

/// One component still to walk.
#[derive(Debug)]
struct Step {
    name: String,
    /// Whether a `..` of the path as written removes it by name.
    removed_by_name: bool,
}

/// A folder the walk reached, or the deepest part that exists once it ends.
#[derive(Debug)]
struct Reached {
    name: String,
    fd: OwnedFd,
    mount: u64,
}

/// The folders from the root to where the walk is.
#[derive(Debug)]
struct Folders {
    root: Reached,
    below: Vec<Reached>,
}

impl Folders {
    fn top(&self) -> &Reached {
        self.below.last().unwrap_or(&self.root)
    }

    /// The walk's own name for where it is.
    fn name(&self) -> String {
        rooted(self.below.iter().map(|folder| folder.name.as_str()))
    }

    /// The walk's own name for `name` in the folder where it is.
    fn child(&self, name: &str) -> String {
        rooted(self.below.iter().map(|folder| folder.name.as_str()).chain([name]))
    }

    fn into_top(mut self) -> Reached {
        self.below.pop().unwrap_or(self.root)
    }
}

/// Walks `path`, an absolute path, from `/`.
pub(super) fn walk(
    path: &str,
    tables: &Tables,
    walking: &Walking,
) -> Result<Walked, PlatformError> {
    absolute(path)?;
    let mut queue = written(path);
    let root = rustix::fs::openat(
        CWD,
        "/",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|errno| os("openat", errno))?;
    let stat = cached_stat(&root)?;
    tables.check(&stat)?;
    let root = Reached { name: String::new(), fd: root, mount: stat.stx_mnt_id };
    let mut folders = Folders { root, below: Vec::new() };
    let (mut missing, mut links) = (Vec::new(), 0);
    while let Some(step) = queue.pop_front() {
        if step.name == ".." {
            // A missing part goes first, then the folder reached, as a tool that creates
            // folders reads it; the root is its own parent.
            if missing.pop().is_none() {
                folders.below.pop();
            }
            continue;
        }
        if !missing.is_empty() {
            missing.push(step.name);
            continue;
        }
        if folders.below.is_empty() && KERNEL_FOLDERS.contains(&step.name.as_str()) {
            return in_kernel_folder(step.name, queue);
        }
        tables.unopened(&folders.child(&step.name))?;
        let folder = folders.top();
        let Some(fd) = walking.on(folder.mount, || open(&folder.fd, &step.name))? else {
            missing.push(step.name);
            continue;
        };
        let stat = cached_stat(&fd)?;
        // Before a link is read: a link sits on its folder's mount, checked already, unless it
        // is itself a mount point (a bind of a link), which no test can make without privilege.
        tables.check(&stat)?;
        if FileType::from_raw_mode(stat.stx_mode.into()) == FileType::Symlink {
            if step.removed_by_name {
                return Err(refused(LINK_REMOVED));
            }
            links += 1;
            if links > MAX_LINKS {
                return Err(refused(TOO_MANY_LINKS));
            }
            walking.on(stat.stx_mnt_id, || follow(&fd, &mut queue, &mut folders))?;
            continue;
        }
        folders.below.push(Reached { name: step.name, fd, mount: stat.stx_mnt_id });
    }
    let name = folders.name();
    let top = folders.into_top();
    if kernel_name(&top.fd)? != name {
        return Err(refused(CHANGED));
    }
    Ok(Walked::Opened { fd: top.fd, name, mount: top.mount, missing })
}

/// The components of `path` as written, each marked when a `..` read by name removes it.
fn written(path: &str) -> VecDeque<Step> {
    let names: Vec<&str> = components(path).collect();
    let mut removed = vec![false; names.len()];
    let mut kept = Vec::new();
    for (at, name) in names.iter().enumerate() {
        if *name == ".." {
            if let Some(mark) = kept.pop().and_then(|gone| removed.get_mut(gone)) {
                *mark = true;
            }
        } else {
            kept.push(at);
        }
    }
    names
        .into_iter()
        .zip(removed)
        .map(|(name, removed_by_name)| Step { name: name.to_owned(), removed_by_name })
        .collect()
}

/// The answer for `/proc`, `/sys` or `/dev` (`first`) and what follows it: a path in a
/// process's folder of `/proc` as its components, unopened; any other refused.
fn in_kernel_folder(first: String, rest: VecDeque<Step>) -> Result<Walked, PlatformError> {
    let process = |name: &str| {
        matches!(name, "self" | "thread-self")
            || (name.starts_with(|c: char| c.is_ascii_digit() && c != '0')
                && name.bytes().all(|byte| byte.is_ascii_digit()))
    };
    match rest.front() {
        Some(next) if first == "proc" && process(&next.name) => {
            if rest.iter().any(|step| step.name == "..") {
                return Err(refused(UP_FROM_PROCESS));
            }
            Ok(Walked::Process(
                std::iter::once(first).chain(rest.into_iter().map(|step| step.name)).collect(),
            ))
        }
        _ => Err(refused(KERNEL_FOLDER)),
    }
}

/// Opens `name` in `folder` without following it or opening the file itself; `None` when it
/// does not exist (or `folder` is not a folder).
fn open(folder: &OwnedFd, name: &str) -> Result<Option<OwnedFd>, PlatformError> {
    let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let resolve = ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS;
    match rustix::fs::openat2(folder, name, flags, Mode::empty(), resolve) {
        Ok(fd) => Ok(Some(fd)),
        Err(Errno::NOENT | Errno::NOTDIR) => Ok(None),
        Err(errno) => Err(os("openat2", errno)),
    }
}

/// The type and the mount of `fd`, from what the kernel holds, without asking a FUSE daemon or
/// a network server and without triggering an automount.
fn cached_stat(fd: &OwnedFd) -> Result<Statx, PlatformError> {
    let flags = AtFlags::EMPTY_PATH
        | AtFlags::SYMLINK_NOFOLLOW
        | AtFlags::NO_AUTOMOUNT
        | AtFlags::STATX_DONT_SYNC;
    let stat = rustix::fs::statx(fd, "", flags, StatxFlags::TYPE | StatxFlags::MNT_ID)
        .map_err(|errno| os("statx", errno))?;
    if StatxFlags::from_bits_retain(stat.stx_mask).contains(StatxFlags::MNT_ID) {
        Ok(stat)
    } else {
        Err(refused(NO_MOUNT_ID))
    }
}

/// Reads the link `link` and puts its target's components first in `queue`, from the root
/// when it is absolute and from the link's folder when it is not.
fn follow(
    link: &OwnedFd,
    queue: &mut VecDeque<Step>,
    folders: &mut Folders,
) -> Result<(), PlatformError> {
    let target =
        rustix::fs::readlinkat(link, "", Vec::new()).map_err(|errno| os("readlinkat", errno))?;
    let target = target.into_string().map_err(|_| refused(NOT_UTF8))?;
    if target.is_empty() {
        return Err(refused(EMPTY_LINK));
    }
    if target.starts_with('/') {
        folders.below.clear();
    }
    for name in components(&target).rev() {
        queue.push_front(Step { name: name.to_owned(), removed_by_name: false });
    }
    Ok(())
}

/// The kernel's own name for `fd`: the link `/proc/self/fd/<n>`.
fn kernel_name(fd: &OwnedFd) -> Result<String, PlatformError> {
    let link = format!("/proc/self/fd/{}", fd.as_raw_fd());
    let name = rustix::fs::readlinkat(CWD, link.as_str(), Vec::new())
        .map_err(|errno| os("readlinkat", errno))?;
    name.into_string().map_err(|_| refused(NOT_UTF8))
}

#[cfg(test)]
mod tests {
    use super::written;

    #[test]
    fn a_dot_dot_marks_the_component_it_removes_by_name() {
        let marks: Vec<(String, bool)> = written("/home/u/job/l/../../.ssh/id")
            .into_iter()
            .map(|step| (step.name, step.removed_by_name))
            .collect();
        let expected = [
            ("home", false),
            ("u", false),
            ("job", true),
            ("l", true),
            ("..", false),
            ("..", false),
            (".ssh", false),
            ("id", false),
        ];
        let expected: Vec<(String, bool)> =
            expected.iter().map(|(name, mark)| ((*name).to_owned(), *mark)).collect();
        assert_eq!(marks, expected);
        let above_the_root = written("/../a");
        assert!(above_the_root.iter().all(|step| !step.removed_by_name), "nothing to remove");
    }
}
