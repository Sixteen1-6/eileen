//! The supervisor's only unsafe code on macOS, all in libSystem: the `setsid` each child makes
//! between fork and exec ([`own_session`]), libproc for what the kernel
//! records of a process and its sockets, `getsockopt` for the process at the other end of a Unix socket,
//! `confstr` for the user's cache folder, `sysctl` for the id of this boot, how many processes a
//! coalition has had, and the access control list of an open file. Every function here is safe to
//! call; each unsafe block holds one call and says why its preconditions hold.
//!
//! The kernel fills whole records, which are read as 8-byte words ([`Record`]) and taken apart
//! by offset in safe code. The offsets are those of `<sys/proc_info.h>` on a 64-bit Mac, and of
//! `struct proc_uniqidentifierinfo` in XNU's `bsd/sys/proc_info_private.h`, whose own comment
//! calls it API. A record of another size is an error, so a changed layout refuses.

use std::ffi::{CStr, OsString, c_char, c_void};
use std::io;
use std::mem::size_of;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::os::fd::{AsFd, AsRawFd as _};
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::Command;

// From libproc.h, unistd.h, sys/socket.h, sys/sysctl.h and sys/acl.h, and the coalition call from
// XNU's libsyscall/wrappers/coalition.c. `pid_t`, `int` and `acl_type_t` are 32 bits; an `acl_t`
// is a pointer to an object only these calls look into.
unsafe extern "C" {
    fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut c_void, size: i32) -> i32;
    fn proc_pidfdinfo(pid: i32, fd: i32, flavor: i32, buffer: *mut c_void, size: i32) -> i32;
    fn proc_listallpids(buffer: *mut c_void, size: i32) -> i32;
    fn proc_pidpath(pid: i32, buffer: *mut c_void, size: u32) -> i32;
    fn getsockopt(socket: i32, level: i32, name: i32, value: *mut c_void, length: *mut u32) -> i32;
    fn confstr(name: i32, buffer: *mut c_char, size: usize) -> usize;
    fn sysctlbyname(
        name: *const c_char,
        value: *mut c_void,
        size: *mut usize,
        new: *const c_void,
        new_size: usize,
    ) -> i32;
    fn coalition_info_resource_usage(coalition: u64, usage: *mut c_void, size: usize) -> i32;
    fn acl_get_fd_np(fd: i32, kind: u32) -> *mut c_void;
    fn acl_init(count: i32) -> *mut c_void;
    fn acl_set_fd_np(fd: i32, acl: *mut c_void, kind: u32) -> i32;
    fn acl_free(object: *mut c_void) -> i32;
}

/// `PROC_PIDLISTFDS`: a `struct proc_fdinfo` for each open file, for its own user's.
const LIST_FDS: i32 = 1;
/// `PROC_PIDTBSDINFO`: `struct proc_bsdinfo`, given only for the caller's own user's processes.
const BSD_INFO: i32 = 3;
/// `PROC_PIDREGIONPATHINFO`: `struct proc_regionwithpathinfo`, for its own user's too.
const REGION_PATH_INFO: i32 = 8;
/// `PROC_PIDT_SHORTBSDINFO`: `struct proc_bsdshortinfo`, for any process.
const SHORT_BSD_INFO: i32 = 13;
/// `PROC_PIDCOALITIONINFO`: `struct proc_pidcoalitioninfo`, for any process.
const COALITIONS: i32 = 20;
/// `PROC_PIDFDSOCKETINFO`: `struct socket_fdinfo`.
const SOCKET_INFO: i32 = 3;
/// `PROX_FDTYPE_SOCKET`.
const SOCKET: u64 = 2;
/// `SOCKINFO_TCP`.
const TCP: u32 = 2;
/// `INI_IPV4`: the socket's addresses are IPv4, which an IPv6 socket's can be too.
const IPV4: u32 = 1;
/// The most entries read into one list: more than the 99999 process ids macOS has, and more
/// than the files it lets one process open.
const LIST_MOST: usize = 1 << 18;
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
/// The id the kernel draws at each boot, as text.
const BOOT_SESSION: &CStr = c"kern.bootsessionuuid";
/// How long that text is, as any UUID's.
const UUID_LENGTH: usize = 36;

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

