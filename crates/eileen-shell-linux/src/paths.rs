//! [`LinuxPathProbe`]: `eileen-platform`'s `PathProbe` on Linux (decision D86; docs/LINUX.md
//! section 5), every OS read of the runtime's path classification.
//!
//! The trait's paths are strings as Linux writes them, not as Windows does: absolute paths that
//! start with `/`, any other refused, with no drive, UNC or `\\?\` form. Each method that reads
//! the disk runs on a named thread within the caller's `Deadline`, and past it answers
//! `DeadlineExceeded` and leaves the read to that thread, since a path on an NFS or FUSE mount
//! can hang (`walks`): at most eight such threads at once, each read that reaches a mount's
//! file system in its turn on that mount, so a hung mount keeps one thread and the paths on
//! other mounts keep the rest.
//!
//! - `full_path` drops `.` and repeated slashes and keeps `..`, which POSIX applies after the
//!   link before it: `final_path` applies it. It reads no disk.
//! - `final_path` is the walk (`walk`), and `link_names` every name its final path has across
//!   the mounts of its file system (`mounts`): `Refused` for a file that is not a folder and has
//!   more than one hard link, which no call can list.
//! - `short_path` is `None` for every path the walk reaches whole, since Linux file systems
//!   keep no 8.3 names, `NotFound` for one with a missing part, and refuses what the walk
//!   refuses, as each method that opens a file does.
//!   `share` compares the host with this machine's names, as text: no Linux path has a host and
//!   a share.
//! - `shortcut_target` reads a desktop entry (`.desktop`), Linux's shortcut, where the trait's
//!   docs say a `.lnk` file (`entry`): what a `Link` or an `Application` entry names, as stored.
//!   The walk reaches it first, under the same rules, and only a regular file is read.
//! - `handler` takes an extension (`.py`) where the trait's docs say Windows' file associations:
//!   its MIME type from shared-mime-info's `globs2` files (`mime`), then the type's default
//!   application from the `mimeapps.list` files and that application's desktop entry
//!   (`handler`), as the desktop finds them; the program and the command line are `Exec`'s as
//!   stored. Each file is walked under the same rules, and only a regular one is read.
//!
//! # Traps
//!
//! - A thread a hung walk holds is left to it, eight at most, and a hung mount keeps one; while
//!   every thread is held, a call answers `DeadlineExceeded` at its deadline (`walks`' traps).

pub(crate) mod entry;
pub(crate) mod handler;
pub(crate) mod mime;
mod mounts;
mod walk;
mod walks;

use std::os::fd::OwnedFd;

use eileen_platform::{Deadline, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind};
use rustix::fs::{AtFlags, FileType, StatxFlags};

use crate::SysRoot;
pub use handler::XdgFolders;
use walk::{Tables, Walked, absolute, components, refused, rooted};
use walks::{Walking, Walks};

/// What `final_path` names when it passes its deadline.
const FINAL_PATH: &str = "final_path";
/// What `link_names` names when it passes its deadline.
const LINK_NAMES: &str = "link_names";
/// What `short_path` names when it passes its deadline.
const SHORT_PATH: &str = "short_path";
/// What `share` names when it passes its deadline.
const SHARE: &str = "share";
/// What `shortcut_target` names when it passes its deadline.
const SHORTCUT_TARGET: &str = "shortcut_target";
/// What `handler` names when it passes its deadline.
const HANDLER: &str = "handler";
/// A file that is not a folder and has more than one name.
const HARD_LINKS: &str = "a file with hard links, whose other names no call lists";
/// A path in a process's folder of `/proc`, which is never opened.
const PROCESS_FOLDER: &str = "a process's folder in /proc";

/// `eileen-platform`'s `PathProbe` on Linux, reading the mount table and this machine's name
/// under a [`SysRoot`], and file types' handlers under [`XdgFolders`]; every path it walks is a
/// real one, from `/`. A clone shares the probe's threads.
#[derive(Debug, Clone)]
pub struct LinuxPathProbe {
    root: SysRoot,
    folders: XdgFolders,
    walks: Walks,
}

