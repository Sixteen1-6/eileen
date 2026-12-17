//! [`LinuxPathProbe`]: `eileen-platform`'s `PathProbe` on Linux (decision D86; docs/LINUX.md
//! section 5), every OS read of the runtime's path classification.
//!
//! The trait's paths are strings as Linux writes them, not as Windows does: absolute paths that
//! start with `/`, any other refused, with no drive, UNC or `\\?\` form. Each method that reads
//! the disk runs on a named thread (`eileen_dbus_linux::bounded`) within the caller's
//! `Deadline`, and past it answers `DeadlineExceeded` and leaves the read to that thread, since a
//! path on an NFS or FUSE mount can hang.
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
//! - A thread a hung walk holds is left to it, and nothing caps how many: each call starts one.

mod entry;
mod handler;
mod mime;
mod mounts;
mod walk;

use std::os::fd::OwnedFd;

use eileen_dbus_linux::bounded;
use eileen_platform::{Deadline, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind};
use rustix::fs::{AtFlags, FileType, StatxFlags};

use crate::SysRoot;
pub use handler::XdgFolders;
use walk::{Tables, Walked, absolute, components, refused, rooted};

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
/// real one, from `/`.
#[derive(Debug, Clone)]
pub struct LinuxPathProbe {
    root: SysRoot,
    folders: XdgFolders,
}

impl LinuxPathProbe {
    /// A probe that reads `proc/self/mountinfo` and `proc/sys/kernel/hostname` under `root`,
    /// with no folders for handlers ([`XdgFolders::NONE`]).
    #[must_use]
    pub const fn new(root: SysRoot) -> Self {
        Self { root, folders: XdgFolders::NONE }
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

    /// Runs `read` on a named thread within `deadline`, answering `call`'s deadline error past it.
    fn on_disk<T: Send + 'static>(
        &self,
        call: &'static str,
        deadline: Deadline,
        read: impl FnOnce(&SysRoot) -> Result<T, PlatformError> + Send + 'static,
    ) -> Result<T, PlatformError> {
        let root = self.root.clone();
        bounded::within(call, deadline, None, move || read(&root))?
    }
}

/// The walk of `path` to a part that exists, as its descriptor (`O_PATH`), final path and mount
/// id: `NotFound` when part of it does not exist, `Refused` for a path in a process's folder of
/// `/proc`.
fn existing(path: &str, tables: &Tables) -> Result<(OwnedFd, String, u64), PlatformError> {
    match walk::walk(path, tables)? {
        Walked::Opened { fd, name, mount, missing } if missing.is_empty() => Ok((fd, name, mount)),
        Walked::Opened { .. } => Err(PlatformError::NotFound { what: "path" }),
        Walked::Process(_) => Err(refused(PROCESS_FOLDER)),
    }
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
        self.on_disk(FINAL_PATH, deadline, move |root| {
            Ok(match walk::walk(&path, &Tables::read(root)?)? {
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
        self.on_disk(LINK_NAMES, deadline, move |root| {
            let tables = Tables::read(root)?;
            let (fd, name, mount) = existing(&path, &tables)?;
            let flags = AtFlags::EMPTY_PATH | AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT;
            let stat = rustix::fs::statx(&fd, "", flags, StatxFlags::TYPE | StatxFlags::NLINK)
                .map_err(|errno| PlatformError::Os {
                    call: "statx",
                    code: i64::from(errno.raw_os_error()),
                })?;
            let folder = FileType::from_raw_mode(stat.stx_mode.into()) == FileType::Directory;
            if !folder && stat.stx_nlink > 1 {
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
        self.on_disk(SHORT_PATH, deadline, move |root| {
            match walk::walk(&path, &Tables::read(root)?)? {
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
        self.on_disk(SHARE, deadline, move |root| {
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
        self.on_disk(SHORTCUT_TARGET, deadline, move |root| {
            let (fd, _, _) = existing(&path, &Tables::read(root)?)?;
            entry::target(&entry::read(&fd, "desktop entry")?)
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
        self.on_disk(HANDLER, deadline, move |root| {
            handler::handler(&extension, &folders, &Tables::read(root)?)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use eileen_platform::{Deadline, PathProbe, PlatformError};
    use proptest::prelude::*;

    use super::LinuxPathProbe;
    use crate::SysRoot;

    /// A probe whose root no test reads.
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
        let held = probe().on_disk("final_path", Deadline::after(Duration::from_millis(20)), {
            move |_| {
                let _released = released.recv();
                let _ignored = ended.send(());
                Ok(())
            }
        });
        assert_eq!(held, Err(PlatformError::DeadlineExceeded { call: "final_path" }));
        drop(release);
        assert_eq!(end.recv(), Ok(()), "the read went on, and ended once released");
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
