//! The pipes between Eileen's processes (BUILD.md sections 2.12 and 3.1, decision D86): a
//! server that owns a pipe's name from its first instance, and one connection with the process
//! id of each end; and the caller checks' facts: the other end's process opened once
//! ([`Peer`]), the owner of a loopback connection ([`tcp_client_pid`]), and token files only
//! the user can open ([`write_user_only`]), with a reader for them ([`read_at_most`]). It also says
//! whether a file or a folder is the user's ([`belongs_to_the_user`]). The module reports facts and
//! decides nothing: which caller a role or an endpoint accepts is the runtime's decision over those
//! facts.
//!
//! The types exist on every OS, so the runtime, the speech process and the shim call them with
//! no `cfg`. On Linux the pipes are stream Unix sockets in `$XDG_RUNTIME_DIR/eileen/` and the
//! caller checks read `/proc` and `sock_diag` (LINUX.md section 5); on macOS they are stream
//! Unix sockets in the user's cache folder, and the checks read what libproc and the socket's
//! audit token say (MACOS.md section 5); on any other OS but Windows each constructor and check
//! answers [`IpcError::Unsupported`]. So no build accepts a caller it could not check.
//!
//! On Windows a pipe is made as its first instance, with remote clients rejected and a DACL
//! that grants only the current user. The DACL belongs to the pipe, so every later instance has
//! it. That keeps another process from holding the name before the core starts, and nothing
//! more: the user cannot be denied the right to add instances, so any process of the user can
//! add one later and catch a client. Every client therefore asks for the [`ServerFacts`] and checks
//! that process before it sends anything.
//!
//! On Linux the folder is made with mode 0700, and its owner and mode are checked at every
//! `bind` and `connect`, which keeps other users' processes from every socket and from a folder
//! of their own in its place. A process of the user can still remove a socket's file and bind
//! its own at the name, so there too every client checks the server first. A child's job is the
//! child and what descends from it by living parents, which a member cannot leave alone; what a
//! member orphans is unknown and refused, once the process that spawns has called
//! [`adopt_orphans`].
//!
//! On macOS the folder is checked as on Linux, its access control list too, and each socket is
//! reached through the folder's inode, so the folder checked is the one used. The process at the
//! other end is pinned by the version of its id that the kernel put in the socket's audit token,
//! so one that ends or runs another program after the accept is refused. A child's job is the
//! child and all that descends from it by living parents, each link shown by numbers the kernel
//! never gives twice. A process that cannot be shown to be in a job or outside every one is an
//! error, so it is refused wherever it calls. So is what another run of Eileen started, whether
//! that run lives or crashed long ago: each leaves a mark that all the others read
//! (`macos/lineage.rs`, which also says what a descendant can still do).
//!
//! # Invariants
//!
//! - A pipe is made only as its first instance, with a protected DACL whose one ACE allows the
//!   current user (`tests::ipc::win::bind_refuses_a_name_that_exists`,
//!   `tests::ipc::win::the_pipe_grants_only_the_current_user`), and with remote clients
//!   rejected, which no test shows: only a client that reaches the pipe through the SMB
//!   server would.
//! - [`PipeServer::accept`] hands a connection over only once the instance that listens in its
//!   place exists; when that instance cannot be made it says so and keeps the connection for
//!   the next call (`tests::ipc::win::an_instance_listens_while_connections_are_open`,
//!   `tests::ipc::win::a_next_instance_that_cannot_be_made_is_an_error_and_keeps_the_connection`).
//! - A dropped connection closes, whatever the other end has not read: writes the OS had finished
//!   still reach it, and what is unread of an unfinished one may be lost
//!   (`tests::ipc::win::a_dropped_connection_closes_whatever_its_client_has_not_read`).
//! - A connection names the process at each end
//!   (`tests::ipc::win::a_connection_names_the_process_at_each_end`,
//!   `tests::ipc::linux::a_connection_names_the_process_at_each_end`).
//! - A [`Peer`] is never a process created after its connection's moment, nor one that cannot
//!   be opened (`tests::callers::win::a_process_created_after_the_connection_is_refused`,
//!   `tests::callers::win::a_process_that_cannot_be_opened_is_refused`).
//! - A loopback connection's owner is its client's process
//!   (`tests::callers::win::the_owner_of_a_loopback_connection_is_named`), and a token file
//!   is replaced whole by one only the user can open
//!   (`tests::callers::win::a_token_file_is_replaced_by_one_only_the_user_can_open`).
//! - On Linux the folder is the user's alone (`tests::ipc::linux::the_folder_is_the_users_alone`),
//!   a server holds its name's lock for its whole life
//!   (`tests::ipc::linux::a_server_between_its_bind_and_its_listen_holds_the_name`) and no
//!   longer, even with a child it started still running
//!   (`tests::ipc::linux::a_child_started_while_a_server_lives_does_not_hold_its_name`), and
//!   [`PipeServer::bind`] fails closed on a name that holds anything but a socket nothing
//!   listens on, which it replaces (`tests::ipc::linux::bind_refuses_a_name_that_exists`,
//!   `tests::ipc::linux::a_stale_socket_from_a_crash_is_replaced`).
//! - On Linux a [`Peer`] is never a process that started after its connection's moment, nor
//!   one that is another user's or not dumpable
//!   (`tests::callers::linux::a_process_created_after_the_connection_is_refused`,
//!   `tests::callers::linux::a_process_that_cannot_be_opened_is_refused`), its descriptor reads
//!   nothing once the process is reaped
//!   (`tests::callers::linux::a_peer_that_ends_is_gone_from_its_descriptor`), and its image is
//!   named only while the path holds the file it runs
//!   (`tests::callers::linux::an_image_removed_or_replaced_since_the_start_is_not_named`). A
//!   process is in the job of the unreaped child it descends from, whatever its session
//!   (`tests::jobs::linux::a_descendant_that_leaves_its_session_is_still_in_its_job`,
//!   `tests::jobs::linux::what_a_reaped_child_left_behind_is_unknown`), and outside every job
//!   only where this process adopts orphans
//!   (`tests::jobs::linux::nothing_else_is_outside_until_this_process_adopts_orphans`). What it
//!   adopts is reaped once it exits, and never a child it started, whose exit another part waits
//!   for (`tests::linux::orphans::what_this_process_adopts_is_reaped_once_it_exits`,
//!   `tests::linux::orphans::every_status_reaches_its_waiter_while_orphans_are_reaped`). A loopback
//!   connection's owner is named only when one process holds its socket
//!   (`tests::callers::linux::the_owner_of_a_loopback_connection_is_named`), and a token file is
//!   replaced whole by one of mode 0600
//!   (`tests::callers::linux::a_token_file_is_replaced_by_one_only_the_user_can_open`).
//! - On macOS the folder is the user's alone (`tests::ipc::macos::the_folder_is_the_users_alone`,
//!   `tests::ipc::macos::a_link_in_place_of_the_folder_or_a_lock_file_is_not_followed`), a name
//!   is held and freed as on Linux
//!   (`tests::ipc::macos::a_server_between_its_bind_and_its_listen_holds_the_name`,
//!   `tests::ipc::macos::a_child_started_while_a_server_lives_does_not_hold_its_name`,
//!   `tests::ipc::macos::bind_refuses_a_name_that_exists`,
//!   `tests::ipc::macos::a_stale_socket_from_a_crash_is_replaced`), and fits however deep the
//!   folder is
//!   (`tests::ipc::macos::a_name_fits_however_deep_the_folder_is_and_one_too_long_is_refused`).
//! - On macOS a child inherits no connection being accepted and no socket being made: it starts
//!   only once each closes on exec
//!   (`tests::ipc::macos::a_child_starts_only_once_no_socket_is_half_made`,
//!   `ipc::macos::tests::a_new_socket_closes_on_exec_before_a_child_can_start`). An accept holds
//!   a start up for no longer than one poll, and a start holds up no accept's thread, whatever
//!   it does itself (`tests::ipc::macos::an_accept_keeps_a_child_from_starting_only_while_it_polls`,
//!   `tests::ipc::macos::a_start_that_hangs_holds_no_other_thread_for_good`,
//!   `tests::ipc::macos::a_start_that_hangs_on_a_worker_leaves_the_runtime_running`,
//!   `tests::ipc::macos::a_start_gives_way_to_an_accept_that_an_earlier_one_kept_out`). A wait
//!   for the turn ends within one 2 s, and at most four calls wait or start at once
//!   (`tests::ipc::macos::turns::a_wait_for_the_turn_has_one_deadline_however_often_others_take_it`,
//!   `tests::ipc::macos::turns::starts_past_the_limit_fail_at_once_and_leave_the_pool_to_the_runtime`).
//! - On macOS a [`Peer`] is never another user's, never started after its connection's moment,
//!   and still runs the program that had the other end when the connection was accepted
//!   (`tests::callers::macos::a_process_that_cannot_be_opened_is_refused`,
//!   `tests::callers::macos::a_process_created_after_the_connection_is_refused`,
//!   `tests::callers::macos::a_caller_that_runs_another_program_after_it_connected_is_refused`,
//!   `tests::callers::macos::a_peer_that_ends_is_refused_whoever_has_its_id`); its image is named
//!   only while the path holds the file mapped as its program, which tells an update, a removal
//!   or a mistake, not a process that means to deceive
//!   (`tests::callers::macos::an_image_removed_or_replaced_since_the_start_is_not_named`); and a
//!   token file is replaced whole by one of mode 0600 with no access control list
//!   (`tests::callers::macos::a_token_file_is_replaced_by_one_only_the_user_can_open`). A
//!   loopback connection's owner is named only when one process holds its socket
//!   (`tests::callers::macos::the_owner_of_a_loopback_connection_is_named`,
//!   `tests::callers::macos::a_loopback_client_two_processes_hold_is_not_named`).
//! - On macOS a process is in a job while its living parents lead to the job's child, whatever
//!   session or group it is in, and one that has cut that chain is unknown, not outside
//!   (`tests::jobs::macos::a_caller_check_finds_a_child_in_its_own_job_alone`,
//!   `tests::jobs::macos::a_descendant_cannot_leave_its_job_unseen`,
//!   `tests::jobs::macos::what_a_reaped_child_left_behind_is_unknown`, and the tests of
//!   `ipc::macos::lineage`). What another run started is never outside, living or gone
//!   (`tests::jobs::macos::runs::what_another_run_started_is_refused_and_the_users_own_is_let_in`,
//!   and over drawn worlds
//!   `ipc::macos::drawn::what_a_run_started_is_never_outside_and_what_no_run_did_is`), and nothing
//!   from outside is let in where the marks cannot be read (`tests::jobs::macos::runs`).
//! - On an OS other than Windows, Linux and macOS every caller check and every pipe call answers
//!   [`IpcError::Unsupported`]
//!   (`tests::callers::every_caller_check_answers_unsupported_off_windows_and_linux`,
//!   `tests::ipc::every_call_answers_unsupported_off_windows_and_linux`).
//!
//! # Traps
//!
//! - Between a client's connect and the `accept` that makes the next instance, no instance of
//!   the server's listens, so a client can find the pipe busy, or reach another process's
//!   instance. [`PipeConn::connect`] never waits: the caller retries under its own deadline.
//! - A client that connects before `accept` is called is stamped when `accept` sees it, so a
//!   server keeps a task in `accept` for as long as it lives.
//! - [`PipeServer::bind`] and [`PipeConn::connect`] need a tokio runtime with I/O. Outside a
//!   runtime they answer [`IpcError::NoRuntime`]; in a runtime without I/O tokio panics.
//! - On Windows a write takes a line of any size at once, and a pipe holds 64 KiB, so a written
//!   line has not arrived: it shows at the next write that the other end has stopped reading, and
//!   dropping the connection right after a long last line cuts it short.
//! - A client that leaves before `accept` runs is handed over as a connection that reads
//!   nothing: tokio takes such a client for a connected one.
//! - On Linux the folder comes from `XDG_RUNTIME_DIR`, or is `/run/user/<euid>` when the
//!   variable is unset, empty or relative, never a shared folder such as `/tmp`, so
//!   `EILEEN_DATA_DIR` does not move the sockets; and a socket's address holds 108 bytes, so a
//!   name longer than 85 bytes can fail at `bind` with `ENAMETOOLONG`.
//! - On Linux a server whose `XDG_RUNTIME_DIR` is not `/run/user/<euid>`, as
//!   `/mnt/wslg/runtime-dir` under Windows' WSL, and a client started without the variable look
//!   in different folders: however often it retries, the client gets [`IpcError::NoServer`]
//!   where `/run/user/<euid>` exists, and [`IpcError::Os`] (`open`) where it does not, so
//!   whoever starts a client of such a server hands it the variable.
//! - On Linux and macOS a process that never called [`adopt_orphans`] refuses every caller from
//!   outside its jobs, since [`Peer::facts`] cannot tell one from a job's orphan. A test that
//!   stands for a run calls it before its first child, and [`end_run`] at its end.
//! - On Linux [`Peer::open`] opens a process by its number, as `SO_PEERCRED` gives it at the
//!   client's connect, so one that took the number between the connect and `since`, or in the
//!   clock tick after, passes; and [`tcp_client_pid`] reads every descriptor of every process
//!   of the user's, so it blocks for that walk: call it off the runtime's workers. On Linux
//!   [`Peer::image`] and [`Peer::facts`] stat the peer's executable on its own file system,
//!   which can block without end on a FUSE mount whose daemon is stopped, so run them off the
//!   runtime's workers within a bound too, as the loopback server runs the whole check.
//! - On macOS the sockets are in `eileen/` in the user's cache folder, which `EILEEN_DATA_DIR`
//!   does not move, so a test that serves a fixed name shares it with a running Eileen. The one
//!   variable that would move it, `DIRHELPER_USER_DIR_SUFFIX`, is refused at `bind` and `connect`
//!   (`tests::ipc::macos::a_cache_folder_moved_by_its_variable_is_refused`).
//! - On macOS a connect to a socket whose backlog is full is refused like one to a socket nothing
//!   listens on, so [`PipeConn::connect`] answers [`IpcError::NoServer`] for both and never
//!   [`IpcError::Busy`].
//! - On macOS an accept that finds no free descriptor ends that client's connection
//!   (`tests::ipc::macos::an_accept_out_of_descriptors_is_an_error_and_ends_that_connection_alone`).
//! - On macOS the audit token names the last process that used the other end, so a client that
//!   lets a child use its connection is taken for that child. The kernel finds that process by its
//!   number at the accept, not at the connect, so one that took the number of a client that ended
//!   in between passes, as on Linux; an accept that is always waiting keeps that time short. A
//!   client that runs another program in between is taken for it, which is no more than it could
//!   have started.
//! - On macOS a background process whose parent has exited, or has run another program since, is
//!   refused as a caller, in a job or not, and so is all that starts under it, as the shells of a
//!   `tmux` do. This holds for one that started after this Eileen, or after another whose mark is
//!   still there, and in the same app, such as a terminal; Windows accepts it in its job. Before
//!   macOS 15.4 the kernel does not record what shows a parent, so only a job's own child is in it.
//! - On macOS [`tcp_client_pid`] reads the open files of every process of the user's, about 2 ms
//!   for 900 processes: call it off the runtime's workers. It counts open descriptors alone, so a
//!   client that hands its connection on by a Mach file port, or in a message not yet read, is
//!   still named for it. That takes the client's own doing, and it could relay the bytes as well.
//! - On macOS no call opens a socket that closes on exec at once, so a child another thread starts
//!   in the instant between would inherit it. Eileen's pipes and [`spawn`](crate::spawn) take
//!   turns, one for the whole process, and a listener that is not a [`PipeServer`] does through
//!   [`accept_uninherited`]. A socket made in any other way, such as an HTTP client's, can still be
//!   inherited. So a start that hangs, as one of a program or in a folder on a file system that has
//!   stopped answering may, keeps every accept waiting until it ends, and any other start,
//!   [`PipeServer::bind`] or [`PipeConn::connect`] meanwhile holds its thread for 2 s in all and
//!   fails, and past four such calls at once one fails at once. On a multi-thread tokio runtime
//!   such a wait or start first hands the worker's other tasks to a thread of the blocking pool,
//!   so it holds up only its own task while the pool has room; on a current-thread runtime it
//!   holds the runtime.
//! - The module logs nothing. Its errors go to the caller, which logs them and raises the
//!   incident for a pipe that cannot make its next instance.

