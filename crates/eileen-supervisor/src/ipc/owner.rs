//! [`belongs_to_the_user`], for whoever has to know what another program makes of a file or a
//! folder that is somebody else's. Git, for one, uses no repository of another user
//! (`tests::ipc::owner`).

use std::io;
use std::path::Path;

/// Whether what is at `path` belongs to the user that this process runs as. Of a link it says whose
/// the link is, and nothing of what it leads to. On Windows what the administrators own is the
/// user's too while this process runs with their rights, since Windows makes them the owners of
/// what such a process creates.
pub fn belongs_to_the_user(path: &Path) -> io::Result<bool> {
    owned(path)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn owned(path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;

    let owner = path.symlink_metadata()?.uid();
    Ok(owner == rustix::process::geteuid().as_raw())
}

#[cfg(windows)]
fn owned(path: &Path) -> io::Result<bool> {
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::AsHandle as _;

    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, READ_CONTROL,
    };

    // With the first a folder opens too, and with the second a link and not what it leads to.
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
    let mut options = File::options();
    let there = options.access_mode(READ_CONTROL.0).custom_flags(flags.0).open(path)?;
    crate::ffi::pipe::belongs_to_the_user(there.as_handle()).map_err(|fault| fault.source)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn owned(_path: &Path) -> io::Result<bool> {
    Err(io::ErrorKind::Unsupported.into())
}
