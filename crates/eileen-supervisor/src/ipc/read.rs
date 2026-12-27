//! [`read_at_most`], for a small file at a path where any program of the user can put something
//! else (`tests::ipc::read`).

use std::fs::File;
use std::io::{self, Read};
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
    if file.metadata()?.is_file() { whole(file, longest) } else { Err(NotRead::NotAFile) }
}

/// All that `from` has, when that is at most `longest` bytes; of more, one byte more is taken. It
/// is apart from the file so that a test can count, since a file long enough to show a lost bound
/// would take the memory of the computer that runs the test.
fn whole(from: impl Read, longest: usize) -> Result<Vec<u8>, NotRead> {
    let mut bytes = Vec::new();
    from.take((longest as u64).saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() > longest { Err(NotRead::TooLong) } else { Ok(bytes) }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, repeat};

    use super::{NotRead, whole};

    /// What is read has far more than the bound and yet an end, so that a reader that takes all of
    /// it fails this test and does no harm.
    #[test]
    fn of_what_is_too_long_no_more_than_one_byte_past_the_bound_is_taken() {
        const HAS: u64 = 1 << 16;
        for (longest, taken) in [(0, 1), (8, 9), (1024, 1025)] {
            let mut from = repeat(b' ').take(HAS);
            assert_eq!(whole(&mut from, longest), Err(NotRead::TooLong));
            assert_eq!(HAS - from.limit(), taken, "with a bound of {longest}");
        }
    }
}
