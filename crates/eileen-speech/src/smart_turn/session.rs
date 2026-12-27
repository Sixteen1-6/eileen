//! The network on ONNX Runtime, on the targets `onnx` names.

use ort::session::Session;
use ort::value::TensorRef;

use super::{Network, NetworkError};
use crate::mel::{FRAMES, MELS};
use crate::models::Checked;
use crate::onnx;

/// The threads one run takes, as BUILD.md section 4.3 measured it.
const THREADS: usize = 4;

/// The model, loaded once.
#[derive(Debug)]
pub(crate) struct OnnxSmartTurn(Session);

impl OnnxSmartTurn {
    /// Loads the model.
    ///
    /// # Errors
    ///
    /// When ONNX Runtime is not there or refuses it, or it is not a graph with v3's input and output.
    pub(crate) fn load(model: &Checked) -> Result<Self, NetworkError> {
        Ok(Self(onnx::session(model, THREADS, &["input_features"], &["logits"])?))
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

impl Network for OnnxSmartTurn {
    fn run(&mut self, features: &[f32]) -> Result<f32, NetworkError> {
        let features = TensorRef::from_array_view(([1, MELS, FRAMES], features))?;
        let outputs = self.0.run(ort::inputs!["input_features" => features])?;
        // The graph ends in a sigmoid, so despite its name the output is the probability itself.
        let scores = onnx::values(&outputs, "logits")?;
        let &[score] = scores else {
            return Err(NetworkError::Failed(format!("it gave {} scores", scores.len())));
        };
        Ok(score)
    }
}
