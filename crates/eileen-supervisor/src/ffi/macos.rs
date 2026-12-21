//! The supervisor's only unsafe code on macOS, all in libSystem: libproc for what the kernel
//! records of a process, `getsockopt` for the process at the other end of a Unix socket,
//! `confstr` for the user's cache folder, and the access control list of an open file. Every
//! function here is safe to call; each unsafe block holds one call and says why its
//! preconditions hold.
//!
//! The kernel fills whole records, which are read as 8-byte words ([`Record`]) and taken apart
//! by offset in safe code. The offsets are those of `<sys/proc_info.h>` on a 64-bit Mac, and of
//! `struct proc_uniqidentifierinfo` in XNU's `bsd/sys/proc_info_private.h`, whose own comment
//! calls it API. A record of another size is an error, so a changed layout refuses.

use std::ffi::{OsString, c_char, c_void};
use std::io;
use std::mem::size_of;
use std::os::fd::{AsFd, AsRawFd as _};
use std::os::unix::ffi::OsStringExt as _;
use std::path::PathBuf;

// From libproc.h, unistd.h, sys/socket.h and sys/acl.h. `pid_t`, `int` and `acl_type_t` are 32
// bits; an `acl_t` is a pointer to an object only these calls look into.
unsafe extern "C" {
    fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut c_void, size: i32) -> i32;
    fn proc_pidpath(pid: i32, buffer: *mut c_void, size: u32) -> i32;
    fn getsockopt(socket: i32, level: i32, name: i32, value: *mut c_void, length: *mut u32) -> i32;
    fn confstr(name: i32, buffer: *mut c_char, size: usize) -> usize;
    fn acl_get_fd_np(fd: i32, kind: u32) -> *mut c_void;
    fn acl_init(count: i32) -> *mut c_void;
    fn acl_set_fd_np(fd: i32, acl: *mut c_void, kind: u32) -> i32;
    fn acl_free(object: *mut c_void) -> i32;
}

/// `PROC_PIDTBSDINFO`: `struct proc_bsdinfo`, given only for the caller's own user's processes.
const BSD_INFO: i32 = 3;
/// `PROC_PIDREGIONPATHINFO`: `struct proc_regionwithpathinfo`, for its own user's too.
const REGION_PATH_INFO: i32 = 8;
/// `PROC_PIDUNIQIDENTIFIERINFO`: `struct proc_uniqidentifierinfo`, for any process.
const UNIQUE_IDS: i32 = 17;
/// `PROC_PIDPATHINFO_MAXSIZE`: the longest path `proc_pidpath` gives.
const PATH_MOST: usize = 4096;
/// `SOL_LOCAL`: the options of a Unix socket.
const SOL_LOCAL: i32 = 0;
/// `LOCAL_PEERTOKEN`: the audit token of the process at the other end.
const PEER_TOKEN: i32 = 6;
/// `_CS_DARWIN_USER_CACHE_DIR`.
const USER_CACHE_DIR: i32 = 65_538;
/// `ACL_TYPE_EXTENDED`: the only kind of access control list macOS keeps.
const EXTENDED: u32 = 0x100;

/// A record the kernel filled, as 8-byte words, the largest alignment any of them has.
struct Record<const WORDS: usize>([u64; WORDS]);

impl<const WORDS: usize> Record<WORDS> {
    /// The 8-byte field at byte `offset`, a multiple of 8.
    fn u64_at(&self, offset: usize) -> u64 {
        self.0.get(offset / 8).copied().unwrap_or_default()
    }

    /// The 4-byte field at byte `offset`, a multiple of 4. Every Mac is little-endian.
    fn u32_at(&self, offset: usize) -> u32 {
        let word = self.u64_at(offset);
        let half = if offset.is_multiple_of(8) { word } else { word >> 32 };
        u32::try_from(half & 0xffff_ffff).unwrap_or_default()
    }
}

/// An id as the kernel's `pid_t`, or `ESRCH` for one no process can have.
fn pid_t(pid: u32) -> io::Result<i32> {
    i32::try_from(pid)
        .map_err(|_| io::Error::from_raw_os_error(rustix::io::Errno::SRCH.raw_os_error()))
}

/// The answer to a libproc call that fills a record of `size` bytes: `filled` is how many it
/// wrote, or 0 with `errno` set.
fn whole<T>(filled: i32, record: T) -> io::Result<T> {
    if filled <= 0 {
        return Err(io::Error::last_os_error());
    }
    if usize::try_from(filled) == Ok(size_of::<T>()) {
        Ok(record)
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidData, "a kernel record of another size"))
    }
}

/// The record `flavor` of process `pid`.
fn info<const WORDS: usize>(pid: u32, flavor: i32) -> io::Result<Record<WORDS>> {
    let pid = pid_t(pid)?;
    let mut words = [0_u64; WORDS];
    let size = i32::try_from(size_of_val(&words)).map_err(io::Error::other)?;
    // SAFETY: `words` is writable for `size` bytes, any bytes are valid `u64`s, and the kernel
    // checks the id and the flavor itself.
    let filled = unsafe { proc_pidinfo(pid, flavor, 0, words.as_mut_ptr().cast(), size) };
    whole(filled, words).map(Record)
}

/// Which process has an id, in numbers the kernel never gives another: `unique` counts every
/// process since the boot, and `version` every fork and exec, so the two together name one
/// process while it runs one program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Kin {
    /// Its number, kept for its whole life.
    pub(crate) unique: u64,
    /// The version of its id, which an exec changes.
    pub(crate) version: u32,
}

