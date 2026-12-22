//! The `ipc` types on Linux (LINUX.md section 5). The pipes are a stream Unix socket in
//! `eileen/` in the user's runtime folder ([`runtime_dir`]), over tokio's `UnixListener` and
//! `UnixStream`, with the folder and the socket made through rustix's safe calls. No unsafe
//! code. The caller checks are in `callers` ([`Peer`] on a `/proc/<pid>` descriptor,
//! [`write_user_only`]), `lineage` (the job a process descends from) and `diag`
//! ([`tcp_client_pid`] through `sock_diag`), over the parser of `/proc/<pid>/stat` in `stat`. Both
//! parse untrusted input, so the whole crate sees `stat` and `diag`: `crate::fuzz_entry` calls
//! their parsers for the fuzz targets `linux_proc_stat` and `linux_sock_diag`.
//!
//! The folder is opened once per call, without following a link, and its owner and mode are
//! checked on that descriptor; every later step names the socket through the same descriptor,
//! as `/proc/self/fd/<n>/<name>`, so a folder renamed or replaced after the check is not the one
//! used, and the address never depends on how deep the runtime folder is. Abstract sockets are
//! not used: their names have no permissions, so any user could take one first.
//!
//! A server holds its name with an exclusive `flock` on `<name>.lock` in the same folder, for as
//! long as it lives, so two servers that start at once cannot both bind: a socket's file alone
//! cannot say whether a server is between its `bind` and its `listen`. A pipe name holds no dot,
//! so no lock file is another pipe's socket. A server removes its lock file as it goes, while it
//! still holds the lock, and a server that locked a file checks that it is still the one at
//! `<name>.lock`, opening it again when it is not, so two servers never lock two different
//! files. The lock's descriptor closes on exec, so no child holds the name after its server.

use std::ffi::OsStr;
use std::io;
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll};

use rustix::fs::{AtFlags, FileType, FlockOperation, Mode, OFlags};
use rustix::io::Errno;
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{UnixListener, UnixStream};

use super::{Connection, IpcError, Moment, pipe_path};

mod callers;
pub(crate) mod diag;
mod lineage;
pub(crate) mod stat;

#[cfg(test)]
pub(super) use callers::file_grants_only_user;
pub(super) use callers::{Peer, write_user_only};
pub(super) use diag::tcp_client_pid;
pub(super) use lineage::adopt_orphans;

/// The folder in the user's runtime folder ([`runtime_dir`]) that holds Eileen's sockets.
const FOLDER: &str = "eileen";

/// The backlog a server's socket listens with, the one tokio's own `UnixListener::bind` sets.
const BACKLOG: i32 = 1024;

/// How many times a server opens `<name>.lock` before it gives up, each time because the file
/// it locked was removed by a server that went in the meantime.
const LOCK_TRIES: usize = 4;

/// The system's clock now, in Windows' file time units, as on every OS: `Moment::now` counts
/// the wall clock in 100 ns steps since 1601 everywhere, as `other.rs` reads it. A Linux
/// process's start is on the boot clock instead, which [`Peer::open`] bridges through the boot's
/// wall time (LINUX.md section 5).
pub(super) fn now() -> Moment {
    // 1601-01-01 to 1970-01-01, in 100 ns steps.
    const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;
    use eileen_stdx::clock::Clock as _;

    // Microseconds since 1970, from the real clock every crate reads.
    let micros = eileen_stdx::clock::system().wall().0;
    let since_epoch = u64::try_from(micros).unwrap_or(0).saturating_mul(10);
    Moment(UNIX_EPOCH_AS_FILETIME.saturating_add(since_epoch))
}

/// An OS error from rustix as the module's error for `call`.
fn os(call: &'static str) -> impl Fn(Errno) -> IpcError {
    move |errno| IpcError::Os { call, source: errno.into() }
}

/// [`IpcError::BadName`] for a name that is not one plain path component, by the rule every OS
/// shares, so nothing but a file in the folder can be named; then [`IpcError::NoRuntime`]
/// outside a tokio runtime, where tokio would panic as it joins the socket to the runtime.
fn ready(name: &str) -> Result<(), IpcError> {
    pipe_path(name)?;
    in_runtime()
}

