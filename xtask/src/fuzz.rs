//! `cargo xtask fuzz`: cargo-fuzz over the fuzz workspace (BUILD.md sections 4.6, 4.7 and
//! 4b.5). It runs on Linux, and on macOS for the targets of neutral code: the targets of WP10's
//! Linux code do not compile there.
//!
//! - `cargo xtask fuzz <target>... [--minutes <n>]` fuzzes the targets from their committed
//!   seeds and regressions, as many at once as the guard gives compile jobs, since a target
//!   keeps one processor busy. A run is exclusive work, so it takes every build slot. What it
//!   writes stays out of git: each target's output in `fuzz/target/fuzz-logs/<target>.log`, the
//!   inputs it finds in `fuzz/target/fuzz-corpus/<target>/`, where the next run starts from them
//!   too, a failing input in `fuzz/artifacts/<target>/`, where cargo-fuzz puts it, and the report
//!   it prints at the end ([`report`]) in `fuzz/target/fuzz-report.md`.
//! - `cargo xtask fuzz --prune <target>...` drops those of the inputs found that add nothing to
//!   the others ([`prune`]), so that a corpus which grows run after run stays small.
//! - `cargo xtask fuzz --build` builds every target, on Linux only, to show that each one builds:
//!   it does not optimize them, which takes a quarter of the time a run's build does. CI's
//!   `fuzz-build` job runs it on every pull request that changes code.
//! - `cargo xtask fuzz --list` prints the targets to fuzz, one per line: every one whose entry
//!   reads its input. A stub's does not (check 17), so a "clean" run of it would claim a parser
//!   that nobody wrote yet, and a run refuses one by name.
//! - `cargo xtask fuzz --touched [--base <rev>]` prints those of them that the commits since the
//!   base touch ([`touched`]). `fuzz.yml` fuzzes them for the `fuzz-10m` label.
//!
//! Before cargo runs, the root `Cargo.lock` is copied into `fuzz/` (`fuzz/AGENTS.md`), so the
//! targets build the versions the root workspace tests. cargo runs under the nightly that
//! `fuzz/rust-toolchain.toml` pins, set in `RUSTUP_TOOLCHAIN`: `cargo xtask` itself runs under
//! the root toolchain, and rustup hands that one down to its children in the same variable, which
//! outranks the file. It builds for this machine's target triple, named outright.

mod prune;
mod report;
mod touched;

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Duration;

use self::report::{End, Input, Outcome};
use crate::cli::{FuzzCommand, GuardOptions};
use crate::guard::{self, Ran, Step};
use crate::lint_repo::{FuzzEntry, fuzz_entries};
use crate::repo::bounded_output;
use crate::report::{began_at, commit, publish};

/// The fuzz workspace, from the repository root.
const WORKSPACE: &str = "fuzz";

/// cargo-fuzz's version in BUILD.md section 4.1.
pub(crate) const CARGO_FUZZ: &str = "0.13.2";

/// Where a run keeps the inputs it finds, its targets' logs and its report, from the fuzz
/// workspace: under cargo's target folder, which git ignores.
const GROWN: &str = "target/fuzz-corpus";
pub(crate) const LOGS: &str = "target/fuzz-logs";
pub(crate) const REPORT: &str = "target/fuzz-report.md";

/// libFuzzer's limits for one input: the seconds after which it counts as a hang and the memory
/// in MB after which it counts as a blow-up.
const LIMITS: [&str; 2] = ["-timeout=30", "-rss_limit_mb=2048"];

/// The minutes a target may take on top of its own, for a cold build of the crates under it. One
/// that still runs after that hangs and is stopped. `fuzz.yml` gives a job time for that, so that
/// the report is written before GitHub ends the job.
pub(crate) const BUILD_MINUTES: u32 = 45;

/// How long cargo-fuzz may take to say its version: rustup installs the nightly first if it has
/// to.
const FIRST_START_MS: u64 = 10 * 60 * 1000;

/// How many lines of a failed target's log are printed: the panic, the sanitizer's stack and
/// cargo-fuzz's own summary.
const TAIL_LINES: usize = 80;

