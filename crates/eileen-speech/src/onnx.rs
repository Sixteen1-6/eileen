//! ONNX Runtime, the one native library of Eileen's speech (BUILD.md section 4.1, decision D98):
//! opening it, and what the engines that run a model on it share, which is quiet threads and the
//! check that a file is the graph expected. Windows and macOS, the systems Eileen ships it on.
//!
//! # Opening it
//!
//! Nothing links the library: `ort` opens it at run time. Left to itself `ort` does that at its
//! first call, by the path in `ORT_DYLIB_PATH` or by the bare name, which on Windows finds an
//! older `onnxruntime.dll` in `System32`, and it panics when there is none. So [`start`] comes
//! first, with the full path [`library`] gives, and whatever makes a session here asks for the
//! [`Runtime`] that only [`start`] returns.
//!
//! - One process gets one try at one file. `ort` answers a second path with the first library and
//!   says nothing. And when a file does not open, `ort` 2.0.0-rc.13 takes it for open from then on
//!   and reads memory nobody wrote. So [`start`] remembers the file and what came of it, and never
//!   asks `ort` twice.
//! - Opening a library runs its code. The check of its build comes after that, so it finds an
//!   installation that went wrong, or a folder the loader looked in first (`DYLD_LIBRARY_PATH`,
//!   which macOS ignores for a program with the hardened runtime). It is no defence against a file
//!   put there on purpose: that is the work of the signature, which macOS checks as it opens it.
//! - Windows looks for the libraries this one needs in the folder of Eileen's own program, in its
//!   system folders, then in the current folder and `PATH`, not beside the library, which in a
//!   release is the program's folder anyway. A library missing from the first two could be planted
//!   in the last two. The pinned build has the C runtime in it, so it should need nothing but
//!   Windows' own.
//! - The system's loader refuses a library for another processor. `ort`'s message leaves its
//!   reason out, so [`StartError`] gives it.
//! - ONNX Runtime can report use to its makers through Windows' event tracing, and does so once
//!   while it makes its environment, before `ort` can turn that off. The event stays on the PC
//!   unless something there collects it. On macOS 1.28.2 reports nothing.

use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::{env, fs, io};

use ort::LoadDynamicError;
use ort::environment::Environment;
use ort::session::builder::SessionBuilder;
use ort::session::{Session, SessionOutputs};
use ort::value::Outlet;

use crate::models::{Checked, CheckedFile};

/// The library's file name.
const LIBRARY: &str = if cfg!(windows) { "onnxruntime.dll" } else { "libonnxruntime.dylib" };

/// The commit ONNX Runtime 1.28.2 was tagged at, which its build text names in short. The text
/// holds no version, and `ort` does not pass on the one it reads.
const COMMIT: &str = "33ca9628233dc8f002435e868d4c2e9f82766ca1";

/// Says that Eileen's ONNX Runtime is open, with its reports off. Only [`start`] makes one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Runtime(());

/// Why there is no ONNX Runtime to run a model on.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StartError {
    #[error("Eileen cannot tell where its own program is, and ONNX Runtime is beside it: {0}")]
    NoProgram(io::Error),
    #[error("ONNX Runtime is opened by its full path only, which {path} is not")]
    NotFull { path: PathBuf },
    #[error("ONNX Runtime is missing: {path} could not be read: {source}")]
    Missing { path: PathBuf, source: io::Error },
    #[error("ONNX Runtime could not be opened from {path}: {why}")]
    Unloadable { path: PathBuf, why: String },
    #[error(
        "{path} is not the ONNX Runtime 1.28.2 Eileen ships, commit {COMMIT}: it says `{build}`"
    )]
    WrongBuild { path: PathBuf, build: String },
    #[error("ONNX Runtime is not opened from {path}, since this process took {first} before")]
    Another { path: PathBuf, first: PathBuf },
    #[error("ONNX Runtime from {path} did not start: {why}")]
    NoEnvironment { path: PathBuf, why: String },
}

/// The full path of the library Eileen opens: the one beside this program. A debug build, which
/// a test is, takes the path in `ORT_DYLIB_PATH` first, which `cargo xtask` sets to the archive it
/// checked; a release build never reads it.
///
/// # Errors
///
/// When the system does not say where this program is.
pub(crate) fn library() -> Result<PathBuf, StartError> {
    choose(cfg!(debug_assertions), || env::var_os("ORT_DYLIB_PATH"), env::current_exe)
}

fn choose(
    debug_build: bool,
    set: impl FnOnce() -> Option<OsString>,
    program: impl FnOnce() -> io::Result<PathBuf>,
) -> Result<PathBuf, StartError> {
    if debug_build && let Some(path) = set().filter(|path| !path.is_empty()) {
        return Ok(path.into());
    }
    Ok(program().map_err(StartError::NoProgram)?.with_file_name(LIBRARY))
}

/// Opens the ONNX Runtime at `path`, checks that it is the pinned build, and makes its
/// environment with its reports off. No other call of `ort` in this process comes before it.
/// Asked again with the same path it answers the same, and a thread that asks meanwhile waits.
///
/// # Errors
///
/// When there is no such file, the system refuses to open it, it is another build, or the process
/// took another file before.
pub(crate) fn start(path: &Path) -> Result<Runtime, StartError> {
    open_once(path)?;
    let build = ort::info();
    if !is_pinned(build) {
        return Err(StartError::WrongBuild { path: path.to_owned(), build: build.to_owned() });
    }
    // `commit` only keeps the options, and answers false when it has some: the first session
    // would make the environment. Making it here says now what is wrong with it.
    let _: bool = ort::init().with_telemetry(false).commit();
    match Environment::current() {
        Ok(_) => Ok(Runtime(())),
        Err(error) => {
            Err(StartError::NoEnvironment { path: path.to_owned(), why: error.to_string() })
        }
    }
}