/// [`IpcError::NoRuntime`] outside a tokio runtime.
fn in_runtime() -> Result<(), IpcError> {
    tokio::runtime::Handle::try_current().map(drop).map_err(|_none| IpcError::NoRuntime)
}

/// The user's runtime folder, which holds [`FOLDER`]: [`runtime_dir_of`] this process's
/// `XDG_RUNTIME_DIR` and effective user.
pub(crate) fn runtime_dir() -> PathBuf {
    let euid = rustix::process::geteuid().as_raw();
    runtime_dir_of(std::env::var_os("XDG_RUNTIME_DIR").as_deref(), euid)
}

/// The runtime folder for a value of `XDG_RUNTIME_DIR` and the effective user `euid`. An
/// absolute path is taken as it is. The XDG Base Directory specification ignores a relative
/// one and asks for a replacement when the variable is unset, so an unset, empty or relative
/// value gives `/run/user/<euid>`, the folder logind makes for the user's sessions in a
/// `/run/user` that only root can write, so no other user can make it first. Never a shared
/// folder such as `/tmp`, where another user could. [`Folder::open`] checks Eileen's folder in
/// it either way, so one that is not the user's alone is refused, and a missing runtime folder
/// fails closed: `bind` and `connect` answer [`IpcError::Os`] (`open`).
fn runtime_dir_of(value: Option<&OsStr>, euid: u32) -> PathBuf {
    match value.map(Path::new) {
        Some(dir) if dir.is_absolute() => dir.to_path_buf(),
        _ => PathBuf::from(format!("/run/user/{euid}")),
    }
}

/// Whether a folder with this owner and mode is the user's alone: owned by `euid`, with no
/// permission for group or others. An access ACL cannot widen that, since with one the group
/// bits are its mask, which bounds every named entry.
fn users_alone(owner: u32, mode: u32, euid: u32) -> bool {
    owner == euid && !Mode::from_raw_mode(mode).intersects(Mode::RWXG | Mode::RWXO)
}

/// A new stream socket that never blocks and closes on exec.
fn new_socket() -> Result<OwnedFd, Errno> {
    let flags = SocketFlags::NONBLOCK | SocketFlags::CLOEXEC;
    rustix::net::socket_with(AddressFamily::UNIX, SocketType::STREAM, flags, None)
}

/// The file that holds `name`'s lock.
fn lock_name(name: &str) -> String {
    format!("{name}.lock")
}

/// The lock that holds a name: the descriptor whose `flock` it is, which closes on exec, and
/// the device and inode of the lock file.
#[derive(Debug)]
struct NameLock {
    _fd: OwnedFd,
    file: (u64, u64),
}

/// The folder that holds the sockets, open, after its owner and mode were checked.
#[derive(Debug)]
struct Folder(OwnedFd);

