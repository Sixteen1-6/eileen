//! Nemotron speech streaming EN 0.6B at 560 ms, int8, as the recognizer's [`Decoder`] (BUILD.md
//! section 2.8's ASR row, decision D98): `nemo_mel` makes the log-mel, `transducer` the greedy
//! search, and `session` runs the model's three ONNX graphs (encoder, decoder, joiner) under it.
//!
//! **A turn** is a [`Stream`]: where the log-mel is and what the search carries, the encoder's
//! caches among it, about 7.7 MB. Windows go in as they come; every 56 mel frames, 560 ms, the
//! encoder runs once on them and the 9 before them. Nothing of a turn is kept anywhere else, so
//! the recognizer's thread settles a pause on a copy and goes on with the original.
//!
//! **The end.** [`Decoder::flush`] first gives the log-mel 201 samples of silence, so the last
//! frame it makes is the one centred on the turn's last sample, as `NeMo` counts frames for a whole
//! clip, then [`LATE_RUNS`] runs of silence, and then lets the search decode to its end. It asks
//! `go_on` before each step that runs the encoder, the padding's own included. So a settle costs
//! four encoder runs, five when the padding's frames start a window of their own: the run that
//! holds the last sound and the three of silence alone that the late words need (the search's
//! own end runs both of its runs, since the late runs leave its frames where they were). That
//! is 150 to 300 ms on an Apple silicon Mac, as other work allows. A turn of digital silence,
//! every sample 0, runs nothing.
//!
//! **Trust.** The three files are checked against the pins in [`PINS`] before ONNX Runtime opens
//! them by path (`onnx::open_file`), and each graph's inputs and outputs, by name, element type and
//! size, against what this code gives and reads ([`fit`]). A graph that differs is refused at load
//! with the file's path, never at the first word: a wrong type or size names the first difference,
//! and a wrong port name, caught first by `onnx`, lists the graph's own ports. Each run is checked
//! again by the search, and its sizes here.
//!
//! **Cost.** Loading runs every graph once on silence, which is the warm-up, then one more whole
//! chunk of silence, timed by the clock it is given: [`Nemotron::measured_cost`] is that chunk's
//! time, against its 560 ms of sound. The encoder runs on 4 threads (the thread table of section
//! 2.8); the decoder and the joiner, which run up to 11 times per encoder frame on a few thousand
//! values, on one, since waking more threads costs them more than it saves.
//!
//! **Memory.** The encoder is opened by its path with its weights kept once (`onnx::open_file`):
//! ONNX Runtime's packed copy of them for its matrix kernels took the process to 1.95 GB on an
//! Apple silicon Mac, against 0.99 to 1.01 GB without it, for chunks about a third faster. The
//! decoder and the joiner, a few megabytes, are handed over as the bytes that were hashed and
//! keep their packing.
//!
//! **Prior art.** Read at pinned commits: sherpa-onnx's
//! [online-transducer-nemo-model.cc](https://github.com/k2-fsa/sherpa-onnx/blob/bf08db5e635a17e2b16fb44fddc115a0c7b87dff/sherpa-onnx/csrc/online-transducer-nemo-model.cc)
//! and its greedy search for `NeMo` models, whose export made these graphs, and `NeMo`'s cache-aware
//! `ConformerEncoder` (`nemo/collections/asr/modules/conformer_encoder.py` at commit
//! 8e1deee609bf5cbf59f993c51c7d15378ec9d5f9). Taken: the inputs and their order, the caches
//! starting at zero with an attention length of 0 that the graph itself grows and clamps, the
//! prediction network's two LSTM states carried by position, and the joiner over one encoder frame
//! at a time. Done otherwise, and why: sherpa-onnx reads only the graphs' names and its metadata,
//! and a graph of other sizes fails at its first run, where its error ends the process; here sizes
//! and types are checked at load and an error is returned. sherpa-onnx moves its tensors through a
//! stream, which cannot be copied, so it settles by padding the live stream; here a turn's state
//! is plain values that a copy shares nothing with. docs/wp/WP4-voice.md has the rest.

