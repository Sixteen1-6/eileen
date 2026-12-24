//! Phonon 31M as a [`Synth`]: the owner's voice since 2026-12-23 (decision D101), through its
//! maker's own pure-Rust runtime `ptts` 0.8.2 on the CPU, with no native library.
//!
//! [`Phonon::open`] takes the data folder's `models`, checks the four files it reads under
//! [`DIR`] against [`PINS`] (size and SHA-256, hashed as they stream), and loads the q8 GGUF weights, the config, the tokenizer and the default voice by
//! path. Nothing here uses the network: `ptts`'s `hub` feature is off, and a model is never named
//! by a Hugging Face address. Text is normalized as English with `Rules::DEFAULT` (`Rules::ALL`
//! reads dates such as 12/21/2026 worse). The model makes 24 kHz mono, the rate the `Synth`
//! contract and `eileen-audio`'s playback (`SYNTH_RATE`) take, so nothing is resampled; a model
//! of another rate is refused at the start.
//!
//! # Streaming
//!
//! Each clause is one `ptts` stream, and each item it yields is one [`Beat::call`]: one frame
//! (80 ms), or up to 16 when its decoder finds several queued. The sound is cut into pieces
//! ([`Gather`]) that grow from one frame to one second, however it came, so the first sound
//! leaves after the first frame and a clause of up to about 28 s fits the 32 runs a clause may
//! have. The last 10 ms of sound is always held back, so the clause's last piece is never empty
//! and always marked `last`, with no wait for a frame that may not come. [`Stop`] is read before
//! each item and each piece. However the clause ends, its stream is dropped inside a
//! [`Beat::call`], since that joins `ptts`'s two workers after the operation they are in.
//! `ids_max` is Kokoro's and is not used: Phonon gives sound frame by frame whatever the length.
//! Text is normalized once, by `ptts` inside the stream; text with nothing left to say is
//! silence, and so is text with no letter or digit, which `ptts` would pass to the model as it is
//! ("..." came out as 2.4 s of breath). A stop that comes in the call that ends the stream leaves
//! the last piece unsaid.
//!
//! # Held to the voice suite
//!
//! `phonon::tests::owner_pc` runs it through `voice::conformance` with the model. On two threads
//! a stop ended a clause within 0.50 s: the call it finds waits for the decode it is in, about
//! 0.23 s for 16 frames, and dropping the stream waits for one more.
//!
//! # Cost of a clause
//!
//! This is the voice's thread, never an audio thread, so it allocates: per clause `ptts` spawns
//! and joins two OS threads, clones the voice's primed state (its KV storage is shared, not
//! copied) and makes a fresh codec state; per item one `Vec<f32>` of 1,920 to 30,720 samples; per
//! piece one `Vec<i16>` and a copy of what is held after it. One primed session is kept, for the
//! last voice used.
//!
//! # Threads
//!
//! `xn`'s pool takes its width once for the whole process. [`start_pool`] starts it on threads
//! of its own through `xn::threadpool::start_pool_with` before the model's first operation, as
//! decision D101 asks; `xn::set_num_threads` is never called, since it writes `RAYON_NUM_THREADS`
//! into the environment while other threads may read it. A second engine in the same process
//! keeps the first one's width.
//!
//! # Prior art
//!
//! - gradium-ai/xn-ptts `ptts-ws-server/src/tts.rs` at 3b4ddd91: one primed session per voice,
//!   reused for every request; text that normalizes to nothing is silence, not an error; a drain
//!   loop that stops at a closed receiver. Taken: all three.
//! - kyutai-labs/pocket-tts `pocket_tts/models/tts_model.py` at 796abfa0: a decoder thread and a
//!   stop event read between frames, one chunk per frame. Taken: the stop between frames.
//! - Done better: both hand out one frame at a time, so a caller with a cap on pieces (32 here)
//!   cuts long clauses; [`Gather`] grows the pieces, and holding back a tail marks the last piece
//!   without waiting for the end. The files are checked against pins before `ptts` sees them.

