//! The `ipc` types on macOS (MACOS.md section 5). The pipes are a stream Unix socket in
//! `eileen/` in the user's own cache folder, over tokio's `UnixListener` and `UnixStream`, with
//! the folder and the socket made through rustix's safe calls; the caller checks are in
//! `callers`, with which job a process is in in `lineage`, the marks that tell one run of Eileen
//! what another started in `runs`, and whose a loopback connection is in `tcp`. The few calls
//! neither covers are in the crate's `ffi` module.
//!
//! The folder is `confstr`'s `_CS_DARWIN_USER_CACHE_DIR`, which macOS makes for each user with
//! mode 0700 and never cleans while the user is signed in, as it does the temporary folder
//! after three days. It is found by the user, not through the environment, but for one variable,
//! `DIRHELPER_USER_DIR_SUFFIX`: a process that has it set is refused its own folder, so a server
//! and a client look in the same place or not at all. The `eileen` folder is opened once per call,
//! without following a link, and its owner, its mode and its access control list are checked on
//! that descriptor. The list counts because macOS reads it before the mode: a folder of mode
//! 0700 can still let anyone in through one.
//!
//! A Unix socket's address holds 104 bytes on macOS, a session's dispatcher has a name of 47,
//! and there is no `bindat`. So each address names the checked folder by its device and inode,
//! `/.vol/<device>/<inode>/<name>`, which the kernel resolves itself: it is short however deep
//! the folder is, and a folder renamed or replaced after its check is not the one used.
//!
//! A server holds its name with an exclusive `flock` on `<name>.lock` in the same folder, for as
//! long as it lives, as on Linux and for one reason more: macOS refuses a connect to a full
//! backlog exactly as it does one to a socket nothing listens on, so without the lock a second
//! server would take a busy one's name.
//!
//! # Prior art
//!
//! - Tailscale's `safesocket/unixsocket.go` (3b4da244) and `peercred_darwin.go` (35a0c7bd):
//!   connect first, then replace the socket, a race it names itself; the peer by
//!   `LOCAL_PEERPID` alone. Here the lock closes that race, and the audit token's version pins
//!   the program as well as the process.
//! - Chromium's `named_platform_channel_posix.cc` (af0fe44f): unlinks whatever is at the name,
//!   unchecked. Its `base/mac/process_requirement.cc` checks a peer's code signature by audit
//!   token, never by process id, which is the check to add here once Eileen's builds are signed.
//! - VS Code's `ipc.net.ts` (7c72ad73) shortens the name to fit the 104 bytes. Naming the folder
//!   by its inode needs no shortening.
//! - XNU (xnu-12377.121.6, ac9718fb): `uipc_usrreq.c` for what each `LOCAL_PEER` option says,
//!   `kern_fork.c` and `kern_exec.c` for when the unique id and its version change.

use std::io;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};

use rustix::fs::{AtFlags, FileType, FlockOperation, Mode, OFlags};
use rustix::io::{Errno, FdFlags};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{UnixListener, UnixStream};

use super::{Connection, IpcError, Moment, pipe_path};
use crate::ffi;

mod apart;
mod callers;
#[cfg(test)]
mod drawn;
mod lineage;
mod runs;
#[cfg(test)]
mod table;
mod tcp;

#[cfg(test)]
pub(crate) use apart::{ASKED, AT_ONCE, GIVING_WAY, TURN, hold_turn};
pub(crate) use apart::{LINE_WITHIN, accept, alone, in_line};
#[cfg(test)]
pub(super) use callers::file_grants_only_user;
pub(super) use callers::{Peer, write_user_only};
pub(crate) use lineage::Leader;
#[cfg(test)]
pub(crate) use runs::TRIED;
pub(super) use runs::{begins, ends};
#[cfg(test)]
pub(super) use runs::{begins_in, ends_in};
pub(super) use tcp::tcp_client_pid;

/// The folder in the user's cache folder that holds Eileen's sockets.
const FOLDER: &str = "eileen";

/// The backlog a server's socket listens with, the one tokio's own `UnixListener::bind` sets;
/// the kernel cuts it to `kern.ipc.somaxconn`, which is 128.
const BACKLOG: i32 = 1024;

/// How many times a server opens `<name>.lock` before it gives up, each time because the file
/// it locked was removed by a server that went in the meantime.
const LOCK_TRIES: usize = 4;

