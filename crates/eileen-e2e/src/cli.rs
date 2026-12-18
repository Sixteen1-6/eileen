//! The `eileen-e2e` command line, which `cargo xtask bench`, `triage` and `fleet-validate`
//! dispatch to (BUILD.md section 4b.5). Only `bench --list` is available so far.

use std::io::{self, Write};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Why a command of this crate failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CliError {
    /// The command exists, and WP9 has not built it yet.
    #[error("`{command}` is not built yet (WP9 builds it)")]
    NotBuilt {
        /// The command as the user typed it, without its arguments.
        command: &'static str,
    },
    /// The catalogue could not be written to standard output.
    #[error("could not list benchmarks: {0}")]
    ListFailed(String),
}

/// `eileen-e2e <command>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Parser)]
#[command(name = "eileen-e2e", version, about = "Eileen's end-to-end tools")]
pub struct E2eCli {
    /// The command.
    #[command(subcommand)]
    pub command: E2eCommand,
}

/// The commands of `eileen-e2e`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Subcommand)]
pub enum E2eCommand {
    /// Inspect the benchmark suite. Execution is not built yet.
    Bench {
        /// List the requests, requirements and measurements without starting a run.
        #[arg(long)]
        list: bool,
        /// Show only the benchmarks defined for CI with stubs.
        #[arg(long, requires = "list")]
        ci: bool,
    },
    /// Cluster fleet failures into issues.
    Triage,
    /// Validate fleet result files.
    FleetValidate,
}

/// Runs `eileen-e2e`.
pub fn run(cli: E2eCli) -> Result<(), CliError> {
    run_to(cli, &mut io::stdout().lock())
}

fn run_to(cli: E2eCli, out: &mut dyn Write) -> Result<(), CliError> {
    match cli.command {
        E2eCommand::Bench { list: true, ci } => {
            crate::bench::list(out, ci).map_err(|error| CliError::ListFailed(error.to_string()))
        }
        E2eCommand::Bench { list: false, .. } => {
            Err(CliError::NotBuilt { command: "eileen-e2e bench" })
        }
        E2eCommand::Triage | E2eCommand::FleetValidate => {
            Err(CliError::NotBuilt { command: "eileen-e2e" })
        }
    }
}

/// The `eileen-e2e` binary: parses its command line, runs it, and reports a failure on
/// standard error. Returns the process's exit code, so no destructor or log flush is skipped.
#[must_use]
pub fn main() -> ExitCode {
    match E2eCli::try_parse() {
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
fn failure(error: &impl std::fmt::Display) -> ExitCode {
    match writeln!(io::stderr().lock(), "Error: {error}") {
        Ok(()) | Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::{CliError, E2eCli, run_to};

    fn bench_listing() -> String {
        let cli = E2eCli::try_parse_from(["eileen-e2e", "bench", "--list"])
            .expect("the benchmark catalogue is available without a desktop");
        let mut output = Vec::new();
        run_to(cli, &mut output).expect("list benchmarks");
        String::from_utf8(output).expect("text catalogue")
    }

    fn learning_plans(listing: &str) -> [&str; 2] {
        ["B8", "B8-curve"].map(|id| {
            listing
                .split("\n\n")
                .find(|entry| entry.split_whitespace().next() == Some(id))
                .expect("learning benchmark listed")
        })
    }

    #[test]
    fn learning_plans_wait_for_the_benchmark_job() {
        for plan in learning_plans(&bench_listing()) {
            assert!(
                plan.contains("learn.verdict then eileen skills distill --job <id> --wait"),
                "{plan}"
            );
            assert!(!plan.contains("distill --wait"), "{plan}");
        }
    }

    #[test]
    fn learning_plans_record_notes_separately() {
        for plan in learning_plans(&bench_listing()) {
            assert!(plan.contains("Empty notes hub with vendor memory off"), "{plan}");
            assert!(plan.contains("Repeat with notes on"), "{plan}");
            assert!(plan.contains("notes written per run in the receipts"), "{plan}");
        }
    }

    #[test]
    fn bench_lists_without_running() {
        let text = bench_listing();
        assert_eq!(text.lines().filter(|line| line.starts_with('B')).count(), 11, "{text}");
        assert!(text.contains("B8-curve") && text.contains("12 runs"), "{text}");
        assert!(text.contains("B10") && text.contains("20 scripted turns"), "{text}");
        assert!(text.contains("150 ms"), "B5 is strict on the owner's PC");
        assert!(text.contains("shadow") && text.contains("runs 3 to 5"), "B8-curve stages");

        let cli = E2eCli::try_parse_from(["eileen-e2e", "bench"]).expect("bench");
        let mut output = Vec::new();
        assert_eq!(
            run_to(cli, &mut output),
            Err(CliError::NotBuilt { command: "eileen-e2e bench" }),
            "only listing is available"
        );
        assert!(output.is_empty(), "a list cannot stand in for a benchmark run");
    }

    #[test]
    fn ci_lists_only_stub_benchmarks() {
        let cli =
            E2eCli::try_parse_from(["eileen-e2e", "bench", "--list", "--ci"]).expect("CI list");
        let mut output = Vec::new();
        run_to(cli, &mut output).expect("list CI benchmarks");
        let text = String::from_utf8(output).expect("text catalogue");
        let ids: Vec<_> = text
            .lines()
            .filter(|line| line.starts_with('B'))
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        assert_eq!(ids, ["B3", "B4", "B5", "B7", "B9"]);
        assert!(text.contains("flaky-login"), "B3 needs its fixture");
        assert!(!text.contains("owner"), "omit checks that need the owner's PC");
        assert!(
            E2eCli::try_parse_from(["eileen-e2e", "bench", "--ci"]).is_err(),
            "--ci only filters a list"
        );
    }

    #[test]
    fn incomplete_listing_is_an_error() {
        let cli = E2eCli::try_parse_from(["eileen-e2e", "bench", "--list"]).expect("list");
        let mut short = [0; 32];
        assert!(
            matches!(run_to(cli, &mut short.as_mut_slice()), Err(CliError::ListFailed(_))),
            "a short write must fail the command"
        );
    }
}
