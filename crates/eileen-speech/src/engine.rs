//! A voice selects a registered engine by name, never by a command supplied in a clause.
//! Register only manifests the user installed. Parsing one starts no process.
//!
//! An external engine supplies a program and literal arguments. This example describes a
//! local bridge to an MLX model.
//!
//! ```toml
//! name = "studio"
//! runtime = "mlx"
//! model = "/models/studio"
//! platforms = ["macos"]
//! cloning = false
//! streaming = true
//! licence = "local use"
//! languages = ["en"]
//! command = ["/opt/voice/bridge", "--stdio"]
//! ```
//!
//! The supervisor starts the program with a cleared environment and the model location in
//! `EILEEN_VOICE_MODEL`. Use an absolute executable path. Standard input and output carry
//! [speech frames](eileen_contracts::speech), with no handshake on these private pipes.
//! Each `Speak` has a fresh local ID, one clause and the same text in `whole_line`. Return
//! one or more nonempty PCM frames (that ID, clause 0, 24 kHz mono i16), then a `SpeakDone`
//! event for that ID. On `Cancel`, stop generating and end with the same event. Flush every
//! frame. The deadline is 60 s per clause, shortened to at most 500 ms on cancellation.
//! Keep the model loaded until EOF. Diagnostics go to standard error.

use std::collections::{BTreeMap, btree_map::Entry};
use std::pin::Pin;

use eileen_contracts::ids::{Personal, TraceCtx, Untrusted};
use eileen_contracts::speech::LanguageSupport;

mod command;

#[cfg(test)]
mod tests;

/// The result of synthesizing one clause. Cancelled clauses have no speed measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Synthesis {
    /// All chunks arrived.
    Complete {
        /// Elapsed time divided by audio duration, in thousandths as in `VoiceEvent::Health`.
        rtf_per_mille: u16,
    },
    /// The callback asked to stop.
    Cancelled,
}

/// One outstanding clause on an engine.
pub type SynthFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Synthesis, EngineError>> + Send + 'a>>;

/// A reusable voice engine. Implementations may run locally or over a supervised pipe.
pub trait Synth: Send {
    /// Language support as reported by the model's publisher.
    fn languages(&self) -> &LanguageSupport;

    /// Deliver 24 kHz mono samples in order. Returning false stops further callbacks.
    fn synthesize<'a>(
        &'a mut self,
        ctx: TraceCtx,
        voice: &'a str,
        clause: &'a str,
        emit: &'a mut (dyn FnMut(&[i16]) -> bool + Send),
    ) -> SynthFuture<'a>;
}

/// Registration, startup and synthesis failures. No command arguments or spoken text.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// Missing or invalid manifest field, or invalid TOML.
    #[error("invalid voice engine manifest ({0})")]
    Invalid(&'static str),
    /// A registered name cannot be replaced.
    #[error("voice engine already registered")]
    Duplicate,
    /// No selection for the voice, or no such registered name.
    #[error("unknown voice engine")]
    Unknown,
    /// The engine does not run here.
    #[error("unsupported voice engine platform")]
    Platform,
    /// The configured command or its pipes could not be opened.
    #[error("could not start voice engine")]
    Start,
    /// The request is empty or too large for a command frame.
    #[error("invalid voice or clause")]
    Clause,
    /// The engine closed its pipes or the connection has already failed.
    #[error("voice engine disconnected")]
    Exited,
    /// A frame or response sequence failed validation.
    #[error("invalid voice engine response")]
    Malformed,
    /// The engine missed the deadline for the clause or cancellation.
    #[error("voice engine timed out")]
    Timeout,
}

/// Validated engine metadata. In-process engines omit `command` and register a constructor.
#[derive(Debug)]
pub struct EngineManifest {
    /// The value of `voice.engines.<voice>`.
    pub name: String,
    /// The runtime that loads the model, for example MLX.
    pub runtime: String,
    /// A path or model identifier understood by that runtime.
    pub model: Personal<String>,
    /// Supported operating systems, named as in `std::env::consts::OS`.
    pub platforms: Vec<String>,
    /// Whether the engine can clone a consented voice.
    pub cloning: bool,
    /// Whether the engine can emit PCM before completing the clause.
    pub streaming: bool,
    /// Terms for this model.
    pub licence: String,
    /// Publisher's language tags. An omitted list claims no languages.
    pub languages: LanguageSupport,
    command: Option<Personal<Vec<String>>>,
}