impl LinuxPathProbe {
    /// A probe that reads `proc/self/mountinfo` and `proc/sys/kernel/hostname` under `root`,
    /// with no folders for handlers ([`XdgFolders::NONE`]).
    #[must_use]
    pub fn new(root: SysRoot) -> Self {
        Self { root, folders: XdgFolders::NONE, walks: Walks::default() }
    }

    /// The probe with `folders` for handlers.
    #[must_use]
    pub fn with_folders(self, folders: XdgFolders) -> Self {
        Self { folders, ..self }
    }

    /// The probe of this machine and this process's session ([`XdgFolders::from_env`]).
    #[must_use]
    pub fn system() -> Self {
        Self::new(SysRoot::system()).with_folders(XdgFolders::from_env())
    }

    /// Runs `read` on one of the probe's threads within `deadline` (`walks`), answering `call`'s
    /// deadline error past it.
    fn on_disk<T: Send + 'static>(
        &self,
        call: &'static str,
        deadline: Deadline,
        read: impl FnOnce(&SysRoot, &Walking) -> Result<T, PlatformError> + Send + 'static,
    ) -> Result<T, PlatformError> {
        let root = self.root.clone();
        self.walks.within(call, deadline, move |walking| read(&root, walking))
    }
}

/// The walk of `path` to a part that exists, as its descriptor (`O_PATH`), final path and mount
/// id: `NotFound` when part of it does not exist, `Refused` for a path in a process's folder of
/// `/proc`.
fn existing(
    path: &str,
    tables: &Tables,
    walking: &Walking,
) -> Result<(OwnedFd, String, u64), PlatformError> {
    match walk::walk(path, tables, walking)? {
        Walked::Opened { fd, name, mount, missing } if missing.is_empty() => Ok((fd, name, mount)),
        Walked::Opened { .. } => Err(PlatformError::NotFound { what: "path" }),
        Walked::Process(_) => Err(refused(PROCESS_FOLDER)),
    }
}

/// Whether the file the walk opened as `fd`, on the mount `mount`, is not a folder and has more
/// than one name, read in its turn on that mount: the link count is read anew, so a network
/// file system asks its server.
fn hard_linked(fd: &OwnedFd, mount: u64, walking: &Walking) -> Result<bool, PlatformError> {
    let flags = AtFlags::EMPTY_PATH | AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT;
    let stat = walking.on(mount, || {
        rustix::fs::statx(fd, "", flags, StatxFlags::TYPE | StatxFlags::NLINK).map_err(|errno| {
            PlatformError::Os { call: "statx", code: i64::from(errno.raw_os_error()) }
        })
    })?;
    let folder = FileType::from_raw_mode(stat.stx_mode.into()) == FileType::Directory;
    Ok(!folder && stat.stx_nlink > 1)
}

/// The text of the desktop entry the walk opened as `fd`, on the mount `mount`, read in its
/// turn on that mount (`entry::read`).
fn entry_text(fd: &OwnedFd, mount: u64, walking: &Walking) -> Result<String, PlatformError> {
    walking.on(mount, || entry::read(fd, "desktop entry"))
}

impl PathProbe for LinuxPathProbe {
    /// `path` with `.` and repeated slashes removed and `..` kept, as `/` and nothing else when
    /// nothing is left. Only an absolute path with no NUL is taken.
    fn full_path(&self, path: &str) -> Result<String, PlatformError> {
        absolute(path)?;
        Ok(rooted(components(path)))
    }

    fn final_path(&self, path: &str, deadline: Deadline) -> Result<FinalPath, PlatformError> {
        absolute(path)?;
        let path = path.to_owned();
        self.on_disk(FINAL_PATH, deadline, move |root, walking| {
            Ok(match walk::walk(&path, &Tables::read(root)?, walking)? {
                Walked::Opened { name, missing, .. } => FinalPath { existing: name, missing },
                Walked::Process(missing) => FinalPath { existing: "/".to_owned(), missing },
            })
        })
    }