use std::io;
use std::net::SocketAddrV4;
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

mod jobs;
#[cfg(target_os = "linux")]
pub(crate) mod linux;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod other;
mod owner;
mod read;
mod server;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
use other as sys;
#[cfg(windows)]
use win as sys;

pub(crate) use jobs::JobEntry;
#[cfg(target_os = "linux")]
pub(crate) use jobs::Leader;
pub use jobs::{JobKey, Jobs, PeerFacts};
pub use owner::belongs_to_the_user;
pub use read::{NotRead, read_at_most};
pub use server::ServerFacts;

/// The longest pipe name [`PipeServer::bind`] and [`PipeConn::connect`] take, in bytes. Windows
/// allows 256 characters for the whole path; Eileen's names are a fixed word and an id. On Linux
/// a socket's address holds 108 bytes, so a name longer than 85 bytes may not fit; on macOS it
/// holds 104, and a name of up to 64 always does.
pub const MAX_PIPE_NAME: usize = 128;

/// Why a pipe call failed.
#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    /// The call is not built for this OS yet, so nothing is served or accepted through it: on
    /// an OS other than Windows, Linux and macOS, every call.
    #[error("this call is not built for this OS yet")]
    Unsupported,
    /// The call was made outside a tokio runtime, which a pipe joins to be read and written, and
    /// which on Linux runs [`adopt_orphans`]' reaper.
    #[error("this call needs a tokio runtime with I/O, and none is entered")]
    NoRuntime,
    /// The name is empty, longer than [`MAX_PIPE_NAME`], or holds a character other than an
    /// ASCII letter, a digit, `-` or `_`, so it could name something other than one pipe. A
    /// dot is refused too: Windows drops trailing dots and resolves `.` and `..` before the
    /// pipe file system sees the path.
    #[error("not a pipe name")]
    BadName,
    /// A pipe of this name already exists, so another process holds the name. On Linux and
    /// macOS: another server holds the name's lock, or a file is at the name that is not a socket
    /// nothing listens on.
    #[error("the pipe {name} already exists")]
    NameTaken {
        /// The name asked for.
        name: String,
    },
    /// A client is connected, but the instance that would listen in its place could not be
    /// made. The server keeps the connection and hands it over once a later
    /// [`PipeServer::accept`] makes that instance. On Linux: the accept ran out of descriptors
    /// or kernel memory, and the client waits in the socket's backlog for a later accept. On
    /// macOS the kernel has closed that client's connection, and the server still listens.
    #[error("the pipe {name} could not make its next instance ({call}): {source}")]
    NextInstance {
        /// The pipe's name.
        name: String,
        /// The OS call that failed.
        call: &'static str,
        /// The OS's error.
        source: io::Error,
    },
    /// No pipe of this name exists. On Linux and macOS: no socket file, or one nothing listens
    /// on; on macOS also one whose backlog is full, which its kernel refuses the same way.
    #[error("no pipe named {name} exists")]
    NoServer {
        /// The name asked for.
        name: String,
    },
    /// The pipe exists, but every instance of it holds a connection. On Linux: the socket's
    /// backlog is full.
    #[error("every instance of the pipe {name} is busy")]
    Busy {
        /// The name asked for.
        name: String,
    },
    /// The process at the other end could not be opened: it has exited, or it is not one the
    /// user may query. Either way it cannot be checked, so it is refused.
    #[error("the process {pid} at the other end could not be opened: {source}")]
    PeerGone {
        /// Its process id.
        pid: u32,
        /// The OS's error.
        source: io::Error,
    },
    /// The process that holds the id now was created after the connection was made, so it
    /// took over the id of the process that connected, which has exited.
    #[error(
        "the process {pid} was created after the connection, so it is not the one that made it"
    )]
    PeerTooNew {
        /// Its process id.
        pid: u32,
    },
    /// Any other failure of an OS call.
    #[error("{call} failed: {source}")]
    Os {
        /// The OS call that failed.
        call: &'static str,
        /// The OS's error.
        source: io::Error,
    },
}