#![cfg_attr(not(test), expect(dead_code, reason = "engines.rs loads it once the join lands"))]

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_contracts::speech::LanguageSupport;
use eileen_stdx::clock::{Clock, ManualClock};
use ptts::preprocess::{Lang, Normalize, Rules};
use ptts::synth::{DeviceKind, Quant, Session, SpeechOptions, SynthBuilder};

use crate::lane::Beat;
use crate::models::{Model, ModelError};
use crate::synth::{Clause, Stop, Synth, SynthError};

/// The model's folder under the data folder's `models`.
pub(crate) const DIR: &str = "tts/phonon-31m-en";

/// The rate the `Synth` contract speaks at.
const RATE: u32 = 24_000;

/// Samples in one of the model's frames: 24 kHz at 12.5 frames a second.
const FRAME: usize = 1_920;

/// Sound held back until the next frame or the end, so the last piece is never empty: 10 ms.
const TAIL: usize = 240;

/// The longest piece, one second, as long as one PCM frame of the pipe.
const PIECE_MAX: usize = 24_000;

/// What warms the engine up and measures a short clause.
const WARM_UP: &str = "Hello, I'm ready.";

/// The voice a clause that names none speaks in.
const DEFAULT_VOICE: &str = "default";

/// Phonon's files, as `models.toml` lists them, at Hugging Face revision a924866d, and the default
/// voice, Hadley, from the maker's voice catalogue (`gradium/phonon-voices`) at 6eb68203. To change
/// the voice, change the `[phonon-voice]` entry alone. Each `file` is
/// its path under the models folder, so the entries can move into `models.toml` as they are with
/// decision D101, which is when `eileen-speech setup` starts fetching them.
const PINS: &str = r#"
[phonon-config]
role = "tts"
file = "tts/phonon-31m-en/config.json"
url = "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026/config.json"
size = 4634
sha256 = "b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85"
license = "Apache-2.0"
languages = { listed = ["en"] }
residency = "always"

[phonon-tokenizer]
role = "tts"
file = "tts/phonon-31m-en/tokenizer.json"
url = "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026/tokenizer.json"
size = 277967
sha256 = "691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936"
license = "Apache-2.0"
languages = { listed = ["en"] }
residency = "always"

[phonon-voice]
role = "tts"
file = "tts/phonon-31m-en/hadley.safetensors"
url = "https://huggingface.co/gradium/phonon-voices/resolve/6eb682034a8b7ddf8b0cc14664975b93f1bcb403/voices/bXwrkHhURL1VFJdG.safetensors"
redirects = ["us.aws.cdn.hf.co"]
size = 256136
sha256 = "a879938aa9a2df0a8220bdadef88137929f71e887bd91e7db205bd5fa11661d2"
license = "Apache-2.0"
languages = { listed = ["en"] }
residency = "always"

[phonon-weights]
role = "tts"
file = "tts/phonon-31m-en/model.q8.gguf"
url = "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026/model.q8.gguf"
redirects = ["us.aws.cdn.hf.co"]
size = 64512352
sha256 = "a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae"
license = "Apache-2.0"
languages = { listed = ["en"] }
residency = "always"
"#;

/// How the engine runs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Options {
    /// The width of `xn`'s pool, for the whole process, set by the first engine opened.
    pub(crate) threads: NonZeroUsize,
}

impl Default for Options {
    fn default() -> Self {
        Self { threads: NonZeroUsize::MIN.saturating_add(3) }
    }
}

/// Why the engine did not open.
#[derive(Debug, thiserror::Error)]
pub(crate) enum OpenError {
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error("Phonon did not load: {0}")]
    Load(String),
}

/// Phonon 31M, loaded and warmed up.
pub(crate) struct Phonon {
    model: ptts::synth::Synth,
    /// The primed session of the last voice used, by name.
    session: Option<(String, Session)>,
    cost: Option<Duration>,
}

