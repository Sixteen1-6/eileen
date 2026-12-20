//! The `eileen-speech` command line (BUILD.md sections 3.5 and 6.6): with no subcommand it runs
//! as the speech process on the pipe the core names; `setup`, `bench` and `voice ...` are what
//! `eileen setup`, `eileen doctor machine --bench` and `eileen voice` run. WP4 has built the
//! speech process with `--stub` so far; every other form says it is not built yet.

use std::convert::Infallible;
use std::fmt;
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;

use clap::{Parser, Subcommand};

use crate::run;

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
    #[error("{0}")]
    Ended(String),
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
    /// Download and verify the speech models, run the self-test and time voice cloning.
    Setup,
    /// Run the machine profile's short speech benchmarks.
    Bench,
    /// Manage voices.
    #[command(subcommand)]
    Voice(VoiceCommand),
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
    /// Render text in a voice to a file.
    Render {
        /// The text.
        text: RenderText,
        /// The voice.
        #[arg(long, value_name = "NAME")]
        voice: String,
        /// The file to write.
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
    },
    /// Check a file for Eileen's watermark.
    CheckMark {
        /// The file.
        file: PathBuf,
    },
}

/// Runs `eileen-speech`.
pub fn run(cli: SpeechCli) -> Result<(), CliError> {
    let not_built = |command| Err(CliError::NotBuilt { command });
    match cli {
        SpeechCli { command: Some(SpeechCommand::Setup), .. } => not_built("eileen-speech setup"),
        SpeechCli { command: Some(SpeechCommand::Bench), .. } => not_built("eileen-speech bench"),
        SpeechCli { command: Some(SpeechCommand::Voice(_)), .. } => {
            not_built("eileen-speech voice")
        }
        SpeechCli { pipe: None, .. } => Err(CliError::NoPipe),
        SpeechCli { stub: None, .. } => not_built("eileen-speech without --stub"),
        SpeechCli { pipe: Some(pipe), stub: Some(stub), command: None } => {
            run::run(pipe, &stub).map_err(|why| CliError::Ended(why.to_string()))
        }
    }
}

/// The `eileen-speech` binary: parses its command line, runs it, and reports a failure on
/// standard error. Returns the process's exit code, so no destructor or log flush is skipped.
#[must_use]
pub fn main() -> ExitCode {
    match SpeechCli::try_parse() {
        Ok(cli) => match run(cli) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => failure(&error),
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

/// Reports a failed command on standard error and returns exit code 1.
fn failure(error: &impl fmt::Display) -> ExitCode {
    match writeln!(io::stderr().lock(), "Error: {error}") {
        Ok(()) | Err(_) => ExitCode::FAILURE,
    }
}
