//! Voice engines behind [`Synth`] (BUILD.md section 2.8, decision D94). Each engine registers
//! under the name in its manifest, a voice selects that name through `voice.engines.<voice>`,
//! and an engine is built only when a voice needs it.
//!
//! A manifest is a small TOML file the user installs on this machine, and parsing one starts no
//! process. An engine that needs another runtime names a local command, which one shared adapter
//! runs. This example describes a local bridge to an MLX model:
//!
//! ```toml
//! name = "ming-3"
//! runtime = "mlx"
//! model = "/Users/me/models/ming-3"
//! platforms = ["macos"]
//! languages = ["en", "zh"]
//! cloning = false
//! streaming = true
//! licence = "MIT"
//! command = ["/Users/me/voice/ming-bridge", "--stdio"]
//! ```
//!
//! A name is 1 to 64 bytes of lowercase ASCII letters, digits, `-`, `.` and `_`, starting with a
//! letter or digit. `languages` holds the publisher's tags, or is `"any"`, and an omitted list
//! claims no language. A command engine's `model` and executable are absolute paths, and its
//! arguments pass as written, with no shell. A built-in engine registers in code with no
//! `command`, and its `model` names its entry in `models.toml`.
//!
//! # The command protocol
//!
//! The adapter starts the command through the supervisor when a voice first speaks with it and
//! keeps it for later utterances. The command's environment holds `EILEEN_VOICE_MODEL`, the
//! manifest's `model`, and only these variables from the speech process: `PATH`, `HOME`,
//! `USERPROFILE`, `SYSTEMROOT`, `TEMP`, `TMP`, `TMPDIR` and `LANG`. Diagnostics go to standard
//! error. Standard input and output carry [speech pipe frames](eileen_contracts::speech) with
//! `source`, `seq` and `turn` zero, and no `Hello` or heartbeat:
//!
//! 1. The adapter sends a `Speak` command with the core's `SpeakId`, the voice, the clauses in
//!    order (clause numbers count from 0) and the whole line.
//! 2. For each clause in order, the command returns one or more nonempty PCM frames carrying
//!    that `SpeakId` and clause number at 24 kHz mono, each at most 1 MiB (about 21 s of
//!    audio), then a `ClauseReady` event with the clause's character count (Unicode scalar
//!    values) and sample count.
//! 3. After the last clause, it sends `SpeakDone`.
//!
//! When the core cancels the utterance, the adapter sends `Cancel` for its `SpeakId`. The command
//! stops and sends `SpeakDone`, and the adapter drops anything that arrives before it. The
//! command ignores a `Cancel` for an utterance it has finished. Each clause has 60 s, the first
//! clause after a start 120 s more to load the model, and `SpeakDone` 500 ms after the last
//! clause or a `Cancel`. A command that misses the cancel's deadline is stopped and started
//! again for the next utterance. A frame out of order, any other missed deadline or a closed
//! pipe is a failure, which stops the command. The next utterance starts it again, at once if it
//! died while idle, at most three times in ten minutes; after that the engine reports
//! [`EngineError::GaveUp`] until it is built again.

use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use eileen_contracts::ids::{Personal, SpeakId, TraceCtx};
use eileen_contracts::speech::LanguageSupport;

mod command;

#[cfg(test)]
mod tests;

/// The largest manifest, in bytes.
const MANIFEST_MAX: usize = 16 * 1024;

/// The longest engine name, in bytes.
const NAME_MAX: usize = 64;

/// One utterance for an engine: the core's `SpeakId`, the voice and the clauses in order.
#[derive(Clone, Copy)]
pub struct Utterance<'a> {
    /// Correlation from the core's `Speak` command.
    pub ctx: TraceCtx,
    /// The core's utterance.
    pub speak: SpeakId,
    /// The voice.
    pub voice: &'a str,
    /// The clauses. A clause's number is its position, from 0.
    pub clauses: &'a [String],
    /// The whole line, for engines that read ahead.
    pub whole_line: &'a str,
}

// Reply text stays out of logs.
impl fmt::Debug for Utterance<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Utterance")
            .field("speak", &self.speak)
            .field("clauses", &self.clauses.len())
            .field("whole_line_len", &self.whole_line.len())
            .finish_non_exhaustive()
    }
}

