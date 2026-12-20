//! The crate's only unsafe code: the Win32 calls behind `WinPathProbe`, and in modules of their
//! own the zone reader's ([`zone`]) and the shell thread's ([`window`], [`raw_input`],
//! [`hotkey`]). Every
//! function here is safe to call; each unsafe block holds one operation and says why its
//! preconditions hold.
//!
//! None of these functions checks a path's form: the caller passes only paths
//! `eileen_platform::path_allow_listed` accepts to anything that opens a file.

pub(crate) mod hotkey;
pub(crate) mod raw_input;
pub(crate) mod window;
pub(crate) mod zone;

use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};

use eileen_platform::PlatformError;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_HANDLE_EOF, ERROR_PATH_NOT_FOUND, HANDLE,
};
use windows::Win32::NetworkManagement::NetManagement::{NERR_NetNameNotFound, NetApiBufferFree};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FileAttributeTagInfo, FindClose, FindFirstFileNameW, FindNextFileNameW,
    GETFINALPATHNAMEBYHANDLE_FLAGS, GetFileInformationByHandle, GetFileInformationByHandleEx,
    GetFinalPathNameByHandleW, GetFullPathNameW, GetShortPathNameW,
    MAXIMUM_REPARSE_DATA_BUFFER_SIZE, NetShareGetInfo, OPEN_EXISTING, QueryDosDeviceW,
    SHARE_INFO_1, VOLUME_NAME_DOS,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;
use windows::Win32::System::SystemInformation::{
    COMPUTER_NAME_FORMAT, ComputerNameDnsFullyQualified, ComputerNameDnsHostname,
    ComputerNameNetBIOS, ComputerNamePhysicalDnsFullyQualified, ComputerNamePhysicalDnsHostname,
    ComputerNamePhysicalNetBIOS, GetComputerNameExW,
};
use windows::core::{HRESULT, HSTRING, PCWSTR, PWSTR};

/// The longest path a wide-character Win32 call returns, in UTF-16 units with its NUL.
const LONGEST: usize = 32_768;

/// Room for the longest computer name of any format, in UTF-16 units.
const NAME_ROOM: u32 = 1_024;

/// An open file or folder, closed on drop.
#[derive(Debug)]
pub(crate) struct File(OwnedHandle);

impl File {
    fn raw(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }
}

/// Whether [`open`] follows a link at the end of the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Last {
    /// Opens a symbolic link or junction itself.
    Link,
    /// Opens what it leads to.
    Followed,
}

fn os(call: &'static str, error: &windows::core::Error) -> PlatformError {
    PlatformError::Os { call, code: i64::from(error.code().0) }
}

fn last_error(call: &'static str) -> PlatformError {
    os(call, &windows::core::Error::from_thread())
}

const fn too_long(call: &'static str) -> PlatformError {
    PlatformError::Refused { what: call, reason: "the answer is longer than any path" }
}

/// The text of the first `written` units of `buffer`, for a call that answers 0 on failure
/// and the size it needs when `buffer` is too small.
fn answer(call: &'static str, buffer: &[u16], written: u32) -> Result<String, PlatformError> {
    if written == 0 {
        return Err(last_error(call));
    }
    let units = usize::try_from(written)
        .ok()
        .and_then(|written| buffer.get(..written).filter(|_| written < buffer.len()))
        .ok_or_else(|| too_long(call))?;
    String::from_utf16(units)
        .map_err(|_| PlatformError::Refused { what: call, reason: "not valid UTF-16" })
}

/// `GetFullPathNameW`: `path` with `..`, `.`, separators and trailing dots and spaces applied.
pub(crate) fn full_path(path: &str) -> Result<String, PlatformError> {
    let name = HSTRING::from(path);
    let mut buffer = vec![0_u16; LONGEST];
    // SAFETY: `name` is a NUL-terminated wide string that outlives the call, `buffer` is
    // writable for the length the slice gives, and no pointer to the file part is asked for.
    let written = unsafe { GetFullPathNameW(&name, Some(&mut buffer), None) };
    answer("GetFullPathNameW", &buffer, written)
}