/// The system's clock now, in Windows' file time units, as on every OS.
pub(super) fn now() -> Moment {
    use eileen_stdx::clock::Clock as _;

    let micros = eileen_stdx::clock::system().wall().0;
    Moment(started(u64::try_from(micros).unwrap_or(0)), None)
}

/// A file time for `micros` microseconds since 1970, the unit the kernel stamps a process's
/// start in, with the clock [`now`] reads.
pub(crate) const fn started(micros: u64) -> u64 {
    // 1601-01-01 to 1970-01-01, in 100 ns steps.
    const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;
    UNIX_EPOCH_AS_FILETIME.saturating_add(micros.saturating_mul(10))
}

/// An OS error from rustix as the module's error for `call`.
fn os(call: &'static str) -> impl Fn(Errno) -> IpcError {
    move |errno| IpcError::Os { call, source: errno.into() }
}

/// A refusal of `call`'s answer, for the reason `why`.
fn denied(call: &'static str, why: &'static str) -> IpcError {
    IpcError::Os { call, source: io::Error::new(io::ErrorKind::PermissionDenied, why) }
}

/// [`IpcError::BadName`] for a name that is not one plain path component, by the rule every OS
/// shares, so nothing but a file in the folder can be named; then [`IpcError::NoRuntime`]
/// outside a tokio runtime, where tokio would panic as it joins the socket to the runtime.
fn ready(name: &str) -> Result<(), IpcError> {
    pipe_path(name)?;
    tokio::runtime::Handle::try_current().map(drop).map_err(|_none| IpcError::NoRuntime)
}

/// A new stream socket that never blocks and closes on exec. macOS has no flag that makes it
/// so at once, so it is made while no child starts. A child's copy would be the same socket, not
/// an empty one: once this process binds it and listens, the child could take its clients.
fn new_socket() -> Result<OwnedFd, IpcError> {
    new_socket_with(|socket| rustix::io::fcntl_setfd(socket, FdFlags::CLOEXEC))
}

/// [`new_socket`] with `mark` having the socket close on exec.
fn new_socket_with(mark: impl FnOnce(&OwnedFd) -> Result<(), Errno>) -> Result<OwnedFd, IpcError> {
    let made = alone(|| {
        let socket = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
        mark(&socket)?;
        rustix::io::ioctl_fionbio(&socket, true)?;
        Ok(socket)
    });
    made.map_err(|source| IpcError::Os { call: "socket", source })
}

/// The device and inode of a file.
type FileId = (i32, u64);

/// The file that holds `name`'s lock.
fn lock_name(name: &str) -> String {
    format!("{name}.lock")
}

/// The lock that holds a name: the descriptor whose `flock` it is, which closes on exec, and
/// the lock file's id.
#[derive(Debug)]
struct NameLock {
    _fd: OwnedFd,
    file: FileId,
}

/// The folder that holds the sockets, or that of the runs' marks in it, open, after its owner,
/// mode and access list were checked.
#[derive(Debug)]
struct Folder {
    fd: OwnedFd,
    id: FileId,
}

