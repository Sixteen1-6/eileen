//! The caller checks on macOS (MACOS.md section 5): the process at the other end, pinned by the
//! two numbers the kernel never gives another process or program ([`Kin`]), and token files
//! written whole with mode 0600 and no access control list.
//!
//! macOS has no descriptor that names a process, as Windows' handle and Linux's `/proc/<pid>`
//! folder do, so every fact is read by process id and then the pin is read again: a process
//! that ended, or ran another program, while it was being read is refused, whoever has its id
//! by then.

use std::ffi::OsString;
use std::io::{self, Write as _};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use rustix::fs::{AtFlags, Mode, OFlags};

use super::lineage::{Darwin, Run, leader_of};
use super::{Leader, Moment, cache_dir, os, runs, started};
use crate::ffi::{self, Kin};
use crate::ipc::{IpcError, JobKey, Jobs, PeerFacts};

/// A process, pinned.
#[derive(Debug)]
pub(in crate::ipc) struct Peer {
    pid: u32,
    kin: Kin,
}

impl Peer {
    /// Pins process `pid`, and refuses it when any of its user ids is not the effective user's,
    /// when it has exited, when it started after `since`, and, for a moment that carries the
    /// version of a pipe's other end, when it is not that process or runs another program now.
    pub(in crate::ipc) fn open(pid: u32, since: Moment) -> Result<Self, IpcError> {
        let gone = |source| IpcError::PeerGone { pid, source };
        let refused = |why| gone(io::Error::new(io::ErrorKind::PermissionDenied, why));
        let peer = Self { pid, kin: ffi::kin(pid).map_err(gone)? };
        let owner = ffi::owner(pid).map_err(gone)?;
        // The owner was read by the id alone: it is this process's while the pin holds.
        peer.still()?;
        let user = rustix::process::geteuid().as_raw();
        if owner.users != [user; 3] {
            return Err(refused("the process is another user's, or runs with another's rights"));
        }
        let Moment(at, version) = since;
        if started(owner.started) > at {
            return Err(IpcError::PeerTooNew { pid });
        }
        if version.is_some_and(|version| version != peer.kin.version) {
            return Err(refused("the process is not running the program that connected"));
        }
        Ok(peer)
    }

    /// [`IpcError::PeerGone`] unless the process pinned still runs the program it ran then.
    fn still(&self) -> Result<(), IpcError> {
        let gone = |source| IpcError::PeerGone { pid: self.pid, source };
        if ffi::kin(self.pid).map_err(gone)? == self.kin {
            return Ok(());
        }
        let why = "the process ended or ran another program while it was checked";
        Err(gone(io::Error::new(io::ErrorKind::NotFound, why)))
    }

    /// The path of the file it runs, when that file is still at the path: `None` for a path
    /// that is not UTF-8 and for a file removed or replaced since the process started. The
    /// `stat` reaches the executable's own file system, so it blocks for as long as it does.
    pub(in crate::ipc) fn image(&self) -> Result<Option<String>, IpcError> {
        let path = ffi::image_path(self.pid);
        let running = ffi::running_file(self.pid);
        self.still()?;
        let path = match path {
            Ok(path) => path,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(IpcError::Os { call: "proc_pidpath", source }),
        };
        let running =
            running.map_err(|source| IpcError::Os { call: "PROC_PIDREGIONPATHINFO", source })?;
        let named = rustix::fs::stat(Path::new(&path))
            .is_ok_and(|named| (named.st_dev.cast_unsigned(), named.st_ino) == running);
        Ok(if named { path.into_string().ok() } else { None })
    }

    /// Its image and the key of the registry's job it descends from.
    pub(in crate::ipc) fn facts(&self, jobs: &Jobs) -> Result<PeerFacts, IpcError> {
        self.facts_in(cache_dir(), jobs)
    }

    /// [`Peer::facts`] with the runs' marks in `cache_dir`. The registry is read before the
    /// process's parents, so a child that enters meanwhile is unknown, not outside.
    pub(in crate::ipc) fn facts_in(
        &self,
        cache_dir: Result<PathBuf, IpcError>,
        jobs: &Jobs,
    ) -> Result<PeerFacts, IpcError> {
        let image = self.image()?;
        let entries: Vec<(Option<JobKey>, Leader)> = jobs.snapshot();
        let leaders: Vec<Leader> = entries.iter().map(|&(_key, leader)| leader).collect();
        let us = Run::this()?;
        let marked = || runs::marked(&cache_dir?, us);
        let found = leader_of(&Darwin, us, &leaders, marked, self.pid, self.kin)?;
        let jobs = entries.into_iter().filter(|&(_key, leader)| Some(leader) == found);
        Ok(PeerFacts {
            image,
            jobs: jobs.filter_map(|(key, _leader)| key).collect(),
            in_any_job: found.is_some(),
        })
    }
}

/// Writes `bytes` to a new file of mode 0600 beside `path`, synced, and renames it over `path`.
/// The file is made with `O_EXCL` and `O_NOFOLLOW`, so it is never an existing file or a link
/// another process put there. A new file takes the inheritable entries of its folder's access
/// control list, which its mode does not bound, so its own list is emptied while it still holds
/// nothing. The folder is not checked: a token belongs in a folder only the user can write,
/// which the caller makes.
pub(in crate::ipc) fn write_user_only(path: &Path, bytes: &[u8]) -> Result<(), IpcError> {
    let bad = || IpcError::Os {
        call: "write_user_only",
        source: io::Error::new(io::ErrorKind::InvalidInput, "the path names no file in a folder"),
    };
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return Err(bad()) };
    let folder = if folder.as_os_str().is_empty() { Path::new(".") } else { folder };
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let folder = rustix::fs::open(folder, flags, Mode::empty()).map_err(os("open"))?;
    let mut temporary = OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".{}.{}.tmp", std::process::id(), Moment::now().as_filetime()));
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mode = Mode::RUSR | Mode::WUSR;
    let file =
        rustix::fs::openat(&folder, temporary.as_bytes(), flags, mode).map_err(os("openat"))?;
    let private = rustix::fs::fchmod(&file, mode).map_err(os("fchmod")).and_then(|()| {
        ffi::clear_acl(&file).map_err(|source| IpcError::Os { call: "acl_set_fd_np", source })
    });
    let written = private.and_then(|()| {
        let mut file = std::fs::File::from(file);
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|source| IpcError::Os { call: "write", source })
    });
    let renamed = written.and_then(|()| {
        rustix::fs::renameat(&folder, temporary.as_bytes(), &folder, name.as_bytes())
            .map_err(os("renameat"))
    });
    if renamed.is_err() {
        let _gone = rustix::fs::unlinkat(&folder, temporary.as_bytes(), AtFlags::empty());
    }
    renamed
}

/// Whether the file at `path` is the user's, with nothing for group or others and no access
/// control list, the macOS form of a DACL that grants only the user.
#[cfg(test)]
pub(in crate::ipc) fn file_grants_only_user(path: &Path) -> Result<bool, IpcError> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let file = rustix::fs::open(path, flags, Mode::empty()).map_err(os("open"))?;
    let stat = rustix::fs::fstat(&file).map_err(os("fstat"))?;
    let only_user = !Mode::from_raw_mode(stat.st_mode).intersects(Mode::RWXG | Mode::RWXO);
    let acl =
        ffi::has_acl(&file).map_err(|source| IpcError::Os { call: "acl_get_fd_np", source })?;
    Ok(!acl && only_user && stat.st_uid == rustix::process::geteuid().as_raw())
}
