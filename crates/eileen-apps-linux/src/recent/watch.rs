//! [`RecentlyUsed::watch`], for `RecentSources::watch`: the files the list gains as apps open or
//! save them. On Windows the recent-work index watches the user's folders with
//! `ReadDirectoryChangesW` (BUILD.md section 2.7); on Linux the source is the list itself, which
//! GTK and KDE's KIO update each time an app opens or saves a file through them, watched with
//! inotify (`inotify(7)`, through rustix). inotify is not recursive, so watching the roots would
//! take a watch for each folder under them, from a limit every app of the user shares; a file
//! that no app adds to the list is not reported.
//!
//! # The watches
//!
//! GTK and KIO replace the file by a rename, which would end a watch on the file, so the watch
//! is on its folder: a file of the list's name closed after writing there (`IN_CLOSE_WRITE`) or
//! renamed there (`IN_MOVED_TO`) reads the list again. A second watch, on the nearest folder
//! above it that exists (its parent, as a rule), waits for the folder's name. A watched folder
//! removed or moved (`IN_DELETE_SELF`, `IN_MOVE_SELF`), a watch the kernel ends (`IN_IGNORED`,
//! as on an unmount), the folder's name made or renamed into the folder above, and the queue's
//! overflow (`IN_Q_OVERFLOW`, which loses events) each set the watches again from the paths and
//! read the list. A watch that moved with its folder is removed, so nothing off the list's path
//! is followed. Setting them goes up from the parent to the first folder that can be watched,
//! then back down while the next folder exists, each watched before the one above it is
//! removed, so a folder made meanwhile is never missed.
//!
//! # What is reported
//!
//! Each read takes the list's items under the roots, each path once at its newest time
//! ([`RecentlyUsed::recent`], with its 16 MiB limit), and reports, oldest first, each path the
//! last read did not hold or held at an older time. The list as the watch starts is known, not
//! reported; a missing or empty one holds nothing, so its first file is reported. When the list
//! cannot be read then, what it holds is unknown, so the first list that can be read is known in
//! its place and not reported, nor is a file added before that read: GTK, for one, replaces a
//! broken list with one that holds only the file it adds. From then on, a list that cannot be
//! read or holds nothing changes nothing, so a folder that vanishes and comes back reports only
//! what changed meanwhile.
//!
//! A root holds a path whose components start with its own (`Path::starts_with`): `/home/sam/Doc`
//! does not hold `/home/sam/Documents/a.txt`. The components are compared as written, so only
//! plain paths count: absolute, with no `..` (which the text alone cannot resolve past a symbolic
//! link). A root that is not plain, the empty one included, holds nothing, and an item that is not
//! plain is never reported, as a list that another process of the user writes may name
//! `/home/sam/Documents/../.ssh/id_ed25519`, which leaves its root. With no plain root nothing
//! is reported. Nothing is resolved on disk, so a symbolic link under a root is followed as
//! written: `/home/sam/Documents/link/id_ed25519`, with `link` pointing at `/home/sam/.ssh`, is
//! reported under `/home/sam/Documents`, though the file it names is outside every root.
//!
//! # The thread
//!
//! The watch runs on a thread of its own, `eileen-recent`, which blocks in its read of the
//! inotify descriptor, reads the list and calls the sink, so a sink that blocks holds back the
//! next read while events queue in the kernel, up to its limit, past which the overflow reads
//! the list again. Dropping the subscription removes every watch, which queues `IN_IGNORED` and
//! so wakes the read, and the thread ends before it reads the list again; a batch under way may
//! still call the sink. The thread also ends when no folder on the path can be watched any
//! more, since nothing could then wake its read, and the descriptor closes with it.

use std::collections::HashMap;
use std::ffi::CStr;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use eileen_contracts::ids::WallTime;
use eileen_platform::Subscription;
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, Reader, WatchFlags};
use rustix::io::Errno;

use super::{RecentItem, RecentlyUsed};
use crate::FileError;

/// What the watch's errors name.
pub(crate) const WATCHING: &str = "watching recent files";