/// Which process has the id `pid` now. An exited one is `ESRCH`, reaped or not.
pub(crate) fn kin(pid: u32) -> io::Result<Kin> {
    // struct proc_uniqidentifierinfo, 56 bytes.
    let record: Record<7> = info(pid, UNIQUE_IDS)?;
    Ok(Kin { unique: record.u64_at(16), version: record.u32_at(32) })
}

/// Whose a process is, and when it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Owner {
    /// Its effective, real and saved user ids.
    pub(crate) users: [u32; 3],
    /// Its start on the wall clock, in microseconds since 1970: its fork's, which an exec keeps.
    pub(crate) started: u64,
}

/// Whose the process `pid` is. Another user's is `EPERM`, and an exited one `ESRCH`.
pub(crate) fn owner(pid: u32) -> io::Result<Owner> {
    // struct proc_bsdinfo, 136 bytes.
    let record: Record<17> = info(pid, BSD_INFO)?;
    Ok(Owner {
        users: [record.u32_at(20), record.u32_at(28), record.u32_at(36)],
        started: record.u64_at(120).saturating_mul(1_000_000).saturating_add(record.u64_at(128)),
    })
}

/// The device and inode of the file at the lowest mapping of the user's process `pid`: its
/// executable's, since nothing maps below a 64-bit program's own image.
pub(crate) fn running_file(pid: u32) -> io::Result<(u32, u64)> {
    // struct proc_regionwithpathinfo, 1272 bytes.
    let record: Record<159> = info(pid, REGION_PATH_INFO)?;
    Ok((record.u32_at(96), record.u64_at(104)))
}

/// The path of the file process `pid` runs, as the kernel finds it now: `ENOENT` when nothing
/// is at it any more.
pub(crate) fn image_path(pid: u32) -> io::Result<OsString> {
    let pid = pid_t(pid)?;
    let mut path = vec![0_u8; PATH_MOST];
    let size = u32::try_from(path.len()).map_err(io::Error::other)?;
    // SAFETY: `path` is writable for `size` bytes, which any path the kernel gives fits.
    let length = unsafe { proc_pidpath(pid, path.as_mut_ptr().cast(), size) };
    if length <= 0 {
        return Err(io::Error::last_os_error());
    }
    path.truncate(usize::try_from(length).map_err(io::Error::other)?);
    Ok(OsString::from_vec(path))
}

/// The process at the other end of the connected Unix socket `socket`: its id, and that id's
/// version ([`Kin::version`]). It is the last process that used that end, and an error once no
/// process has the end open.
pub(crate) fn peer(socket: impl AsFd) -> io::Result<(u32, u32)> {
    // audit_token_t: eight 32-bit words, of which 5 is the id and 7 its version.
    let mut token = [0_u32; 8];
    let mut length = u32::try_from(size_of_val(&token)).map_err(io::Error::other)?;
    let socket = socket.as_fd().as_raw_fd();
    // SAFETY: `token` is writable for `length` bytes, `length` is a separate writable value,
    // and `socket` is open for the call, which borrows it.
    let result = unsafe {
        getsockopt(socket, SOL_LOCAL, PEER_TOKEN, token.as_mut_ptr().cast(), &raw mut length)
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let [.., pid, _session, version] = token;
    if usize::try_from(length) == Ok(size_of_val(&token)) && pid != 0 {
        Ok((pid, version))
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidData, "not an audit token"))
    }
}

/// The user's own cache folder, `/var/folders/<..>/<..>/C`, which macOS makes with mode 0700
/// and finds by the user, not through the environment.
pub(crate) fn user_cache_dir() -> io::Result<PathBuf> {
    let mut path = vec![0_u8; PATH_MOST];
    // SAFETY: `path` is writable for the length given.
    let length = unsafe { confstr(USER_CACHE_DIR, path.as_mut_ptr().cast(), path.len()) };
    // The length counts the terminating NUL, and 0 is an error.
    let end = length.checked_sub(1).ok_or_else(io::Error::last_os_error)?;
    if end >= path.len() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "a path longer than any"));
    }
    path.truncate(end);
    Ok(OsString::from_vec(path).into())
}

/// Whether the open file `file` has an access control list, which grants or denies whatever
/// its mode says.
pub(crate) fn has_acl(file: impl AsFd) -> io::Result<bool> {
    // SAFETY: the descriptor is open for the call, which borrows it.
    let acl = unsafe { acl_get_fd_np(file.as_fd().as_raw_fd(), EXTENDED) };
    if acl.is_null() {
        let error = io::Error::last_os_error();
        return if error.kind() == io::ErrorKind::NotFound { Ok(false) } else { Err(error) };
    }
    free_acl(acl);
    Ok(true)
}

/// Takes every entry from the access control list of the open file `file`.
pub(crate) fn clear_acl(file: impl AsFd) -> io::Result<()> {
    // SAFETY: it allocates an empty list, or answers null.
    let empty = unsafe { acl_init(0) };
    if empty.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor is open for the call, which borrows it, and `empty` is the list
    // `acl_init` gave, not yet freed.
    let set = unsafe { acl_set_fd_np(file.as_fd().as_raw_fd(), empty, EXTENDED) };
    let result = if set == 0 { Ok(()) } else { Err(io::Error::last_os_error()) };
    free_acl(empty);
    result
}

/// Frees a list one of the calls above gave, which nothing uses after.
fn free_acl(acl: *mut c_void) {
    // SAFETY: both callers pass a list they were given, once, as the last use of it.
    let _freed = unsafe { acl_free(acl) };
}
