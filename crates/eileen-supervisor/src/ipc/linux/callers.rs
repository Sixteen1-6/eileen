//! The caller checks on Linux (LINUX.md section 5): the process at the other end opened once as
//! its `/proc/<pid>` folder, with every fact read through that descriptor, and token files
//! written whole with mode 0600. Through rustix's safe calls, with no unsafe code.
//!
//! A `/proc/<pid>` descriptor names the process it was opened on and no other: once that
//! process is reaped, every read through it fails, even when another process has its number by
//! then. What it cannot say is whether the process it opened is the one that connected, since
//! `SO_PEERCRED` gives a number; so [`Peer::open`] refuses a process that started after the
//! connection's moment, as Windows does.

use std::ffi::OsString;
use std::io::{self, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

use rustix::fs::{AtFlags, Mode, OFlags};
use rustix::io::Errno;

use super::stat::{self, Stat};
use super::{Moment, lineage, os};
use crate::ipc::{IpcError, Jobs, PeerFacts};

/// The most of a `stat` the checks read: the kernel's line is a few hundred bytes, and the
/// process's name in it at most 64.
const STAT_MOST: u64 = 4096;

/// 100 ns steps in a second: a [`Moment`]'s unit.
const STEPS_PER_SECOND: u64 = 10_000_000;

/// A process, open as its `/proc/<pid>` folder.
#[derive(Debug)]
pub(in crate::ipc) struct Peer {
    pid: u32,
    folder: OwnedFd,
}

impl Peer {
    /// [`Peer::hold`], and refuses the process when it is not the user's, not dumpable, or its
    /// main thread has exited (a zombie among them), or when it started after `since`. The
    /// kernel gives the files in the folder of a process that is not dumpable, or whose leader
    /// has no memory map, to root, though the folder itself stays its user's, so the owner of
    /// its `stat` says all three.
    pub(in crate::ipc) fn open(pid: u32, since: Moment) -> Result<Self, IpcError> {
        let peer = Self::hold(pid)?;
        let (stat, owner) = peer.read_stat()?;
        if owner != rustix::process::geteuid().as_raw() {
            return Err(IpcError::PeerGone {
                pid,
                source: io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "the process is another user's, not dumpable, or its main thread has \
                     exited, so it cannot be checked",
                ),
            });
        }
        if started(stat.start) > since.as_filetime() {
            return Err(IpcError::PeerTooNew { pid });
        }
        Ok(peer)
    }

    /// Opens `/proc/<pid>`, whosever process it is, as a process's parents can be another user's
    /// (`lineage`).
    pub(super) fn hold(pid: u32) -> Result<Self, IpcError> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let folder = rustix::fs::open(format!("/proc/{pid}"), flags, Mode::empty())
            .map_err(|errno| IpcError::PeerGone { pid, source: errno.into() })?;
        Ok(Self { pid, folder })
    }

    /// Its process id.
    pub(super) const fn pid(&self) -> u32 {
        self.pid
    }

    /// Its `stat`, read through the folder: [`IpcError::PeerGone`] once the process is reaped.
    pub(super) fn stat(&self) -> Result<Stat, IpcError> {
        self.read_stat().map(|(stat, _owner)| stat)
    }

    /// Whether it is in this process's own PID namespace. `false` too when that cannot be read:
    /// the process is gone, or is one whose `exe` could not be read either.
    pub(super) fn shares_pid_namespace(&self) -> bool {
        let ours = rustix::fs::readlink("/proc/self/ns/pid", Vec::new());
        let its = rustix::fs::readlinkat(&self.folder, "ns/pid", Vec::new());
        ours.is_ok() && ours == its
    }

    /// Its `stat` and the user id that owns the file.
    fn read_stat(&self) -> Result<(Stat, u32), IpcError> {
        let gone = |source| IpcError::PeerGone { pid: self.pid, source };
        let flags = OFlags::RDONLY | OFlags::CLOEXEC;
        let file = rustix::fs::openat(&self.folder, "stat", flags, Mode::empty())
            .map_err(|errno| gone(errno.into()))?;
        let owner = rustix::fs::fstat(&file).map_err(os("fstat"))?.st_uid;
        let mut text = Vec::new();
        std::fs::File::from(file).take(STAT_MOST).read_to_end(&mut text).map_err(gone)?;
        let stat = stat::parse(&text).ok_or_else(|| IpcError::Os {
            call: "/proc/<pid>/stat",
            source: io::Error::new(io::ErrorKind::InvalidData, "not a stat line"),
        })?;
        Ok((stat, owner))
    }

    /// The path its `exe` link names, when that path still names the file the process runs:
    /// `None` for a process with no executable to name (a zombie, or one whose main thread has
    /// exited since it was opened, which [`Peer::open`] refuses), a path that is not UTF-8, and
    /// a file removed or replaced since it started, whose link reads `<path> (deleted)` or
    /// names another file now. Both `statat` calls reach the executable's own file system, so
    /// they block for as long as it does, as a FUSE mount whose daemon is stopped does.
    pub(in crate::ipc) fn image(&self) -> Result<Option<String>, IpcError> {
        let link = match rustix::fs::readlinkat(&self.folder, "exe", Vec::new()) {
            Ok(link) => link,
            // A process that is gone is that, whatever the link's read answered.
            Err(errno) => {
                self.stat()?;
                return if errno == Errno::NOENT { Ok(None) } else { Err(os("readlinkat")(errno)) };
            }
        };
        let Ok(path) = link.into_string() else { return Ok(None) };
        let file = |stat: rustix::fs::Stat| (stat.st_dev, stat.st_ino);
        let running = rustix::fs::statat(&self.folder, "exe", AtFlags::empty()).map(file);
        let named = rustix::fs::statat(rustix::fs::CWD, path.as_str(), AtFlags::empty()).map(file);
        Ok((running.is_ok() && running == named).then_some(path))
    }

    /// Its image and the key of the job it descends from (`lineage`). The registry is read
    /// before the process's parents, so a child that enters meanwhile is unknown, not outside.
    pub(in crate::ipc) fn facts(&self, jobs: &Jobs) -> Result<PeerFacts, IpcError> {
        let image = self.image()?;
        let (keys, leaders): (Vec<_>, Vec<_>) = jobs.snapshot().into_iter().unzip();
        let found = lineage::leader_of(self, &leaders)?;
        let key = found.and_then(|leader| keys.get(leader).copied().flatten());
        Ok(PeerFacts { image, jobs: Vec::from_iter(key), in_any_job: found.is_some() })
    }
}