/// What an engine hands to playback, in order. Returning `false` from the sink cancels the
/// utterance, and no chunk follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chunk<'a> {
    /// 24 kHz mono samples of one clause.
    Pcm {
        /// The clause.
        clause: u16,
        /// At least one sample.
        samples: &'a [i16],
    },
    /// The clause's last samples were handed over.
    ClauseEnd {
        /// The clause.
        clause: u16,
        /// Its samples, for `ClauseReady`.
        samples: u32,
        /// Its synthesis time divided by its audio duration, per mille.
        rtf_per_mille: u16,
    },
}

/// How an utterance ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Synthesis {
    /// Every clause arrived.
    Complete {
        /// The utterance's synthesis time divided by its audio duration, per mille, as in
        /// `VoiceEvent::Health`.
        rtf_per_mille: u16,
        /// The engine started for this utterance, so the time includes loading its model and
        /// says little about its speed.
        cold: bool,
    },
    /// The sink cancelled it, and the engine acknowledged.
    Cancelled,
}

/// How a voice may speak at a measured real-time factor (BUILD.md section 2.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// At or under 0.8: live conversation.
    Live,
    /// Above 0.8: announcements, summaries and read-alouds, streamed. Conversation falls back
    /// to the default voice on the next reply.
    Announcements,
    /// Above 0.9: as `Announcements`, but each line renders whole before it plays.
    WholeLine,
}

impl Pace {
    /// The pace for a real-time factor in thousandths.
    #[must_use]
    pub const fn at(rtf_per_mille: u16) -> Self {
        match rtf_per_mille {
            0..=800 => Self::Live,
            801..=900 => Self::Announcements,
            _ => Self::WholeLine,
        }
    }
}

/// One outstanding utterance on an engine.
pub type SynthFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Synthesis, EngineError>> + Send + 'a>>;

/// The sink an engine hands its chunks to.
pub type Sink<'a> = dyn FnMut(Chunk<'_>) -> bool + Send + 'a;

/// A reusable voice engine: clauses in, PCM chunks out, cancellation through the sink, and a
/// measured real-time factor. It may run in this process or over a supervised pipe.
pub trait Synth: Send {
    /// Language support as reported by the model's publisher.
    fn languages(&self) -> &LanguageSupport;

    /// Synthesizes the utterance clause by clause into `sink`.
    fn speak<'a>(&'a mut self, utterance: Utterance<'a>, sink: &'a mut Sink<'a>)
    -> SynthFuture<'a>;
}

/// Registration, selection, startup and synthesis failures. They name no command argument or
/// spoken text, so the HUD can show them as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    /// A missing or invalid manifest field, or invalid TOML.
    #[error("invalid voice engine manifest ({0})")]
    Invalid(&'static str),
    /// A registered name cannot be replaced.
    #[error("voice engine already registered")]
    Duplicate,
    /// No engine is selected for the voice, or no engine has that name.
    #[error("unknown voice engine")]
    Unknown,
    /// The engine does not run on this operating system.
    #[error("voice engine does not run on this platform")]
    Platform,
    /// The voice is a clone and the engine cannot clone.
    #[error("voice engine cannot clone voices")]
    Capability,
    /// The command's executable is not a file.
    #[error("voice engine command is missing")]
    CommandMissing,
    /// The external model's path does not exist.
    #[error("voice engine model is unavailable")]
    ModelMissing,
    /// The command or its pipes could not be opened.
    #[error("could not start voice engine")]
    Start,
    /// The utterance has no clauses, blank text or too much text for one command frame.
    #[error("invalid utterance for voice engine")]
    Utterance,
    /// The engine closed its pipes.
    #[error("voice engine disconnected")]
    Exited,
    /// A frame or the order of frames failed validation.
    #[error("invalid voice engine response")]
    Malformed,
    /// The engine missed a clause or acknowledgement deadline.
    #[error("voice engine timed out")]
    Timeout,
    /// The engine failed too often, and the adapter stopped restarting it.
    #[error("voice engine stopped after repeated failures")]
    GaveUp,
}

