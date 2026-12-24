//! [`read_at_most`], for a small file at a path where any program of the user can put something
//! else (`tests::ipc::read`).

use std::fs::File;
use std::io::{self, Read as _};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::os::unix::fs::OpenOptionsExt as _;
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::Path;

#[cfg(any(target_os = "linux", target_os = "macos"))]
use rustix::fs::OFlags;
#[cfg(windows)]
use windows::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

/// The flags beside read-only: `O_NONBLOCK`, so a named pipe does not hold the open, and
/// `O_NOCTTY`, so a terminal does not become this process's own.
#[cfg(any(target_os = "linux", target_os = "macos"))]
const OPEN_FLAGS: i32 = OFlags::NONBLOCK.union(OFlags::NOCTTY).bits().cast_signed();
/// The flag beside read-only: without it a folder is no folder but "access denied".
#[cfg(windows)]
const OPEN_FLAGS: u32 = FILE_FLAG_BACKUP_SEMANTICS.0;

/// Why [`read_at_most`] read no file. The words name neither the path nor what is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotRead {
    /// There is nothing at the path.
    #[error("there is no file")]
    Missing,
    /// Something else is there: a folder, a named pipe, a device.
    #[error("it is not a file")]
    NotAFile,
    /// It is longer than was asked for.
    #[error("it is too long")]
    TooLong,
    /// The OS did not give it, which is also what it says of a device or a pipe on Windows.
    #[error("{0}")]
    Os(io::ErrorKind),
}

impl From<io::Error> for NotRead {
    fn from(error: io::Error) -> Self {
        let kind = error.kind();
        if kind == io::ErrorKind::NotFound { Self::Missing } else { Self::Os(kind) }
    }
}

/// The whole of the file at `path`, when it has at most `longest` bytes; of a longer one only one
/// byte more is read. What is at the path is opened without waiting for the other end of a named
/// pipe, and only then looked at, so nothing that takes the file's place, at any moment, holds
/// this thread. A disk or a file server that has stopped answering still can.
pub fn read_at_most(path: &Path, longest: usize) -> Result<Vec<u8>, NotRead> {
    let mut options = File::options();
    options.read(true);
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    options.custom_flags(OPEN_FLAGS);
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(NotRead::NotAFile);
    }
    let mut bytes = Vec::new();
    file.take((longest as u64).saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() > longest { Err(NotRead::TooLong) } else { Ok(bytes) }
}