/// Opens `path` to read its attributes, sharing it fully; `None` when it does not exist.
pub(crate) fn open(path: &str, last: Last) -> Result<Option<File>, PlatformError> {
    let name = HSTRING::from(path);
    let flags = match last {
        Last::Link => FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
        Last::Followed => FILE_FLAG_BACKUP_SEMANTICS,
    };
    // SAFETY: `name` is a NUL-terminated wide string that outlives the call; no security
    // attributes or template are passed, and the handle is not inheritable.
    let opened = unsafe {
        CreateFileW(
            &name,
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            flags,
            None,
        )
    };
    match opened {
        // SAFETY: CreateFileW just returned this handle to this process, which owns it alone.
        Ok(handle) => Ok(Some(File(unsafe { OwnedHandle::from_raw_handle(handle.0) }))),
        Err(error) if missing(&error) => Ok(None),
        Err(error) => Err(os("CreateFileW", &error)),
    }
}

fn missing(error: &windows::core::Error) -> bool {
    [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND]
        .into_iter()
        .any(|code| error.code() == HRESULT::from_win32(code.0))
}

/// The reparse tag of an open file that is a reparse point; `None` for any other.
pub(crate) fn reparse_tag(file: &File) -> Result<Option<u32>, PlatformError> {
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    let size = u32::try_from(size_of::<FILE_ATTRIBUTE_TAG_INFO>()).unwrap_or(u32::MAX);
    // SAFETY: the handle is open with read-attributes access while `file` lives, and `info` is
    // a writable FILE_ATTRIBUTE_TAG_INFO of `size` bytes, as FileAttributeTagInfo requires.
    unsafe {
        GetFileInformationByHandleEx(file.raw(), FileAttributeTagInfo, (&raw mut info).cast(), size)
    }
    .map_err(|error| os("GetFileInformationByHandleEx", &error))?;
    let reparse =
        FILE_FLAGS_AND_ATTRIBUTES(info.FileAttributes).contains(FILE_ATTRIBUTE_REPARSE_POINT);
    Ok(reparse.then_some(info.ReparseTag))
}

/// The raw `REPARSE_DATA_BUFFER` of a reparse point opened with [`Last::Link`].
pub(crate) fn reparse_data(file: &File) -> Result<Vec<u8>, PlatformError> {
    let mut buffer = vec![0_u8; usize::try_from(MAXIMUM_REPARSE_DATA_BUFFER_SIZE).unwrap_or(0)];
    let room = u32::try_from(buffer.len()).unwrap_or(0);
    let mut returned = 0_u32;
    // SAFETY: the handle is open while `file` lives; the control code takes no input, the
    // output buffer is writable for `room` bytes, `returned` is a writable u32, and the call
    // is synchronous because the handle was not opened for overlapped IO.
    unsafe {
        DeviceIoControl(
            file.raw(),
            FSCTL_GET_REPARSE_POINT,
            None,
            0,
            Some(buffer.as_mut_ptr().cast()),
            room,
            Some(&raw mut returned),
            None,
        )
    }
    .map_err(|error| os("DeviceIoControl", &error))?;
    buffer.truncate(usize::try_from(returned).unwrap_or(0));
    Ok(buffer)
}

/// `GetFinalPathNameByHandleW` of an open file: its normalised name with its drive letter.
pub(crate) fn final_name(file: &File) -> Result<String, PlatformError> {
    let mut buffer = vec![0_u16; LONGEST];
    // SAFETY: the handle is open while `file` lives and `buffer` is writable for the length the
    // slice gives.
    let written = unsafe {
        GetFinalPathNameByHandleW(
            file.raw(),
            &mut buffer,
            GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0),
        )
    };
    answer("GetFinalPathNameByHandleW", &buffer, written)
}

/// How many names an open file has.
pub(crate) fn link_count(file: &File) -> Result<u32, PlatformError> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open with read-attributes access while `file` lives, and `info` is
    // a writable BY_HANDLE_FILE_INFORMATION.
    unsafe { GetFileInformationByHandle(file.raw(), &raw mut info) }
        .map_err(|error| os("GetFileInformationByHandle", &error))?;
    Ok(info.nNumberOfLinks)
}

/// Closes a `FindFirstFileNameW` search on drop.
struct Search(HANDLE);

impl Drop for Search {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful FindFirstFileNameW and is closed only here.
        let _closed = unsafe { FindClose(self.0) };
    }
}