impl Phonon {
    /// Checks and loads the model under `models`, the data folder's models folder, and warms it
    /// up by saying a short clause, whose time `clock` measures.
    pub(crate) fn open(
        models: &Path,
        options: Options,
        clock: &dyn Clock,
    ) -> Result<Self, OpenError> {
        let pins: BTreeMap<String, Model> =
            toml::from_str(PINS).map_err(|error| OpenError::Model(error.into()))?;
        let mut paths = BTreeMap::new();
        for (name, model) in &pins {
            paths.insert(name.as_str(), model.check_file(models)?);
        }
        let path = |name: &str| -> Result<PathBuf, OpenError> {
            paths.get(name).cloned().ok_or_else(|| ModelError::Unlisted(name.to_owned()).into())
        };
        start_pool(options.threads)?;
        let config = ptts::checkpoint::read_config(path("phonon-config")?).map_err(load)?;
        let english = Normalize::for_lang(Lang::En).with_rules(Rules::DEFAULT);
        let model = SynthBuilder::new(config, path("phonon-weights")?, english)
            .quant(Quant::Q80)
            .device(DeviceKind::Cpu)
            .tokenizer_file(path("phonon-tokenizer")?)
            .add_voice(DEFAULT_VOICE, path("phonon-voice")?)
            .voice(DEFAULT_VOICE)
            .build()
            .map_err(load)?;
        if model.sample_rate() != RATE {
            return Err(OpenError::Load(format!("it speaks at {} Hz", model.sample_rate())));
        }
        let mut phonon = Self { model, session: None, cost: None };
        let clause = Clause { text: WARM_UP.to_owned(), voice: String::new(), ids_max: 0 };
        // Nobody watches the warm-up's beat: the load's own limit covers it.
        let beat = Beat::new(Arc::new(ManualClock::new(WallTime(0))));
        let began = clock.mono().0;
        phonon.say(&clause, &beat, &Stop::default(), &mut |_, _| true).map_err(load)?;
        phonon.cost = Some(Duration::from_nanos(clock.mono().0.saturating_sub(began)));
        Ok(phonon)
    }

    /// The primed session of `voice`, made once and kept until another voice is asked for.
    fn session(&mut self, voice: &str, beat: &Beat) -> Result<&Session, SynthError> {
        if self.session.as_ref().is_none_or(|(name, _)| name != voice) {
            beat.call(|| self.session = None);
            let options = SpeechOptions::default().voice(voice);
            let made = beat
                .call(|| self.model.session_default(&options))
                .map_err(|error| failed(&error))?;
            self.session = Some((voice.to_owned(), made));
        }
        self.session.as_ref().map(|(_, session)| session).ok_or(SynthError::NoVoice)
    }
}

impl Synth for Phonon {
    fn say(
        &mut self,
        clause: &Clause,
        beat: &Beat,
        stop: &Stop,
        sink: &mut dyn FnMut(Vec<i16>, bool) -> bool,
    ) -> Result<(), SynthError> {
        if stop.stopped() {
            return Ok(());
        }
        if !has_words(&clause.text) {
            return Ok(());
        }
        let voice = if clause.voice.is_empty() { DEFAULT_VOICE } else { clause.voice.as_str() };
        let session = self.session(voice, beat)?;
        match started(beat.call(|| session.stream(&clause.text)))? {
            Some(frames) => speak(frames, beat, stop, sink),
            None => Ok(()),
        }
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Listed(self.model.languages().to_vec())
    }

    fn measured_cost(&self) -> Option<Duration> {
        self.cost
    }
}