    /// The names of the final path of `path`, which must exist: `NotFound` when part of it does
    /// not, and `Refused` for a file with hard links or a path in a process's folder of `/proc`.
    fn link_names(&self, path: &str, deadline: Deadline) -> Result<Vec<String>, PlatformError> {
        absolute(path)?;
        let path = path.to_owned();
        self.on_disk(LINK_NAMES, deadline, move |root, walking| {
            let tables = Tables::read(root)?;
            let (fd, name, mount) = existing(&path, &tables, walking)?;
            if hard_linked(&fd, mount, walking)? {
                return Err(refused(HARD_LINKS));
            }
            tables.names(mount, &name)
        })
    }

    /// `None` for a path the walk reaches whole, and for one in a process's folder of `/proc`,
    /// answered unopened: Linux file systems keep no short names. `NotFound` when part of it does
    /// not exist, as the trait asks of an existing path and as `link_names` answers. The walk
    /// refuses what it refuses for `final_path`, so a path off the allow-list is `Refused` here
    /// too, unopened.
    fn short_path(&self, path: &str, deadline: Deadline) -> Result<Option<String>, PlatformError> {
        absolute(path)?;
        let path = path.to_owned();
        self.on_disk(SHORT_PATH, deadline, move |root, walking| {
            match walk::walk(&path, &Tables::read(root)?, walking)? {
                Walked::Opened { missing, .. } if !missing.is_empty() => {
                    Err(PlatformError::NotFound { what: "path" })
                }
                Walked::Opened { .. } | Walked::Process(_) => Ok(None),
            }
        })
    }

    /// [`ShareKind::OtherShare`] when `host` names this machine (a loopback address, `localhost`
    /// or this machine's name in `proc/sys/kernel/hostname`, compared as text), else
    /// [`ShareKind::NotThisMachine`]; `Refused` when `proc/sys/kernel/hostname` cannot be read,
    /// so an unknown name never counts as another machine. Linux has no administrative drive
    /// shares.
    fn share(
        &self,
        host: &str,
        _share: &str,
        deadline: Deadline,
    ) -> Result<ShareKind, PlatformError> {
        let host = host.to_owned();
        self.on_disk(SHARE, deadline, move |root, _| {
            let own = root.read_trimmed(walk::HOSTNAME).ok_or(refused(mounts::NO_OWN_NAME))?;
            Ok(if mounts::names_this_machine(&host, &own) {
                ShareKind::OtherShare
            } else {
                ShareKind::NotThisMachine
            })
        })
    }

    /// What the desktop entry at `path` names, read as stored and never launched or resolved: a
    /// `Link` entry's `URL`, a `file:` URL as the path it names; an `Application` entry's
    /// program, the first argument of `Exec`; `None` for an entry that names no file. The walk
    /// reaches the file under `final_path`'s rules first: `NotFound` when part of `path` does not
    /// exist, and `Refused` for a file that is not a regular one, is longer than 1 MiB, is not a
    /// desktop entry, or names its file in a form a launcher could read otherwise.
    fn shortcut_target(
        &self,
        path: &str,
        deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        absolute(path)?;
        let path = path.to_owned();
        self.on_disk(SHORTCUT_TARGET, deadline, move |root, walking| {
            let (fd, _, mount) = existing(&path, &Tables::read(root)?, walking)?;
            entry::target(&entry_text(&fd, mount, walking)?)
        })
    }