/// The name of the thread the watch runs on.
const THREAD: &str = "eileen-recent";

/// What the list's folder is watched for: a file closed after writing or renamed into it, and
/// the folder itself removed or moved.
const FOLDER: WatchFlags = WatchFlags::CLOSE_WRITE
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::DELETE_SELF)
    .union(WatchFlags::MOVE_SELF)
    .union(WatchFlags::ONLYDIR);

/// What the folder above is watched for: a folder made or renamed into it, and itself removed
/// or moved.
const ABOVE: WatchFlags = WatchFlags::CREATE
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::DELETE_SELF)
    .union(WatchFlags::MOVE_SELF)
    .union(WatchFlags::ONLYDIR);

/// What takes a watch off the path: its folder removed or moved, the watch ended, or its file
/// system unmounted.
const GONE: ReadFlags = ReadFlags::DELETE_SELF
    .union(ReadFlags::MOVE_SELF)
    .union(ReadFlags::IGNORED)
    .union(ReadFlags::UNMOUNT);

/// The read buffer: room for 16 events with the longest names (`NAME_MAX`, 255 bytes, and a NUL
/// after a 16-byte header).
const BUFFER_BYTES: usize = 16 * (16 + 256);

/// What a watch waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Role {
    /// The list's folder: the list written or renamed into place.
    Folder,
    /// The nearest folder above it that exists: `child`, its folder on the path, made or
    /// renamed into it.
    Above {
        /// The child's name.
        child: Vec<u8>,
    },
}

/// What a batch of events asks for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Batch {
    /// Set the watches again, then read the list.
    arm: bool,
    /// Read the list.
    read: bool,
}

/// The watches a running watch holds, which its subscription removes when it drops, leaving
/// `None`.
type Held = Arc<Mutex<Option<Vec<i32>>>>;

/// A running watch: its list, its roots, its watches and what it last read.
struct Watcher {
    list: RecentlyUsed,
    /// The list's folder.
    folder: PathBuf,
    /// The list's file name, as events name it.
    name: Vec<u8>,
    roots: Vec<PathBuf>,
    /// The inotify descriptor, which closes, ending every watch, when the thread ends.
    fd: Arc<OwnedFd>,
    held: Held,
    watches: Vec<(i32, Role)>,
    /// Each path under the roots the last read held, at its newest time; `None` until the list
    /// has been read once.
    known: Option<HashMap<String, WallTime>>,
}

impl RecentlyUsed {
    /// Calls `sink` with each item under `roots` that the list gains, or holds at a newer time,
    /// until the returned subscription drops. The watches are set and the list read before it
    /// answers; the module's doc gives the rules. Fails when no folder on the list's path can be
    /// watched, or the descriptor or the thread cannot be made.
    pub(crate) fn watch(
        &self,
        roots: Vec<PathBuf>,
        sink: impl Fn(RecentItem) + Send + 'static,
    ) -> Result<Subscription, FileError> {
        let path = self.path.get();
        let fd = Arc::new(inotify::init(CreateFlags::CLOEXEC).map_err(error)?);
        let held: Held = Arc::new(Mutex::new(Some(Vec::new())));
        let mut watcher = Watcher {
            list: self.clone(),
            folder: path.parent().map(Path::to_path_buf).unwrap_or_default(),
            name: path.file_name().map_or_else(Vec::new, |name| name.as_bytes().to_vec()),
            roots,
            fd: Arc::clone(&fd),
            held: Arc::clone(&held),
            watches: Vec::new(),
            known: None,
        };
        watcher.arm().map_err(error)?;
        // What the list holds as the watch starts is known, not reported. When it cannot be read
        // now, the thread's first read that can is known instead.
        drop(watcher.fresh());
        drop(
            eileen_stdx::thread::spawn_named(THREAD, move || watcher.run(&sink))
                .map_err(|error| FileError::io(WATCHING, &error))?,
        );
        let fd = Arc::downgrade(&fd);
        Ok(Subscription::new(move || unsubscribe(&fd, &held)))
    }
}