impl EngineManifest {
    /// Parse up to 16 KiB of TOML. No local adapter type is serialized.
    pub fn parse(text: &str) -> Result<Self, EngineError> {
        if text.len() > 16 * 1024 {
            return Err(EngineError::Invalid("size"));
        }
        let mut table = toml::from_str::<Untrusted<toml::Table>>(text)
            .map_err(|_| EngineError::Invalid("TOML"))?
            .into_inner();
        let command = table.remove("command").map(|v| strings(v, "command")).transpose()?;
        let languages = match table.remove("languages") {
            Some(toml::Value::String(s)) if s == "any" => LanguageSupport::Any,
            Some(v) => LanguageSupport::Listed(strings(v, "languages")?),
            None => LanguageSupport::Listed(Vec::new()),
        };
        let mut take = |key| table.remove(key).ok_or(EngineError::Invalid(key));
        let manifest = Self {
            name: string(take("name")?, "name")?,
            runtime: string(take("runtime")?, "runtime")?,
            model: Personal::new(string(take("model")?, "model")?),
            platforms: strings(take("platforms")?, "platforms")?,
            cloning: take("cloning")?.as_bool().ok_or(EngineError::Invalid("cloning"))?,
            streaming: take("streaming")?.as_bool().ok_or(EngineError::Invalid("streaming"))?,
            licence: string(take("licence")?, "licence")?,
            languages,
            command: command.map(Personal::new),
        };
        if !table.is_empty() {
            return Err(EngineError::Invalid("unknown field"));
        }
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<(), EngineError> {
        for (key, s) in [
            ("name", &self.name),
            ("runtime", &self.runtime),
            ("model", self.model.get()),
            ("licence", &self.licence),
        ] {
            if !valid(s) {
                return Err(EngineError::Invalid(key));
            }
        }
        if self.platforms.is_empty()
            || self.platforms.iter().any(|os| !matches!(os.as_str(), "windows" | "linux" | "macos"))
        {
            return Err(EngineError::Invalid("platforms"));
        }
        Ok(())
    }
}

fn valid(text: &str) -> bool {
    !text.trim().is_empty() && !text.contains('\0')
}

fn string(value: toml::Value, key: &'static str) -> Result<String, EngineError> {
    value.try_into().map_err(|_| EngineError::Invalid(key))
}

fn strings(value: toml::Value, key: &'static str) -> Result<Vec<String>, EngineError> {
    let list: Vec<String> = value.try_into().map_err(|_| EngineError::Invalid(key))?;
    if list.is_empty() || !list.iter().all(|s| valid(s)) {
        return Err(EngineError::Invalid(key));
    }
    Ok(list)
}

/// Constructs one adapter from a registered manifest.
pub type Factory = fn(&EngineManifest) -> Result<Box<dyn Synth>, EngineError>;

/// The speech process's installed engines. Only building an engine loads it.
#[derive(Debug, Default)]
pub struct Registry {
    entries: BTreeMap<String, (EngineManifest, Factory)>,
}

impl Registry {
    /// Register a command engine without executing it.
    pub fn register(&mut self, manifest: EngineManifest) -> Result<(), EngineError> {
        if manifest.command.is_none() {
            return Err(EngineError::Invalid("command"));
        }
        self.register_with(manifest, command::start)
    }

    /// Register an adapter with its own constructor.
    pub fn register_with(
        &mut self,
        manifest: EngineManifest,
        build: Factory,
    ) -> Result<(), EngineError> {
        manifest.validate()?;
        let Entry::Vacant(slot) = self.entries.entry(manifest.name.clone()) else {
            return Err(EngineError::Duplicate);
        };
        slot.insert((manifest, build));
        Ok(())
    }

    /// Inspect capabilities and terms without loading the engine.
    #[must_use]
    pub fn manifest(&self, name: &str) -> Option<&EngineManifest> {
        self.entries.get(name).map(|(manifest, _)| manifest)
    }

    /// Construct the named engine on a tokio runtime with I/O and timers enabled.
    pub fn build(&self, name: &str) -> Result<Box<dyn Synth>, EngineError> {
        let (manifest, build) = self.entries.get(name).ok_or(EngineError::Unknown)?;
        if !manifest.platforms.iter().any(|os| os == std::env::consts::OS) {
            return Err(EngineError::Platform);
        }
        build(manifest)
    }

    /// Resolve the voice's setting from the applied `voice.engines` table.
    pub fn for_voice(
        &self,
        engines: &BTreeMap<String, String>,
        voice: &str,
    ) -> Result<Box<dyn Synth>, EngineError> {
        self.build(engines.get(voice).ok_or(EngineError::Unknown)?)
    }
}