impl Folder {
    /// Opens `<runtime_dir>/eileen`, first making it with mode 0700 when `make` is set and it is
    /// missing. Fails closed unless it is a folder, not a link to one, owned by the effective
    /// user with nothing for group or others: it is never repaired, since another user may
    /// have made it.
    fn open(runtime_dir: &Path, make: bool) -> Result<Self, IpcError> {
        let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let parent = rustix::fs::open(runtime_dir, flags, Mode::empty()).map_err(os("open"))?;
        if make {
            match rustix::fs::mkdirat(&parent, FOLDER, Mode::RWXU) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(errno) => return Err(os("mkdirat")(errno)),
            }
        }
        let folder = rustix::fs::openat(&parent, FOLDER, flags | OFlags::NOFOLLOW, Mode::empty())
            .map_err(os("openat"))?;
        let stat = rustix::fs::fstat(&folder).map_err(os("fstat"))?;
        if !users_alone(stat.st_uid, stat.st_mode, rustix::process::geteuid().as_raw()) {
            return Err(IpcError::Os {
                call: "fstat",
                source: io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "the sockets' folder is not the user's own with nothing for group or others",
                ),
            });
        }
        Ok(Self(folder))
    }

    /// The address of `name` in this folder, through the folder's descriptor. It holds at most
    /// 108 bytes, so a name that does not fit is `ENAMETOOLONG`, never cut.
    fn address(&self, name: &str) -> Result<SocketAddrUnix, Errno> {
        let fd = self.0.as_raw_fd();
        SocketAddrUnix::new(format!("/proc/self/fd/{fd}/{name}"))
    }

    /// The device and inode of the file at `name`, not following a link.
    fn file_id(&self, name: &str) -> Option<(u64, u64)> {
        let stat = rustix::fs::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
        Some((stat.st_dev, stat.st_ino))
    }

    /// Takes the lock that holds `name`: an exclusive `flock` on `<name>.lock`, made with mode
    /// 0600 when it is missing and opened without following a link. The lock lasts as long as
    /// the descriptor. A lock another server holds is [`IpcError::NameTaken`].
    fn lock(&self, name: &str) -> Result<NameLock, IpcError> {
        let flags =
            OFlags::RDONLY | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        self.lock_with(name, || {
            rustix::fs::openat(&self.0, lock_name(name), flags, Mode::RUSR | Mode::WUSR)
                .map_err(os("openat"))
        })
    }

    /// [`Folder::lock`] with `open` giving each descriptor of `<name>.lock`: it locks what
    /// `open` gives, up to [`LOCK_TRIES`] times, until the file it locked is still the one at
    /// the name, and answers [`IpcError::NameTaken`] after that.
    fn lock_with(
        &self,
        name: &str,
        mut open: impl FnMut() -> Result<OwnedFd, IpcError>,
    ) -> Result<NameLock, IpcError> {
        for _ in 0..LOCK_TRIES {
            if let Some(lock) = self.lock_opened(name, open()?)? {
                return Ok(lock);
            }
        }
        Err(IpcError::NameTaken { name: name.to_owned() })
    }

    /// Locks `fd`, opened at `<name>.lock`, and answers the lock when that file is still the one
    /// at `<name>.lock`. A server removes its lock file before its lock goes, so a file locked
    /// after that holds no name, and `None` says to open the name's file again.
    fn lock_opened(&self, name: &str, fd: OwnedFd) -> Result<Option<NameLock>, IpcError> {
        match rustix::fs::flock(&fd, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(Errno::WOULDBLOCK) => return Err(IpcError::NameTaken { name: name.to_owned() }),
            Err(errno) => return Err(os("flock")(errno)),
        }
        let stat = rustix::fs::fstat(&fd).map_err(os("fstat"))?;
        let file = (stat.st_dev, stat.st_ino);
        Ok((self.file_id(&lock_name(name)) == Some(file)).then_some(NameLock { _fd: fd, file }))
    }

    /// Removes `name`'s lock file while `lock` still holds it, so the next server makes a new
    /// one, and one that locked this file after it goes opens the name's file again.
    fn unlock(&self, name: &str, lock: &NameLock) {
        self.remove_if_same(&lock_name(name), lock.file);
    }

    /// Takes `name`'s lock, then binds a new socket at `name`, and answers both. A failed bind
    /// removes the lock file again.
    fn bind(&self, name: &str) -> Result<(NameLock, OwnedFd), IpcError> {
        let address = self.address(name).map_err(os("bind"))?;
        let lock = self.lock(name)?;
        match self.bind_locked(name, &address) {
            Ok(socket) => Ok((lock, socket)),
            Err(error) => {
                self.unlock(name, &lock);
                Err(error)
            }
        }
    }

    /// Binds a new socket at `name`, whose lock is held. With the lock held no other server is
    /// binding, so a socket already there is stale when a connect to it is refused, which says
    /// nothing listens, as a server that crashed leaves it; that one is replaced. Anything else
    /// holds the name: a file of another type, a socket another program listens on, and a
    /// socket bound again before the second bind.
    fn bind_locked(&self, name: &str, address: &SocketAddrUnix) -> Result<OwnedFd, IpcError> {
        let socket = new_socket().map_err(os("socket"))?;
        match rustix::net::bind(&socket, address) {
            Ok(()) => return Ok(socket),
            Err(Errno::ADDRINUSE) => {}
            Err(errno) => return Err(os("bind")(errno)),
        }
        if !self.is_stale(name, address) {
            return Err(IpcError::NameTaken { name: name.to_owned() });
        }
        match rustix::fs::unlinkat(&self.0, name, AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => {}
            Err(errno) => return Err(os("unlinkat")(errno)),
        }
        match rustix::net::bind(&socket, address) {
            Ok(()) => Ok(socket),
            Err(Errno::ADDRINUSE) => Err(IpcError::NameTaken { name: name.to_owned() }),
            Err(errno) => Err(os("bind")(errno)),
        }
    }

    /// Whether the file at `name` is a socket nothing listens on. A connect to a file that is
    /// not a socket is refused too, so the file's type is read first. The connect never
    /// waits: a listener takes it or its full backlog answers `EAGAIN`, and both hold the name.
    fn is_stale(&self, name: &str, address: &SocketAddrUnix) -> bool {
        let socket = rustix::fs::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::Socket);
        socket
            && new_socket()
                .is_ok_and(|probe| rustix::net::connect(&probe, address) == Err(Errno::CONNREFUSED))
    }

    /// Removes the file at `name` when it is still the one with the id `file`, so a server
    /// never removes a socket another process put at its name.
    fn remove_if_same(&self, name: &str, file: (u64, u64)) {
        if self.file_id(name) == Some(file) {
            let _gone = rustix::fs::unlinkat(&self.0, name, AtFlags::empty());
        }
    }
}