/// A moment on the system's clock, read when a connection was accepted or made. It exists to
/// be compared with a process's creation time, which tells the process that connected from a
/// later one that took over its process id. On macOS a pipe's moment also carries the version
/// of the other end's process id, which every fork and exec changes, so [`Peer::open`] refuses
/// a process that runs another program by then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Moment(u64, #[cfg(target_os = "macos")] Option<u32>);

impl Moment {
    /// The system's clock now. A loopback server reads it when it accepts a connection, to
    /// open the process behind it with [`Peer::open`].
    #[must_use]
    pub fn now() -> Self {
        sys::now()
    }

    /// The moment `filetime`, for a test that compares it with a process's creation time.
    #[cfg(all(any(windows, target_os = "linux", target_os = "macos"), test))]
    pub(crate) const fn from_filetime(filetime: u64) -> Self {
        Self(
            filetime,
            #[cfg(target_os = "macos")]
            None,
        )
    }

    /// The moment as Windows counts file times: 100 ns steps since 1601-01-01 UTC, the unit
    /// in which the OS reports when a process was created.
    #[must_use]
    pub const fn as_filetime(self) -> u64 {
        self.0
    }
}

/// The full path of the pipe `name`, or [`IpcError::BadName`]. A name with a separator, a
/// wildcard or a device prefix never reaches the OS.
#[cfg(any(windows, target_os = "linux", target_os = "macos", test))]
pub(crate) fn pipe_path(name: &str) -> Result<String, IpcError> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if name.is_empty() || name.len() > MAX_PIPE_NAME || !name.chars().all(plain) {
        return Err(IpcError::BadName);
    }
    Ok(format!(r"\\.\pipe\{name}"))
}

