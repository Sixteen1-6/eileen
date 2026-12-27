//! Opens the one ONNX Runtime an install ships, on Windows, macOS and Linux x64 (BUILD.md section
//! 4.1, decisions D98 and D100), before anything else of `ort` runs.
//!
//! Left to itself, `ort` opens a library on its first call: the one `ORT_DYLIB_PATH` names, else
//! the library by its bare name, which the loader looks for itself: on Linux in `LD_LIBRARY_PATH`,
//! its own cache and the system's folders, where Ubuntu 26.04 can have an older ONNX Runtime; on
//! Windows in `System32`, which holds an older `onnxruntime.dll`. So [`open`] hands `ort` a full
//! path or nothing at all.
//!
//! Opening a library runs its code. The check of its build comes after that, so it finds an
//! installation that went wrong, or a folder the loader looked in first (`DYLD_LIBRARY_PATH`,
//! which macOS ignores for a program with the hardened runtime). It is no defence against a file
//! put there on purpose: that is the work of the signature, which macOS checks as it opens it.
//! Windows looks for the libraries this one needs beside Eileen's own program and in its system
//! folders first; the pinned build has the C runtime in it, so it needs nothing but Windows' own.
//! ONNX Runtime can report use to its makers through Windows' event tracing, once while it makes
//! its environment, before `ort` can turn that off; the event stays on the PC unless something
//! there collects it. On macOS and Linux 1.28.2 reports nothing.
//!
//! Two habits of `ort` 2.0.0-rc.13 shape this file:
//!
//! - It panics when a call finds no library, and making an `ort::Error` is such a call. So what
//!   goes wrong before one is open has errors of its own here.
//! - It cannot try twice. Its `OnceLock` (`src/util/once_lock_std.rs`) counts a failed load as
//!   done, so the next `init_from` answers `Ok` and every call after it reads a library handle
//!   nobody wrote. So [`open`] asks once in the life of the process, and keeps the answer.

use std::error::Error as _;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::{env, io};

use ort::environment::Environment;

use super::COMMIT;

/// The library's file name in an install, beside this program: the one file section 4.1 ships
/// from its system's archive.
const LIBRARY: &str = if cfg!(windows) {
    "onnxruntime.dll"
} else if cfg!(target_os = "macos") {
    "libonnxruntime.dylib"
} else {
    "libonnxruntime.so.1.28.2"
};

/// The variable by which `cargo xtask` names the copy `fetch-native` checked. A release never
/// reads it, so that nobody picks the code it runs by setting a variable.
const NAMED: &str = "ORT_DYLIB_PATH";

/// Why ONNX Runtime is not there to run a model.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LibraryError {
    #[error("ONNX Runtime belongs beside this program, whose own path is not known: {0}")]
    NoProgram(io::Error),
    #[error("{NAMED} has to be a full path, and is `{0}`")]
    NotFull(PathBuf),
    #[error(
        "ONNX Runtime is missing: there is no file {0} (`cargo xtask fetch-native` fetches it \
         for a development build)"
    )]
    Missing(PathBuf),
    /// Apart from [`Missing`](Self::Missing), since a file put beside the program does not help
    /// while the variable names another.
    #[error("ONNX Runtime is missing: there is no file {0}, which {NAMED} names")]
    NamedMissing(PathBuf),
    #[error("ONNX Runtime did not open: {0}{why}", why = loader(.0))]
    NotOpened(#[from] ort::LoadDynamicError),
    #[error("{path} is not the ONNX Runtime 1.28.2 that Eileen ships, but another build: {build}")]
    OtherBuild { path: PathBuf, build: String },
    #[error("ONNX Runtime did not start: {0}")]
    NotStarted(ort::Error),
}

/// Why the loader refused the file, in its own words, which `ort` leaves out of its message.
fn loader(error: &ort::LoadDynamicError) -> String {
    let ort::LoadDynamicError::Dlopen { error, .. } = error else { return String::new() };
    error.source().map(|why| format!(" ({why})")).unwrap_or_default()
}

/// Opens the library and makes ONNX Runtime's environment for the whole process, with its reports
/// to its makers turned off. After the first call, only answers what that one did.
///
/// # Errors
///
/// When the library is missing, does not open or is another build than the one Eileen ships.
pub(crate) fn open() -> Result<(), &'static LibraryError> {
    once(|| {
        let named = if cfg!(debug_assertions) { env::var_os(NAMED) } else { None };
        let program = env::current_exe().map_err(LibraryError::NoProgram)?;
        library(named, program.with_file_name(LIBRARY))
    })
}

/// Starts ONNX Runtime from the library `find` gives, the first time only.
fn once(find: impl FnOnce() -> Result<PathBuf, LibraryError>) -> Result<(), &'static LibraryError> {
    static STARTED: OnceLock<Result<(), LibraryError>> = OnceLock::new();
    STARTED.get_or_init(|| start(find()?)).as_ref().copied()
}

/// The library to open: the file `named`, else the one `beside` this program. The loader gets no
/// path that is not full, because it searches for one without a folder.
fn library(named: Option<OsString>, beside: PathBuf) -> Result<PathBuf, LibraryError> {
    let named = named.filter(|path| !path.is_empty()).map(PathBuf::from);
    let missing = if named.is_some() { LibraryError::NamedMissing } else { LibraryError::Missing };
    let path = named.unwrap_or(beside);
    if !path.is_absolute() {
        Err(LibraryError::NotFull(path))
    } else if path.is_file() {
        Ok(path)
    } else {
        Err(missing(path))
    }
}

fn start(path: PathBuf) -> Result<(), LibraryError> {
    let environment = ort::init_from(&path)?;
    shipped(path, ort::info())?;
    // It answers false when an environment was made before, which nothing else here does.
    let _: bool = environment.with_telemetry(false).commit();
    // `commit` only keeps the options; this makes the environment with them.
    Environment::current().map(drop).map_err(LibraryError::NotStarted)
}

/// Refuses the library at `path` unless its build text is that of the one Eileen ships. The text
/// names no version, only the commit it was built from.
fn shipped(path: PathBuf, build: &str) -> Result<(), LibraryError> {
    if build.contains(COMMIT) {
        Ok(())
    } else {
        Err(LibraryError::OtherBuild { path, build: build.to_owned() })
    }
}

#[cfg(test)]
mod tests;