/// `cargo xtask fuzz`.
pub(crate) fn main(
    root: &Path,
    command: &FuzzCommand,
    out: &mut dyn Write,
) -> io::Result<ExitCode> {
    let result = match command {
        FuzzCommand::Run { guard, targets, minutes } => run(root, *guard, targets, *minutes, out),
        FuzzCommand::Prune { guard, targets } => prune::main(root, *guard, targets, out),
        FuzzCommand::Build(guard) => build(root, *guard, out),
        FuzzCommand::List => fuzzable(root).and_then(|targets| print(&targets, out)),
        FuzzCommand::Touched { base } => fuzzable(root).and_then(|fuzzable| {
            let mut targets = touched::since(root, base)?;
            targets.retain(|target| fuzzable.contains(target));
            print(&targets, out)
        }),
    };
    result.or_else(|problem| {
        writeln!(out, "fuzz: {problem}")?;
        Ok(ExitCode::from(crate::EXIT_ERROR))
    })
}

/// Fuzzes `names` side by side and reports how each ended.
fn run(
    root: &Path,
    options: GuardOptions,
    names: &[String],
    minutes: u32,
    out: &mut dyn Write,
) -> Result<ExitCode, String> {
    let targets = to_run(root, names)?;
    let toolchain = prepare(root)?;
    clear(root, names)
        .map_err(|error| format!("cannot make room for a run in {WORKSPACE}/target: {error}"))?;
    installed(root, &toolchain, out)?;
    let fuzzed = commit(root);
    let line = format!("cargo xtask fuzz {} --minutes {minutes}", names.join(" "));
    let ran = work(root, options, names, minutes, &toolchain).run(&line, out)?;
    if let Ran::Steps(ended) | Ran::CutShort(ended) = &ran {
        let ended = ended.iter().map(|(name, passed)| (name.as_str(), *passed)).collect();
        report_on(root, fuzzed, minutes, &targets, &ended, out)
            .map_err(|error| format!("cannot write the report: {error}"))?;
    }
    crate::cargo_run::finish(&ran, &mut io::sink()).map_err(|error| error.to_string())
}

/// What a run or a prune asks of the build guard.
struct Work {
    options: GuardOptions,
    steps: Vec<Step>,
    /// For each target, from its own start.
    limit: Duration,
}

impl Work {
    /// Exclusive work of `minutes` for each target, and what a build may take. A target comes with
    /// cargo-fuzz's arguments and its log.
    fn new<'a>(
        root: &Path,
        options: GuardOptions,
        toolchain: &str,
        minutes: u32,
        targets: impl Iterator<Item = (&'a String, Vec<String>, String)>,
    ) -> Self {
        let workspace = root.join(WORKSPACE);
        let steps = targets.map(|(name, args, log)| {
            let mut step = step(name, args, root, toolchain);
            step.invocation = step.invocation.logged_to(workspace.join(log));
            // The report quotes the log, where colour codes are noise.
            step.invocation = step.invocation.with_env([("CARGO_TERM_COLOR", "never")]);
            step
        });
        Self {
            options: GuardOptions { exclusive: true, ..options },
            steps: steps.collect(),
            limit: Duration::from_secs(u64::from(minutes + BUILD_MINUTES) * 60),
        }
    }

    /// Does it, side by side.
    fn run(self, command: &str, out: &mut dyn Write) -> Result<Ran, String> {
        let Self { options, steps, limit } = self;
        guard::run_side_by_side(command, options, Vec::new(), &mut steps.into_iter(), limit, out)
            .map_err(|error| error.to_string())
    }
}

/// The run of `names` for `minutes` each.
fn work(
    root: &Path,
    options: GuardOptions,
    names: &[String],
    minutes: u32,
    toolchain: &str,
) -> Work {
    let exists = |path: &str| root.join(WORKSPACE).join(path).is_dir();
    let runs = names.iter().map(|name| (name, run_args(name, minutes, &exists), log(name)));
    Work::new(root, options, toolchain, minutes, runs)
}

