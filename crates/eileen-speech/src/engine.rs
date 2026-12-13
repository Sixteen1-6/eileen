//! Voice engines behind [`Synth`] (BUILD.md section 2.8, decision D94). Each engine registers
//! under the name in its manifest, a voice selects that name through `voice.engines.<voice>`,
//! and an engine is built only when a voice needs it.
//!
//! A manifest is an [`EngineManifest`] from `eileen-contracts`, whose doc shows its TOML form.
//! The user installs one on this machine for each engine that needs another runtime, and
//! [`parse_manifest`] reads and validates it without starting anything. A name is 1 to 64 bytes
//! of lowercase ASCII letters, digits, `-`, `.` and `_`, starting with a letter or digit. A
//! command engine's `model` and executable are absolute paths, and its arguments pass as written,
//! with no shell. A command engine cannot claim `cloning` yet: its `Speak` names the voice but
//! cannot carry the consented reference clip, so the consent checks could not cover it. A
//! built-in engine registers in code with no `command`, and its `model` names its entry in
//! `models.toml`.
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
//! When the core cancels the utterance, through the [`Cancel`] signal or the sink, the adapter
//! sends `Cancel` for its `SpeakId` at once, whether or not any audio has come, and drops
//! anything that arrives before the command answers with `SpeakDone`. The command ignores a
//! `Cancel` for an utterance it has finished. Each clause has 60 s, and the first clause after a
//! start 120 s more to load the model. `SpeakDone` has 500 ms after the last clause or a
//! `Cancel`, so the command reads its input while it renders a clause. A command that has sent
//! no audio since it started may read the `Cancel` only once its model has loaded: it keeps the
//! load's deadline, so a cancel does not throw the load away. A command that misses the cancel's
//! deadline, or whose utterance the caller drops, is stopped and started again for the next
//! utterance without counting as a failure. An utterance cancelled before it starts sends
//! nothing. A frame out of order, any other missed deadline or a closed pipe is a failure, which
//! stops the command. The next utterance starts it again, at once if it died while idle, at most
//! three times in ten minutes; after that the engine reports [`EngineError::GaveUp`] until it is
//! built again.
//!
//! # Logs
//!
//! The supervisor logs a command's start and its standard error as the child `voice.engine`.
//! Each wait on the command that passes its deadline logs `deadline.passed` with `call`
//! (`voice.engine.write`, `.clause`, `.done` or `.cancel`) and the wait's whole limit in
//! `deadline_ms`. Each lost connection logs "voice engine connection lost" at warn with the
//! `error` (`Start`, `Exited`, `Malformed` or `Timeout`), the number of restarts the engine has
//! been granted since it was built (`restarts`) and `gave_up`. A command stopped because it did
//! not acknowledge a cancel logs one warn line.

use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt;
use std::path::Path;
use std::pin::Pin;

use eileen_contracts::connectors::Platform;
use eileen_contracts::ids::{SpeakId, TraceCtx};
use eileen_contracts::speech::{EngineManifest, LanguageSupport};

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

/// The core's cancel for one utterance: it turns `true` when the core cancels the utterance, and
/// the engine stops without waiting for its next chunk. A sender dropped before that cancels
/// nothing.
pub type Cancel = tokio::sync::watch::Receiver<bool>;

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
        /// The first clause since the engine started, before any audio had come from it, so its
        /// time includes loading the model and says little about the engine's speed.
        cold: bool,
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
        /// No audio had come from the engine since it started, so the time includes loading
        /// its model and says little about its speed.
        cold: bool,
    },
    /// The core cancelled it: the engine acknowledged, was stopped, or never started.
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

/// A reusable voice engine: clauses in, PCM chunks out, cancellation through a signal or the
/// sink, and a measured real-time factor. It may run in this process or over a supervised pipe.
pub trait Synth: Send {
    /// Language support as reported by the model's publisher.
    fn languages(&self) -> &LanguageSupport;

    /// Synthesizes the utterance clause by clause into `sink`, until it ends or `cancel` turns
    /// `true`.
    fn speak<'a>(
        &'a mut self,
        utterance: Utterance<'a>,
        cancel: Cancel,
        sink: &'a mut Sink<'a>,
    ) -> SynthFuture<'a>;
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

/// Parses and validates a manifest of up to 16 KiB of TOML.
pub fn parse_manifest(text: &str) -> Result<EngineManifest, EngineError> {
    if text.len() > MANIFEST_MAX {
        return Err(EngineError::Invalid("size"));
    }
    let manifest =
        toml::from_str::<EngineManifest>(text).map_err(|_| EngineError::Invalid("TOML"))?;
    validate(&manifest)?;
    Ok(manifest)
}

/// Checks what the manifest's types cannot: names, blank text, paths and capabilities.
fn validate(manifest: &EngineManifest) -> Result<(), EngineError> {
    if !is_name(&manifest.name) {
        return Err(EngineError::Invalid("name"));
    }
    for (key, text) in [
        ("runtime", &manifest.runtime),
        ("model", manifest.model.get()),
        ("licence", &manifest.licence),
    ] {
        if !valid(text) {
            return Err(EngineError::Invalid(key));
        }
    }
    if manifest.platforms.is_empty() {
        return Err(EngineError::Invalid("platforms"));
    }
    if let LanguageSupport::Listed(tags) = &manifest.languages
        && !tags.iter().all(|tag| valid(tag))
    {
        return Err(EngineError::Invalid("languages"));
    }
    if let Some(command) = &manifest.command {
        let Some((program, args)) = command.get().split_first() else {
            return Err(EngineError::Invalid("command"));
        };
        if !valid(program)
            || !Path::new(program).is_absolute()
            || args.iter().any(|arg| arg.contains('\0'))
        {
            return Err(EngineError::Invalid("command"));
        }
        if !Path::new(manifest.model.get()).is_absolute() {
            return Err(EngineError::Invalid("model"));
        }
        // `Speak` cannot carry the consented reference clip to a command.
        if manifest.cloning {
            return Err(EngineError::Invalid("cloning"));
        }
    }
    Ok(())
}

/// The operating system this build runs on.
const fn this_platform() -> Option<Platform> {
    if cfg!(windows) {
        Some(Platform::Windows)
    } else if cfg!(target_os = "linux") {
        Some(Platform::Linux)
    } else if cfg!(target_os = "macos") {
        Some(Platform::MacOs)
    } else {
        None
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
        validate(&manifest)?;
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
        if !this_platform().is_some_and(|here| manifest.platforms.contains(&here)) {
            return Err(EngineError::Platform);
        }
        if needs.cloning && !manifest.cloning {
            return Err(EngineError::Capability);
        }
        if let Some(command) = &manifest.command {
            if !command.get().first().is_some_and(|program| Path::new(program).is_file()) {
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
