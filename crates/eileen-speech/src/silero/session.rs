//! The network on ONNX Runtime, on the targets `onnx` names.

use std::cell::RefCell;
use std::rc::Rc;

use ort::session::Session;
use ort::value::TensorRef;

use super::{INPUT, MEMORY, Network, NetworkError};
use crate::models::Checked;
use crate::onnx;

/// The model loaded once and shared by every source, each with its own memory.
#[derive(Debug, Clone)]
pub(crate) struct OnnxSilero(Rc<RefCell<Session>>);

impl OnnxSilero {
    /// Loads the model.
    ///
    /// # Errors
    ///
    /// When ONNX Runtime is not there or refuses it, or it is not a graph with v6's inputs and outputs.
    pub(crate) fn load(model: &Checked) -> Result<Self, NetworkError> {
        let session = onnx::session(model, 1, &["input", "state", "sr"], &["output", "stateN"])?;
        Ok(Self(Rc::new(RefCell::new(session))))
    }
}

impl From<onnx::LoadError> for NetworkError {
    fn from(error: onnx::LoadError) -> Self {
        Self::Failed(error.to_string())
    }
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
        let (score, next) = (onnx::values(&outputs, "output")?, onnx::values(&outputs, "stateN")?);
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