/// What each OS's connection gives [`PipeConn`]: one shape, checked by the compiler, whether
/// or not the OS has pipes yet.
trait Connection: AsyncRead + AsyncWrite + Unpin {
    fn client_pid(&self) -> Result<u32, IpcError>;
    fn server_pid(&self) -> Result<u32, IpcError>;
    fn since(&self) -> Moment;
}

/// The serving side of one pipe. It owns the name from the pipe's first instance and, until it
/// is dropped, hands no connection over before an instance exists for the next client.
#[derive(Debug)]
pub struct PipeServer {
    inner: sys::Server,
}

impl PipeServer {
    /// Makes `\\.\pipe\<name>` as the pipe's first instance, with remote clients rejected and
    /// a DACL that grants only the current user. Fails with [`IpcError::NameTaken`] when a
    /// pipe of that name exists. Call it inside a tokio runtime with I/O, which the pipe joins:
    /// outside one it answers [`IpcError::NoRuntime`].
    ///
    /// On Linux it binds a stream Unix socket at `$XDG_RUNTIME_DIR/eileen/<name>`, or at
    /// `/run/user/<euid>/eileen/<name>` when the variable is unset, empty or relative, first
    /// making the folder with mode 0700. A missing runtime folder is [`IpcError::Os`] (`open`),
    /// and a folder that is not the user's alone is refused. The server holds the name with an
    /// exclusive `flock` on `<name>.lock` beside the socket, so of two servers that start at
    /// once one gets [`IpcError::NameTaken`]. With the lock held, a socket file that a connect
    /// is refused at, as a server that crashed leaves it, is replaced; any other file at the
    /// name is [`IpcError::NameTaken`].
    ///
    /// On macOS it does the same in `eileen/` in the user's cache folder (`confstr`'s
    /// `_CS_DARWIN_USER_CACHE_DIR`), and also refuses a folder that has an access control list. A
    /// socket's address there holds 104 bytes, so a name longer than 64 bytes can be
    /// [`IpcError::Os`] (`bind`).
    pub fn bind(name: &str) -> Result<Self, IpcError> {
        sys::Server::bind(name, None).map(|inner| Self { inner })
    }