/// Makes the child of `command` lead a session of its own, which makes it the leader of a new
/// process group with no controlling terminal: it cannot open `/dev/tty`, and so cannot type into
/// the terminal of the run that started it with `TIOCSTI`. The command must not also ask for a
/// process group of its own (`process_group`), which std sets before this runs and which makes
/// the `setsid` fail.
pub(crate) fn own_session(command: &mut Command) {
    let setup = || -> io::Result<()> {
        rustix::process::setsid()?;
        Ok(())
    };
    // SAFETY: `setup` runs in the forked child before exec, where only async-signal-safe work
    // is sound. It makes one call, setsid, which POSIX lists as async-signal-safe, and turns a
    // failure into an `io::Error` from its raw code; it allocates nothing and takes no lock.
    unsafe { command.pre_exec(setup) };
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

/// The record `flavor` of process `pid`, and with `arg` 1, where the flavor takes it, of one
/// that has exited and is not yet reaped.
fn info<const WORDS: usize>(pid: u32, flavor: i32, arg: u64) -> io::Result<Record<WORDS>> {
    let pid = pid_t(pid)?;
    let mut words = [0_u64; WORDS];
    let size = i32::try_from(size_of_val(&words)).map_err(io::Error::other)?;
    // SAFETY: `words` is writable for `size` bytes, any bytes are valid `u64`s, and the kernel
    // checks the id and the flavor itself.
    let filled = unsafe { proc_pidinfo(pid, flavor, arg, words.as_mut_ptr().cast(), size) };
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
    /// The number of its parent at its fork, or of the parent it had at its last exec.
    pub(crate) parent: u64,
    /// The version of its parent's id at its fork, which nothing changes after. 0 before macOS
    /// 15.4, which did not record it.
    pub(crate) parent_version: u32,
}

/// Which process has the id `pid` now. An exited one is `ESRCH`, reaped or not.
pub(crate) fn kin(pid: u32) -> io::Result<Kin> {
    kin_of(pid, 0)
}

/// [`kin`] of a child of this process that has not been reaped, whether it has exited or not.
pub(crate) fn unreaped_kin(child: u32) -> io::Result<Kin> {
    kin_of(child, 1)
}

fn kin_of(pid: u32, arg: u64) -> io::Result<Kin> {
    // struct proc_uniqidentifierinfo, 56 bytes.
    let record: Record<7> = info(pid, UNIQUE_IDS, arg)?;
    Ok(Kin {
        unique: record.u64_at(16),
        version: record.u32_at(32),
        parent: record.u64_at(24),
        parent_version: record.u32_at(36),
    })
}

/// Whether `error` says that no process, or no coalition, has the id asked about.
pub(crate) fn is_gone(error: &io::Error) -> bool {
    error.raw_os_error() == Some(rustix::io::Errno::SRCH.raw_os_error())
}

/// The id of process `pid`'s parent now.
pub(crate) fn parent(pid: u32) -> io::Result<u32> {
    // struct proc_bsdshortinfo, 64 bytes.
    let record: Record<8> = info(pid, SHORT_BSD_INFO, 0)?;
    Ok(record.u32_at(4))
}

/// The resource coalition process `pid` was started in: the kernel's group for one app or
/// service and all it starts.
pub(crate) fn coalition(pid: u32) -> io::Result<u64> {
    // struct proc_pidcoalitioninfo, 40 bytes.
    let record: Record<5> = info(pid, COALITIONS, 0)?;
    Ok(record.u64_at(0))
}

/// How many processes `coalition` has had, and how many of them have ended, counted at one
/// moment: the kernel counts one in as its fork makes it and out as its last thread ends, before
/// it is reaped. An exec adds one to each. None and none once the coalition is gone.
pub(crate) fn had_and_ended(coalition: u64) -> io::Result<(u64, u64)> {
    // The first two fields of struct coalition_resource_usage. The kernel fills what is asked for.
    let mut counts = [0_u64; 2];
    // SAFETY: `counts` is writable for the size given, any bytes are valid `u64`s, and the kernel
    // checks the id itself.
    let result = unsafe {
        coalition_info_resource_usage(coalition, counts.as_mut_ptr().cast(), size_of_val(&counts))
    };
    let [had, ended] = counts;
    if result == 0 {
        return Ok((had, ended));
    }
    let error = io::Error::last_os_error();
    if is_gone(&error) { Ok((0, 0)) } else { Err(error) }
}

/// The id of this boot: no other has it, and sleep does not change it.
pub(crate) fn boot_session() -> io::Result<String> {
    // The text and the NUL after it.
    let mut text = vec![0_u8; UUID_LENGTH + 1];
    let mut size = text.len();
    // SAFETY: the name is a C string, `text` is writable for `size` bytes, `size` is a separate
    // writable value, and a null new value of no length sets nothing.
    let result = unsafe {
        let (value, none) = (text.as_mut_ptr().cast(), std::ptr::null());
        sysctlbyname(BOOT_SESSION.as_ptr(), value, &raw mut size, none, 0)
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    text.truncate(UUID_LENGTH);
    let is_id = text.iter().all(|byte| byte.is_ascii_hexdigit() || *byte == b'-');
    let id = String::from_utf8(text).ok().filter(|_| is_id);
    id.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "a boot with no id"))
}