/// Whether `text` has a letter or a digit to say. `ptts` keeps punctuation alone, such as "..." or
/// "?!", and the model makes one to three seconds of breath of it, where a clause of no words has
/// to be silence.
fn has_words(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// What `ptts`'s own normalization says when nothing is left of a clause's text.
const NOTHING_TO_SAY: &str = "nothing to synthesize: the text is empty";

/// A stream `ptts` started, or `None` for text with nothing to say, which is silence. `ptts`
/// finds that itself, so the text is normalized once (decision D101).
fn started<T>(made: Result<T, ptts::Error>) -> Result<Option<T>, SynthError> {
    match made {
        Ok(stream) => Ok(Some(stream)),
        Err(ptts::Error::InvalidArgument(detail)) if detail == NOTHING_TO_SAY => Ok(None),
        Err(error) => Err(failed(&error)),
    }
}

/// Drives `frames` into `sink` as pieces, one [`Beat::call`] an item, reading `stop` before each
/// item and each piece, and drops `frames` inside a call too.
fn speak<E: std::fmt::Display>(
    mut frames: impl Iterator<Item = Result<Vec<f32>, E>>,
    beat: &Beat,
    stop: &Stop,
    sink: &mut dyn FnMut(Vec<i16>, bool) -> bool,
) -> Result<(), SynthError> {
    let mut gather = Gather::default();
    let said = 'clause: loop {
        if stop.stopped() {
            break Ok(());
        }
        match beat.call(|| frames.next()) {
            // A stop that came while the stream was ending leaves the last piece unsaid.
            None if stop.stopped() => break Ok(()),
            None => {
                if let Some(last) = gather.finish() {
                    sink(last, true);
                }
                break Ok(());
            }
            Some(Err(error)) => break Err(SynthError::Failed(error.to_string())),
            Some(Ok(samples)) => gather.push(&samples),
        }
        while !stop.stopped()
            && let Some(piece) = gather.piece()
        {
            if !sink(piece, false) {
                break 'clause Ok(());
            }
        }
    };
    // Dropping `ptts`'s stream joins its two workers: a wait into the model like any other.
    beat.call(|| drop(frames));
    said
}

/// The model's sound, cut into pieces that grow from one frame to [`PIECE_MAX`] however it
/// comes, with [`TAIL`] always held back for the last.
#[derive(Debug, Default)]
struct Gather {
    held: Vec<i16>,
    sent: u32,
}

impl Gather {
    /// The samples the next piece has: a frame less the tail, then two, four and eight frames,
    /// then a second.
    fn wanted(&self) -> usize {
        match self.sent {
            0 => FRAME - TAIL,
            sent => (FRAME << sent.min(4)).min(PIECE_MAX),
        }
    }

    /// Takes the model's next samples.
    fn push(&mut self, samples: &[f32]) {
        self.held.extend(samples.iter().copied().map(to_i16));
    }

    /// The next full piece, if one is held: call it until there is none.
    fn piece(&mut self) -> Option<Vec<i16>> {
        let wanted = self.wanted();
        if self.held.len() < wanted.saturating_add(TAIL) {
            return None;
        }
        let tail = self.held.split_off(wanted);
        self.sent = self.sent.saturating_add(1);
        Some(std::mem::replace(&mut self.held, tail))
    }

    /// The last piece: all that is held.
    fn finish(self) -> Option<Vec<i16>> {
        (!self.held.is_empty()).then_some(self.held)
    }
}

/// A sample as the pipe's `i16`: clamped to full scale, and silence for a NaN.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the value is clamped to full scale first, and a NaN casts to zero"
)]
fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16
}

/// Starts `xn`'s pool `threads` wide on threads of its own, unless it was started already, and
/// gives its width. It writes nothing into the environment, unlike `xn::set_num_threads`.
pub(crate) fn start_pool(threads: NonZeroUsize) -> Result<usize, OpenError> {
    /// A pool thread that did not start would leave the pool waiting for it for good.
    static BROKEN: AtomicBool = AtomicBool::new(false);
    let config = xn::threadpool::PoolConfig { workers: threads.get() - 1, spin_budget: None };
    let width = xn::threadpool::start_pool_with(config, |job| {
        if eileen_stdx::thread::spawn_named("eileen-voice-xn", job).is_err() {
            BROKEN.store(true, Ordering::Relaxed);
        }
    });
    if BROKEN.load(Ordering::Relaxed) {
        return Err(OpenError::Load("a thread of the voice's pool did not start".to_owned()));
    }
    Ok(width)
}

fn failed(error: &ptts::Error) -> SynthError {
    if matches!(*error, ptts::Error::UnknownVoice { .. }) {
        SynthError::NoVoice
    } else {
        SynthError::Failed(error.to_string())
    }
}

fn load(error: impl std::fmt::Display) -> OpenError {
    OpenError::Load(error.to_string())
}

#[cfg(test)]
mod tests;