impl Watcher {
    /// Waits for events and reads the list as they ask, until the subscription drops or no
    /// folder on the path can be watched.
    fn run(mut self, sink: &dyn Fn(RecentItem)) {
        let fd = Arc::clone(&self.fd);
        let mut buffer = [MaybeUninit::uninit(); BUFFER_BYTES];
        let mut events = Reader::new(&*fd, &mut buffer);
        // Each turn hands the subscription the watches it would remove before the read blocks.
        while self.publish() {
            let Ok(batch) = self.next_batch(&mut events) else { return };
            if !self.running() || (batch.arm && self.arm().is_err()) {
                return;
            }
            if batch.arm || batch.read {
                for item in self.fresh() {
                    sink(item);
                }
            }
        }
    }

    /// Hands the subscription the watches held now; `false` once it has dropped.
    fn publish(&self) -> bool {
        let watches = self.watches.iter().map(|(wd, _)| *wd).collect();
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.as_mut().map(|held| *held = watches).is_some()
    }

    /// Whether the subscription is still held.
    fn running(&self) -> bool {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    /// Reads events until none is left in the buffer, blocking for the first, and answers what
    /// they ask together.
    fn next_batch(&self, events: &mut Reader<'_, &OwnedFd>) -> Result<Batch, Errno> {
        let mut batch = Batch::default();
        loop {
            match events.next() {
                Ok(event) => note(
                    &mut batch,
                    (&self.watches, &self.name),
                    event.wd(),
                    event.events(),
                    event.file_name().map(CStr::to_bytes),
                ),
                Err(Errno::INTR) => continue,
                Err(error) => return Err(error),
            }
            if events.is_buffer_empty() {
                return Ok(batch);
            }
        }
    }

    /// Sets the watches from the paths and removes those no longer on them.
    fn arm(&mut self) -> Result<(), Errno> {
        let watches = watches_for(&self.fd, &self.folder)?;
        for (wd, _) in &self.watches {
            if !watches.iter().any(|(kept, _)| kept == wd) {
                // A watch the kernel already ended answers `EINVAL`, which changes nothing.
                let _ignored = inotify::remove_watch(&*self.fd, *wd);
            }
        }
        self.watches = watches;
        Ok(())
    }

    /// The items under the roots the list now holds and the last read did not, or held at an
    /// older time, oldest first; none at the first read, which has nothing to compare with. What
    /// the list now holds under the roots becomes what is known, unless it cannot be read, or
    /// holds nothing after the first read.
    fn fresh(&mut self) -> Vec<RecentItem> {
        let items = match self.list.recent(usize::MAX) {
            Ok(items) if !items.is_empty() || self.known.is_none() => items,
            _ => return Vec::new(),
        };
        let mut known = HashMap::new();
        let mut fresh = Vec::new();
        // The list is newest first.
        for item in items.into_iter().rev() {
            if !holds(&self.roots, Path::new(item.path.get())) {
                continue;
            }
            let path = item.path.get().clone();
            if let Some(before) = &self.known
                && before.get(&path).is_none_or(|before| *before < item.opened_at)
            {
                fresh.push(item.clone());
            }
            known.insert(path, item.opened_at);
        }
        self.known = Some(known);
        fresh
    }
}

/// Whether `path` is absolute and holds no `..`, so that its components, compared as written,
/// say where it is.
fn plain(path: &Path) -> bool {
    path.is_absolute() && !path.components().any(|part| part == Component::ParentDir)
}

/// Whether one of `roots` holds `path`: both are plain, and the path's components start with the
/// root's.
fn holds(roots: &[PathBuf], path: &Path) -> bool {
    plain(path) && roots.iter().any(|root| plain(root) && path.starts_with(root))
}

/// Notes in `batch` what one event asks for: the overflow and a watch taken off the path set
/// the watches again, the list's name in its folder reads the list, and the folder's name made
/// above it sets them again. An event of a watch no longer held, such as the `IN_IGNORED` of
/// one just removed, asks for nothing.
fn note(
    batch: &mut Batch,
    (watches, list): (&[(i32, Role)], &[u8]),
    wd: i32,
    flags: ReadFlags,
    name: Option<&[u8]>,
) {
    if flags.contains(ReadFlags::QUEUE_OVERFLOW) {
        batch.arm = true;
        return;
    }
    let Some((_, role)) = watches.iter().find(|(held, _)| *held == wd) else { return };
    if flags.intersects(GONE) {
        batch.arm = true;
        return;
    }
    match role {
        Role::Folder => batch.read |= name == Some(list),
        Role::Above { child } => batch.arm |= name == Some(child.as_slice()),
    }
}

/// The watches for the list's folder `folder`: the nearest folder above it that exists, then
/// the folder itself once its parent is watched. Fails, with the last error, when no folder
/// above it can be watched.
fn watches_for(fd: &OwnedFd, folder: &Path) -> Result<Vec<(i32, Role)>, Errno> {
    // Each folder above the list's folder, nearest first, with its child on the path.
    let above: Vec<(&Path, &Path)> = folder.ancestors().skip(1).zip(folder.ancestors()).collect();
    let mut found = Err(Errno::NOENT);
    for (at, (path, _)) in above.iter().enumerate() {
        match inotify::add_watch(fd, *path, ABOVE) {
            Ok(wd) => {
                found = Ok((at, wd));
                break;
            }
            Err(error) => found = Err(error),
        }
    }
    let (mut at, mut wd) = found?;
    // Back down while the next folder exists, each watched before the one above it is removed.
    while let Some(next) = at.checked_sub(1) {
        let Some((path, _)) = above.get(next) else { break };
        let Ok(below) = inotify::add_watch(fd, *path, ABOVE) else { break };
        let _ignored = inotify::remove_watch(fd, wd);
        (at, wd) = (next, below);
    }
    let child = above.get(at).and_then(|(_, child)| child.file_name());
    let mut watches =
        vec![(wd, Role::Above { child: child.map_or_else(Vec::new, |c| c.as_bytes().to_vec()) })];
    if at == 0
        && let Ok(folder_wd) = inotify::add_watch(fd, folder, FOLDER)
    {
        watches.push((folder_wd, Role::Folder));
    }
    Ok(watches)
}

/// Ends a watch: takes its watches, so its thread stops at its next turn, and removes each,
/// which queues `IN_IGNORED` and so wakes a read that waits. A thread that has ended has closed
/// the descriptor, and nothing is left to remove.
fn unsubscribe(fd: &Weak<OwnedFd>, held: &Mutex<Option<Vec<i32>>>) {
    let watches = held.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(fd) = fd.upgrade() {
        for wd in watches.into_iter().flatten() {
            let _ignored = inotify::remove_watch(&*fd, wd);
        }
    }
}

/// What a failed inotify call means: a folder that may not be read is refused, and any other
/// error is `Io` with the system's text, which holds no path.
fn error(errno: Errno) -> FileError {
    if errno == Errno::ACCESS {
        FileError::Refused { what: WATCHING, reason: "not readable" }
    } else {
        FileError::Io { what: WATCHING, detail: errno.to_string() }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use rustix::fs::inotify::ReadFlags;
    use rustix::io::Errno;

    use super::{Batch, Role, WATCHING, error, holds, note};
    use crate::FileError;

    /// The list's folder is watch 1, the folder above it watch 2, waiting for `share`.
    fn watches() -> Vec<(i32, Role)> {
        vec![(2, Role::Above { child: b"share".to_vec() }), (1, Role::Folder)]
    }

    /// What one event asks for.
    fn asks(wd: i32, flags: ReadFlags, name: Option<&str>) -> Batch {
        let mut batch = Batch::default();
        let watches = watches();
        note(&mut batch, (&watches, b"recently-used.xbel"), wd, flags, name.map(str::as_bytes));
        batch
    }

    const READ: Batch = Batch { arm: false, read: true };
    const ARM: Batch = Batch { arm: true, read: false };
    const NOTHING: Batch = Batch { arm: false, read: false };

    #[test]
    fn the_list_written_or_renamed_into_its_folder_reads_it() {
        let list = Some("recently-used.xbel");
        assert_eq!(asks(1, ReadFlags::MOVED_TO, list), READ, "renamed over it, as GTK writes it");
        assert_eq!(asks(1, ReadFlags::CLOSE_WRITE, list), READ, "written in place");
        let temporary = Some("recently-used.xbel.7GQ4X2");
        assert_eq!(asks(1, ReadFlags::CLOSE_WRITE, temporary), NOTHING, "GTK's temporary file");
        assert_eq!(asks(1, ReadFlags::MOVED_TO, Some("other.xbel")), NOTHING, "another file");
    }

    #[test]
    fn a_folder_taken_off_the_path_or_made_above_sets_the_watches_again() {
        for gone in [ReadFlags::DELETE_SELF, ReadFlags::MOVE_SELF, ReadFlags::IGNORED] {
            assert_eq!(asks(1, gone, None), ARM, "the list's folder: {gone:?}");
            assert_eq!(asks(2, gone, None), ARM, "the folder above: {gone:?}");
        }
        assert_eq!(asks(1, ReadFlags::UNMOUNT, None), ARM, "unmounted");
        assert_eq!(asks(2, ReadFlags::CREATE | ReadFlags::ISDIR, Some("share")), ARM, "made");
        assert_eq!(asks(2, ReadFlags::MOVED_TO | ReadFlags::ISDIR, Some("share")), ARM, "renamed");
        assert_eq!(asks(2, ReadFlags::CREATE, Some("sharer")), NOTHING, "another name above");
        assert_eq!(asks(2, ReadFlags::MOVED_TO, Some("recently-used.xbel")), NOTHING, "not here");
    }

    #[test]
    fn the_overflow_sets_the_watches_again_and_a_watch_no_longer_held_asks_nothing() {
        assert_eq!(asks(-1, ReadFlags::QUEUE_OVERFLOW, None), ARM, "events were lost");
        assert_eq!(asks(7, ReadFlags::IGNORED, None), NOTHING, "a removed watch's last event");
        let list = Some("recently-used.xbel");
        assert_eq!(asks(7, ReadFlags::MOVED_TO, list), NOTHING, "a moved folder's event");
    }

    #[test]
    fn a_root_holds_the_plain_paths_whose_components_start_with_its_own() {
        let documents = [PathBuf::from("/home/sam/Documents/")];
        let held = |path| holds(&documents, Path::new(path));
        assert!(held("/home/sam/Documents/a.txt"), "a file under it");
        assert!(held("/home/sam/Documents/./old//a.txt"), "`.` and `//` change no component");
        assert!(!held("/home/sam/Documents2/a.txt"), "a folder whose name only starts with it");
        assert!(!held("/home/sam/Documents/../.ssh/id_ed25519"), "`..` leaves it");
        assert!(!held("/home/sam/Documents/x/../a.txt"), "nor resolved where it stays");
        assert!(!held("home/sam/Documents/a.txt"), "a relative path");
        // The empty root's components, none, start every path's.
        let unplain = ["", "home/sam", "/home/sam/Music/.."].map(PathBuf::from);
        for path in ["/home/sam/.ssh/id_ed25519", "/home/sam/Music/a.flac", "/home/sam/a.txt"] {
            assert!(!holds(&unplain, Path::new(path)), "a root that is not plain holds nothing");
        }
    }

    #[test]
    fn a_folder_that_may_not_be_read_is_refused_and_any_other_failure_is_io() {
        assert_eq!(
            error(Errno::ACCESS),
            FileError::Refused { what: WATCHING, reason: "not readable" },
            "no folder on the list's path may be read"
        );
        assert_eq!(
            error(Errno::NOSPC),
            FileError::Io { what: WATCHING, detail: Errno::NOSPC.to_string() },
            "the user's inotify watches used up, with the system's text"
        );
    }
}