impl Folder {
    /// Opens `<cache_dir>/eileen`, as [`Folder::inside`] does.
    fn open(cache_dir: &Path, make: bool) -> Result<Self, IpcError> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let parent = rustix::fs::open(cache_dir, flags, Mode::empty()).map_err(os("open"))?;
        Self::inside(&parent, FOLDER, make)
    }

    /// Opens the folder `name` in `parent`, first making it with mode 0700 when `make` is set and
    /// it is missing. Fails closed unless it is a folder, not a link to one, owned by the effective
    /// user, with nothing for group or others and no access control list: it is never repaired,
    /// since another user may have made it.
    fn inside(parent: &OwnedFd, name: &str, make: bool) -> Result<Self, IpcError> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        if make {
            match rustix::fs::mkdirat(parent, name, Mode::RWXU) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(errno) => return Err(os("mkdirat")(errno)),
            }
        }
        let fd = rustix::fs::openat(parent, name, flags, Mode::empty()).map_err(os("openat"))?;
        let stat = rustix::fs::fstat(&fd).map_err(os("fstat"))?;
        let others = Mode::from_raw_mode(stat.st_mode).intersects(Mode::RWXG | Mode::RWXO);
        if others || stat.st_uid != rustix::process::geteuid().as_raw() {
            let why = "Eileen's folder is not the user's own with nothing for group or others";
            return Err(denied("fstat", why));
        }
        if ffi::has_acl(&fd).map_err(|source| IpcError::Os { call: "acl_get_fd_np", source })? {
            let why = "Eileen's folder has an access control list, which may let others in";
            return Err(denied("acl_get_fd_np", why));
        }
        Ok(Self { fd, id: (stat.st_dev, stat.st_ino) })
    }

    /// The address of `name` in this folder, by the folder's device and inode. A name that does
    /// not fit is `ENAMETOOLONG`, never cut.
    fn address(&self, name: &str) -> Result<SocketAddrUnix, Errno> {
        let (device, inode) = self.id;
        SocketAddrUnix::new(format!("/.vol/{device}/{inode}/{name}"))
    }

    /// The id of the file at `name`, not following a link.
    fn file_id(&self, name: &str) -> Option<FileId> {
        let stat = rustix::fs::statat(&self.fd, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
        Some((stat.st_dev, stat.st_ino))
    }

    /// Takes the lock that holds `name`: an exclusive `flock` on `<name>.lock`, made with mode
    /// 0600 when it is missing and opened without following a link. The lock lasts as long as
    /// the descriptor. A lock another server holds is [`IpcError::NameTaken`].
    fn lock(&self, name: &str) -> Result<NameLock, IpcError> {
        let flags = OFlags::RDONLY | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        self.lock_with(name, || {
            let flags = flags | OFlags::NONBLOCK;
            rustix::fs::openat(&self.fd, lock_name(name), flags, Mode::RUSR | Mode::WUSR)
                .map_err(os("openat"))
        })
    }

    /// [`Folder::lock`] with `open` giving each descriptor of `<name>.lock`. A server removes
    /// its lock file before its lock goes, so a file locked after that holds no name: the name
    /// is held only once the file locked is still the one at `<name>.lock`, and the file there
    /// is opened again otherwise, up to [`LOCK_TRIES`] times.
    fn lock_with(
        &self,
        name: &str,
        mut open: impl FnMut() -> Result<OwnedFd, IpcError>,
    ) -> Result<NameLock, IpcError> {
        let taken = || IpcError::NameTaken { name: name.to_owned() };
        for _ in 0..LOCK_TRIES {
            let fd = open()?;
            match rustix::fs::flock(&fd, FlockOperation::NonBlockingLockExclusive) {
                Ok(()) => {}
                Err(Errno::WOULDBLOCK) => return Err(taken()),
                Err(errno) => return Err(os("flock")(errno)),
            }
            let stat = rustix::fs::fstat(&fd).map_err(os("fstat"))?;
            let file = (stat.st_dev, stat.st_ino);
            if self.file_id(&lock_name(name)) == Some(file) {
                return Ok(NameLock { _fd: fd, file });
            }
        }
        Err(taken())
    }

    /// Removes `name`'s lock file while `lock` still holds it.
    fn unlock(&self, name: &str, lock: &NameLock) {
        self.remove_if_same(&lock_name(name), lock.file);
    }

    /// Binds a new socket at `name`, whose lock is held, and has it listen. With the lock held
    /// no other server of Eileen's has the name, so a socket already there is stale when a
    /// connect to it is refused, as a server that crashed leaves it, and is replaced. Anything
    /// else holds the name: a file of another type, a socket another program listens on, and a
    /// socket bound again before the second bind.
    fn listen(&self, name: &str, backlog: i32) -> Result<(OwnedFd, FileId), IpcError> {
        let taken = || IpcError::NameTaken { name: name.to_owned() };
        let address = self.address(name).map_err(os("bind"))?;
        let socket = new_socket()?;
        match rustix::net::bind(&socket, &address) {
            Ok(()) => {}
            Err(Errno::ADDRINUSE) if self.is_stale(name, &address) => {
                match rustix::fs::unlinkat(&self.fd, name, AtFlags::empty()) {
                    Ok(()) | Err(Errno::NOENT) => {}
                    Err(errno) => return Err(os("unlinkat")(errno)),
                }
                match rustix::net::bind(&socket, &address) {
                    Ok(()) => {}
                    Err(Errno::ADDRINUSE) => return Err(taken()),
                    Err(errno) => return Err(os("bind")(errno)),
                }
            }
            Err(Errno::ADDRINUSE) => return Err(taken()),
            Err(errno) => return Err(os("bind")(errno)),
        }
        let file = self.file_id(name).ok_or_else(taken)?;
        if let Err(errno) = rustix::net::listen(&socket, backlog) {
            self.remove_if_same(name, file);
            return Err(os("listen")(errno));
        }
        Ok((socket, file))
    }

    /// Whether the file at `name` is a socket that refuses a connect, which says that nothing
    /// listens on it or that its backlog is full. Our own busy server is told from a stale
    /// socket by its lock, so what is taken for stale here and is not is another program's.
    fn is_stale(&self, name: &str, address: &SocketAddrUnix) -> bool {
        let socket = rustix::fs::statat(&self.fd, name, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::Socket);
        socket
            && new_socket()
                .is_ok_and(|probe| rustix::net::connect(&probe, address) == Err(Errno::CONNREFUSED))
    }

    /// Removes the file at `name` when it is still the one with the id `file`, so a server
    /// never removes a socket another process put at its name.
    fn remove_if_same(&self, name: &str, file: FileId) {
        if self.file_id(name) == Some(file) {
            let _gone = rustix::fs::unlinkat(&self.fd, name, AtFlags::empty());
        }
    }
}