/// The file `ort` was asked to open, and why it did not.
struct Tried {
    path: PathBuf,
    failed: Option<String>,
}

/// Has `ort` open the library at `path`, the one time in a process that it is asked to.
fn open_once(path: &Path) -> Result<(), StartError> {
    static TRIED: OnceLock<Tried> = OnceLock::new();

    let path = path.to_owned();
    if TRIED.get().is_none() {
        // `ort` hands a relative path to the loader, which would search for it.
        if !path.is_absolute() {
            return Err(StartError::NotFull { path });
        }
        // macOS may search too when the file is gone, and Windows says the same of a library that
        // is missing as of one that needs a library that is missing.
        if let Err(source) = fs::metadata(&path) {
            return Err(StartError::Missing { path, source });
        }
    }
    let tried = TRIED.get_or_init(|| {
        // What `ort` answers are the environment's options, which `start` gives.
        let failed = ort::init_from(&path).err().map(|error| reason(&error));
        Tried { path: path.clone(), failed }
    });
    if tried.path != path {
        Err(StartError::Another { path, first: tried.path.clone() })
    } else if let Some(why) = &tried.failed {
        Err(StartError::Unloadable { path, why: why.clone() })
    } else {
        Ok(())
    }
}

/// Whether a library's build text names [`COMMIT`], shortened as git does, to seven digits or
/// more by the size of the clone it was built from.
fn is_pinned(build: &str) -> bool {
    let commit = build.split_once("git-commit-id=").map_or("", |(_, rest)| rest);
    let commit = commit.split([',', ' ']).next().unwrap_or_default();
    commit.len() >= 7 && COMMIT.starts_with(commit)
}

/// Why a file did not open. `ort`'s own words name the file, which [`StartError`] does, and leave
/// out what the system's loader said.
fn reason(error: &LoadDynamicError) -> String {
    match error {
        LoadDynamicError::Dlopen { error, .. } => match error.source() {
            Some(system) => format!("{error}: {system}"),
            None => error.to_string(),
        },
        LoadDynamicError::MissingApi { .. } => {
            "it is no ONNX Runtime, for it has no `OrtGetApiBase`".to_owned()
        }
        LoadDynamicError::BadVersion { version_str, .. } => {
            format!("it is version {version_str}, older than `ort` can use")
        }
    }
}

/// Loads `model` to run on `threads` threads, and checks the names of its inputs and outputs.
///
/// # Errors
///
/// When ONNX Runtime refuses the model, or its inputs or outputs are not these.
pub(crate) fn session(
    runtime: Runtime,
    model: &Checked,
    threads: usize,
    inputs: &[&str],
    outputs: &[&str],
) -> ort::Result<Session> {
    expected(quiet(runtime, threads)?.commit_from_memory(model.bytes())?, inputs, outputs)
}

/// [`session`] for a model too large to be in memory twice: ONNX Runtime reads the file itself.
///
/// Its bytes are then not the ones that were hashed but those the path has a moment later. What
/// that leaves open is written at [`CheckedFile`]. A graph may also keep its weights in files
/// beside it, which ONNX Runtime opens by the names in the graph: each needs an entry in the model
/// list, and a check, of its own.
///
/// # Errors
///
/// As [`session`].
pub(crate) fn open_file(
    runtime: Runtime,
    model: &CheckedFile,
    threads: usize,
    inputs: &[&str],
    outputs: &[&str],
) -> ort::Result<Session> {
    expected(quiet(runtime, threads)?.commit_from_file(model.path())?, inputs, outputs)
}

/// The session, when its model takes `inputs` and gives `outputs`.
fn expected(session: Session, inputs: &[&str], outputs: &[&str]) -> ort::Result<Session> {
    let takes: Vec<&str> = session.inputs().iter().map(Outlet::name).collect();
    let gives: Vec<&str> = session.outputs().iter().map(Outlet::name).collect();
    if takes != inputs || gives != outputs {
        return Err(ort::Error::new(format!("it takes {takes:?} and gives {gives:?}")));
    }
    Ok(session)
}

/// Threads that sleep between runs: ONNX Runtime's otherwise spin while they wait, which engines
/// that run all day cannot afford.
fn quiet(_open: Runtime, threads: usize) -> ort::Result<SessionBuilder> {
    Ok(Session::builder()?
        .with_intra_threads(threads)?
        .with_inter_threads(1)?
        .with_intra_op_spinning(false)?
        .with_inter_op_spinning(false)?)
}

/// The values of the output `name`.
///
/// # Errors
///
/// When the run gave no such output, or one that is not of `f32`.
pub(crate) fn values<'a>(outputs: &'a SessionOutputs<'_>, name: &str) -> ort::Result<&'a [f32]> {
    let output =
        outputs.get(name).ok_or_else(|| ort::Error::new(format!("it gave no `{name}`")))?;
    Ok(output.try_extract_tensor::<f32>()?.1)
}

/// ONNX Runtime, the model `name` of the list and its file on this computer, for a test that runs
/// it.
#[cfg(test)]
pub(crate) fn on_this_pc(name: &str) -> (Runtime, crate::models::Model, Checked) {
    let runtime = start(&library().unwrap()).unwrap();
    let data = env::var_os("EILEEN_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(env::var_os("LOCALAPPDATA")?).join("eileen")))
        .expect("set EILEEN_DATA_DIR to the data folder that holds the models");
    let model = crate::models::listed(name).unwrap();
    let file = model.read(&data.join("models")).unwrap();
    (runtime, model, file)
}

#[cfg(test)]
mod tests;
