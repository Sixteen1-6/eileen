//! Repository tasks for Eileen, run as `cargo xtask <command>` (BUILD.md section 4b.5): the
//! guarded build commands, the fast repository checks, the pull request checks and the machine
//! commands. Every command section 4b.5 names parses; those later work builds say when it does.
//!
//! # Owns
//!
//! - The command line, its exit codes (0 pass, 1 findings, 2 usage or IO, 75 no build slot or no
//!   desktop) and the guard's use: one slot per command, the re-check, the waiting report and the
//!   guard's log (`guard`, over `eileen-buildguard`).
//! - `lint-repo` (checks 1, 2, 4, 6, 10, 12, 14, 16, 17, 20, 21 and 29 with
//!   `xtask/tidy/*.toml`) and `pr-meta` (checks 7, 8, 30, 31 and the fix half of 19), with the
//!   path classes of section 4.6; `fuzz`, which runs cargo-fuzz and says how to replay what it
//!   finds; `nightly-report` (by the logs that `failures` reads), `weekly-plan`, `weekly-report`.
//! - `check`, `test`, `clippy`, `build`, `insta`, `ci`, `pre-push`, `sim`, `setup`, `slots`,
//!   `desktop-lock`, `fetch-native` (`native`), `lock`, `deps-age` and `tidy denylist-add`.
//!
//! # Does not own
//!
//! - Admission, the slots and the machine-wide files (`eileen-buildguard`), the simulator
//!   (`eileen-sim`, which `sim` runs), and the `evidence` job and `codegen` (phase B).
//!
//! # Invariants
//!
//! - Every command that runs cargo takes a slot first and exits 75 without one (`guard::tests`).
//! - `pr-meta` reads only commits, never the working tree, and only `tests:` and `scenarios:`
//!   lines as ids (test `hyphenated_prose_is_not_an_id`); its path classes equal the `plan`
//!   job's filters (test `ci_filters_match_the_classifier`).
//! - The desktop group's filter is nextest's (`cargo_run::tests::the_desktop_filter_is_nextests`).
//! - `ci.yml`'s cache-saving jobs keep only the pinned toolchain and date their artifacts before
//!   `main` saves, and only `main` prunes superseded caches (tests in `workflows::tests`).
//! - Every `ci.yml` job that runs Rust tests runs on after a failure and keeps the pending
//!   snapshots it leaves in its artifact, never in the tree; `hygiene` rejects a committed one
//!   (tests in `workflows::tests::pending`, each rule also shown failing on a fixture).
//! - At the PR file limit, CI runs the Rust lanes whatever paths it was given, and `all-green`
//!   rejects a failed or cancelled job (tests in `workflows::tests::lanes` and
//!   `pr_meta::classes::tests`).
//! - `logic-linux` and `windows-clippy` lint every target, then libraries and binaries as they ship
//!   (`workflows::tests::clippy_lints_the_shipped_configuration_as_well_as_every_target`).
//! - Check 11 stays on: every member inherits `missing_docs`, and CI's doc step denies warnings
//!   (tests in `workflows::tests::public_docs`, each rule also shown failing on a fixture).
//! - A fuzz run refuses a stub, whose clean run would prove nothing (test
//!   `fuzz::tests::a_run_names_only_known_targets_that_read_their_input`).
//! - A failed run of CI on `main` is told of once (test `a_failure_on_main_is_told_of_once`).
//! - Every failure names its check or step, where it is, the fix and the command to rerun.
//!
//! # Boundaries
//!
//! - Called by people and agents at the shell, `.githooks/pre-push` and the workflows.
//! - May depend on `eileen-buildguard`, `serde_json` and `toml` (section 4b.5).
//! - Must not depend on any other Eileen crate, so it compiles in seconds (check 15).
//! - Wire types: the guard's log lines; it reads Markdown, TOML and git output.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p xtask` (xtask itself compiles before the guard can run).
//! - Layers: unit tests over in-memory trees and repositories for every check, the guard with
//!   fake memory and a manual clock, and scratch git repositories (they need `git` on `PATH`).
//!   On Unix, the workflow fixtures run the shell steps with Bash and `jq`.
//! - `it::public_docs` runs rustdoc over a scratch crate (check 11), `it::fuzz_corpus` replays the
//!   seeds of the fuzz target `job_log`, and on Unix `it::reports` runs a report with a fake `gh`.
//! - A bug here starts as a fixture test: a tree, description or memory reading misjudged.
//!
//! # Traps
//!
//! - Descriptions edited in the browser arrive with CRLF; parsing normalises first.
//! - git exports `GIT_DIR` and friends to hooks, and in a worktree they beat `-C`; every git
//!   command xtask starts removes them.
//! - A `## ` line inside a fenced code block is not a heading, and HTML comments outside code
//!   are removed before anything is read.
//! - Under `fetch-native --print-env`, standard output carries only the variable.
//!
//! # Logs and tracing
//!
//! - No tracing. Reports go to standard output, and on GitHub Actions each finding is also an
//!   `::error` annotation. The guard's log is `buildguard-log.jsonl` in the machine root.
//!
//! # Do not change without a decision record
//!
//! - The Evidence field grammar, the type values and the type-fits-files rule (D63, D68).
//! - The exit codes, which workflows and agents read, and the guard's log format.

