//! The network on ONNX Runtime. Windows only, as BUILD.md section 4.1 keeps `ort`.

use std::cell::RefCell;
use std::rc::Rc;

use ort::session::Session;
use ort::session::builder::SessionBuilder;
use ort::value::{Outlet, TensorRef};

use super::{INPUT, MEMORY, Network, NetworkError};
use crate::models::Checked;

/// The model loaded once and shared by every source, each with its own memory.
#[derive(Debug, Clone)]
pub(crate) struct OnnxSilero(Rc<RefCell<Session>>);

impl OnnxSilero {
    /// Loads the model. The first engine to start makes ONNX Runtime's environment for the whole
    /// process, so this one has to come before any that runs through sherpa-onnx, which has no
    /// switch for telemetry.
    ///
    /// # Errors
    ///
    /// When ONNX Runtime refuses it, or it is not a graph with v6's inputs and outputs.
    pub(crate) fn load(model: &Checked) -> Result<Self, NetworkError> {
        // ONNX Runtime can report use to its makers through Windows; Eileen reports nothing. It
        // answers false when the environment was made before, as at a reload of this model.
        let _: bool = ort::init().with_telemetry(false).commit();
        let session = one_quiet_thread()?.commit_from_memory(model.bytes())?;
        let inputs: Vec<&str> = session.inputs().iter().map(Outlet::name).collect();
        let outputs: Vec<&str> = session.outputs().iter().map(Outlet::name).collect();
        if inputs != ["input", "state", "sr"] || outputs != ["output", "stateN"] {
            let found = format!("it takes {inputs:?} and gives {outputs:?}");
            return Err(NetworkError::Failed(found));
        }
        Ok(Self(Rc::new(RefCell::new(session))))
    }
}

/// One thread that sleeps between windows: ONNX Runtime's threads otherwise spin while they wait,
/// which an engine that runs every 32 ms all day cannot afford.
fn one_quiet_thread() -> ort::Result<SessionBuilder> {
    Ok(Session::builder()?
        .with_intra_threads(1)?
        .with_inter_threads(1)?
        .with_intra_op_spinning(false)?
        .with_inter_op_spinning(false)?)
}

impl From<ort::Error> for NetworkError {
    fn from(error: ort::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

impl Network for OnnxSilero {
    fn run(
        &mut self,
        input: &[f32; INPUT],
        memory: &mut [f32; MEMORY],
    ) -> Result<f32, NetworkError> {
        let mut session = self.0.borrow_mut();
        let inputs = ort::inputs![
            "input" => TensorRef::from_array_view(([1, INPUT], input.as_slice()))?,
            "state" => TensorRef::from_array_view(([2_usize, 1, 128], memory.as_slice()))?,
            "sr" => TensorRef::from_array_view(([1_usize], [16_000_i64].as_slice()))?,
        ];
        let outputs = session.run(inputs)?;
        let values = |name: &str| {
            let output = outputs
                .get(name)
                .ok_or_else(|| NetworkError::Failed(format!("it gave no `{name}`")))?;
            Ok::<_, NetworkError>(output.try_extract_tensor::<f32>()?.1)
        };
        let (score, next) = (values("output")?, values("stateN")?);
        let (&[score], Ok(next)) = (score, <&[f32; MEMORY]>::try_from(next)) else {
            let sizes = format!("it gave {} scores and {} values", score.len(), next.len());
            return Err(NetworkError::Failed(sizes));
        };
        let next = *next;
        drop(outputs);
        *memory = next;
        Ok(score)
    }
}