/// Prints the end of each failed target's log, then the report, which it also writes to
/// [`REPORT`]. `fuzzed` is the commit the run began with, `targets` pairs each target with its
/// entry's crate, and `ended` says of those that ran whether they passed.
fn report_on(
    root: &Path,
    fuzzed: String,
    minutes: u32,
    targets: &[(String, String)],
    ended: &BTreeMap<&str, bool>,
    out: &mut dyn Write,
) -> io::Result<()> {
    let workspace = root.join(WORKSPACE);
    let (mut outcomes, mut ends) = (Vec::new(), Vec::new());
    for (name, package) in targets {
        let mut outcome = Outcome {
            target: name.clone(),
            package: package.clone(),
            end: End::NotRun,
            log: report::Log::default(),
        };
        if let Some(passed) = ended.get(name.as_str()) {
            let log = log(name);
            let text = match std::fs::read(workspace.join(&log)) {
                Ok(text) => String::from_utf8_lossy(&text).into_owned(),
                Err(error) => format!("cannot read {WORKSPACE}/{log}: {error}"),
            };
            outcome.log = report::read_log(&text);
            outcome.end = if *passed {
                End::Clean
            } else {
                writeln!(ends, "\nxtask: the end of {WORKSPACE}/{log}:")?;
                let skipped = text.lines().count().saturating_sub(TAIL_LINES);
                for line in text.lines().skip(skipped) {
                    writeln!(ends, "{}", report::for_a_terminal(line))?;
                }
                End::Failed(outcome.log.input.as_deref().and_then(|input| {
                    let file = workspace.join("artifacts").join(name).join(input);
                    let bytes = std::fs::read(file).ok()?;
                    Some(Input { name: input.to_owned(), bytes })
                }))
            };
        }
        outcomes.push(outcome);
    }
    let text = report::render(&began_at(fuzzed, root), minutes, &outcomes);
    publish(&ends, &text, &workspace.join(REPORT), out)
}

/// A target's log, from the fuzz workspace.
fn log(target: &str) -> String {
    format!("{LOGS}/{target}.log")
}

/// Builds every target.
fn build(root: &Path, options: GuardOptions, out: &mut dyn Write) -> Result<ExitCode, String> {
    if !cfg!(target_os = "linux") {
        return Err("some targets call code that exists only on Linux, so all of them build only \
                    there"
            .to_owned());
    }
    let toolchain = prepare(root)?;
    installed(root, &toolchain, out)?;
    guard::run("cargo xtask fuzz --build", options, vec![building(root, &toolchain)], false, out)
        .and_then(|ran| crate::cargo_run::finish(&ran, out))
        .map_err(|error| error.to_string())
}

/// The build of every target, without optimizing.
fn building(root: &Path, toolchain: &str) -> Step {
    let args = ["build", "--dev", "--target", host()].map(str::to_owned).to_vec();
    step("build", args, root, toolchain)
}

/// The targets whose entry reads its input, in name order.
fn fuzzable(root: &Path) -> Result<Vec<String>, String> {
    let entries = fuzz_entries(root).map_err(|error| error.to_string())?;
    let reads = |entry: &Option<FuzzEntry>| entry.as_ref().is_some_and(|entry| entry.reads);
    Ok(entries.into_iter().filter(|(_, entry)| reads(entry)).map(|(target, _)| target).collect())
}

/// Prints the targets, one per line.
fn print(targets: &[String], out: &mut dyn Write) -> Result<ExitCode, String> {
    for target in targets {
        writeln!(out, "{target}").map_err(|error| error.to_string())?;
    }
    Ok(ExitCode::SUCCESS)
}

/// The named targets on a system that runs cargo-fuzz.
fn to_run(root: &Path, names: &[String]) -> Result<Vec<(String, String)>, String> {
    if cfg!(windows) {
        return Err("cargo-fuzz runs only on Linux and macOS; on Windows, run it in WSL".to_owned());
    }
    targets(&fuzz_entries(root).map_err(|error| error.to_string())?, names)
}

/// Each named target with the crate of its entry, whose replay test runs what fuzzing finds.
/// Fails on a target the fuzz workspace does not have, naming the ones it has, and on a stub.
fn targets(
    entries: &BTreeMap<String, Option<FuzzEntry>>,
    names: &[String],
) -> Result<Vec<(String, String)>, String> {
    let mut targets = Vec::new();
    for name in names {
        let entry = entries.get(name).ok_or_else(|| {
            let known: Vec<&str> = entries.keys().map(String::as_str).collect();
            format!("no fuzz target `{name}`; the targets are {}", known.join(", "))
        })?;
        let entry = entry.as_ref().ok_or_else(|| {
            format!("`{name}` calls no entry of its own; `cargo xtask lint-repo` says why")
        })?;
        let package = entry.folder.rsplit('/').next().unwrap_or_default();
        if !entry.reads {
            return Err(format!(
                "`{name}` is a stub: its entry in {package} does not read its input yet, so a \
                 clean run would prove nothing"
            ));
        }
        targets.push((name.clone(), package.to_owned()));
    }
    Ok(targets)
}