#![forbid(unsafe_code)]

mod cargo_run;
mod cli;
mod deps_age;
mod failures;
mod fuzz;
#[doc(hidden)]
pub mod fuzz_entry;
mod github;
mod guard;
mod lint_repo;
mod machine;
mod nightly;
mod pr_meta;
mod repo;
mod report;
mod sha256;
mod sim;
mod tidy;
mod weekly;
mod workflows;

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

/// Exit code for a check that found problems.
pub(crate) const EXIT_FINDINGS: u8 = 1;
/// Exit code for a usage, IO or git error: the check could not run.
pub(crate) const EXIT_ERROR: u8 = 2;

/// `n` with the noun's singular or plural form: "1 problem", "7 problems".
pub(crate) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The repository root: xtask lives one folder below it.
fn repo_root() -> std::path::PathBuf {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir.parent().unwrap_or(manifest_dir).to_path_buf()
}

/// `cargo xtask lint-repo` over the tree at `root`, for the integration tests' scratch trees.
#[doc(hidden)]
pub fn lint_repo(root: &std::path::Path, out: &mut dyn Write) -> io::Result<ExitCode> {
    lint_repo::main(root, out)
}

/// Runs one `cargo xtask` command with the arguments after the program name and returns the
/// process exit code.
pub fn run<I>(args: I) -> ExitCode
where
    I: IntoIterator<Item = OsString>,
{
    let mut out = io::stdout().lock();
    match dispatch(args, &mut out) {
        Ok(code) => code,
        Err(error) => report_output_failure(&error),
    }
}

/// Standard output is gone (a closed pipe, for example), so standard error is the last resort.
/// If it is closed too there is nobody left to tell, and the exit code still says so.
fn report_output_failure(error: &io::Error) -> ExitCode {
    match writeln!(io::stderr().lock(), "xtask: cannot write the report: {error}") {
        Ok(()) | Err(_) => ExitCode::from(EXIT_ERROR),
    }
}

fn dispatch<I>(args: I, out: &mut dyn Write) -> io::Result<ExitCode>
where
    I: IntoIterator<Item = OsString>,
{
    match cli::parse(args) {
        Ok(cli::Command::Help) => {
            out.write_all(cli::USAGE.as_bytes())?;
            Ok(ExitCode::SUCCESS)
        }
        Ok(cli::Command::PrMeta(options)) => pr_meta::main(&options, out),
        Ok(cli::Command::LintRepo) => lint_repo::main(&repo_root(), out),
        Ok(cli::Command::Cargo(command)) => cargo_run::cargo(&command, out),
        Ok(cli::Command::Ci(guard)) => cargo_run::ci(guard, out),
        Ok(cli::Command::PrePush(options)) => cargo_run::pre_push(&options, out),
        Ok(cli::Command::Sim(options)) => cargo_run::sim(&options, out),
        Ok(cli::Command::Seeds(options)) => sim::main(&repo_root(), &options, out),
        Ok(cli::Command::Eval(options)) => cargo_run::eval(&options, out),
        Ok(cli::Command::Setup) => machine::setup(out),
        Ok(cli::Command::Slots(command)) => machine::slots(command, out),
        Ok(cli::Command::DesktopLock(options)) => machine::desktop_lock(options, out),
        Ok(cli::Command::FetchNative(options)) => machine::fetch_native(options, out),
        Ok(cli::Command::Lock) => machine::lock(out),
        Ok(cli::Command::Fuzz(command)) => fuzz::main(&repo_root(), &command, out),
        Ok(cli::Command::Failures { log }) => failures::main(&log, out),
        Ok(cli::Command::NightlyReport(options)) => github::main(&options, nightly::report, out),
        Ok(cli::Command::WeeklyPlan) => {
            weekly::plan::main(&repo_root(), &mut io::stdin().lock(), out)
        }
        Ok(cli::Command::WeeklyReport(options)) => {
            let mutants = options.mutants.as_deref();
            github::main(&options, |github, run| weekly::report(github, run, mutants), out)
        }
        Ok(cli::Command::DepsAge { base }) => deps_age::main(&repo_root(), &base, out),
        Ok(cli::Command::TidyDenylistAdd) => {
            tidy::denylist_add(&repo_root(), &mut io::stdin().lock(), tidy::interactive(), out)
        }
        Ok(cli::Command::Later { name, when }) => {
            writeln!(
                out,
                "xtask: `cargo xtask {name}` is not built yet; it arrives with {when} \
                 (BUILD.md section 4b.5)"
            )?;
            Ok(ExitCode::from(EXIT_ERROR))
        }
        Err(problem) => {
            writeln!(out, "xtask: {problem}\n")?;
            out.write_all(cli::USAGE.as_bytes())?;
            Ok(ExitCode::from(EXIT_ERROR))
        }
    }
}