    /// [`PipeServer::bind`] with the pipe held to `max_instances`, the way a test brings about
    /// a next instance that cannot be made.
    #[cfg(all(windows, test))]
    pub(crate) fn bind_limited(name: &str, max_instances: usize) -> Result<Self, IpcError> {
        sys::Server::bind(name, Some(max_instances)).map(|inner| Self { inner })
    }

    /// [`PipeServer::bind`] with `runtime_dir` in place of `$XDG_RUNTIME_DIR` and the socket's
    /// backlog held to `backlog`, the way a test serves from a folder of its own and brings
    /// about a busy server.
    #[cfg(all(any(target_os = "linux", target_os = "macos"), test))]
    pub(crate) fn bind_in(
        runtime_dir: &Path,
        name: &str,
        backlog: Option<i32>,
    ) -> Result<Self, IpcError> {
        sys::Server::bind_in(runtime_dir, name, backlog).map(|inner| Self { inner })
    }

    /// Waits for the next client, makes the instance that listens in its place, with the same
    /// DACL, and only then hands the connection over.
    ///
    /// When that instance cannot be made it returns [`IpcError::NextInstance`] and keeps the
    /// connection: the caller reports the error, waits a little and calls `accept` again,
    /// which tries the instance again before it does anything else. So a server whose caller
    /// keeps calling never stops listening without saying so.
    ///
    /// A client that leaves before it is accepted is no error: it is handed over as a
    /// connection that reads nothing and whose writes fail, so no bytes reach whichever
    /// process now has its id.
    ///
    /// On Linux one socket takes every client, so there is no next instance to make: an accept
    /// that runs out of descriptors returns [`IpcError::NextInstance`], and the client waits in
    /// the backlog for the next call. On macOS one socket takes every client too, but its kernel
    /// closes the client it has no descriptor for, so that client reads the end of its
    /// connection and the next call takes the next one.
    ///
    /// The wait for a client has no deadline of its own, because a server listens for as long
    /// as it lives. The future is cancel safe: dropping it loses no connection.
    pub async fn accept(&mut self) -> Result<PipeConn, IpcError> {
        self.inner.accept().await.map(|inner| PipeConn { inner })
    }

