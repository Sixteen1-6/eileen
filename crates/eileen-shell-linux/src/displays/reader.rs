//! The reader: a named thread of its own for each watch, which waits on the watch's uevent socket
//! and tells the display half of each drm uevent the kernel sent. tokio 1.53.3, the workspace's, puts
//! a raw socket on its reactor only through `AsyncFd::register`, which is `unsafe` (its safe
//! `AsyncFd::new` is deprecated as unsound, tokio#8587), and the crate forbids `unsafe`; so the
//! socket waits in a blocking `poll` here and never touches the runtime.
//!
//! - It polls the socket and its stop, a socket pair whose other end the display half holds:
//!   when that end drops, with the watch, the thread wakes and ends. It also ends when the
//!   display half's channel has closed, a test's socket ends, or a read fails.
//! - It tells the display half through a channel of one place: a drm uevent heard while one is
//!   already waiting there is the same news, so the channel never holds more.
//! - It reads every message waiting before it polls again, each into one buffer of
//!   [`MAX_MESSAGE`] bytes.

use std::io;
use std::os::fd::OwnedFd;

use rustix::event::{PollFd, PollFlags};
use rustix::io::Errno;
use rustix::net::netlink::{self, SocketAddrNetlink};
use rustix::net::{AddressFamily, RecvFlags, SocketAddrAny, SocketFlags, SocketType};
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;

use crate::uevent::{MAX_MESSAGE, Uevent};

/// The multicast group the kernel sends its uevents to; udev's daemon sends its own on group 2.
const KERNEL_GROUP: u32 = 1;
/// The name of the readers' threads, within Linux's 15 bytes.
const THREAD: &str = "eileen-uevents";

/// A reader under way: what it heard, and its stop.
#[derive(Debug)]
pub(crate) struct Reader {
    /// A drm uevent heard, or messages the kernel dropped; closed once the reader has ended.
    pub(crate) heard: mpsc::Receiver<()>,
    /// Its end of the stop: the reader ends once it drops.
    pub(crate) _stop: OwnedFd,
}

/// Starts the reader of `socket`, whose messages count only from the kernel when `kernel` is
/// true, as each on a test's socket counts as the kernel's.
pub(crate) fn start(socket: OwnedFd, kernel: bool) -> io::Result<Reader> {
    rustix::io::ioctl_fionbio(&socket, true)?;
    let (stop, stopped) = rustix::net::socketpair(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )?;
    let (tell, heard) = mpsc::channel(1);
    // Detached: it ends when its stop drops, which the display half holds.
    drop(eileen_stdx::thread::spawn_named(THREAD, move || read(&socket, kernel, &stopped, &tell))?);
    Ok(Reader { heard, _stop: stop })
}

/// Opens a socket on the kernel's uevent group, non-blocking.
pub(crate) fn kernel_socket() -> io::Result<OwnedFd> {
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    let socket = rustix::net::socket_with(
        AddressFamily::NETLINK,
        SocketType::RAW,
        flags,
        Some(netlink::KOBJECT_UEVENT),
    )?;
    rustix::net::bind(&socket, &SocketAddrNetlink::new(0, KERNEL_GROUP))?;
    Ok(socket)
}

/// The reader's thread: polls `socket` and `stopped` until it ends, telling `heard`.
fn read(socket: &OwnedFd, kernel: bool, stopped: &OwnedFd, heard: &mpsc::Sender<()>) {
    let mut buffer = vec![0; MAX_MESSAGE];
    loop {
        let mut fds = [PollFd::new(socket, PollFlags::IN), PollFd::new(stopped, PollFlags::IN)];
        match rustix::event::poll(&mut fds, None) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(errno) => {
                ended(&errno.into());
                return;
            }
        }
        // Nothing is written to the stop: any event on it is its other end's drop.
        let [_, stop] = &fds;
        if !stop.revents().is_empty() {
            return;
        }
        loop {
            match receive(socket, &mut buffer, kernel) {
                Ok(Read::Drm | Read::Lost) => match heard.try_send(()) {
                    Ok(()) | Err(TrySendError::Full(())) => {}
                    Err(TrySendError::Closed(())) => return,
                },
                Ok(Read::Other) => {}
                Ok(Read::End) => return,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => {
                    ended(&error);
                    return;
                }
            }
        }
    }
}

/// Logs the reader's end on `error`.
fn ended(error: &io::Error) {
    tracing::warn!(%error, "display changes are no longer reported: the uevent socket failed");
}

/// Whether `sender` is the kernel: a netlink address with port id 0.
pub(crate) fn from_kernel(sender: Option<SocketAddrAny>) -> bool {
    sender
        .and_then(|sender| SocketAddrNetlink::try_from(sender).ok())
        .is_some_and(|sender| sender.pid() == 0)
}

/// What one read of a socket brought.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Read {
    /// A drm uevent from the kernel.
    Drm,
    /// Anything else, or nothing (an interrupted read).
    Other,
    /// The kernel dropped messages for want of room.
    Lost,
    /// The end of a test's socket, whose other end closed.
    End,
}

/// Reads one message of `socket` into `buffer`; [`Errno::AGAIN`] when none waits.
pub(crate) fn receive(socket: &OwnedFd, buffer: &mut [u8], kernel: bool) -> io::Result<Read> {
    let received = rustix::net::recvfrom(socket, &mut *buffer, RecvFlags::TRUNC);
    read_of(received, buffer, kernel)
}

/// What a read that `received` into `buffer` brought: its length in all and its sender, or an
/// error. A message longer than the buffer is no uevent, and the kernel's socket takes one only
/// from the kernel.
pub(crate) fn read_of(
    received: rustix::io::Result<(usize, usize, Option<SocketAddrAny>)>,
    buffer: &[u8],
    kernel: bool,
) -> io::Result<Read> {
    match received {
        // A process can send an empty message to the kernel's socket, which has no end.
        Ok((_, 0, _)) if !kernel => Ok(Read::End),
        Ok((_, length, sender)) => {
            let taken = !kernel || from_kernel(sender);
            let message = buffer.get(..length).filter(|_| taken);
            let drm = message.and_then(Uevent::parse).is_some_and(|event| event.is_drm());
            Ok(if drm { Read::Drm } else { Read::Other })
        }
        Err(Errno::NOBUFS) => Ok(Read::Lost),
        Err(Errno::INTR) => Ok(Read::Other),
        Err(errno) => Err(errno.into()),
    }
}