/// The names of the file at `path`, each from its volume's root (`\folder\file`), at most
/// `most`; [`PlatformError::Refused`] when there are more.
pub(crate) fn file_names(path: &str, most: usize) -> Result<Vec<String>, PlatformError> {
    let name = HSTRING::from(path);
    let mut buffer = vec![0_u16; LONGEST];
    let mut length = u32::try_from(buffer.len()).unwrap_or(0);
    // SAFETY: `name` is a NUL-terminated wide string that outlives the call, `length` holds
    // the room in `buffer`, which is writable for that many units, and no flags are passed.
    let search =
        unsafe { FindFirstFileNameW(&name, 0, &raw mut length, PWSTR(buffer.as_mut_ptr())) }
            .map(Search)
            .map_err(|error| os("FindFirstFileNameW", &error))?;
    let mut names = vec![link_name(&buffer, length)?];
    loop {
        length = u32::try_from(buffer.len()).unwrap_or(0);
        // SAFETY: the search handle is open while `search` lives, `length` holds the room in
        // `buffer`, which is writable for that many units.
        let next =
            unsafe { FindNextFileNameW(search.0, &raw mut length, PWSTR(buffer.as_mut_ptr())) };
        match next {
            Ok(()) if names.len() < most => names.push(link_name(&buffer, length)?),
            Ok(()) => {
                return Err(PlatformError::Refused { what: "path", reason: "too many hard links" });
            }
            Err(error) if error.code() == HRESULT::from_win32(ERROR_HANDLE_EOF.0) => {
                return Ok(names);
            }
            Err(error) => return Err(os("FindNextFileNameW", &error)),
        }
    }
}

/// One name from a `FindFirstFileNameW` buffer, whose length counts its NUL.
fn link_name(buffer: &[u16], length: u32) -> Result<String, PlatformError> {
    let units = usize::try_from(length).ok().and_then(|length| buffer.get(..length));
    let name = units.ok_or_else(|| too_long("FindFirstFileNameW"))?;
    // Cut at the first NUL whatever the length says: the call documents the length only when
    // the buffer was too small.
    let name = name.split(|unit| *unit == 0).next().unwrap_or_default();
    String::from_utf16(name)
        .map_err(|_| PlatformError::Refused { what: "path", reason: "not valid UTF-16" })
}

/// What the drive or volume name `name` (`C:`, `Volume{...}`) stands for in the object
/// manager, the first answer of `QueryDosDeviceW`. It reads names only and touches no disk.
pub(crate) fn dos_device(name: &str) -> Result<String, PlatformError> {
    let name = HSTRING::from(name);
    let mut buffer = vec![0_u16; LONGEST];
    // SAFETY: `name` is a NUL-terminated wide string that outlives the call, and `buffer` is
    // writable for the length the slice gives.
    let written = unsafe { QueryDosDeviceW(&name, Some(&mut buffer)) };
    if written == 0 {
        return Err(last_error("QueryDosDeviceW"));
    }
    let first = buffer.split(|unit| *unit == 0).next().unwrap_or_default();
    String::from_utf16(first)
        .map_err(|_| PlatformError::Refused { what: "drive", reason: "not valid UTF-16" })
}

/// `GetShortPathNameW` of an existing path.
pub(crate) fn short_path(path: &str) -> Result<String, PlatformError> {
    let name = HSTRING::from(path);
    let mut buffer = vec![0_u16; LONGEST];
    // SAFETY: `name` is a NUL-terminated wide string that outlives the call, and `buffer` is
    // writable for the length the slice gives.
    let written = unsafe { GetShortPathNameW(&name, Some(&mut buffer)) };
    answer("GetShortPathNameW", &buffer, written)
}

/// Every name this computer answers to, in each format `GetComputerNameExW` gives that is set.
pub(crate) fn computer_names() -> Vec<String> {
    let formats: [COMPUTER_NAME_FORMAT; 6] = [
        ComputerNameNetBIOS,
        ComputerNameDnsHostname,
        ComputerNameDnsFullyQualified,
        ComputerNamePhysicalNetBIOS,
        ComputerNamePhysicalDnsHostname,
        ComputerNamePhysicalDnsFullyQualified,
    ];
    formats.into_iter().filter_map(computer_name).filter(|name| !name.is_empty()).collect()
}

fn computer_name(format: COMPUTER_NAME_FORMAT) -> Option<String> {
    let mut buffer = vec![0_u16; usize::try_from(NAME_ROOM).unwrap_or(0)];
    let mut size = NAME_ROOM;
    // SAFETY: `buffer` is writable for `size` units, which `size` says, and the call writes
    // the length it used back into `size`.
    unsafe { GetComputerNameExW(format, Some(PWSTR(buffer.as_mut_ptr())), &raw mut size) }.ok()?;
    let units = buffer.get(..usize::try_from(size).ok()?)?;
    String::from_utf16(units).ok()
}