    /// Whether the DACL of the instance that listens now grants only the current user.
    #[cfg(all(windows, test))]
    pub(crate) fn grants_only_user(&self) -> Result<bool, IpcError> {
        self.inner.grants_only_user()
    }
}

/// One connection of a pipe, from [`PipeServer::accept`] or [`PipeConn::connect`]. It reads and
/// writes bytes; the protocol on them belongs to the crate that owns the pipe.
#[derive(Debug)]
pub struct PipeConn {
    inner: sys::Conn,
}

impl PipeConn {
    /// Connects to `\\.\pipe\<name>` without waiting: [`IpcError::NoServer`] when no such pipe
    /// exists, [`IpcError::Busy`] when every instance holds a connection. The caller owns the
    /// retry and its deadline. Call it inside a tokio runtime with I/O: outside one it answers
    /// [`IpcError::NoRuntime`] before it opens anything.
    ///
    /// The other end is whichever process owns the instance that answered, which need not be
    /// the one that made the pipe: check [`PipeConn::server_pid`] before sending anything.
    ///
    /// On Linux it connects to `<name>` in the folder `bind` uses and refuses a folder that is
    /// not the user's alone; a missing `eileen` folder or socket file, or a socket file nothing
    /// listens on, is [`IpcError::NoServer`], a missing runtime folder [`IpcError::Os`]
    /// (`open`), and a full backlog [`IpcError::Busy`]. On macOS it does the same in the folder
    /// `bind` uses there, except that a full backlog is [`IpcError::NoServer`] too, and that in a
    /// process that is starting a child it waits for that, for at most 2 s in all, and is then
    /// [`IpcError::Os`] (`socket`), as it is at once when four calls wait for that already.
    pub fn connect(name: &str) -> Result<Self, IpcError> {
        sys::Conn::connect(name).map(|inner| Self { inner })
    }

    /// [`PipeConn::connect`] with `runtime_dir` in place of `$XDG_RUNTIME_DIR`.
    #[cfg(all(any(target_os = "linux", target_os = "macos"), test))]
    pub(crate) fn connect_in(runtime_dir: &Path, name: &str) -> Result<Self, IpcError> {
        sys::Conn::connect_in(runtime_dir, name).map(|inner| Self { inner })
    }

    /// The process id of the client end, as the OS recorded it when the client connected. On
    /// Linux the server reads it with `SO_PEERCRED`, and the client gives its own. On macOS it
    /// is the process that last used the client's end when the connection was accepted, and an
    /// error when none had it open any more.
    pub fn client_pid(&self) -> Result<u32, IpcError> {
        self.inner.client_pid()
    }

    /// The process id of the server end: the process that made this instance of the pipe. On
    /// Linux the process that called `listen`, which the client reads with `SO_PEERCRED`. On
    /// macOS the process that last used the listening socket when the client connected.
    pub fn server_pid(&self) -> Result<u32, IpcError> {
        self.inner.server_pid()
    }

    /// The moment this connection was accepted or made. A caller check refuses a process
    /// created after it.
    #[must_use]
    pub fn since(&self) -> Moment {
        self.inner.since()
    }
}

impl AsyncRead for PipeConn {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for PipeConn {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

/// The process at the other end of a connection, opened once, so its id cannot pass to
/// another process while the caller checks it.
#[derive(Debug)]
pub struct Peer {
    pid: u32,
    inner: sys::Peer,
}

impl Peer {
    /// Opens process `pid` with query access, and refuses it with [`IpcError::PeerTooNew`]
    /// when it was created after `since`, the moment its connection was accepted or made: such
    /// a process took over the id of one that connected and has since exited. A process that
    /// cannot be opened is [`IpcError::PeerGone`]. The check holds for as long as the [`Peer`]
    /// lives, since an open process keeps its id.
    ///
    /// Windows stamps a process's creation with its coarse clock, which moves once a tick
    /// (about 15.6 ms), so a process that took over the id within the tick before `since`
    /// still passes. Both times are the wall clock: one set back between a caller's start and
    /// `since` refuses that caller.
    ///
    /// On Linux it opens `/proc/<pid>` and reads every fact through that descriptor, which
    /// names that process for good, and also refuses as [`IpcError::PeerGone`] a process that
    /// is another user's, is not dumpable, or whose main thread has exited (a zombie among
    /// them), since the kernel gives the files of each to root. A process's start counts clock
    /// ticks since boot (10 ms each), read as a wall-clock moment through the boot clock at the
    /// check, so a step of the wall clock between `since` and the check moves the comparison:
    /// forward refuses the caller, back passes it. Unlike Windows, a step before `since` does
    /// not.
    ///
    /// On macOS nothing opens a process, so it is pinned by its unique id and the version of its
    /// process id, neither of which the kernel gives out twice, and every later answer reads them
    /// again: once the process has exited or runs another program, each is
    /// [`IpcError::PeerGone`]. So is a process that runs with any user id but the user's, and,
    /// for a pipe's `since`, one that is not running the program it ran at the accept. A start is
    /// stamped in microseconds of the wall clock, which bounds the check for a `since` that
    /// carries no version, as a loopback connection's.
    pub fn open(pid: u32, since: Moment) -> Result<Self, IpcError> {
        sys::Peer::open(pid, since).map(|inner| Self { pid, inner })
    }

