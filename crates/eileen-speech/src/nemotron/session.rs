//! The three graphs on ONNX Runtime, on the targets `onnx` names, as the search's [`Network`].

use std::path::Path;

use ort::session::Session;
use ort::value::TensorElementType;
use ort::value::{Outlet, TensorRef, ValueType};

use super::{Declared, ENCODER_THREADS, Element, OpenError, SMALL_THREADS, fit, ports};
use crate::models::{Checked, CheckedFile};
use crate::onnx;
use crate::transducer::{FRAMES, MELS, Network, Shape, TransducerError, WINDOW};

/// The encoder's caches after the runs so far, as the graph lays them out.
#[derive(Debug, Clone)]
pub(crate) struct Caches {
    /// The attention's: 1, layers, encoder frames, width.
    channel: Vec<f32>,
    /// The convolutions': 1, layers, width, kernel.
    time: Vec<f32>,
    /// How many of the attention's frames hold something, which the graph grows and clamps.
    filled: i64,
}

/// The prediction network's output after the last token, and its LSTM's two states.
#[derive(Debug, Clone)]
pub(crate) struct Memory {
    output: Vec<f32>,
    hidden: Vec<f32>,
    cell: Vec<f32>,
}

/// The model's three sessions, shared by every turn.
#[derive(Debug)]
pub(crate) struct OnnxNemotron {
    encoder: Session,
    decoder: Session,
    joiner: Session,
    shape: Shape,
    /// The three files' names, encoder first, which a failed run names.
    files: [String; 3],
}

fn failed(error: impl std::fmt::Display) -> TransducerError {
    TransducerError::Failed(error.to_string())
}

/// A graph's input or output as [`fit`] reads it.
fn declared(outlet: &Outlet) -> Declared {
    let (element, sizes) = match outlet.dtype() {
        ValueType::Tensor { ty, shape, .. } => {
            // Compared, not matched: the list of types grows with ONNX and `ort`'s features.
            let element = [
                (TensorElementType::Float32, Element::F32),
                (TensorElementType::Int32, Element::I32),
                (TensorElementType::Int64, Element::I64),
            ]
            .into_iter()
            .find_map(|(known, element)| (known == *ty).then_some(element))
            .unwrap_or(Element::Other);
            (element, shape.to_vec())
        }
        ValueType::Sequence(_) | ValueType::Map { .. } | ValueType::Optional(_) => {
            (Element::Other, Vec::new())
        }
    };
    Declared { name: outlet.name().to_owned(), element, sizes }
}

/// The names of `ports`.
fn named(ports: &[super::Port]) -> Vec<&'static str> {
    ports.iter().map(|port| port.name).collect()
}

/// Opens the small graph `model`, read from `path`, on `threads`, with the names its ports have
/// in `wanted`. It is handed over as the bytes that were hashed, a few megabytes.
fn opened(
    (model, path): (&Checked, &Path),
    threads: usize,
    wanted: &(Vec<super::Port>, Vec<super::Port>),
) -> Result<Session, OpenError> {
    let session = onnx::session(model, threads, &named(&wanted.0), &named(&wanted.1))
        .map_err(|error| OpenError::Load { file: path.to_owned(), why: error.to_string() })?;
    checked(path, &session, wanted)?;
    Ok(session)
}

/// Refuses `session` unless its ports fit `wanted`, naming `path`.
fn checked(
    path: &Path,
    session: &Session,
    wanted: &(Vec<super::Port>, Vec<super::Port>),
) -> Result<(), OpenError> {
    let inputs: Vec<Declared> = session.inputs().iter().map(declared).collect();
    let outputs: Vec<Declared> = session.outputs().iter().map(declared).collect();
    fit(wanted, &inputs, &outputs).map_err(|what| OpenError::Graph { file: path.to_owned(), what })
}

impl OnnxNemotron {
    /// Opens the encoder by its path and the decoder and the joiner from their bytes, each given
    /// with its path for errors, reads the caches' sizes from the encoder's metadata and checks
    /// every port of all three against them and `vocabulary`, the tokens with the blank.
    ///
    /// # Errors
    ///
    /// When ONNX Runtime is missing or refuses a graph, or a graph does not fit.
    pub(crate) fn load(
        encoder: &CheckedFile,
        decoder: (&Checked, &Path),
        joiner: (&Checked, &Path),
        vocabulary: usize,
    ) -> Result<Self, OpenError> {
        // The names alone, to read the metadata, which no size changes; the sizes are checked
        // once they are known.
        let blank = Shape { attention: [0; 3], convolution: [0; 3], memory: [0; 2] };
        let [names, ..] = ports(&blank, 0);
        let load = |why: String| OpenError::Load { file: encoder.path().to_owned(), why };
        let encoder_session =
            onnx::open_file(encoder, ENCODER_THREADS, &named(&names.0), &named(&names.1))
                .map_err(|error| load(error.to_string()))?;
        let metadata = encoder_session.metadata().map_err(|error| load(error.to_string()))?;
        let shape =
            Shape::read(|key| metadata.custom(key)).map_err(|error| load(error.to_string()))?;
        drop(metadata);
        let [wanted_encoder, wanted_decoder, wanted_joiner] = ports(&shape, vocabulary);
        checked(encoder.path(), &encoder_session, &wanted_encoder)?;
        let name =
            |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(Self {
            files: [name(encoder.path()), name(decoder.1), name(joiner.1)],
            encoder: encoder_session,
            decoder: opened(decoder, SMALL_THREADS, &wanted_decoder)?,
            joiner: opened(joiner, SMALL_THREADS, &wanted_joiner)?,
            shape,
        })
    }

    const fn state(&self) -> [usize; 3] {
        let [layers, hidden] = self.shape.memory;
        [layers, 1, hidden]
    }

