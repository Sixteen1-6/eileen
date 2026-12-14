//! The pipe types where they are not built yet: every constructor answers
//! [`IpcError::Unsupported`], so neither type ever has a value and no method can run.

use std::convert::Infallible;
use std::future::Ready;
use std::io;
use std::net::SocketAddrV4;
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use super::{Connection, IpcError, Moment};

/// A server that cannot exist.
#[derive(Debug)]
pub(super) struct Server {
    never: Infallible,
}

impl Server {
    pub(super) const fn bind(_name: &str, _max_instances: Option<usize>) -> Result<Self, IpcError> {
        Err(IpcError::Unsupported)
    }

    pub(super) const fn accept(&mut self) -> Ready<Result<Conn, IpcError>> {
        match self.never {}
    }
}

/// A connection that cannot exist.
#[derive(Debug)]
pub(super) struct Conn {
    never: Infallible,
}

impl Conn {
    pub(super) const fn connect(_name: &str) -> Result<Self, IpcError> {
        Err(IpcError::Unsupported)
    }
}

impl Connection for Conn {
    fn client_pid(&self) -> Result<u32, IpcError> {
        match self.never {}
    }

    fn server_pid(&self) -> Result<u32, IpcError> {
        match self.never {}
    }

    fn since(&self) -> Moment {
        match self.never {}
    }
}

impl AsyncRead for Conn {
    fn poll_read(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        _buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.never {}
    }
}

impl AsyncWrite for Conn {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        _buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.never {}
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.never {}
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.never {}
    }
}

/// The system's clock now, in Windows' file time units, so a [`Moment`] means the same on
/// every OS.
pub(super) fn now() -> Moment {
    // 1601-01-01 to 1970-01-01, in 100 ns steps.
    const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;
    use eileen_stdx::clock::Clock as _;

    // Microseconds since 1970, from the real clock every crate reads.
    let micros = eileen_stdx::clock::system().wall().0;
    let since_epoch = u64::try_from(micros).unwrap_or(0).saturating_mul(10);
    Moment(UNIX_EPOCH_AS_FILETIME.saturating_add(since_epoch))
}

/// A process that cannot be opened here.
#[derive(Debug)]
pub(super) struct Peer {
    never: Infallible,
}

impl Peer {
    pub(super) const fn open(_pid: u32, _since: Moment) -> Result<Self, IpcError> {
        Err(IpcError::Unsupported)
    }

    pub(super) const fn image(&self) -> Result<Option<String>, IpcError> {
        match self.never {}
    }

    pub(super) const fn facts(&self, _jobs: &super::Jobs) -> Result<super::PeerFacts, IpcError> {
        match self.never {}
    }
}

pub(super) const fn tcp_client_pid(
    _local: SocketAddrV4,
    _peer: SocketAddrV4,
) -> Result<Option<u32>, IpcError> {
    Err(IpcError::Unsupported)
}

pub(super) const fn write_user_only(_path: &Path, _bytes: &[u8]) -> Result<(), IpcError> {
    Err(IpcError::Unsupported)
}