    /// Its process id.
    #[must_use]
    pub const fn pid(&self) -> u32 {
        self.pid
    }

    /// The full path of its executable, or `None` when the path is not valid Unicode, which
    /// no Eileen binary's path is. On Linux also `None` when the process has no executable to
    /// name (a zombie, or one whose main thread has exited since it was opened) or its file was
    /// removed or replaced since it started, and [`IpcError::PeerGone`] once it is reaped. On
    /// Linux it stats the executable through its link and at its path, on the executable's own
    /// file system, so it blocks for as long as that file system does: a FUSE mount whose
    /// daemon is stopped holds it without end. Call it, and [`Peer::facts`], off the runtime's
    /// workers within a bound. On macOS `None` for a file removed or replaced too; it stats the
    /// path the kernel names, on the executable's own file system, so the same holds.
    #[cfg_attr(
        not(any(windows, target_os = "linux", target_os = "macos")),
        expect(
            clippy::missing_const_for_fn,
            reason = "it could be const only where it is not built"
        )
    )]
    pub fn image(&self) -> Result<Option<String>, IpcError> {
        self.inner.image()
    }

    /// Its image, the keys of the registry's jobs it is in, and whether it is in any of them
    /// (`IsProcessInJob` against each job `jobs` holds now). On Linux a job is its child and what
    /// descends from it: the process is in the job of the first child, not yet reaped, that its
    /// chain of parents reaches. An error when that chain shows neither a job nor a way out of
    /// them: a process that a job orphaned and what descends from it, a child of this process that
    /// `jobs` does not hold, a process of another PID namespace (a container's) in no job, and,
    /// unless this process called [`adopt_orphans`], any process outside but this one itself. A
    /// caller check refuses all of these.
    ///
    /// On macOS a job is its child and what descends from it, and a process that can be shown
    /// neither in a job nor outside every one is [`IpcError::Os`] (`proc_pidinfo`), as is one that
    /// another run of Eileen started, or may have. So is any process outside but this one itself
    /// when this run has left no mark ([`adopt_orphans`]) or the runs' marks cannot all be read.
    #[cfg_attr(
        not(any(windows, target_os = "linux", target_os = "macos")),
        expect(
            clippy::missing_const_for_fn,
            reason = "it could be const only where it is not built"
        )
    )]
    pub fn facts(&self, jobs: &Jobs) -> Result<PeerFacts, IpcError> {
        self.inner.facts(jobs)
    }

    /// [`Peer::facts`] with `cache_dir` in place of the user's cache folder.
    #[cfg(all(target_os = "macos", test))]
    pub(crate) fn facts_in(&self, cache_dir: &Path, jobs: &Jobs) -> Result<PeerFacts, IpcError> {
        self.inner.facts_in(Ok(cache_dir.to_owned()), jobs)
    }
}

/// The next connection from `poll_accept`, a listener's own, that no child started here inherits:
/// for a listener that is not a [`PipeServer`]. macOS gives out an accepted socket before it can be
/// marked to close on exec, so there `poll_accept` runs only while no child is starting. For one
/// that is, the future waits as it does for a client, holding no thread, however long the start
/// takes. Elsewhere this is `poll_accept` alone.
///
/// `poll_accept` must not block, nor start a child. The future is as cancel safe as it is.
pub async fn accept_uninherited<T>(poll_accept: impl FnMut(&mut Context<'_>) -> Poll<T>) -> T {
    #[cfg(target_os = "macos")]
    return sys::accept(poll_accept).await;
    #[cfg(not(target_os = "macos"))]
    std::future::poll_fn(poll_accept).await
}

/// Begins this process's run of Eileen for the caller checks, so that [`Peer::facts`] can say that
/// a process is outside every job. Call it once, inside the process's tokio runtime, as the
/// process that holds the [`Jobs`] starts and before its first child: what was orphaned before the
/// call passes for a process outside on Linux, and what outlives this run would to a later one on
/// macOS.
///
/// On Linux it makes the process a child subreaper (`PR_SET_CHILD_SUBREAPER`), which holds for
/// the whole process and to its end, and which its children do not inherit. A task of the runtime
/// then reaps each orphan that exits, for as long as the runtime runs, and no child that this
/// process started: neither one of [`crate::spawn`]'s, whose exit its own waiter reads, nor one
/// still in this process's session, as the guard is. The runtime needs I/O and time, without which
/// tokio panics.
///
/// On macOS, where nothing adopts an orphan but launchd, it leaves this run's mark in the user's
/// cache folder: an empty file that names the process, by which every other run refuses what this
/// one starts. It takes away the marks that nothing needs any more. [`end_run`] is its other half.
/// On every other OS it does nothing: a Job Object keeps its orphans on Windows.
///
/// # Errors
///
/// On Linux [`IpcError::NoRuntime`] outside a tokio runtime, before it sets anything, and
/// [`IpcError::Os`] when `SIGCHLD` cannot be listened for or the kernel refuses the setting, which
/// Linux since 3.4 does not. On macOS [`IpcError::Os`] when the mark cannot be left, as in a
/// folder that is not the user's alone.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos")),
    expect(
        clippy::missing_const_for_fn,
        clippy::unnecessary_wraps,
        reason = "it could be const, and answer nothing, only where it does nothing"
    )
)]
pub fn adopt_orphans() -> Result<(), IpcError> {
    #[cfg(target_os = "linux")]
    sys::adopt_orphans()?;
    #[cfg(target_os = "macos")]
    sys::begins()?;
    Ok(())
}