/// Frees a buffer the network management functions allocated, on drop.
struct NetBuffer(*mut SHARE_INFO_1);

impl Drop for NetBuffer {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the pointer came from NetShareGetInfo, which allocated it with the
            // network management allocator, and it is freed only here.
            let _freed = unsafe { NetApiBufferFree(Some(self.0.cast_const().cast())) };
        }
    }
}

/// The `shi1_type` of this machine's share `share` (`NetShareGetInfo` at level 1, which needs
/// no administrator rights); `None` when this machine has no such share.
pub(crate) fn share_type(share: &str) -> Result<Option<u32>, PlatformError> {
    let name = HSTRING::from(share);
    let mut info: *mut SHARE_INFO_1 = std::ptr::null_mut();
    // SAFETY: a null server name asks this machine; `name` is a NUL-terminated wide string
    // that outlives the call, and `info` is a writable pointer the call sets to its buffer.
    let status = unsafe { NetShareGetInfo(PCWSTR::null(), &name, 1, (&raw mut info).cast()) };
    let info = NetBuffer(info);
    if status == NERR_NetNameNotFound {
        return Ok(None);
    }
    if status != 0 || info.0.is_null() {
        return Err(PlatformError::Os { call: "NetShareGetInfo", code: i64::from(status) });
    }
    // SAFETY: on success at level 1 the buffer holds one SHARE_INFO_1, which the allocator
    // aligned for any structure, and it lives until `info` is dropped below.
    let found = unsafe { info.0.read() };
    Ok(Some(found.shi1_type.0))
}

/// Making junctions in the tests, which needs no privilege, unlike a symbolic link.
#[cfg(test)]
pub(crate) mod junction {
    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};

    use windows::Win32::Foundation::{GENERIC_WRITE, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_MODE,
        OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
    use windows::core::HSTRING;

    /// Makes the empty folder `folder` a junction with the reparse data `data`.
    pub(crate) fn set(folder: &str, data: &[u8]) -> windows::core::Result<()> {
        let name = HSTRING::from(folder);
        // SAFETY: `name` is a NUL-terminated wide string that outlives the call; no security
        // attributes or template are passed.
        let handle = unsafe {
            CreateFileW(
                &name,
                GENERIC_WRITE.0,
                FILE_SHARE_MODE::default(),
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                None,
            )
        }?;
        // SAFETY: CreateFileW just returned this handle to this process, which owns it alone.
        let owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
        let size = u32::try_from(data.len()).unwrap_or(u32::MAX);
        // SAFETY: the handle is open for writing while `owned` lives, the input buffer is
        // readable for `size` bytes, nothing is written back, and the call is synchronous.
        unsafe {
            DeviceIoControl(
                HANDLE(owned.as_raw_handle()),
                FSCTL_SET_REPARSE_POINT,
                Some(data.as_ptr().cast()),
                size,
                None,
                0,
                None,
                None,
            )
        }
    }
}

/// Defining drive letters in the tests: a name in the user's own device map, removed on drop.
#[cfg(test)]
pub(crate) mod drive {
    use windows::Win32::Storage::FileSystem::{
        DDD_EXACT_MATCH_ON_REMOVE, DDD_RAW_TARGET_PATH, DDD_REMOVE_DEFINITION, DefineDosDeviceW,
    };
    use windows::core::HSTRING;

    /// A drive letter defined as an object manager path, removed on drop.
    pub(crate) struct Defined {
        name: HSTRING,
        target: HSTRING,
    }

    impl Defined {
        /// Defines `name` (`Q:`) as `target` (`\Device\NamedPipe`, `\??\C:\x`).
        pub(crate) fn new(name: &str, target: &str) -> windows::core::Result<Self> {
            let (name, target) = (HSTRING::from(name), HSTRING::from(target));
            // SAFETY: both are NUL-terminated wide strings that outlive the call.
            unsafe { DefineDosDeviceW(DDD_RAW_TARGET_PATH, &name, &target) }?;
            Ok(Self { name, target })
        }
    }

    impl Drop for Defined {
        fn drop(&mut self) {
            let flags = DDD_RAW_TARGET_PATH | DDD_REMOVE_DEFINITION | DDD_EXACT_MATCH_ON_REMOVE;
            // SAFETY: both are NUL-terminated wide strings that outlive the call, and the exact
            // match removes only the definition `new` made.
            let _removed = unsafe { DefineDosDeviceW(flags, &self.name, &self.target) };
        }
    }
}
