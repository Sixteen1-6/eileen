//! What the engines that run a model on ONNX Runtime themselves share (`silero`, `smart_turn`):
//! the process's one environment, quiet threads and the check that a file is the graph expected.
//! On Windows and Linux x64, the targets that have `ort` so far (BUILD.md section 4.1). Windows
//! links ONNX Runtime; on Linux `library` opens it.

use ort::session::builder::SessionBuilder;
use ort::session::{Session, SessionOutputs};
use ort::value::Outlet;

use crate::models::Checked;

#[cfg(target_os = "linux")]
mod library;

/// The commit the ONNX Runtime 1.28.2 that Eileen ships was built from, the one its tag v1.28.2
/// points to, as the library's build text names it.
#[cfg(any(test, target_os = "linux"))]
const COMMIT: &str = "git-commit-id=33ca962";

/// Why a model did not load.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LoadError {
    #[cfg(target_os = "linux")]
    #[error(transparent)]
    Library(#[from] &'static library::LibraryError),
    #[error(transparent)]
    Model(#[from] ort::Error),
}

/// Loads `model` to run on `threads` threads, and checks the names of its inputs and outputs. The
/// first engine to start makes ONNX Runtime's environment for the whole process, so one that loads
/// here has to come before any that runs through sherpa-onnx, which has no switch for telemetry.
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
    #[cfg(target_os = "linux")]
    library::open()?;
    // ONNX Runtime can report use to its makers through Windows; Eileen reports nothing. It
    // answers false when the environment was made before, by another engine or a reload.
    #[cfg(windows)]
    let _: bool = ort::init().with_telemetry(false).commit();
    let session = quiet(threads)?.commit_from_memory(model.bytes())?;
    let takes: Vec<&str> = session.inputs().iter().map(Outlet::name).collect();
    let gives: Vec<&str> = session.outputs().iter().map(Outlet::name).collect();
    if takes != inputs || gives != outputs {
        return Err(ort::Error::new(format!("it takes {takes:?} and gives {gives:?}")).into());
    }
    Ok(session)
}

/// Threads that sleep between runs: ONNX Runtime's otherwise spin while they wait, which engines
/// that run all day cannot afford.
fn quiet(threads: usize) -> ort::Result<SessionBuilder> {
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

/// The model `name` of the list and its file on this PC, for a test that runs it. The file is in
/// `models` of the folder `EILEEN_DATA_DIR` names, else of Windows' own data folder.
#[cfg(test)]
pub(crate) fn on_this_pc(name: &str) -> (crate::models::Model, Checked) {
    use std::path::PathBuf;

    #[cfg(target_os = "linux")]
    library::open().unwrap();
    // On Windows, `System32` can hold an older ONNX Runtime, and the loader takes it when the
    // shipped one is not beside this binary.
    let build = ort::info();
    assert!(build.contains(COMMIT), "the wrong ONNX Runtime: {build}");
    let data = std::env::var_os("EILEEN_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("eileen")))
        .expect("set EILEEN_DATA_DIR to the folder whose `models` folder holds the model");
    let model = crate::models::listed(name).unwrap();
    let file = model.read(&data.join("models")).unwrap();
    (model, file)
}