#![cfg_attr(not(test), expect(dead_code, reason = "the recognizer's thread runs it once joined"))]

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, LanguageSupport};
use eileen_stdx::clock::Clock;

use crate::decoder::{DecodeError, Decoder, Flushed};
use crate::listen::Heard;
use crate::models::{Model, ModelError};
use crate::nemo_mel::{Frame, MelState, NemoMel};
use crate::transducer::{
    FRAMES, MELS, Network, SHIFT, Shape, Tokens, Transducer, TransducerError, Turn, WINDOW,
};

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
mod session;

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) use session::OnnxNemotron;

/// The model's folder under the data folder's `models`.
pub(crate) const DIR: &str = "asr/nemotron-speech-streaming-en-0.6b-560ms";

/// The silence the log-mel is given at the end: half a window and the sample after it, so the last
/// frame is centred on the last sample of sound.
const PAD: usize = 201;

/// The runs of silence a flush decodes before the search's own end, which stops at the first run
/// of silence that gives nothing. This model writes a short word alone, or a quiet one, up to
/// 2 s after its sound: the Phonon "pause" of the short commands came out in the fourth run
/// after it, and 2 runs more were the fewest that heard all twelve (docs/wp/WP4-voice.md).
const LATE_RUNS: usize = 2;

/// What the log-mel makes of no sound at all: the logarithm of its guard, 2^-24.
const SILENCE: f32 = -24.0 * std::f32::consts::LN_2;

/// The samples of one encoder run, 560 ms, in whole windows: the 18 that make 57 mel frames.
const CHUNK_WINDOWS: usize = 18;

/// The encoder's threads, the recognizer's row of the thread table in section 2.8.
#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) const ENCODER_THREADS: usize = 4;

/// The decoder's and the joiner's threads.
#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) const SMALL_THREADS: usize = 1;

/// Nemotron's files at Hugging Face commit 52056fdc0709 of csukuangfj2's export, as BUILD.md
/// section 4.2 pins them, with `tokens.txt`'s SHA-256 taken from the file. Each `file` is its path
/// under the models folder, so the entries can move into `models.toml` as they are, which is when
/// `eileen-speech setup` starts fetching them.
const PINS: &str = r#"
[nemotron-encoder]
role = "asr"
file = "asr/nemotron-speech-streaming-en-0.6b-560ms/encoder.int8.onnx"
url = "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-speech-streaming-en-0.6b-560ms-int8-2026-04-25/resolve/52056fdc070914a48dcd68b31b44d6a6f5b85902/encoder.int8.onnx"
redirects = ["us.aws.cdn.hf.co", "us.gcp.cdn.hf.co", "cdn-lfs-us-1.hf.co", "cdn-lfs-eu-1.hf.co"]
size = 652916849
sha256 = "7d932213491ad355c6e5576705dc3494731a52af87d7a1b954559340147909d8"
license = "NVIDIA Open Model License"
languages = { listed = ["en"] }
residency = "always"

[nemotron-decoder]
role = "asr"
file = "asr/nemotron-speech-streaming-en-0.6b-560ms/decoder.int8.onnx"
url = "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-speech-streaming-en-0.6b-560ms-int8-2026-04-25/resolve/52056fdc070914a48dcd68b31b44d6a6f5b85902/decoder.int8.onnx"
redirects = ["us.aws.cdn.hf.co", "us.gcp.cdn.hf.co", "cdn-lfs-us-1.hf.co", "cdn-lfs-eu-1.hf.co"]
size = 7257753
sha256 = "0be9702c2f427a2b6bb241d298e0d3836a558de1f5b9fd3018f1cce6e2b3fa98"
license = "NVIDIA Open Model License"
languages = { listed = ["en"] }
residency = "always"

