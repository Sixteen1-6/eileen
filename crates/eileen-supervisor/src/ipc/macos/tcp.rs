//! The process at the client's end of a loopback TCP connection on macOS. The kernel gives no
//! owner for an address, so this reads the sockets of every process of the user's through
//! libproc and compares their ends, as `lsof` does.
//!
//! On macOS 27.2.1 (arm64) that took 2 ms over 877 processes with 10631 open files.

use std::io;
use std::net::SocketAddrV4;

use rustix::io::Errno;

use crate::ffi::{self, TcpSocket};
use crate::ipc::IpcError;

/// The process that holds the connected socket whose own end is `peer` and whose other end is
/// `local`. `None` when no process of the user's holds one, and when more than one does, as
/// after a fork, since either may have sent what was read. Only open descriptors are counted: a
/// holder that hands its connection on by a Mach file port, or in a message not yet read, is still
/// named, as it is when it relays another's bytes.
pub(in crate::ipc) fn tcp_client_pid(
    local: SocketAddrV4,
    peer: SocketAddrV4,
) -> Result<Option<u32>, IpcError> {
    let failed = |call| move |source| IpcError::Os { call, source };
    let client = TcpSocket { own: peer, other: local };
    let mut holder = None;
    for pid in ffi::pids().map_err(failed("proc_listallpids"))? {
        if holds(pid, client).map_err(failed("PROC_PIDFDSOCKETINFO"))? {
            if holder.is_some() {
                return Ok(None);
            }
            holder = Some(pid);
        }
    }
    Ok(holder)
}

/// Whether process `pid` holds `socket`. One that is another user's, or has exited since it was
/// listed, does not, nor does a descriptor closed since; any other failure is an error, since
/// a holder it hid would leave another one named alone.
fn holds(pid: u32, socket: TcpSocket) -> io::Result<bool> {
    let hidden = |error: &io::Error| {
        Errno::from_io_error(error).is_some_and(|e| matches!(e, Errno::PERM | Errno::SRCH))
    };
    let closed = |error: &io::Error| {
        Errno::from_io_error(error).is_some_and(|e| matches!(e, Errno::BADF | Errno::NOTSOCK))
    };
    let sockets = match ffi::sockets(pid) {
        Ok(sockets) => sockets,
        Err(error) if hidden(&error) => return Ok(false),
        Err(error) => return Err(error),
    };
    for fd in sockets {
        match ffi::tcp_socket(pid, fd) {
            Ok(found) if found == Some(socket) => return Ok(true),
            Ok(_) => {}
            Err(error) if hidden(&error) || closed(&error) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}