/// Whether an accept failed for want of a descriptor or of kernel memory, which leaves the
/// client in the backlog for the next call: the incident Windows raises for an instance it
/// cannot make.
fn out_of_descriptors(error: &io::Error) -> bool {
    Errno::from_io_error(error)
        .is_some_and(|e| matches!(e, Errno::MFILE | Errno::NFILE | Errno::NOBUFS | Errno::NOMEM))
}

#[derive(Debug)]
pub(super) struct Server {
    name: String,
    folder: Folder,
    listener: UnixListener,
    /// The process that called `listen`, which the kernel gives each client as the server.
    pid: u32,
    /// The device and inode of the socket's file, which the drop removes.
    file: (u64, u64),
    /// The lock that holds the name. Its descriptor closes after the drop has removed the
    /// socket's file and the lock file, so no other server binds before that.
    lock: NameLock,
}

impl Server {
    pub(super) fn bind(name: &str, backlog: Option<i32>) -> Result<Self, IpcError> {
        ready(name)?;
        Self::bind_in(&runtime_dir(), name, backlog)
    }

    /// [`Server::bind`] in `runtime_dir`'s `eileen` folder.
    pub(super) fn bind_in(
        runtime_dir: &Path,
        name: &str,
        backlog: Option<i32>,
    ) -> Result<Self, IpcError> {
        ready(name)?;
        let folder = Folder::open(runtime_dir, true)?;
        let (lock, socket) = folder.bind(name)?;
        let Some(file) = folder.file_id(name) else {
            folder.unlock(name, &lock);
            return Err(IpcError::NameTaken { name: name.to_owned() });
        };
        let listener = rustix::net::listen(&socket, backlog.unwrap_or(BACKLOG))
            .map_err(os("listen"))
            .and_then(|()| {
                UnixListener::from_std(socket.into())
                    .map_err(|source| IpcError::Os { call: "epoll_ctl", source })
            });
        match listener {
            Ok(listener) => Ok(Self {
                name: name.to_owned(),
                folder,
                listener,
                pid: std::process::id(),
                file,
                lock,
            }),
            Err(error) => {
                folder.remove_if_same(name, file);
                folder.unlock(name, &lock);
                Err(error)
            }
        }
    }

    pub(super) async fn accept(&mut self) -> Result<Conn, IpcError> {
        match self.listener.accept().await {
            Ok((stream, _address)) => {
                Ok(Conn { stream, end: End::Server { pid: self.pid }, since: Moment::now() })
            }
            Err(source) if out_of_descriptors(&source) => {
                Err(IpcError::NextInstance { name: self.name.clone(), call: "accept4", source })
            }
            Err(source) => Err(IpcError::Os { call: "accept4", source }),
        }
    }
}

impl Drop for Server {
    /// Removes the socket's file, as a pipe goes with its last handle, so a later client finds
    /// no server rather than a stale file, then the lock file, before the lock's descriptor
    /// closes.
    fn drop(&mut self) {
        self.folder.remove_if_same(&self.name, self.file);
        self.folder.unlock(&self.name, &self.lock);
    }
}

/// Which end of the socket a connection holds, with the process id of that end.
#[derive(Debug)]
enum End {
    /// The server's: the process that called `listen`.
    Server { pid: u32 },
    /// The client's: this process, which called `connect`.
    Client { pid: u32 },
}