    /// `error` of the graph `graph`, 0 to 2, with its file's name.
    fn of(&self, graph: usize, error: TransducerError) -> TransducerError {
        let file = self.files.get(graph).map_or("", String::as_str);
        if let TransducerError::Failed(why) = error {
            TransducerError::Failed(format!("{file}: {why}"))
        } else {
            error
        }
    }
}

/// The values of output `name`, which must be `wanted` of them.
fn exactly<'a, T: ort::value::PrimitiveTensorElementType + std::fmt::Debug>(
    outputs: &'a ort::session::SessionOutputs<'_>,
    name: &str,
    wanted: usize,
) -> Result<&'a [T], TransducerError> {
    let output = outputs.get(name).ok_or_else(|| failed(format!("it gave no `{name}`")))?;
    let values = output.try_extract_tensor::<T>().map_err(failed)?.1;
    if values.len() == wanted {
        Ok(values)
    } else {
        Err(failed(format!("its `{name}` has {} values, not {wanted}", values.len())))
    }
}

impl Network for OnnxNemotron {
    type Caches = Caches;
    type Memory = Memory;

    /// Empty, with an attention length of 0, as `NeMo` starts a stream.
    fn caches(&self) -> Caches {
        let values = |sizes: [usize; 3]| vec![0.0; sizes.iter().product()];
        Caches {
            channel: values(self.shape.attention),
            time: values(self.shape.convolution),
            filled: 0,
        }
    }

    fn memory(&self) -> Memory {
        let [layers, hidden] = self.shape.memory;
        let state = vec![0.0; layers * hidden];
        Memory { output: vec![0.0; hidden], hidden: state.clone(), cell: state }
    }

    fn encode(&mut self, window: &[f32], caches: &mut Caches) -> Result<Vec<f32>, TransducerError> {
        self.encoded(window, caches).map_err(|error| self.of(0, error))
    }

    fn predict(&mut self, token: u16, memory: &mut Memory) -> Result<(), TransducerError> {
        self.predicted(token, memory).map_err(|error| self.of(1, error))
    }

    fn join(&mut self, frame: &[f32], memory: &Memory) -> Result<Vec<f32>, TransducerError> {
        self.joined(frame, memory).map_err(|error| self.of(2, error))
    }
}

impl OnnxNemotron {
    fn encoded(
        &mut self,
        window: &[f32],
        caches: &mut Caches,
    ) -> Result<Vec<f32>, TransducerError> {
        let ([layers, frames, width], [_, _, kernel]) =
            (self.shape.attention, self.shape.convolution);
        let (length, filled) = ([i64::try_from(WINDOW).map_err(failed)?], [caches.filled]);
        let inputs = ort::inputs![
            "audio_signal" => TensorRef::from_array_view(([1, MELS, WINDOW], window)).map_err(failed)?,
            "length" => TensorRef::from_array_view(([1_usize], length.as_slice())).map_err(failed)?,
            "cache_last_channel" => TensorRef::from_array_view(
                ([1, layers, frames, width], caches.channel.as_slice())
            ).map_err(failed)?,
            "cache_last_time" => TensorRef::from_array_view(
                ([1, layers, width, kernel], caches.time.as_slice())
            ).map_err(failed)?,
            "cache_last_channel_len" => TensorRef::from_array_view(
                ([1_usize], filled.as_slice())
            ).map_err(failed)?,
        ];
        let outputs = self.encoder.run(inputs).map_err(failed)?;
        let encoded = exactly::<f32>(&outputs, "outputs", width * FRAMES)?.to_vec();
        let channel =
            exactly::<f32>(&outputs, "cache_last_channel_next", caches.channel.len())?.to_vec();
        let time = exactly::<f32>(&outputs, "cache_last_time_next", caches.time.len())?.to_vec();
        let &[filled] = exactly::<i64>(&outputs, "cache_last_channel_next_len", 1)? else {
            return Err(failed("no attention length"));
        };
        drop(outputs);
        *caches = Caches { channel, time, filled };
        Ok(encoded)
    }

    fn predicted(&mut self, token: u16, memory: &mut Memory) -> Result<(), TransducerError> {
        let (state, target) = (self.state(), [i32::from(token)]);
        let inputs = ort::inputs![
            "targets" => TensorRef::from_array_view(([1_usize, 1], target.as_slice())).map_err(failed)?,
            "target_length" => TensorRef::from_array_view(([1_usize], [1_i32].as_slice())).map_err(failed)?,
            "states.1" => TensorRef::from_array_view((state, memory.hidden.as_slice())).map_err(failed)?,
            "onnx::Slice_3" => TensorRef::from_array_view((state, memory.cell.as_slice())).map_err(failed)?,
        ];
        let outputs = self.decoder.run(inputs).map_err(failed)?;
        let output = exactly::<f32>(&outputs, "outputs", memory.output.len())?.to_vec();
        let hidden = exactly::<f32>(&outputs, "states", memory.hidden.len())?.to_vec();
        let cell = exactly::<f32>(&outputs, "162", memory.cell.len())?.to_vec();
        drop(outputs);
        *memory = Memory { output, hidden, cell };
        Ok(())
    }

    fn joined(&mut self, frame: &[f32], memory: &Memory) -> Result<Vec<f32>, TransducerError> {
        let inputs = ort::inputs![
            "encoder_outputs" => TensorRef::from_array_view(([1, frame.len(), 1], frame)).map_err(failed)?,
            "decoder_outputs" => TensorRef::from_array_view(
                ([1, memory.output.len(), 1], memory.output.as_slice())
            ).map_err(failed)?,
        ];
        let outputs = self.joiner.run(inputs).map_err(failed)?;
        Ok(onnx::values(&outputs, "outputs").map_err(failed)?.to_vec())
    }
}