/// When a process that started `ticks` clock ticks after boot started, as a [`Moment`]'s file
/// time: the wall clock now less the time since then on the boot clock. The wall clock is read
/// first, so the answer errs early, toward passing the peer, by the time between the reads;
/// ticks are whole, so a process that started within a tick after `since` passes too.
fn started(ticks: u64) -> u64 {
    let wall = Moment::now().as_filetime();
    let boot = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    let boot = u64::try_from(boot.tv_sec)
        .unwrap_or(0)
        .saturating_mul(STEPS_PER_SECOND)
        .saturating_add(u64::try_from(boot.tv_nsec).unwrap_or(0) / 100);
    filetime_of(ticks, rustix::param::clock_ticks_per_second(), boot, wall)
}

/// [`started`] with the clocks read: `ticks` at `per_second`, against `boot` and `wall` now,
/// both in 100 ns steps.
fn filetime_of(ticks: u64, per_second: u64, boot: u64, wall: u64) -> u64 {
    let steps = u128::from(ticks) * u128::from(STEPS_PER_SECOND) / u128::from(per_second.max(1));
    let since_start = boot.saturating_sub(u64::try_from(steps).unwrap_or(u64::MAX));
    wall.saturating_sub(since_start)
}

/// Writes `bytes` to a new file of mode 0600 beside `path`, synced, and renames it over `path`.
/// The file is made with `O_EXCL` and `O_NOFOLLOW`, so it is never an existing file or a link
/// another process put there, and its mode is set again once it is made, so the umask takes
/// nothing from it, and an ACL it takes from the folder's default one grants nothing past the
/// mode, whose group bits are that ACL's mask. It also gets the sticky bit,
/// which the XDG Base Directory specification gives a file in the runtime folder that must not
/// be cleaned up. The folder is not checked: a token belongs in a folder only the user can
/// write, which the caller makes.
pub(in crate::ipc) fn write_user_only(path: &Path, bytes: &[u8]) -> Result<(), IpcError> {
    let bad = || IpcError::Os {
        call: "write_user_only",
        source: io::Error::new(io::ErrorKind::InvalidInput, "the path names no file in a folder"),
    };
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return Err(bad()) };
    let folder = if folder.as_os_str().is_empty() { Path::new(".") } else { folder };
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let folder = rustix::fs::open(folder, flags, Mode::empty()).map_err(os("open"))?;
    let mut temporary = OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".{}.{}.tmp", std::process::id(), Moment::now().as_filetime()));
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mode = Mode::RUSR | Mode::WUSR;
    let file =
        rustix::fs::openat(&folder, temporary.as_bytes(), flags, mode).map_err(os("openat"))?;
    let written =
        rustix::fs::fchmod(&file, mode | Mode::SVTX).map_err(os("fchmod")).and_then(|()| {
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
/// ACL, the Linux form of a DACL that grants only the user.
#[cfg(test)]
pub(in crate::ipc) fn file_grants_only_user(path: &Path) -> Result<bool, IpcError> {
    let stat = rustix::fs::lstat(path).map_err(os("lstat"))?;
    let mut acl = [0_u8; 64];
    let no_acl = match rustix::fs::lgetxattr(path, "system.posix_acl_access", &mut acl[..]) {
        Err(Errno::NODATA | Errno::NOTSUP) => true,
        // An ACL too long for the buffer is still an ACL.
        Ok(_) | Err(Errno::RANGE) => false,
        Err(errno) => return Err(os("lgetxattr")(errno)),
    };
    let only_user = !Mode::from_raw_mode(stat.st_mode).intersects(Mode::RWXG | Mode::RWXO);
    Ok(no_acl && only_user && stat.st_uid == rustix::process::geteuid().as_raw())
}

#[cfg(test)]
mod tests {
    use super::filetime_of;

    #[test]
    fn a_start_on_the_boot_clock_becomes_a_wall_moment() {
        // Booted 1000 s ago by the boot clock, at wall time 5000 s, both in 100 ns steps.
        let (boot, wall) = (1_000 * 10_000_000, 5_000 * 10_000_000);
        assert_eq!(filetime_of(0, 100, boot, wall), 4_000 * 10_000_000, "a start at boot");
        assert_eq!(filetime_of(25_050, 100, boot, wall), 42_505_000_000, "250.5 s after boot");
        assert_eq!(filetime_of(250, 1_000, boot, wall), 40_002_500_000, "ticks at 1000 Hz");
        assert_eq!(filetime_of(u64::MAX, 100, boot, wall), wall, "a start past now is now");
        assert_eq!(filetime_of(0, 0, boot, 10), 0, "no tick rate and no wall time saturate");
    }
}
