//! The Win32 calls behind the `ipc` module's caller checks: opening the other end's process,
//! its creation time and image, the owner of a loopback connection, and a file written with a
//! DACL that grants only the current user.

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::net::SocketAddrV4;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::windows::io::{AsRawHandle as _, BorrowedHandle, FromRawHandle as _, OwnedHandle};
use std::path::Path;

use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, FILETIME, HANDLE, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
    TCP_TABLE_OWNER_PID_CONNECTIONS,
};
use windows::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    FILE_SHARE_NONE,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::{PCWSTR, PWSTR};

use super::pipe::{Fault, os_error, with_user_only_attributes};

/// The IPv4 address family of Windows sockets: the only constant this module needs from them,
/// so the `windows` crate's networking feature stays out.
const AF_INET: u32 = 2;

fn fault(call: &'static str) -> impl FnOnce(windows::core::Error) -> Fault {
    move |error| Fault { call, source: os_error(error) }
}

const fn filetime(time: FILETIME) -> u64 {
    ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64
}

/// Opens process `pid` with query access only, which every process of the user grants.
pub(crate) fn open_process(pid: u32) -> Result<OwnedHandle, Fault> {
    // SAFETY: OpenProcess takes plain values and returns a new handle or an error.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .map_err(fault("OpenProcess"))?;
    // SAFETY: OpenProcess just returned this handle to this process, which owns it alone.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

/// When the process behind `process` was created, as a file time.
pub(crate) fn created(process: BorrowedHandle<'_>) -> Result<u64, Fault> {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: the borrow keeps the handle, opened with query access, alive across the call,
    // and the four outputs are writable.
    unsafe {
        GetProcessTimes(
            HANDLE(process.as_raw_handle()),
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .map_err(fault("GetProcessTimes"))?;
    Ok(filetime(created))
}

/// The full path of the executable of the process behind `process`, as Win32 spells it.
pub(crate) fn image(process: BorrowedHandle<'_>) -> Result<OsString, Fault> {
    // Long paths can run to 32,767 characters, the most a Win32 path holds.
    let mut buffer = vec![0_u16; 32_768];
    let mut len = u32::try_from(buffer.len()).unwrap_or(0);
    // SAFETY: the borrow keeps the handle, opened with query access, alive across the call;
    // the buffer is writable for `len` characters and `len` is a writable u32.
    unsafe {
        QueryFullProcessImageNameW(
            HANDLE(process.as_raw_handle()),
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &raw mut len,
        )
    }
    .map_err(fault("QueryFullProcessImageNameW"))?;
    let written = buffer.get(..usize::try_from(len).unwrap_or(0)).unwrap_or_default();
    Ok(OsString::from_wide(written))
}

/// The process that owns the IPv4 TCP connection whose local end is `local` and whose remote
/// end is `remote`, from the OS's table of connections with their owners; `None` when the
/// table holds no such connection.
pub(crate) fn tcp_owner(local: SocketAddrV4, remote: SocketAddrV4) -> Result<Option<u32>, Fault> {
    let call = "GetExtendedTcpTable";
    // The table grows between calls while connections open, so ask again with the size the
    // last call said it needs, a few times.
    let mut size: u32 = 16 * 1024;
    for _ in 0..4 {
        // 32-bit words, so the table's rows are aligned.
        let mut table = vec![0_u32; usize::try_from(size.div_ceil(4)).unwrap_or(0)];
        let mut len = size;
        // SAFETY: the buffer is writable for `len` bytes and aligned for the table, and `len`
        // is a writable u32.
        let code = unsafe {
            GetExtendedTcpTable(
                Some(table.as_mut_ptr().cast()),
                &raw mut len,
                false,
                AF_INET,
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            )
        };
        if code == ERROR_INSUFFICIENT_BUFFER.0 {
            size = len.saturating_add(4 * 1024);
            continue;
        }
        if code != NO_ERROR.0 {
            let source = io::Error::from_raw_os_error(i32::try_from(code).unwrap_or(i32::MAX));
            return Err(Fault { call, source });
        }
        let header: *const MIB_TCPTABLE_OWNER_PID = table.as_ptr().cast();
        // SAFETY: the call above wrote a table at the front of the buffer, which is aligned
        // for one and alive.
        let count = unsafe { (*header).dwNumEntries };
        let rows_at = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
        let room = size_of_val(table.as_slice()).saturating_sub(rows_at)
            / size_of::<MIB_TCPROW_OWNER_PID>();
        let count = usize::try_from(count).unwrap_or(0).min(room);
        let first: *const MIB_TCPROW_OWNER_PID = header.wrapping_byte_add(rows_at).cast();
        // SAFETY: the table holds `count` rows after its header, all inside the buffer, as
        // `room` checks, and the buffer lives as long as the slice.
        let rows = unsafe { std::slice::from_raw_parts(first, count) };
        let owner = rows.iter().find(|row| {
            endpoint(row.dwLocalAddr, row.dwLocalPort) == local
                && endpoint(row.dwRemoteAddr, row.dwRemotePort) == remote
        });
        return Ok(owner.map(|row| row.dwOwningPid));
    }
    Err(Fault {
        call,
        source: io::Error::from_raw_os_error(ERROR_INSUFFICIENT_BUFFER.0.cast_signed()),
    })
}

/// An address and port as the TCP table stores them: both in network byte order, the port in
/// the low 16 bits.
fn endpoint(addr: u32, port: u32) -> SocketAddrV4 {
    let port = u16::try_from(port & 0xFFFF).unwrap_or(0);
    SocketAddrV4::new(addr.to_ne_bytes().into(), u16::from_be(port))
}

/// Creates the new file `path`, which must not exist, with a protected DACL that grants only
/// the current user, and returns it open for writing.
pub(crate) fn create_user_only(path: &Path) -> Result<File, Fault> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    with_user_only_attributes(|attributes| {
        // SAFETY: `wide` is a NUL-terminated path that lives across the call, and `attributes`
        // points at a SECURITY_ATTRIBUTES whose descriptor, ACL and SID outlive the call.
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                FILE_SHARE_NONE,
                Some(attributes),
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .map_err(fault("CreateFileW"))?;
        // SAFETY: CreateFileW just returned this handle to this process, which owns it alone.
        let owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
        Ok(File::from(owned))
    })
}
