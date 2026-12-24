//! The session file (BUILD.md section 3.3.9), by which a session the user started finds the
//! Eileen that runs now. It is read again at each try to connect, so the shim also finds an
//! Eileen that starts later, or starts again as another process with another token.
//!
//! # What it protects, and what not
//!
//! Any program of the user can write the file, so nothing in it is believed: the token goes to
//! the process that the OS says serves the pipe, once that is process `pid` running `eileen`
//! from this shim's own folder (`crate::pipe`).
//!
//! - **A file changed so that the shim talks to another program.** That program is told nothing.
//!   One that runs the real `eileen`, with settings or code of its own, is taken for Eileen: it
//!   could as well change the settings that start this shim.
//! - **A file a crash left, whose process id another program has now.** That program does not run
//!   `eileen`, and mostly serves no pipe, so it is told nothing either.
//! - **A file that names another pipe.** Only who serves it counts. Eileen's own other pipes
//!   refuse this token and this role, and a name with a path in it, as a pipe of another
//!   computer has on Windows, is not opened.
//! - **A worker Eileen started** cannot use the role. Running this shim, it is inside its job;
//!   connecting itself, it is not `eileen-shim`: the dispatcher refuses both. What it has the OS
//!   start for it outside its job passes, as section 7 of BUILD.md says.
//! - **Any other program of the user** can run this shim as the user's session does. The file
//!   keeps out other users and Eileen's workers, no more.
//! - **A file without an end, or something else in its place**, holds one thread and no request.
//!
//! # Prior art
//!
//! Read on 2026-12-24: Bazel's client (`src/main/cpp/blaze.cc`, 20e2e12) and Tailscale's
//! (`safesocket/safesocket_darwin.go`, 71dd0c8) also read an address and a secret from a file at
//! each connect. Both send the secret to whoever listens there; here the OS is asked first.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::Path;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::tools::{
    DISPATCH_VERSION, SESSION_FILE_MAX_BYTES, SessionFile, SessionFileError, ShimHello,
};

use crate::pipe::Core;

/// Why the session file names no core. The words hold neither its path nor what it says.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum NoFile {
    /// There is none, which is usual while no Eileen runs.
    #[error("there is no session file, so no Eileen is running")]
    Missing,
    /// A folder, a named pipe or a device is in its place.
    #[error("the session file is not a file")]
    NotAFile,
    /// The OS did not give it.
    #[error("the session file could not be read: {0}")]
    Unreadable(io::ErrorKind),
    /// It is not a session file this build reads.
    #[error("{0}")]
    Refused(#[from] SessionFileError),
}

impl From<io::Error> for NoFile {
    fn from(error: io::Error) -> Self {
        let kind = error.kind();
        if kind == io::ErrorKind::NotFound { Self::Missing } else { Self::Unreadable(kind) }
    }
}

/// The core that the file at `path` says is running, and what the `session` role says to it.
pub(crate) fn read(path: &Path) -> Result<Core, NoFile> {
    // Opening a named pipe or a device can wait for ever, so nothing but a file is opened.
    if !fs::metadata(path)?.is_file() {
        return Err(NoFile::NotAFile);
    }
    // One byte past the bound shows that a file is too long, however long it is.
    let mut bytes = Vec::new();
    File::open(path)?.take(SESSION_FILE_MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    let SessionFile { format: _, pipe, pid, token } = SessionFile::read(&bytes)?;
    let hello = ShimHello { v: DISPATCH_VERSION, token, role: ShimRole::Session };
    Ok(Core { pipe, hello, pid })
}

#[cfg(test)]
pub(crate) mod tests;