/// Whether an accept failed for want of a descriptor or of kernel memory: the incident Windows
/// raises for an instance it cannot make. XNU's `accept` has closed that client by then
/// (`uipc_syscalls.c`), and the socket still listens for the next.
fn out_of_descriptors(error: &io::Error) -> bool {
    Errno::from_io_error(error)
        .is_some_and(|e| matches!(e, Errno::MFILE | Errno::NFILE | Errno::NOBUFS | Errno::NOMEM))
}

/// The user's cache folder, which holds [`FOLDER`]. Two servers of one name that found it in two
/// places would both hold the name, so it is refused where the one variable that moves it is set.
fn cache_dir() -> Result<std::path::PathBuf, IpcError> {
    if std::env::var_os("DIRHELPER_USER_DIR_SUFFIX").is_some_and(|suffix| !suffix.is_empty()) {
        return Err(denied("confstr", "DIRHELPER_USER_DIR_SUFFIX moves the user's cache folder"));
    }
    ffi::user_cache_dir().map_err(|source| IpcError::Os { call: "confstr", source })
}

#[derive(Debug)]
pub(super) struct Server {
    name: String,
    folder: Folder,
    listener: UnixListener,
    /// The id of the socket's file, which the drop removes.
    file: FileId,
    /// The lock that holds the name. Its descriptor closes after the drop has removed the
    /// socket's file and the lock file, so no other server binds before that.
    lock: NameLock,
}

impl Server {
    pub(super) fn bind(name: &str, backlog: Option<i32>) -> Result<Self, IpcError> {
        ready(name)?;
        Self::bind_in(&cache_dir()?, name, backlog)
    }

    /// [`Server::bind`] in `cache_dir`'s `eileen` folder.
    pub(super) fn bind_in(
        cache_dir: &Path,
        name: &str,
        backlog: Option<i32>,
    ) -> Result<Self, IpcError> {
        ready(name)?;
        let folder = Folder::open(cache_dir, true)?;
        let lock = folder.lock(name)?;
        let made = folder.listen(name, backlog.unwrap_or(BACKLOG)).and_then(|(socket, file)| {
            match UnixListener::from_std(socket.into()) {
                Ok(listener) => Ok((listener, file)),
                Err(source) => {
                    folder.remove_if_same(name, file);
                    Err(IpcError::Os { call: "kevent", source })
                }
            }
        });
        match made {
            Ok((listener, file)) => {
                Ok(Self { name: name.to_owned(), folder, listener, file, lock })
            }
            Err(error) => {
                folder.unlock(name, &lock);
                Err(error)
            }
        }
    }

