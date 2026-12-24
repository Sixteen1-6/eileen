//! The `eileen-e2e` command line, which `cargo xtask bench`, `triage` and `fleet-validate`
//! dispatch to (BUILD.md section 4b.5; `contract-claude` goes to WP3's harness binary). `eval`
//! rehearses a suite with scripted answers; every other command says it is not built yet.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

use crate::eval::report::{self, Source};
use crate::eval::run;
use crate::eval::standin::{StandIn, StandInError};
use crate::eval::suite::{Suite, SuiteError};

/// Why a command of this crate failed.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    /// The command exists, and WP9 has not built it yet.
    #[error("`{command}` is not built yet (WP9 builds it)")]
    NotBuilt {
        /// The command as the user typed it, without its arguments.
        command: &'static str,
    },
    /// `eval` was asked for a real run.
    #[error("runs against a real Eileen are not built yet: give `--stand-in <file>`")]
    NoLiveRuns,
    /// A file could not be read.
    #[error("cannot read {}: {source}", .path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The suite cannot run.
    #[error(transparent)]
    Suite(#[from] SuiteError),
    /// The stand-in cannot be used.
    #[error(transparent)]
    StandIn(#[from] StandInError),
    /// The report could not be printed.
    #[error("cannot print the report: {0}")]
    Print(#[from] io::Error),
}

/// `eileen-e2e <command>`.
#[derive(Debug, Clone, PartialEq, Eq, Parser)]
#[command(name = "eileen-e2e", version, about = "Eileen's end-to-end tools")]
pub struct E2eCli {
    /// The command.
    #[command(subcommand)]
    pub command: E2eCommand,
}

/// The commands of `eileen-e2e`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum E2eCommand {
    /// Run the benchmarks.
    Bench,
    /// Cluster fleet failures into issues.
    Triage,
    /// Validate fleet result files.
    FleetValidate,
    /// Run an evaluation suite and print its report.
    Eval(EvalArgs),
}

/// `eileen-e2e eval`.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct EvalArgs {
    /// The suite file.
    #[arg(long)]
    pub suite: PathBuf,
    /// Scripted answers to use in place of Eileen. No model runs.
    #[arg(long)]
    pub stand_in: Option<PathBuf>,
    /// Say what the suite would run and could prove, and stop.
    #[arg(long)]
    pub plan: bool,
}

/// Runs `eileen-e2e`, printing results to `out`.
pub fn run(cli: E2eCli, out: &mut dyn io::Write) -> Result<(), CliError> {
    let command = match cli.command {
        E2eCommand::Eval(args) => return eval(&args, out),
        E2eCommand::Bench => "bench",
        E2eCommand::Triage => "triage",
        E2eCommand::FleetValidate => "fleet-validate",
    };
    Err(CliError::NotBuilt { command })
}

fn eval(args: &EvalArgs, out: &mut dyn io::Write) -> Result<(), CliError> {
    let suite = Suite::parse(&read(&args.suite)?)?;
    writeln!(out, "{}", report::preview(&suite))?;
    if args.plan {
        return Ok(());
    }
    let stand_in = args.stand_in.as_deref().ok_or(CliError::NoLiveRuns)?;
    let mut driver = StandIn::parse(&read(stand_in)?, &suite)?;
    let done = run::run(&suite, &mut driver);
    write!(out, "{}", report::markdown(&suite, &done, Source::StandIn))?;
    Ok(())
}

fn read(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|source| CliError::Read { path: path.to_owned(), source })
}

/// The `eileen-e2e` binary: parses its command line, runs it, and reports a failure on
/// standard error. Returns the process's exit code, so no destructor or log flush is skipped.
#[must_use]
pub fn main() -> ExitCode {
    match E2eCli::try_parse() {
        Ok(cli) => match run(cli, &mut io::stdout().lock()) {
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
fn failure(error: &impl std::fmt::Display) -> ExitCode {
    match writeln!(io::stderr().lock(), "Error: {error}") {
        Ok(()) | Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(args: &[&str]) -> (Result<(), CliError>, String) {
        let cli = E2eCli::try_parse_from([&["eileen-e2e"], args].concat()).unwrap();
        let mut out = Vec::new();
        let result = run(cli, &mut out);
        (result, String::from_utf8(out).unwrap())
    }

    const SUITE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/learning.toml");
    const ANSWERS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/stand-in.toml");

    #[test]
    fn eval_plans_rehearses_and_refuses_a_live_run() {
        let (result, planned) = said(&["eval", "--suite", SUITE, "--plan"]);
        assert!(result.is_ok() && !planned.contains("# Evaluation"), "{planned}");
        let (result, report) = said(&["eval", "--suite", SUITE, "--stand-in", ANSWERS]);
        assert!(result.is_ok() && report.starts_with(&planned), "{report}");
        assert!(report.contains("| `play-at` | **Helps** |"), "{report}");
        let (result, said) = said(&["eval", "--suite", SUITE]);
        assert!(matches!(result, Err(CliError::NoLiveRuns)) && said == planned, "{said}");
    }
}