/// [`adopt_orphans`] with `cache_dir` in place of the user's cache folder.
#[cfg(all(target_os = "macos", test))]
pub(crate) fn adopt_orphans_in(cache_dir: &Path) -> Result<(), IpcError> {
    sys::begins_in(cache_dir)
}

/// Ends the run that [`adopt_orphans`] began, as the last thing it does. On macOS this process
/// starts no child and makes no pipe from then on: each is an error. The run's mark goes once it is
/// shown that nothing the run started lives, for which this can hold its thread for half a second,
/// or for 2 s behind a child whose start hangs. The mark stays otherwise, as after a crash, until a
/// later run finds nothing left, and till then a background process of the user's own can be
/// refused with what the run left behind ([`Peer::facts`]). On every other OS it does nothing.
#[cfg_attr(
    not(target_os = "macos"),
    expect(clippy::missing_const_for_fn, reason = "it could be const only where it does nothing")
)]
pub fn end_run() {
    #[cfg(target_os = "macos")]
    sys::ends();
}

/// [`end_run`] with `cache_dir` in place of the user's cache folder.
#[cfg(all(target_os = "macos", test))]
pub(crate) fn end_run_in(cache_dir: &Path) {
    sys::ends_in(cache_dir);
}

/// Whether this OS keeps what another run of Eileen started from passing for the user's own, that
/// is, whether a caller check that takes only a process outside every job refuses it. True on
/// Windows and macOS. Elsewhere a door that is for the user's own processes stays shut.
///
/// - On Windows what an earlier run started ended with that run's Job Objects, but for what it let
///   out of them on purpose: the guard, an app opened for the user. What a run beside this one
///   started is not refused. Only the one name of the owner's pipe, which a run holds from its
///   start to its end, keeps a second from running, so two that serve it under different names are
///   not kept apart.
/// - On macOS [`Peer::facts`] refuses it, whether that run lives or not, once both runs have called
///   [`adopt_orphans`]. It cannot for a run of an Eileen from before there were marks, nor once a
///   process of the user's has taken the run's mark away. A file that one adds there lets nothing
///   in, but can refuse every caller from outside until the next boot.
/// - On Linux what outlives a run is a child of the user's service manager, as the user's own
///   background processes are.
///
/// It promises nothing, on any OS, of a process that something outside the jobs started because a
/// job's process asked it to: launchd, the Task Scheduler, a terminal multiplexer's server.
#[must_use]
pub const fn refuses_what_other_runs_started() -> bool {
    cfg!(any(windows, target_os = "macos"))
}

/// The process that owns the client end of a loopback TCP connection: `local` is the
/// server's end and `peer` the client's, as the server's socket reports them. `None` when the
/// OS lists no such connection, which a client that already closed leaves. Open the answer
/// with [`Peer::open`] and the moment the connection was accepted.
///
/// On Linux one `sock_diag` request finds the client's socket, IPv4 or an IPv6 socket that
/// connected through IPv4-mapped addresses, and a walk of the user's `/proc/<pid>/fd` folders
/// finds the process that holds it. `None` also when the socket is another user's, and when
/// more than one process holds it, as one does after a `fork`. The walk counts only processes
/// whose descriptors it can read: a holder that is not dumpable is not counted, so with one
/// beside it the other holder is named alone.
///
/// On macOS it reads the sockets of every process of the user's, and answers `None` in the same
/// cases; a holder of another user's is not counted, nor is one by any other means than an open
/// descriptor.
#[cfg_attr(
    not(any(windows, target_os = "linux", target_os = "macos")),
    expect(clippy::missing_const_for_fn, reason = "it could be const only where it is not built")
)]
pub fn tcp_client_pid(local: SocketAddrV4, peer: SocketAddrV4) -> Result<Option<u32>, IpcError> {
    sys::tcp_client_pid(local, peer)
}

/// Whether the file at `path` has a protected DACL that grants only the current user. On Linux
/// and macOS: whether it is the user's, with nothing for group or others and no access ACL.
#[cfg(all(any(windows, target_os = "linux", target_os = "macos"), test))]
pub(crate) fn file_grants_only_user(path: &Path) -> Result<bool, IpcError> {
    sys::file_grants_only_user(path)
}

/// Writes `bytes` to `path` in a file whose protected DACL grants only the current user. The
/// bytes go to a new file in the same folder, made with that DACL, which is then renamed over
/// `path`, so a token never sits in a file with inherited access, and a reader sees the old
/// file or the new one, never part of one. On Linux the new file has mode 0600, and the sticky
/// bit that keeps a file in the runtime folder from being cleaned up. On macOS it has mode 0600
/// and an empty access control list, whatever its folder's says new files inherit.
#[cfg_attr(
    not(any(windows, target_os = "linux", target_os = "macos")),
    expect(clippy::missing_const_for_fn, reason = "it could be const only where it is not built")
)]
pub fn write_user_only(path: &Path, bytes: &[u8]) -> Result<(), IpcError> {
    sys::write_user_only(path, bytes)
}
