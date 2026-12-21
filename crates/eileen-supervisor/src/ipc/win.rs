//! The pipe types on Windows, over tokio's named pipes. The calls tokio has no safe form of
//! (an instance with a security descriptor, the process ids, the clock) are in the crate's
//! `ffi` module.

use std::ffi::OsString;
use std::io;
use std::io::Write as _;
use std::net::SocketAddrV4;
use std::os::windows::io::{AsHandle as _, OwnedHandle};
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_BUSY,
};

use super::{Connection, IpcError, Moment, pipe_path};
use crate::ffi::{peer, pipe};

/// The Win32 code of an OS error, when it has one.
fn os_code(error: &io::Error) -> Option<u32> {
    error.raw_os_error().and_then(|code| u32::try_from(code).ok())
}

/// [`IpcError::NoRuntime`] outside a tokio runtime, where tokio would panic as it joins a pipe
/// to the runtime.
fn runtime_here() -> Result<(), IpcError> {
    tokio::runtime::Handle::try_current().map(drop).map_err(|_none| IpcError::NoRuntime)
}

/// The system's clock now.
pub(super) fn now() -> Moment {
    Moment(pipe::now_filetime())
}

#[derive(Debug)]
pub(super) struct Server {
    name: String,
    path: String,
    max_instances: Option<usize>,
    /// The instance clients reach: listening, or, while `connected_at` is set, connected and
    /// waiting for the instance that takes its place.
    front: NamedPipeServer,
    /// When `front`'s client connected, while that connection has not been handed over. It is
    /// read once, as the client connects, so a later retry does not move the moment forward
    /// past a process that took the client's id in between.
    connected_at: Option<Moment>,
}

impl Server {
    pub(super) fn bind(name: &str, max_instances: Option<usize>) -> Result<Self, IpcError> {
        let path = pipe_path(name)?;
        runtime_here()?;
        let front = pipe::create_instance(&path, true, max_instances).map_err(|fault| {
            // With the first-instance flag an existing pipe answers access denied, whatever
            // its DACL says; a full one may answer busy. Either way the name is not ours.
            let taken = [ERROR_ACCESS_DENIED.0, ERROR_PIPE_BUSY.0];
            if fault.call == pipe::CREATE
                && os_code(&fault.source).is_some_and(|c| taken.contains(&c))
            {
                IpcError::NameTaken { name: name.to_owned() }
            } else {
                IpcError::Os { call: fault.call, source: fault.source }
            }
        })?;
        Ok(Self { name: name.to_owned(), path, max_instances, front, connected_at: None })
    }

    pub(super) async fn accept(&mut self) -> Result<Conn, IpcError> {
        let since = if let Some(at) = self.connected_at {
            at
        } else {
            // The only await: a caller that drops this future leaves `front` listening, or
            // connected with the client still on it for the next call to find. mio, under
            // tokio, takes ERROR_NO_DATA for success, so a client that closed before the
            // connect completed usually shows as connected and reads nothing.
            loop {
                let Err(source) = self.front.connect().await else { break };
                // A failed connect can leave the instance half open. Disconnecting clears
                // it, so the next connect starts it listening again; an instance with no
                // client only reports that.
                let _no_client = self.front.disconnect();
                // A client that closed before the connect completed is no fault of the
                // server's, and any process of the user can cause one at will, so it is not
                // the caller's to report: listen again.
                let gone = [ERROR_NO_DATA.0, ERROR_BROKEN_PIPE.0];
                if os_code(&source).is_none_or(|c| !gone.contains(&c)) {
                    return Err(IpcError::Os { call: "ConnectNamedPipe", source });
                }
            }
            let at = now();
            self.connected_at = Some(at);
            at
        };
        let next =
            pipe::create_instance(&self.path, false, self.max_instances).map_err(|fault| {
                IpcError::NextInstance {
                    name: self.name.clone(),
                    call: fault.call,
                    source: fault.source,
                }
            })?;
        self.connected_at = None;
        let connected = std::mem::replace(&mut self.front, next);
        Ok(Conn { end: End::Server(connected), since })
    }

    #[cfg(test)]
    pub(super) fn grants_only_user(&self) -> Result<bool, IpcError> {
        pipe::grants_only_user(self.front.as_handle(), pipe::USER_RIGHTS)
            .map_err(|fault| IpcError::Os { call: fault.call, source: fault.source })
    }
}

/// Which end of the pipe a connection holds.
#[derive(Debug)]
enum End {
    Server(NamedPipeServer),
    Client(NamedPipeClient),
}

#[derive(Debug)]
pub(super) struct Conn {
    end: End,
    since: Moment,
}

impl Conn {
    pub(super) fn connect(name: &str) -> Result<Self, IpcError> {
        let path = pipe_path(name)?;
        runtime_here()?;
        // tokio's defaults: read and write access, and identification-level impersonation, so
        // a server that is not the core learns who called and can do nothing as the caller.
        match ClientOptions::new().open(&path) {
            Ok(client) => Ok(Self { end: End::Client(client), since: now() }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                Err(IpcError::NoServer { name: name.to_owned() })
            }
            Err(e) if os_code(&e) == Some(ERROR_PIPE_BUSY.0) => {
                Err(IpcError::Busy { name: name.to_owned() })
            }
            Err(source) => Err(IpcError::Os { call: "CreateFileW", source }),
        }
    }
}