    /// The default application of the MIME type a file whose name ends in `extension` (a `.`
    /// and a name, such as `.py` or `.tar.gz`) has by its name: its desktop entry's `Exec`
    /// program and `Exec` line, as stored, field codes and all (`/usr/bin/gedit`,
    /// `/usr/bin/gedit %U`). `None` when nothing is registered for the type or the types it is
    /// a subclass of; `Refused` for any other extension, and where the readers of the
    /// specifications read the answer otherwise (the `handler` and `mime` modules' Traps).
    fn handler(
        &self,
        extension: &str,
        deadline: Deadline,
    ) -> Result<Option<FileHandler>, PlatformError> {
        handler::extension(extension)?;
        let (extension, folders) = (extension.to_owned(), self.folders.clone());
        self.on_disk(HANDLER, deadline, move |root, walking| {
            handler::handler(&extension, &folders, &Tables::read(root)?, walking)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::Duration;

    use eileen_platform::{Deadline, PathProbe, PlatformError, ShareKind};
    use proptest::prelude::*;
    use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, StatxFlags};

    use super::handler::{file_kind, file_text};
    use super::walks::MAX_WALKS;
    use super::{LinuxPathProbe, XdgFolders, entry_text, hard_linked};
    use crate::SysRoot;

    /// The probe of this machine: the tests that read its disk read only what every test machine
    /// has.
    fn probe() -> LinuxPathProbe {
        LinuxPathProbe::system()
    }

    #[test]
    fn full_path_drops_dots_and_repeated_slashes_and_keeps_dot_dot() {
        let probe = probe();
        let full = |path| probe.full_path(path).unwrap();
        assert_eq!(full("/home//u/./job/"), "/home/u/job", "dots and slashes");
        assert_eq!(full("/home/u/job/l/../../x"), "/home/u/job/l/../../x", "`..` kept");
        assert_eq!(full("/"), "/", "the root");
        assert_eq!(full("//./"), "/", "nothing left but the root");
        let refused = |reason| Err(PlatformError::Refused { what: "path", reason });
        assert_eq!(probe.full_path("job/x"), refused("not an absolute path"), "relative");
        assert_eq!(probe.full_path(""), refused("not an absolute path"), "empty");
        assert_eq!(probe.full_path(r"C:\x"), refused("not an absolute path"), "a drive path");
        assert_eq!(probe.full_path("/a\0b"), refused("holds a NUL"), "a NUL");
    }

    #[test]
    fn a_read_held_past_the_deadline_answers_deadline_exceeded_and_is_left_to_its_thread() {
        let (release, released) = mpsc::sync_channel::<()>(0);
        let (ended, end) = mpsc::sync_channel(1);
        let held = probe().on_disk("final_path", SHORT, {
            move |_, _| {
                let _released = released.recv();
                let _ignored = ended.send(());
                Ok(())
            }
        });
        assert_eq!(held, Err(PlatformError::DeadlineExceeded { call: "final_path" }));
        drop(release);
        assert_eq!(end.recv(), Ok(()), "the read went on, and ended once released");
    }

    /// A deadline no walk here comes near, unless it is held.
    const LONG: Deadline = Deadline::after(Duration::from_secs(30));
    /// The deadline of a call that waits: it passes whatever its length.
    const SHORT: Deadline = Deadline::after(Duration::from_millis(20));
    /// This crate's folder, a real one that every test machine can walk.
    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    /// The id of the mount that holds `path`.
    fn mount_id(path: &str) -> u64 {
        rustix::fs::statx(CWD, path, AtFlags::empty(), StatxFlags::MNT_ID).unwrap().stx_mnt_id
    }

    /// The answer past `call`'s deadline.
    const fn past<T>(call: &'static str) -> Result<T, PlatformError> {
        Err(PlatformError::DeadlineExceeded { call })
    }

    /// A read on the mount `mount`, held on one of `probe`'s threads until the release drops, by
    /// a call with a deadline no thread's start comes near; it answers once the read has started.
    fn hold(
        probe: &LinuxPathProbe,
        mount: u64,
    ) -> (mpsc::SyncSender<()>, JoinHandle<Result<(), PlatformError>>) {
        let (release, released) = mpsc::sync_channel::<()>(0);
        let (to_test, started) = mpsc::sync_channel(1);
        let probe = probe.clone();
        let call = eileen_stdx::thread::spawn_named("held-call", move || {
            probe.on_disk("final_path", LONG, move |_, walking| {
                walking.on(mount, || {
                    let _ignored = to_test.send(());
                    let _released = released.recv();
                    Ok(())
                })
            })
        })
        .unwrap();
        started.recv().unwrap();
        (release, call)
    }

    #[test]
    fn a_walk_waits_in_its_turn_on_each_mount_it_reads_and_a_held_one_stalls_no_other() {
        let probe = probe();
        let walked = probe.final_path(CRATE, LONG);
        assert!(matches!(&walked, Ok(found) if found.missing.is_empty()), "{walked:?}");
        let (release, held) = hold(&probe, u64::MAX);
        assert_eq!(probe.final_path(CRATE, LONG), walked, "a mount it does not read is no stall");
        drop(release);
        assert_eq!(held.join().unwrap(), Ok(()));

        let (release, held) = hold(&probe, mount_id(CRATE));
        assert_eq!(probe.final_path(CRATE, SHORT), past("final_path"), "its last lookup waits");
        let process = probe.final_path("/proc/self/fd", LONG);
        assert!(matches!(&process, Ok(found) if found.existing == "/"), "reads no mount");
        // A clone with other folders shares the probe's threads and mounts.
        let data = XdgFolders { data_dirs: vec![CRATE.to_owned()], ..XdgFolders::NONE };
        let session = probe.clone().with_folders(data);
        assert_eq!(session.handler(".txt", SHORT), past("handler"), "so do handler's walks");
        drop(release);
        assert_eq!(held.join().unwrap(), Ok(()));
        assert_eq!(probe.final_path(CRATE, LONG), walked, "walked again once the read returns");
        assert_eq!(session.handler(".txt", LONG), Ok(None), "no MIME database in the crate");
    }

    #[test]
    fn the_reads_after_the_walk_wait_in_their_turn_on_the_files_mount() {
        let probe = probe();
        let mount = mount_id(CRATE);
        let opened = || rustix::fs::open(CRATE, OFlags::PATH | OFlags::CLOEXEC, Mode::empty());
        let (folder, file) = (opened().unwrap(), opened().unwrap());
        let (release, held) = hold(&probe, mount);
        let links = probe.on_disk("link_names", SHORT, move |_, w| hard_linked(&folder, mount, w));
        assert_eq!(links, past("link_names"), "the link count waits for the mount");
        let text = probe.on_disk("shortcut_target", SHORT, move |_, w| entry_text(&file, mount, w));
        assert_eq!(text, past("shortcut_target"), "and the entry's text");
        let (listed, kind) = (opened().unwrap(), opened().unwrap());
        let text = probe.on_disk("handler", SHORT, move |_, w| file_text(&listed, mount, w, "x"));
        assert_eq!(text, past("handler"), "and the text of a handler's file");
        let kind = probe.on_disk("handler", SHORT, move |_, w| file_kind(&kind, mount, w));
        assert_eq!(kind, past("handler"), "and its type and permissions");
        drop(release);
        assert_eq!(held.join().unwrap(), Ok(()));

        let folder = opened().unwrap();
        let links = probe.on_disk("link_names", LONG, move |_, w| hard_linked(&folder, mount, w));
        assert_eq!(links, Ok(false), "a folder's names are its own");
        let file = opened().unwrap();
        let text = probe.on_disk("shortcut_target", LONG, move |_, w| entry_text(&file, mount, w));
        assert!(matches!(text, Err(PlatformError::Refused { .. })), "no entry: {text:?}");
        let listed = opened().unwrap();
        let text = probe.on_disk("handler", LONG, move |_, w| file_text(&listed, mount, w, "x"));
        assert!(matches!(text, Err(PlatformError::Refused { what: "x", .. })), "{text:?}");
        let kind = opened().unwrap();
        let kind = probe.on_disk("handler", LONG, move |_, w| file_kind(&kind, mount, w));
        assert!(matches!(kind, Ok((FileType::Directory, _))), "a folder: {kind:?}");
    }

    #[test]
    fn every_method_that_reads_the_disk_takes_a_place_under_the_cap_its_clones_share() {
        let probe = probe();
        // Each held read runs on a clone of the probe, which shares its places.
        let held: Vec<_> = (0_u64..).take(MAX_WALKS).map(|mount| hold(&probe, mount)).collect();
        assert_eq!(probe.final_path(CRATE, SHORT), past("final_path"), "no place left");
        assert_eq!(probe.link_names(CRATE, SHORT), past("link_names"));
        assert_eq!(probe.shortcut_target(CRATE, SHORT), past("shortcut_target"));
        assert_eq!(probe.share("localhost", "x", SHORT), past("share"));
        assert_eq!(probe.short_path(CRATE, SHORT), past("short_path"), "it walks the path");
        assert_eq!(probe.handler(".txt", SHORT), past("handler"), "it walks the session's files");
        let refused =
            Err(PlatformError::Refused { what: "file type", reason: "not a `.` and a name" });
        assert_eq!(probe.handler("txt", SHORT), refused, "refused before it takes a place");
        assert_eq!(probe.full_path("/a/./b"), Ok("/a/b".to_owned()), "it reads no disk");

        for (release, call) in held {
            drop(release);
            assert_eq!(call.join().unwrap(), Ok(()));
        }
        assert_eq!(probe.share("localhost", "x", LONG), Ok(ShareKind::OtherShare), "a place anew");
    }

    /// `short_path` of an absolute path walks the disk, so `it::paths` checks it over a tree of
    /// its own; a relative one is refused before any read, as an extension that is not a `.`
    /// and a name is by `handler`.
    #[test]
    fn short_path_refuses_a_relative_path_and_a_probe_with_no_folders_has_no_handlers() {
        let probe = probe();
        let soon = Deadline::after(Duration::from_secs(5));
        let relative = Err(PlatformError::Refused { what: "path", reason: "not an absolute path" });
        assert_eq!(probe.short_path("x", soon), relative, "a relative path is refused");
        let bare = LinuxPathProbe::new(SysRoot::system());
        assert_eq!(bare.handler(".txt", soon), Ok(None), "nothing registered");
        let reason = "not a `.` and a name";
        for extension in ["txt", ".", "", "./x", ".a/b", ".a\0b"] {
            let refused = Err(PlatformError::Refused { what: "file type", reason });
            assert_eq!(probe.handler(extension, soon), refused, "{extension:?}");
        }
        let long = format!(".{}", "x".repeat(255));
        assert!(probe.handler(&long, soon).is_err(), "longer than a file name");
    }

    /// An absolute path of names, `.`, `..` and empty components.
    fn written_path() -> impl Strategy<Value = String> {
        let part = prop_oneof![
            Just(String::new()),
            Just(".".to_owned()),
            Just("..".to_owned()),
            "[a-z.]{1,6}",
            "[^/\0]{1,4}",
        ];
        prop::collection::vec(part, 0..12).prop_map(|parts| format!("/{}", parts.join("/")))
    }

    proptest! {
        #[test]
        fn full_path_keeps_every_name_and_dot_dot_in_order(path in written_path()) {
            let full = probe().full_path(&path).unwrap();
            let kept: Vec<&str> =
                path.split('/').filter(|name| !name.is_empty() && *name != ".").collect();
            let answered: Vec<&str> = full.split('/').filter(|name| !name.is_empty()).collect();
            prop_assert_eq!(&answered, &kept, "only `.` and empty components go");
            prop_assert!(full.starts_with('/'), "absolute");
            prop_assert!(full == "/" || !full.ends_with('/'), "no trailing slash");
            prop_assert!(!full.contains("//"), "no repeated slash");
        }

        #[test]
        fn full_path_is_its_own_full_path(path in written_path()) {
            let probe = probe();
            let full = probe.full_path(&path).unwrap();
            prop_assert_eq!(probe.full_path(&full).unwrap(), full);
        }

        #[test]
        fn full_path_refuses_every_relative_path(path in "[^/][^\0]{0,20}") {
            prop_assert!(probe().full_path(&path).is_err());
        }
    }
}
