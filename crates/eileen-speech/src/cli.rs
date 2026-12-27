//! The `eileen-speech` command line (BUILD.md sections 3.5 and 6.6): with no subcommand it runs
//! as the speech process on the pipe the core names; `setup`, `bench` and `voice ...` are what
//! `eileen setup`, `eileen doctor machine --bench` and `eileen voice` run. WP4 has built `setup`'s
//! download, `voice render` and the speech process, on its models or with `--stub`, so far; every
//! other form says it is not built yet.
//!
//! The exit code is 0 when the command did its work, 1 when it failed, 2 for a command line that
//! does not read, and 3 when `setup` waits for the user's yes. The speech process alone also ends
//! with 4 when a listening model is missing and 5 when ONNX Runtime is not
//! beside it (`eileen_contracts::speech`), so that the core can say which.

use std::convert::Infallible;
use std::fmt;
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;

use clap::{Args, Parser, Subcommand};

use crate::{render, run, setup};

/// Why a command of this crate failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CliError {
    /// The command exists, and WP4 has not built it yet.
    #[error("`{command}` is not built yet (WP4 builds it)")]
    NotBuilt {
        /// The command as the user typed it, without its arguments.
        command: &'static str,
    },
    /// It was started by hand: the core names the pipe.
    #[error("Eileen starts this process and gives it a pipe (`--pipe`)")]
    NoPipe,
    /// The speech process ended, and not because the core closed its connection.
    #[error("{why}")]
    Ended {
        /// What it says of it.
        why: String,
        /// The process's exit code.
        code: u8,
    },
    /// Setup could not put every model in place.
    #[error("{0}")]
    Setup(String),
    /// Setup left models out because the user has not said yes to them.
    #[error("{0}")]
    NeedsYes(String),
    /// A text was not rendered, or not played.
    #[error("{0}")]
    Render(String),
}

impl CliError {
    /// The process's exit code.
    const fn code(&self) -> u8 {
        match self {
            Self::NotBuilt { .. } | Self::NoPipe | Self::Setup(_) | Self::Render(_) => 1,
            Self::Ended { code, .. } => *code,
            Self::NeedsYes(_) => 3,
        }
    }
}

/// The text `voice render` speaks. Its `Debug` gives the length only, because the text is the
/// user's own words.
#[derive(Clone, PartialEq, Eq)]
pub struct RenderText(pub String);

impl fmt::Debug for RenderText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RenderText").field("len", &self.0.len()).finish()
    }
}

impl FromStr for RenderText {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(Self(text.to_owned()))
    }
}

/// `eileen-speech --pipe NAME [--stub FILE]`, or `eileen-speech setup | bench | voice ...`.
#[derive(Debug, Clone, PartialEq, Eq, Parser)]
#[command(name = "eileen-speech", version, about = "Eileen's speech process")]
pub struct SpeechCli {
    /// The core's speech pipe.
    #[arg(long, value_name = "NAME")]
    pub pipe: Option<String>,
    /// Hear the lines of this file, one a turn, instead of running the models.
    #[arg(long, value_name = "FILE")]
    pub stub: Option<PathBuf>,
    /// What to do instead of running as the speech process.
    #[command(subcommand)]
    pub command: Option<SpeechCommand>,
}

/// The subcommands of `eileen-speech`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum SpeechCommand {
    /// Download and verify the speech models.
    Setup(SetupArgs),
    /// Run the machine profile's short speech benchmarks.
    Bench,
    /// Manage voices.
    #[command(subcommand)]
    Voice(VoiceCommand),
}

/// What `eileen-speech setup` is told instead of asking.
#[derive(Debug, Clone, Default, PartialEq, Eq, Args)]
pub struct SetupArgs {
    /// Fetch the missing models without asking. It accepts no license.
    #[arg(long)]
    pub yes: bool,
    /// Accept a license that asks for it, by the name setup shows; once for each license.
    #[arg(long, value_name = "LICENSE")]
    pub accept_license: Vec<String>,
}

/// The forms of `eileen-speech voice`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum VoiceCommand {
    /// List the voices.
    List,
    /// Learn a voice from a consented recording.
    Learn,
    /// Use a voice, optionally with another engine.
    Use {
        /// The voice.
        name: String,
        /// The engine to speak it with.
        #[arg(long, value_name = "E")]
        engine: Option<String>,
    },
    /// Delete a voice and every file it left.
    Delete,
    /// Say a text in a voice, into a WAV file, out loud, or both.
    Render(RenderArgs),
    /// Check a file for Eileen's watermark.
    CheckMark {
        /// The file.
        file: PathBuf,
    },
}

/// What `eileen-speech voice render` says, and where to.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group = clap::ArgGroup::new("to").args(["out", "play"]).required(true).multiple(true))]
pub struct RenderArgs {
    /// The text.
    pub text: RenderText,
    /// The voice; Eileen's own without it.
    #[arg(long, value_name = "NAME")]
    pub voice: Option<String>,
    /// The WAV file to write, in place of one that is there.
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
    /// Play it straight away.
    #[arg(long)]
    pub play: bool,
}

/// Runs `eileen-speech`.
pub fn run(cli: SpeechCli) -> Result<(), CliError> {
    let not_built = |command| Err(CliError::NotBuilt { command });
    match cli {
        SpeechCli { command: Some(SpeechCommand::Setup(args)), .. } => {
            setup::run(&args).map_err(|why| {
                let said = why.to_string();
                if why.needs_a_yes() { CliError::NeedsYes(said) } else { CliError::Setup(said) }
            })
        }
        SpeechCli { command: Some(SpeechCommand::Bench), .. } => not_built("eileen-speech bench"),
        SpeechCli { command: Some(SpeechCommand::Voice(VoiceCommand::Render(args))), .. } => {
            render::run(&args).map_err(|why| CliError::Render(why.to_string()))
        }
        SpeechCli { command: Some(SpeechCommand::Voice(_)), .. } => {
            not_built("eileen-speech voice")
        }
        SpeechCli { pipe: None, .. } => Err(CliError::NoPipe),
        SpeechCli { pipe: Some(pipe), stub, command: None } => run::run(pipe, stub.as_deref())
            .map_err(|why| {
                let code = why.code();
                CliError::Ended { why: why.to_string(), code }
            }),
    }
}

/// The `eileen-speech` binary: parses its command line, runs it, and reports a failure on
/// standard error. Returns the process's exit code, so no destructor or log flush is skipped.
#[must_use]
pub fn main() -> ExitCode {
    match SpeechCli::try_parse() {
        Ok(cli) => match run(cli) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => failure(&error, error.code()),
        },
        Err(error) => usage_exit(&error),
    }
}

/// Prints clap's help, version or usage error and returns its exit code: 0 for help and
/// version, 2 for a usage error.
fn usage_exit(error: &clap::Error) -> ExitCode {
    let printed = error.print();
    if error.use_stderr() || printed.is_err() { ExitCode::from(2) } else { ExitCode::SUCCESS }
}

/// Reports a failed command on standard error and returns its exit code.
fn failure(error: &impl fmt::Display, code: u8) -> ExitCode {
    match writeln!(io::stderr().lock(), "Error: {error}") {
        Ok(()) | Err(_) => ExitCode::from(code),
    }
}