#[derive(Debug)]
pub(super) struct Conn {
    stream: UnixStream,
    end: End,
    since: Moment,
}

impl Conn {
    pub(super) fn connect(name: &str) -> Result<Self, IpcError> {
        ready(name)?;
        Self::connect_in(&runtime_dir(), name)
    }

    /// [`Conn::connect`] to a socket in `runtime_dir`'s `eileen` folder. A missing `eileen`
    /// folder, a missing file and a socket nothing listens on are [`IpcError::NoServer`], as a
    /// core that has not started yet leaves them; a missing `runtime_dir` is [`IpcError::Os`]
    /// (`open`), as at `bind`, since no server can be there; a full backlog is
    /// [`IpcError::Busy`]. A folder that is not the user's alone is refused as it is at `bind`,
    /// so no client reaches a socket another user could have made.
    pub(super) fn connect_in(runtime_dir: &Path, name: &str) -> Result<Self, IpcError> {
        ready(name)?;
        let no_server = || IpcError::NoServer { name: name.to_owned() };
        let folder = match Folder::open(runtime_dir, false) {
            Err(IpcError::Os { call: "openat", source })
                if source.kind() == io::ErrorKind::NotFound =>
            {
                return Err(no_server());
            }
            other => other?,
        };
        let address = folder.address(name).map_err(os("connect"))?;
        let socket = new_socket().map_err(os("socket"))?;
        match rustix::net::connect(&socket, &address) {
            Ok(()) => {}
            Err(Errno::NOENT | Errno::CONNREFUSED) => return Err(no_server()),
            Err(Errno::AGAIN) => return Err(IpcError::Busy { name: name.to_owned() }),
            Err(errno) => return Err(os("connect")(errno)),
        }
        let since = Moment::now();
        let stream = UnixStream::from_std(socket.into())
            .map_err(|source| IpcError::Os { call: "epoll_ctl", source })?;
        Ok(Self { stream, end: End::Client { pid: std::process::id() }, since })
    }

    /// The process id of the other end, as the kernel recorded it (`SO_PEERCRED`): the client's
    /// at its `connect`, the server's at its `listen`.
    fn peer_pid(&self) -> Result<u32, IpcError> {
        let cred = self
            .stream
            .peer_cred()
            .map_err(|source| IpcError::Os { call: "SO_PEERCRED", source })?;
        peer_pid(cred.pid())
    }
}

/// A peer's process id from `SO_PEERCRED`. The kernel gives 0 for a process in another PID
/// namespace, whose number here names no process, so that is an error, never an id.
fn peer_pid(pid: Option<i32>) -> Result<u32, IpcError> {
    pid.and_then(|pid| u32::try_from(pid).ok()).filter(|&pid| pid != 0).ok_or_else(|| {
        IpcError::Os {
            call: "SO_PEERCRED",
            source: io::Error::other("the peer's process is in another PID namespace"),
        }
    })
}

impl Connection for Conn {
    fn client_pid(&self) -> Result<u32, IpcError> {
        match self.end {
            End::Client { pid } => Ok(pid),
            End::Server { .. } => self.peer_pid(),
        }
    }

    fn server_pid(&self) -> Result<u32, IpcError> {
        match self.end {
            End::Server { pid } => Ok(pid),
            End::Client { .. } => self.peer_pid(),
        }
    }

    fn since(&self) -> Moment {
        self.since
    }
}

impl AsyncRead for Conn {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Conn {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().stream).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::{Path, PathBuf};

    use rustix::fs::{AtFlags, Mode, OFlags};

    use super::{Folder, IpcError, peer_pid, runtime_dir_of, users_alone};

    /// A runtime folder for one test, removed however the test ends.
    struct Runtime(PathBuf);

