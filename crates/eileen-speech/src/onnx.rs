//! ONNX Runtime, the one native library of Eileen's speech (BUILD.md section 4.1, decisions D98
//! and D100), and what the engines that run a model on it share (`silero`, `smart_turn`): quiet
//! threads and the check that a file is the graph expected. On Windows, macOS and Linux x64, the
//! systems section 4.1 pins an archive for. Nothing links the library: `library` opens it, by its
//! full path, before any other call of `ort`, and every way to a session here asks it first.

use ort::session::builder::SessionBuilder;
use ort::session::{Session, SessionOutputs};
use ort::value::Outlet;

use crate::models::{Checked, CheckedFile};

mod library;

pub(crate) use library::{LibraryError, open as open_library};

/// The commit the ONNX Runtime 1.28.2 that Eileen ships was built from, the one its tag v1.28.2
/// points to, as the library's build text names it.
const COMMIT: &str = "git-commit-id=33ca962";

/// Why a model did not load.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LoadError {
    #[error(transparent)]
    Library(#[from] &'static LibraryError),
    #[error(transparent)]
    Model(#[from] ort::Error),
}

/// Loads `model` to run on `threads` threads, and checks the names of its inputs and outputs. The
/// first call opens ONNX Runtime for the whole process ([`library::open`]).
///
/// # Errors
///
/// When ONNX Runtime is not there or refuses the model, or its inputs or outputs are not these.
pub(crate) fn session(
    model: &Checked,
    threads: usize,
    inputs: &[&str],
    outputs: &[&str],
) -> Result<Session, LoadError> {
    library::open()?;
    expected(quiet(threads)?.commit_from_memory(model.bytes())?, inputs, outputs)
}

/// [`session`] for a model too large to be in memory twice: ONNX Runtime reads the file itself,
/// and [`Large`] says what it does with the weights and how its threads wait.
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
    model: &CheckedFile,
    threads: usize,
    inputs: &[&str],
    outputs: &[&str],
) -> Result<Session, LoadError> {
    library::open()?;
    expected(large(threads)?.commit_from_file(model.path())?, inputs, outputs)
}

/// The session, when its model takes `inputs` and gives `outputs`.
fn expected(session: Session, inputs: &[&str], outputs: &[&str]) -> Result<Session, LoadError> {
    let takes: Vec<&str> = session.inputs().iter().map(Outlet::name).collect();
    let gives: Vec<&str> = session.outputs().iter().map(Outlet::name).collect();
    if takes != inputs || gives != outputs {
        return Err(ort::Error::new(format!("it takes {takes:?} and gives {gives:?}")).into());
    }
    Ok(session)
}

/// Threads that sleep whenever they wait: ONNX Runtime's otherwise spin, after a run too, which
/// engines that run all day cannot afford.
fn quiet(threads: usize) -> ort::Result<SessionBuilder> {
    Ok(Session::builder()?
        .with_intra_threads(threads)?
        .with_inter_threads(1)?
        .with_intra_op_spinning(false)?
        .with_inter_op_spinning(false)?)
}

/// [`quiet`], with what [`Large`] says for this system.
fn large(threads: usize) -> ort::Result<SessionBuilder> {
    let Large { entries, spins } = Large::on(cfg!(target_os = "linux"));
    let mut builder = quiet(threads)?.with_intra_op_spinning(spins)?;
    for (key, value) in entries {
        builder = builder.with_config_entry(key, value)?;
    }
    Ok(builder)
}

/// What a large model's session is told, in the keys of ONNX Runtime's
/// [header](https://github.com/microsoft/onnxruntime/blob/v1.28.2/include/onnxruntime/core/session/onnxruntime_session_options_config_keys.h).
/// ONNX Runtime packs weights for its matrix kernels, once at load or again in every run.
///
/// - On Linux, once: the outputs are the same bits and each run is about a sixth shorter. The
///   weights are allocated one by one, so that those it packed are freed, and glibc gives them
///   back to the system under the two variables the core starts the speech process with. Inside a
///   run the threads spin for up to 1 ms before they sleep, which saves waking them many times,
///   and they stop when it ends. The limit is for a computer that has no processor free.
/// - Elsewhere, in every run, so that the packed copy is not kept as well: it took the process to
///   1.95 GB on an Apple silicon Mac, against 0.99 to 1.01 GB. Windows was not measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Large {
    entries: &'static [(&'static str, &'static str)],
    spins: bool,
}

impl Large {
    const fn on(linux: bool) -> Self {
        if linux {
            let entries = &[
                ("session.use_device_allocator_for_initializers", "1"),
                ("session.force_spinning_stop", "1"),
                ("session.intra_op.spin_duration_us", "1000"),
            ];
            Self { entries, spins: true }
        } else {
            Self { entries: &[("session.disable_prepacking", "1")], spins: false }
        }
    }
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

/// The model `name` of the list and its file on this computer, for a test that runs it. The file
/// is in `models` of the folder `EILEEN_DATA_DIR` names, else of Windows' own data folder.
#[cfg(test)]
pub(crate) fn on_this_pc(name: &str) -> (crate::models::Model, Checked) {
    use std::path::PathBuf;

    library::open().unwrap();
    let data = std::env::var_os("EILEEN_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("eileen")))
        .expect("set EILEEN_DATA_DIR to the folder whose `models` folder holds the model");
    let model = crate::models::listed(name).unwrap();
    let file = model.read(&data.join("models")).unwrap();
    (model, file)
}

#[cfg(test)]
mod tests;