    pub(super) async fn accept(&mut self) -> Result<Conn, IpcError> {
        match accept(|cx| self.listener.poll_accept(cx)).await {
            Ok((stream, _address)) => Ok(Conn::new(stream, true)),
            Err(source) if out_of_descriptors(&source) => {
                Err(IpcError::NextInstance { name: self.name.clone(), call: "accept", source })
            }
            Err(source) => Err(IpcError::Os { call: "accept", source }),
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

#[derive(Debug)]
pub(super) struct Conn {
    stream: UnixStream,
    /// Whether this process is the server's end.
    serves: bool,
    /// The process at the other end when the connection was accepted or made, or `None` for one
    /// that had left by then.
    peer: Option<u32>,
    since: Moment,
}

impl Conn {
    /// The connection `stream`, of which this process is the server's end when `serves`. The
    /// clock is read before the other end's process, so one that took over its id after the
    /// clock was read started too late; and the moment carries the version of that id, so one
    /// that takes it over later, or runs another program by then, is refused as well.
    fn new(stream: UnixStream, serves: bool) -> Self {
        let Moment(at, _) = now();
        let (peer, version) = ffi::peer(&stream).ok().unzip();
        Self { stream, serves, peer, since: Moment(at, version) }
    }

    pub(super) fn connect(name: &str) -> Result<Self, IpcError> {
        ready(name)?;
        Self::connect_in(&cache_dir()?, name)
    }

    /// [`Conn::connect`] to a socket in `cache_dir`'s `eileen` folder. A missing folder, a
    /// missing file and a socket that refuses a connect are [`IpcError::NoServer`]. A folder
    /// that is not the user's alone is refused as it is at `bind`, so no client reaches a
    /// socket another user could have made.
    pub(super) fn connect_in(cache_dir: &Path, name: &str) -> Result<Self, IpcError> {
        ready(name)?;
        let no_server = || IpcError::NoServer { name: name.to_owned() };
        let folder = match Folder::open(cache_dir, false) {
            Err(IpcError::Os { call: "openat", source })
                if source.kind() == io::ErrorKind::NotFound =>
            {
                return Err(no_server());
            }
            other => other?,
        };
        let address = folder.address(name).map_err(os("connect"))?;
        let socket = new_socket()?;
        match rustix::net::connect(&socket, &address) {
            Ok(()) => {}
            Err(Errno::NOENT | Errno::CONNREFUSED) => return Err(no_server()),
            Err(errno) => return Err(os("connect")(errno)),
        }
        let stream = UnixStream::from_std(socket.into())
            .map_err(|source| IpcError::Os { call: "kevent", source })?;
        Ok(Self::new(stream, false))
    }

    /// The process at one end: this one, or the other end's.
    fn end(&self, ours: bool) -> Result<u32, IpcError> {
        if ours {
            return Ok(std::process::id());
        }
        self.peer.ok_or_else(|| IpcError::Os {
            call: "LOCAL_PEERTOKEN",
            source: io::Error::new(io::ErrorKind::NotConnected, "the other end had already left"),
        })
    }
}

impl Connection for Conn {
    fn client_pid(&self) -> Result<u32, IpcError> {
        self.end(!self.serves)
    }

    fn server_pid(&self) -> Result<u32, IpcError> {
        self.end(self.serves)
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
    use std::path::PathBuf;

    use rustix::fs::{AtFlags, Mode, OFlags};

    use super::{Folder, IpcError, TURN, new_socket_with};

    /// A cache folder for one test, removed however the test ends.
    struct Cache(PathBuf);

    impl Cache {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("eileen-supervisor-{}-{name}", std::process::id()));
            let _ignored = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Cache {
        fn drop(&mut self) {
            let _ignored = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The other half, that no child starts then, is the pipe tests'.
    #[test]
    fn a_new_socket_closes_on_exec_before_a_child_can_start() {
        let mut kept_out = false;
        let socket = new_socket_with(|_socket| {
            kept_out = TURN.lock().unwrap().taken;
            Ok(())
        });
        assert!(socket.is_ok() && kept_out, "the mark is part of the turn that makes the socket");
    }

    /// Two servers never hold one name through two lock files: one that locked a file its
    /// server had already removed opens the name's file again, and gives up after four.
    #[test]
    fn a_lock_file_removed_after_its_open_holds_no_name() {
        let cache = Cache::new("ipc-relock");
        let folder = Folder::open(&cache.0, true).unwrap();
        let open = || {
            let flags = OFlags::RDONLY | OFlags::CREATE | OFlags::CLOEXEC;
            rustix::fs::openat(&folder.fd, "name.lock", flags, Mode::RUSR | Mode::WUSR).unwrap()
        };
        let remove = || rustix::fs::unlinkat(&folder.fd, "name.lock", AtFlags::empty()).unwrap();
        let mut opens = 0;
        let held = folder.lock_with("name", || {
            opens += 1;
            let fd = open();
            if opens == 1 {
                remove();
            }
            Ok(fd)
        });
        let held = held.expect("the file it first locked is not the name's, so it tries again");
        assert_eq!(opens, 2, "it opened the name's file a second time");
        assert_eq!(folder.file_id("name.lock"), Some(held.file), "and holds the one at the name");
        drop(held);

        let mut opens = 0;
        let gone = folder.lock_with("name", || {
            opens += 1;
            let fd = open();
            remove();
            Ok(fd)
        });
        assert!(matches!(gone, Err(IpcError::NameTaken { .. })), "never the one it locked");
        assert_eq!(opens, 4, "after four tries");
    }
}