    impl Runtime {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("eileen-supervisor-{}-{name}", std::process::id()));
            let _ignored = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Runtime {
        fn drop(&mut self) {
            let _ignored = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_lock_file_removed_after_its_open_is_opened_again() {
        let runtime = Runtime::new("ipc-relock");
        let folder = Folder::open(&runtime.0, true).unwrap();
        let first = folder.lock("name").unwrap();
        // A second server opens the lock file while the first holds it, and the first goes.
        let flags = OFlags::RDONLY | OFlags::CLOEXEC;
        let late = rustix::fs::openat(&folder.0, "name.lock", flags, Mode::empty()).unwrap();
        let removed = folder.file_id("name.lock");
        // A copy keeps the removed file open, so its inode is not given to the next file.
        let _kept = late.try_clone().unwrap();
        folder.unlock("name", &first);
        drop(first);
        // Its first open gave `late`, whose file is gone from the name; every later one opens
        // the name's file as `lock` does.
        let mut late = Some(late);
        let mut opens = 0;
        let next = folder.lock_with("name", || {
            opens += 1;
            match late.take() {
                Some(fd) => Ok(fd),
                None => Ok(rustix::fs::openat(
                    &folder.0,
                    "name.lock",
                    flags | OFlags::CREATE,
                    Mode::RUSR | Mode::WUSR,
                )
                .unwrap()),
            }
        });
        let next =
            next.expect("the file it first locked is no longer the name's, so it tries again");
        assert_eq!(opens, 2, "it opened the name's file a second time");
        assert_ne!(Some(next.file), removed, "and holds the new file, not the removed one");
        assert_eq!(folder.file_id("name.lock"), Some(next.file), "the one now at the name");
    }

    #[test]
    fn a_lock_file_removed_after_every_open_is_name_taken_after_four_tries() {
        let runtime = Runtime::new("ipc-relock-gives-up");
        let folder = Folder::open(&runtime.0, true).unwrap();
        // Each open gives a lock file that is removed from the name before its `flock`.
        let mut opens = 0;
        let gone = folder.lock_with("name", || {
            opens += 1;
            let flags = OFlags::RDONLY | OFlags::CREATE | OFlags::CLOEXEC;
            let fd =
                rustix::fs::openat(&folder.0, "name.lock", flags, Mode::RUSR | Mode::WUSR).unwrap();
            rustix::fs::unlinkat(&folder.0, "name.lock", AtFlags::empty()).unwrap();
            Ok(fd)
        });
        assert!(
            matches!(gone, Err(IpcError::NameTaken { .. })),
            "a name whose file is never the one it locked is taken"
        );
        assert_eq!(opens, 4, "after four tries");
    }

    #[test]
    fn the_folder_falls_back_to_run_user_when_xdg_runtime_dir_is_unset_empty_or_relative() {
        // WSLg's folder, outside /run/user, and one whose name is not UTF-8.
        for set in [OsStr::new("/mnt/wslg/runtime-dir"), OsStr::from_bytes(b"/run/\xff")] {
            assert_eq!(
                runtime_dir_of(Some(set), 1000),
                Path::new(set),
                "{set:?} is taken as it is"
            );
        }
        for value in [None, Some(""), Some("relative/run"), Some("run/user/1000"), Some(".")] {
            assert_eq!(
                runtime_dir_of(value.map(OsStr::new), 1000),
                Path::new("/run/user/1000"),
                "{value:?} names no absolute path, so the folder is the effective user's own"
            );
        }
        assert_eq!(runtime_dir_of(None, 0), Path::new("/run/user/0"), "and root's for root");
    }

    #[test]
    fn a_folder_of_another_user_or_open_to_others_is_refused() {
        assert!(users_alone(1000, 0o40700, 1000), "the user's own folder, mode 0700");
        assert!(users_alone(1000, 0o40500, 1000), "a mode narrower than 0700 grants no one more");
        assert!(!users_alone(1001, 0o40700, 1000), "another user's folder, however narrow");
        assert!(!users_alone(0, 0o40700, 1000), "and root's");
        for mode in [0o40710, 0o40701, 0o40770, 0o40755, 0o40777, 0o41777] {
            assert!(!users_alone(1000, mode, 1000), "mode {mode:o} grants group or others");
        }
    }

    #[test]
    fn a_peer_in_another_pid_namespace_has_no_process_id() {
        assert_eq!(peer_pid(Some(4242)).unwrap(), 4242, "a peer in this namespace");
        for unnamed in [Some(0), None, Some(-1)] {
            assert!(
                matches!(peer_pid(unnamed), Err(IpcError::Os { call: "SO_PEERCRED", .. })),
                "{unnamed:?} names no process here"
            );
        }
    }
}