/// Copies the root lockfile into the fuzz workspace and gives the nightly it pins.
fn prepare(root: &Path) -> Result<String, String> {
    let workspace = root.join(WORKSPACE);
    let pins = std::fs::read_to_string(workspace.join("rust-toolchain.toml"))
        .map_err(|error| format!("cannot read fuzz/rust-toolchain.toml: {error}"))?;
    let toolchain = channel(&pins).ok_or("fuzz/rust-toolchain.toml names no channel")?;
    std::fs::copy(root.join("Cargo.lock"), workspace.join("Cargo.lock"))
        .map_err(|error| format!("cannot copy Cargo.lock into fuzz/: {error}"))?;
    Ok(toolchain)
}

/// Fails, saying what installs it, when cargo-fuzz does not run under the pinned nightly. This is
/// also the one start in which rustup installs a nightly that is missing: the targets start
/// together, and each would try to.
fn installed(root: &Path, toolchain: &str, out: &mut dyn Write) -> Result<(), String> {
    writeln!(out, "fuzz: under {toolchain}, which rustup installs first if it is missing")
        .and_then(|()| out.flush())
        .map_err(|error| error.to_string())?;
    let mut version = Command::new("cargo");
    version.args(["fuzz", "--version"]).current_dir(root.join(WORKSPACE));
    version.env("RUSTUP_TOOLCHAIN", toolchain);
    let why = match bounded_output(&mut version, FIRST_START_MS) {
        Ok(output) if output.status.success() => return Ok(()),
        Ok(output) => String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        Err(error) => error.to_string(),
    };
    Err(format!(
        "cargo-fuzz does not run under {toolchain} (`cargo binstall cargo-fuzz@{CARGO_FUZZ}` \
         installs it): {why}"
    ))
}

/// Makes the folders a run of `targets` writes to, since libFuzzer does not, and removes an
/// earlier run's report, which could pass for this one's.
fn clear(root: &Path, targets: &[String]) -> io::Result<()> {
    let workspace = root.join(WORKSPACE);
    std::fs::create_dir_all(workspace.join(LOGS))?;
    for target in targets {
        std::fs::create_dir_all(workspace.join(GROWN).join(target))?;
    }
    match std::fs::remove_file(workspace.join(REPORT)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// One cargo-fuzz step in the fuzz workspace, under its pinned nightly.
fn step(label: &str, args: Vec<String>, root: &Path, toolchain: &str) -> Step {
    let mut step = Step::cargo(label, std::iter::once("fuzz".to_owned()).chain(args));
    step.invocation.cwd = Some(root.join(WORKSPACE));
    step.invocation = step.invocation.with_env([("RUSTUP_TOOLCHAIN", toolchain)]);
    step
}

/// cargo-fuzz's arguments for one run: the grown corpus first, where libFuzzer writes what it
/// finds, then the committed seeds and regressions that exist, read only.
fn run_args(target: &str, minutes: u32, exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    let time = format!("-max_total_time={}", u64::from(minutes) * 60);
    let folders = [format!("{GROWN}/{target}")];
    // The last is libFuzzer's closing count of the inputs it ran.
    fuzzer_args(target, folders, exists, &[&time, "-print_final_stats=1"])
}

/// cargo-fuzz's arguments to start a target's fuzzer with these folders, the committed ones and
/// these options.
fn fuzzer_args<const N: usize>(
    target: &str,
    folders: [String; N],
    exists: &dyn Fn(&str) -> bool,
    options: &[&str],
) -> Vec<String> {
    let mut args = vec!["run".to_owned(), "--target".to_owned(), host().to_owned()];
    args.push(target.to_owned());
    args.extend(folders);
    let committed = [format!("corpus/{target}"), format!("regressions/{target}")];
    args.extend(committed.into_iter().filter(|folder| exists(folder)));
    args.push("--".to_owned());
    args.extend(options.iter().chain(&LIMITS).map(|&arg| arg.to_owned()));
    args
}

/// The target triple to build for: this machine's. cargo-fuzz otherwise builds for the one it
/// was built for itself, and its prebuilt Linux release is a musl binary, for which the nightly
/// has no standard library installed.
const fn host() -> &'static str {
    match (std::env::consts::ARCH.as_bytes(), std::env::consts::OS.as_bytes()) {
        (b"aarch64", b"linux") => "aarch64-unknown-linux-gnu",
        (b"aarch64", b"macos") => "aarch64-apple-darwin",
        (b"x86_64", b"macos") => "x86_64-apple-darwin",
        _ => "x86_64-unknown-linux-gnu",
    }
}

/// The channel a `rust-toolchain.toml` pins.
fn channel(text: &str) -> Option<String> {
    let table: toml::Table = text.parse().ok()?;
    table.get("toolchain")?.get("channel")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests;