[nemotron-joiner]
role = "asr"
file = "asr/nemotron-speech-streaming-en-0.6b-560ms/joiner.int8.onnx"
url = "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-speech-streaming-en-0.6b-560ms-int8-2026-04-25/resolve/52056fdc070914a48dcd68b31b44d6a6f5b85902/joiner.int8.onnx"
redirects = ["us.aws.cdn.hf.co", "us.gcp.cdn.hf.co", "cdn-lfs-us-1.hf.co", "cdn-lfs-eu-1.hf.co"]
size = 1735862
sha256 = "a35eac38a22ebceb04d230ed7afe0d68f446ba6914a036b97f14fece95967e23"
license = "NVIDIA Open Model License"
languages = { listed = ["en"] }
residency = "always"

[nemotron-tokens]
role = "asr"
file = "asr/nemotron-speech-streaming-en-0.6b-560ms/tokens.txt"
url = "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-speech-streaming-en-0.6b-560ms-int8-2026-04-25/raw/52056fdc070914a48dcd68b31b44d6a6f5b85902/tokens.txt"
size = 8952
sha256 = "dc0b4584ab2e4ddbf888425c076c61b736e7356a015250db7d307e6f1a8188ff"
license = "NVIDIA Open Model License"
languages = { listed = ["en"] }
residency = "always"
"#;

/// Why the recognizer did not load.
#[derive(Debug, thiserror::Error)]
#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) enum OpenError {
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error("{file} did not load: {why}")]
    Load { file: PathBuf, why: String },
    #[error("{file} is not the graph the recognizer runs: {what}")]
    Graph { file: PathBuf, what: String },
    #[error("the recognizer does not run: {0}")]
    Search(#[from] TransducerError),
}

/// The pinned entry `name`.
pub(crate) fn pin(name: &str) -> Result<Model, ModelError> {
    let mut pins: std::collections::BTreeMap<String, Model> =
        toml::from_str(PINS).map_err(ModelError::List)?;
    pins.remove(name).ok_or_else(|| ModelError::Unlisted(name.to_owned()))
}

/// An element type of a graph's input or output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Element {
    F32,
    I32,
    I64,
    /// One this code never gives or reads.
    Other,
}

/// An input or output as a graph declares it: a size of -1 is one the graph takes as it comes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Declared {
    pub(crate) name: String,
    pub(crate) element: Element,
    pub(crate) sizes: Vec<i64>,
}

/// An input this code gives or an output it reads, with its exact sizes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Port {
    name: &'static str,
    element: Element,
    sizes: Vec<usize>,
}

impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` of {:?} {:?}", self.name, self.element, self.sizes)
    }
}

fn port(name: &'static str, element: Element, sizes: &[usize]) -> Port {
    Port { name, element, sizes: sizes.to_vec() }
}

/// What the three graphs take and give, for a model of `shape` writing `vocabulary` tokens with
/// the blank: inputs, then outputs, of the encoder, the decoder and the joiner.
pub(crate) fn ports(shape: &Shape, vocabulary: usize) -> [(Vec<Port>, Vec<Port>); 3] {
    use Element::{F32, I32, I64};
    let ([layers, frames, width], [_, _, kernel], [lstm, hidden]) =
        (shape.attention, shape.convolution, shape.memory);
    let (attention, convolution) = ([1, layers, frames, width], [1, layers, width, kernel]);
    let state = [lstm, 1, hidden];
    let encoder = (
        vec![
            port("audio_signal", F32, &[1, MELS, WINDOW]),
            port("length", I64, &[1]),
            port("cache_last_channel", F32, &attention),
            port("cache_last_time", F32, &convolution),
            port("cache_last_channel_len", I64, &[1]),
        ],
        vec![
            port("outputs", F32, &[1, width, FRAMES]),
            port("encoded_lengths", I64, &[1]),
            port("cache_last_channel_next", F32, &attention),
            port("cache_last_time_next", F32, &convolution),
            port("cache_last_channel_next_len", I64, &[1]),
        ],
    );
    // The export names the LSTM's two states by what its tracer saw, and they go by position.
    let decoder = (
        vec![
            port("targets", I32, &[1, 1]),
            port("target_length", I32, &[1]),
            port("states.1", F32, &state),
            port("onnx::Slice_3", F32, &state),
        ],
        vec![
            port("outputs", F32, &[1, hidden, 1]),
            port("prednet_lengths", I32, &[1]),
            port("states", F32, &state),
            port("162", F32, &state),
        ],
    );
    let joiner = (
        vec![
            port("encoder_outputs", F32, &[1, width, 1]),
            port("decoder_outputs", F32, &[1, hidden, 1]),
        ],
        vec![port("outputs", F32, &[1, 1, 1, vocabulary])],
    );
    [encoder, decoder, joiner]
}

/// Whether a graph that declares `inputs` and `outputs` takes and gives what `ports` says: the
/// same names in the same order, each of the same element type, with each size the same or one
/// the graph leaves open. The answer names the first that differs.
pub(crate) fn fit(
    ports: &(Vec<Port>, Vec<Port>),
    inputs: &[Declared],
    outputs: &[Declared],
) -> Result<(), String> {
    for (side, wanted, declared) in [("input", &ports.0, inputs), ("output", &ports.1, outputs)] {
        let names = |list: &mut dyn Iterator<Item = String>| list.collect::<Vec<_>>();
        let wanted_names = names(&mut wanted.iter().map(|port| port.name.to_owned()));
        let declared_names = names(&mut declared.iter().map(|port| port.name.clone()));
        if wanted_names != declared_names {
            return Err(format!("its {side}s are {declared_names:?}, not {wanted_names:?}"));
        }
        for (port, declared) in wanted.iter().zip(declared) {
            let sizes = port.sizes.len() == declared.sizes.len()
                && port.sizes.iter().zip(&declared.sizes).all(|(&size, &open)| {
                    open == -1 || i64::try_from(size).is_ok_and(|size| size == open)
                });
            if port.element != declared.element || !sizes {
                let (element, open) = (declared.element, &declared.sizes);
                return Err(format!(
                    "its {side} is `{}` of {element:?} {open:?}, not {port}",
                    declared.name
                ));
            }
        }
    }
    Ok(())
}

/// One turn: the log-mel's place and the search's state.
pub(crate) struct Stream<N: Network> {
    mel: MelState,
    turn: Turn<N>,
    /// Whether a sample other than 0 came. A turn of digital silence has nothing to settle, and
    /// its flush runs nothing.
    heard: bool,
}

impl<N: Network> Clone for Stream<N> {
    fn clone(&self) -> Self {
        Self { mel: self.mel.clone(), turn: self.turn.clone(), heard: self.heard }
    }
}

/// The recognizer over the network `N`: the real graphs, or a script in the tests.
pub(crate) struct Nemotron<N: Network> {
    mel: NemoMel,
    search: Transducer<N>,
    languages: LanguageSupport,
    /// The mel frames of one call, kept for their memory.
    frames: Vec<Frame>,
    /// One run's new mel frames of silence.
    silence: Box<[f32]>,
    cost: Duration,
}

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
impl Nemotron<OnnxNemotron> {
    /// Checks the model's files under `models`, the data folder's models folder, loads the three
    /// graphs and warms them up, timing a chunk by `clock`.
    ///
    /// # Errors
    ///
    /// When a file is missing or not the one pinned, ONNX Runtime is missing or refuses a graph,
    /// a graph takes or gives other than this code does, or the model does not run on silence.
    pub(crate) fn load(models: &std::path::Path, clock: &dyn Clock) -> Result<Self, OpenError> {
        let tokens = pin("nemotron-tokens")?;
        let languages = tokens.languages.clone();
        let list = tokens.read(models)?;
        let file = models.join(&tokens.file);
        let tokens = Tokens::read(list.bytes())
            .map_err(|error| OpenError::Load { file, why: error.to_string() })?;
        // Read, the list has a token on each line, the blank's last.
        let vocabulary =
            list.bytes().split(|&byte| byte == b'\n').filter(|line| !line.is_empty()).count();
        let encoder = pin("nemotron-encoder")?.check(models)?;
        let (decoder, joiner) = (pin("nemotron-decoder")?, pin("nemotron-joiner")?);
        let (decoder_path, joiner_path) = (models.join(&decoder.file), models.join(&joiner.file));
        let (decoder, joiner) = (decoder.read(models)?, joiner.read(models)?);
        let network = OnnxNemotron::load(
            &encoder,
            (&decoder, &decoder_path),
            (&joiner, &joiner_path),
            vocabulary,
        )?;
        Ok(Self::new(network, tokens, languages, clock)?)
    }
}

impl<N: Network> Nemotron<N> {
    /// The recognizer over `network`, which writes `tokens` and hears `languages`. Runs every
    /// network on silence, then times one chunk more by `clock`.
    ///
    /// # Errors
    ///
    /// When a network does not run, or gives other sizes than the search takes.
    pub(crate) fn new(
        network: N,
        tokens: Tokens,
        languages: LanguageSupport,
        clock: &dyn Clock,
    ) -> Result<Self, TransducerError> {
        let search = Transducer::new(network, tokens)?;
        let mut nemotron = Self {
            mel: NemoMel::new(),
            search,
            languages,
            frames: Vec::new(),
            silence: vec![SILENCE; SHIFT * MELS].into(),
            cost: Duration::ZERO,
        };
        let mut stream = nemotron.stream();
        let began = clock.mono().0;
        for _ in 0..CHUNK_WINDOWS {
            nemotron.hear(&mut stream, &[0; AUDIO_FRAME_SAMPLES])?;
        }
        nemotron.cost = Duration::from_nanos(clock.mono().0.saturating_sub(began));
        Ok(nemotron)
    }

    /// A new turn.
    fn stream(&self) -> Stream<N> {
        Stream { mel: MelState::new(), turn: self.search.open(), heard: false }
    }

    /// What the warm-up's chunk of 560 ms took.
    pub(crate) const fn measured_cost(&self) -> Duration {
        self.cost
    }

    /// Takes `audio` into the turn, decoding every window of mel frames it completes.
    fn hear(&mut self, stream: &mut Stream<N>, audio: &[i16]) -> Result<(), TransducerError> {
        self.frames.clear();
        self.mel
            .feed(&mut stream.mel, audio, &mut self.frames)
            .map_err(|error| TransducerError::Failed(error.to_string()))?;
        self.search.feed(&mut stream.turn, self.frames.as_flattened())
    }
}

#[expect(clippy::needless_pass_by_value, reason = "it is what `map_err` hands over")]
fn decode_error(error: TransducerError) -> DecodeError {
    DecodeError(error.to_string())
}

impl<N> Decoder for Nemotron<N>
where
    N: Network + Send + 'static,
    N::Caches: Send,
    N::Memory: Send,
{
    type State = Stream<N>;

    fn open(&self) -> Self::State {
        self.stream()
    }

    fn feed(
        &mut self,
        state: &mut Self::State,
        window: &[i16; AUDIO_FRAME_SAMPLES],
    ) -> Result<(), DecodeError> {
        state.heard |= window.iter().any(|&sample| sample != 0);
        self.hear(state, window).map_err(decode_error)
    }

    fn flush(
        &mut self,
        state: &mut Self::State,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Result<Flushed, DecodeError> {
        if !state.heard {
            return Ok(Flushed::Whole);
        }
        // The padding can complete a window, and so run the encoder.
        if !go_on() {
            return Ok(Flushed::GivenUp);
        }
        self.hear(state, &[0; PAD]).map_err(decode_error)?;
        for _ in 0..LATE_RUNS {
            if !go_on() {
                return Ok(Flushed::GivenUp);
            }
            self.search.feed(&mut state.turn, &self.silence).map_err(decode_error)?;
        }
        let whole = self.search.flush(&mut state.turn, &mut *go_on).map_err(decode_error)?;
        Ok(if whole { Flushed::Whole } else { Flushed::GivenUp })
    }

    fn heard(&self, state: &Self::State) -> Heard {
        self.search.heard(&state.turn)
    }

    fn languages(&self) -> LanguageSupport {
        self.languages.clone()
    }
}

#[cfg(test)]
mod tests;