/// A local command: an absolute executable and literal arguments.
#[derive(Debug)]
struct Command {
    program: PathBuf,
    args: Vec<String>,
}

/// Validated engine metadata.
#[derive(Debug)]
pub struct EngineManifest {
    /// The value `voice.engines.<voice>` selects.
    pub name: String,
    /// The runtime that loads the model, for example `mlx` or `ort`.
    pub runtime: String,
    /// An absolute path for a command engine, or the entry in `models.toml` for a built-in one.
    pub model: Personal<String>,
    /// Supported operating systems, named as in `std::env::consts::OS`.
    pub platforms: Vec<String>,
    /// The publisher's language tags.
    pub languages: LanguageSupport,
    /// Whether the engine can speak in a consented, cloned voice.
    pub cloning: bool,
    /// Whether the engine can emit PCM before it finishes a clause.
    pub streaming: bool,
    /// The model's terms.
    pub licence: String,
    command: Option<Personal<Command>>,
}

impl EngineManifest {
    /// Parses and validates up to 16 KiB of TOML.
    pub fn parse(text: &str) -> Result<Self, EngineError> {
        if text.len() > MANIFEST_MAX {
            return Err(EngineError::Invalid("size"));
        }
        let mut table =
            toml::from_str::<toml::Table>(text).map_err(|_| EngineError::Invalid("TOML"))?;
        let command = table.remove("command").map(command_line).transpose()?.map(Personal::new);
        let languages = match table.remove("languages") {
            Some(toml::Value::String(any)) if any == "any" => LanguageSupport::Any,
            Some(list) => LanguageSupport::Listed(strings(list, "languages")?),
            None => LanguageSupport::Listed(Vec::new()),
        };
        let mut take = |key| table.remove(key).ok_or(EngineError::Invalid(key));
        let manifest = Self {
            name: string(take("name")?, "name")?,
            runtime: string(take("runtime")?, "runtime")?,
            model: Personal::new(string(take("model")?, "model")?),
            platforms: strings(take("platforms")?, "platforms")?,
            languages,
            cloning: take("cloning")?.as_bool().ok_or(EngineError::Invalid("cloning"))?,
            streaming: take("streaming")?.as_bool().ok_or(EngineError::Invalid("streaming"))?,
            licence: string(take("licence")?, "licence")?,
            command,
        };
        if !table.is_empty() {
            return Err(EngineError::Invalid("unknown field"));
        }
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<(), EngineError> {
        if !is_name(&self.name) {
            return Err(EngineError::Invalid("name"));
        }
        for (key, text) in
            [("runtime", &self.runtime), ("model", self.model.get()), ("licence", &self.licence)]
        {
            if !valid(text) {
                return Err(EngineError::Invalid(key));
            }
        }
        if self.platforms.is_empty()
            || self.platforms.iter().any(|os| !matches!(os.as_str(), "windows" | "linux" | "macos"))
        {
            return Err(EngineError::Invalid("platforms"));
        }
        if let LanguageSupport::Listed(tags) = &self.languages
            && !tags.iter().all(|tag| valid(tag))
        {
            return Err(EngineError::Invalid("languages"));
        }
        if let Some(command) = &self.command {
            let command = command.get();
            if !command.program.is_absolute() || !command.args.iter().all(|arg| !arg.contains('\0'))
            {
                return Err(EngineError::Invalid("command"));
            }
            if !Path::new(self.model.get()).is_absolute() {
                return Err(EngineError::Invalid("model"));
            }
        }
        Ok(())
    }

    /// Whether this engine runs on the current operating system.
    fn runs_here(&self) -> bool {
        self.platforms.iter().any(|os| os == std::env::consts::OS)
    }
}

/// Whether `text` is a registrable engine name.
fn is_name(text: &str) -> bool {
    let mut bytes = text.bytes();
    text.len() <= NAME_MAX
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._".contains(&b))
}

/// Nonblank text with no NUL.
fn valid(text: &str) -> bool {
    !text.trim().is_empty() && !text.contains('\0')
}

fn string(value: toml::Value, key: &'static str) -> Result<String, EngineError> {
    value.try_into().map_err(|_| EngineError::Invalid(key))
}

/// An executable and its arguments, which may be blank.
fn command_line(value: toml::Value) -> Result<Command, EngineError> {
    let list: Vec<String> = value.try_into().map_err(|_| EngineError::Invalid("command"))?;
    let (program, args) = list.split_first().ok_or(EngineError::Invalid("command"))?;
    if !valid(program) {
        return Err(EngineError::Invalid("command"));
    }
    Ok(Command { program: program.into(), args: args.to_vec() })
}

fn strings(value: toml::Value, key: &'static str) -> Result<Vec<String>, EngineError> {
    let list: Vec<String> = value.try_into().map_err(|_| EngineError::Invalid(key))?;
    if list.is_empty() || !list.iter().all(|s| valid(s)) {
        return Err(EngineError::Invalid(key));
    }
    Ok(list)
}

/// What a voice needs from its engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Needs {
    /// The voice is a consented clone, so the engine must clone.
    pub cloning: bool,
}