/// Closes the pipe at once, whatever the other end has not read. mio, under tokio, takes a write
/// of any size whole and leaves it running when the pipe is dropped, so that it is flushed, and
/// until it ends the handle and the buffer stay: for as long as the other end likes.
impl Drop for Conn {
    fn drop(&mut self) {
        let handle = match &self.end {
            End::Server(pipe) => pipe.as_handle(),
            End::Client(pipe) => pipe.as_handle(),
        };
        // An error only says that nothing was waiting.
        let _nothing_waiting = pipe::cancel_all(handle);
    }
}

impl Connection for Conn {
    fn client_pid(&self) -> Result<u32, IpcError> {
        let handle = match &self.end {
            End::Server(pipe) => pipe.as_handle(),
            End::Client(pipe) => pipe.as_handle(),
        };
        pipe::client_pid(handle)
            .map_err(|source| IpcError::Os { call: "GetNamedPipeClientProcessId", source })
    }

    fn server_pid(&self) -> Result<u32, IpcError> {
        let handle = match &self.end {
            End::Server(pipe) => pipe.as_handle(),
            End::Client(pipe) => pipe.as_handle(),
        };
        pipe::server_pid(handle)
            .map_err(|source| IpcError::Os { call: "GetNamedPipeServerProcessId", source })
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
        match &mut self.get_mut().end {
            End::Server(pipe) => Pin::new(pipe).poll_read(cx, buf),
            End::Client(pipe) => Pin::new(pipe).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Conn {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match &mut self.get_mut().end {
            End::Server(pipe) => Pin::new(pipe).poll_write(cx, buf),
            End::Client(pipe) => Pin::new(pipe).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut self.get_mut().end {
            End::Server(pipe) => Pin::new(pipe).poll_flush(cx),
            End::Client(pipe) => Pin::new(pipe).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut self.get_mut().end {
            End::Server(pipe) => Pin::new(pipe).poll_shutdown(cx),
            End::Client(pipe) => Pin::new(pipe).poll_shutdown(cx),
        }
    }
}

/// A process opened with query access.
#[derive(Debug)]
pub(super) struct Peer {
    process: OwnedHandle,
}

impl Peer {
    pub(super) fn open(pid: u32, since: Moment) -> Result<Self, IpcError> {
        let process = peer::open_process(pid)
            .map_err(|fault| IpcError::PeerGone { pid, source: fault.source })?;
        let created = peer::created(process.as_handle()).map_err(os)?;
        if created > since.as_filetime() {
            return Err(IpcError::PeerTooNew { pid });
        }
        Ok(Self { process })
    }

    pub(super) fn facts(&self, jobs: &super::Jobs) -> Result<super::PeerFacts, IpcError> {
        let image = self.image()?;
        let mut keys = Vec::new();
        let mut in_any_job = false;
        for (key, job) in jobs.snapshot() {
            let inside = crate::ffi::job::contains(job.as_handle(), self.process.as_handle())
                .map_err(|source| IpcError::Os { call: "IsProcessInJob", source })?;
            in_any_job |= inside;
            if inside && let Some(key) = key {
                keys.push(key);
            }
        }
        keys.sort_unstable();
        keys.dedup();
        Ok(super::PeerFacts { image, jobs: keys, in_any_job })
    }

    pub(super) fn image(&self) -> Result<Option<String>, IpcError> {
        peer::image(self.process.as_handle()).map(OsString::into_string).map(Result::ok).map_err(os)
    }
}

fn os(fault: pipe::Fault) -> IpcError {
    IpcError::Os { call: fault.call, source: fault.source }
}

pub(super) fn tcp_client_pid(
    local: SocketAddrV4,
    peer: SocketAddrV4,
) -> Result<Option<u32>, IpcError> {
    // The client's row in the table has its own end as local and the server's as remote.
    peer::tcp_owner(peer, local).map_err(os)
}

pub(super) fn write_user_only(path: &Path, bytes: &[u8]) -> Result<(), IpcError> {
    let bad = || IpcError::Os {
        call: "write_user_only",
        source: io::Error::new(io::ErrorKind::InvalidInput, "the path names no file in a folder"),
    };
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return Err(bad()) };
    let mut temporary = OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".{}.{}.tmp", std::process::id(), pipe::now_filetime()));
    let temporary = folder.join(temporary);
    let written = peer::create_user_only(&temporary).map_err(os).and_then(|mut file| {
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|source| IpcError::Os { call: "WriteFile", source })
    });
    // A rename keeps the file's own DACL, so `path` ends with the one made above.
    let renamed = written.and_then(|()| {
        std::fs::rename(&temporary, path)
            .map_err(|source| IpcError::Os { call: "MoveFileExW", source })
    });
    if renamed.is_err() {
        let _gone = std::fs::remove_file(&temporary);
    }
    renamed
}

/// Whether the file at `path` has a protected DACL that grants only the current user.
#[cfg(test)]
pub(super) fn file_grants_only_user(path: &Path) -> Result<bool, IpcError> {
    let file =
        std::fs::File::open(path).map_err(|source| IpcError::Os { call: "CreateFileW", source })?;
    pipe::grants_only_user(file.as_handle(), pipe::FILE_RIGHTS).map_err(os)
}