/// A list that `fill` writes into the buffer it is given, saying how many entries. The kernel
/// cuts a list to the buffer without saying so, so a full buffer is read again into a larger one.
fn list<T: Clone + Default>(
    mut fill: impl FnMut(&mut [T]) -> io::Result<usize>,
) -> io::Result<Vec<T>> {
    let mut entries = vec![T::default(); 1024];
    loop {
        let filled = fill(&mut entries)?;
        if filled < entries.len() {
            entries.truncate(filled);
            return Ok(entries);
        }
        if entries.len() >= LIST_MOST {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "a list longer than any"));
        }
        entries.resize(entries.len() * 4, T::default());
    }
}

/// The ids of every process.
pub(crate) fn pids() -> io::Result<Vec<u32>> {
    list(|ids: &mut [u32]| {
        let size = i32::try_from(size_of_val(ids)).map_err(io::Error::other)?;
        // SAFETY: `ids` is writable for `size` bytes, and any bytes are valid `u32`s.
        let count = unsafe { proc_listallpids(ids.as_mut_ptr().cast(), size) };
        if count <= 0 {
            return Err(io::Error::last_os_error());
        }
        usize::try_from(count).map_err(io::Error::other)
    })
}

/// The descriptors of the user's process `pid` that are sockets.
pub(crate) fn sockets(pid: u32) -> io::Result<Vec<i32>> {
    let id = pid_t(pid)?;
    // struct proc_fdinfo, 8 bytes: the descriptor, then its type.
    let files = list(|files: &mut [u64]| {
        let size = i32::try_from(size_of_val(files)).map_err(io::Error::other)?;
        // SAFETY: `files` is writable for `size` bytes, any bytes are valid `u64`s, and the
        // kernel checks the id itself.
        let filled = unsafe { proc_pidinfo(id, LIST_FDS, 0, files.as_mut_ptr().cast(), size) };
        if filled <= 0 {
            // A process with no file open gives 0 and no error, one that may not be read 0 too,
            // so ask what tells them apart.
            return owner(pid).map(|_one_of_ours| 0);
        }
        Ok(usize::try_from(filled).map_err(io::Error::other)? / size_of::<u64>())
    })?;
    let sockets = files.into_iter().filter(|file| file >> 32 == SOCKET);
    Ok(sockets.filter_map(|file| i32::try_from(file & 0xffff_ffff).ok()).collect())
}

/// The two ends of a TCP socket with IPv4 addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TcpSocket {
    /// The end that holds it.
    pub(crate) own: SocketAddrV4,
    /// The end it is connected to: port 0 for a listener.
    pub(crate) other: SocketAddrV4,
}

/// The ends of the socket the user's process `pid` has at `fd`, or `None` when it is not a TCP
/// socket with IPv4 addresses.
pub(crate) fn tcp_socket(pid: u32, fd: i32) -> io::Result<Option<TcpSocket>> {
    let pid = pid_t(pid)?;
    // struct socket_fdinfo, 792 bytes.
    let mut words = [0_u64; 99];
    let size = i32::try_from(size_of_val(&words)).map_err(io::Error::other)?;
    // SAFETY: `words` is writable for `size` bytes, any bytes are valid `u64`s, and the kernel
    // checks the id and the descriptor itself.
    let filled = unsafe { proc_pidfdinfo(pid, fd, SOCKET_INFO, words.as_mut_ptr().cast(), size) };
    let record = whole(filled, words).map(Record)?;
    if record.u32_at(256) != TCP || record.u32_at(288) & IPV4 == 0 {
        return Ok(None);
    }
    // A port and an address are in network order; an IPv4 address is the last four bytes of the
    // field that could hold an IPv6 one.
    let end = |address: usize, port: usize| {
        let [high, low, ..] = record.u32_at(port).to_le_bytes();
        let address = Ipv4Addr::from(record.u32_at(address + 12).to_le_bytes());
        SocketAddrV4::new(address, u16::from_be_bytes([high, low]))
    };
    Ok(Some(TcpSocket { own: end(312, 268), other: end(296, 264) }))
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
    let record: Record<17> = info(pid, BSD_INFO, 0)?;
    Ok(Owner {
        users: [record.u32_at(20), record.u32_at(28), record.u32_at(36)],
        started: record.u64_at(120).saturating_mul(1_000_000).saturating_add(record.u64_at(128)),
    })
}

/// The device and inode of the file at the lowest mapping of the user's process `pid`. It is its
/// executable's, since nothing maps below a 64-bit program's own image, unless the process has
/// mapped another file over that itself.
pub(crate) fn running_file(pid: u32) -> io::Result<(u32, u64)> {
    // struct proc_regionwithpathinfo, 1272 bytes.
    let record: Record<159> = info(pid, REGION_PATH_INFO, 0)?;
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
/// and finds by the user; or the folder in it that `DIRHELPER_USER_DIR_SUFFIX` names, which it
/// makes too.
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