/// Builds one in-process adapter from its registered manifest.
pub type Factory = fn(&EngineManifest) -> Result<Box<dyn Synth>, EngineError>;

/// The speech process's installed engines. Registering one loads nothing.
#[derive(Debug, Default)]
pub struct Registry {
    entries: BTreeMap<String, (EngineManifest, Factory)>,
}

impl Registry {
    /// Registers a command engine without starting it.
    pub fn register(&mut self, manifest: EngineManifest) -> Result<(), EngineError> {
        if manifest.command.is_none() {
            return Err(EngineError::Invalid("command"));
        }
        self.insert(manifest, command::build)
    }

    /// Registers a built-in adapter with its own constructor.
    pub fn register_with(
        &mut self,
        manifest: EngineManifest,
        build: Factory,
    ) -> Result<(), EngineError> {
        if manifest.command.is_some() {
            return Err(EngineError::Invalid("command"));
        }
        self.insert(manifest, build)
    }

    fn insert(&mut self, manifest: EngineManifest, build: Factory) -> Result<(), EngineError> {
        manifest.validate()?;
        let Entry::Vacant(slot) = self.entries.entry(manifest.name.clone()) else {
            return Err(EngineError::Duplicate);
        };
        slot.insert((manifest, build));
        Ok(())
    }

    /// The registered manifest, to show capabilities and terms without loading the engine.
    #[must_use]
    pub fn manifest(&self, name: &str) -> Option<&EngineManifest> {
        self.entries.get(name).map(|(manifest, _)| manifest)
    }

    /// Checks that the named engine can serve a voice here: it runs on this platform, has the
    /// capability the voice needs and, for a command engine, its executable and model exist.
    /// The settings flow keeps the old engine and shows the error when this fails.
    pub fn check(&self, name: &str, needs: Needs) -> Result<&EngineManifest, EngineError> {
        let manifest = self.manifest(name).ok_or(EngineError::Unknown)?;
        if !manifest.runs_here() {
            return Err(EngineError::Platform);
        }
        if needs.cloning && !manifest.cloning {
            return Err(EngineError::Capability);
        }
        if let Some(command) = &manifest.command {
            if !command.get().program.is_file() {
                return Err(EngineError::CommandMissing);
            }
            if !Path::new(manifest.model.get()).exists() {
                return Err(EngineError::ModelMissing);
            }
        }
        Ok(manifest)
    }

    /// Builds the named engine after [`Registry::check`]. A command engine starts on its first
    /// utterance, on the tokio runtime that drives it, which needs I/O and timers.
    pub fn build(&self, name: &str, needs: Needs) -> Result<Box<dyn Synth>, EngineError> {
        let manifest = self.check(name, needs)?;
        let (_, build) = self.entries.get(name).ok_or(EngineError::Unknown)?;
        build(manifest)
    }

    /// Builds the engine the applied `voice.engines` table selects for `voice`.
    pub fn for_voice(
        &self,
        engines: &BTreeMap<String, String>,
        voice: &str,
        needs: Needs,
    ) -> Result<Box<dyn Synth>, EngineError> {
        self.build(engines.get(voice).ok_or(EngineError::Unknown)?, needs)
    }
}
