//! `cargo xtask sim --minutes <n>`: random seeds of the simulator, for the nightly lane and
//! `long.yml` (BUILD.md sections 4.6 and 4.7). Without `--minutes`, `sim` hands its arguments to
//! the simulator instead ([`crate::cargo_run::sim`]).
//!
//! - It builds the simulator optimized first. That runs a seed about five times as fast, with
//!   the same trace, and keeps the overflow checks and debug assertions a release build leaves
//!   out.
//! - It runs as many seeds at once as the guard gives compile jobs, since a seed keeps one
//!   processor busy. The next seed is always of the profile that has had a processor for the
//!   shortest time, until each has had its minutes.
//! - Each seed is a process of its own, so one that crashes or hangs is a failure like any other
//!   and leaves the rest running. One in [`TWICE_IN`] runs twice and has to give the same trace.
//! - A profile goes on after a failure, since of several the seed that fails in the fewest steps
//!   is the easiest to look into. [`ENOUGH`] of them end it.
//! - What a failing seed printed stays in `target/sim-logs/` until the next run. The run ends
//!   with a report, which is also in `target/sim-report.md`.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::hash::{BuildHasher as _, RandomState};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use eileen_buildguard::CargoInvocation;

use crate::cli::{GuardOptions, SeedOptions};
use crate::guard::{self, Ran, Source, Step};
use crate::report::{self, grouped, minutes, quoted};

/// The simulator's package and its program.
const SIMULATOR: &str = "eileen-sim";

/// The simulator's profiles, one TOML file each, and what it runs by a name without a file: the
/// outside agents and the handoffs to screen drivers.
const PROFILES: &str = "crates/eileen-sim/profiles";
const APART: [&str; 2] = ["guests", "handoffs"];

/// Where a run keeps what its seeds print and its report, from the root.
pub(crate) const LOGS: &str = "target/sim-logs";
pub(crate) const REPORT: &str = "target/sim-report.md";

/// A seed takes about a second, so one that still runs after this hangs.
pub(crate) const SEED_LIMIT: Duration = Duration::from_mins(5);

/// One seed of a profile in this many runs twice.
const TWICE_IN: u64 = 10;

/// How many failing seeds end a profile.
const ENOUGH: usize = 10;

/// How many lines of a failing seed the report quotes: its last steps and what they broke.
const QUOTED_LINES: usize = 12;

/// `cargo xtask sim --minutes <n>`.
pub(crate) fn main(
    root: &Path,
    options: &SeedOptions,
    out: &mut dyn Write,
) -> io::Result<ExitCode> {
    // cargo puts the simulator beside this program, wherever the target folder is.
    let program = format!("{SIMULATOR}{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .map_err(|error| format!("cannot say where the simulator will be: {error}"))
        .and_then(|xtask| run(root, options, xtask.with_file_name(program), guarded, out))
        .or_else(|problem| {
            writeln!(out, "sim: {problem}")?;
            Ok(ExitCode::from(crate::EXIT_ERROR))
        })
}

/// Runs seeds of `program` the way `guarded` does what it is asked to, and reports on them.
fn run(
    root: &Path,
    options: &SeedOptions,
    program: PathBuf,
    guarded: impl FnOnce(Work, &mut Seeds<'_>, &mut dyn Write) -> io::Result<Ran>,
    out: &mut dyn Write,
) -> Result<ExitCode, String> {
    let names = chosen(profiles(root)?, &options.profiles)?;
    let commit = report::commit(root);
    let mut draw = || RandomState::new().hash_one(());
    let mut seeds = Seeds::new(names, options.minutes, program, root, &mut draw);
    let ran = guarded(work(options), &mut seeds, out);
    if seeds.given > 0 {
        let early = match &ran {
            Ok(Ran::CutShort(_)) => Some("stopped early for want of memory"),
            Err(_) => Some("stopped early by an error"),
            Ok(Ran::Steps(_) | Ran::NoSlot) => None,
        };
        let commit = report::began_at(commit, root);
        let report = render(&commit, options.minutes, &seeds.profiles, early);
        report::publish(b"", &report, &seeds.report, out)
            .map_err(|error| format!("cannot write the report: {error}"))?;
    }
    let ran = ran.map_err(|error| error.to_string())?;
    crate::cargo_run::finish(&ran, &mut io::sink()).map_err(|error| error.to_string())
}

/// What a run asks of the build guard.
struct Work {
    /// The command, for whoever waits for its slots.
    line: String,
    options: GuardOptions,
    /// What has to pass before the seeds.
    first: Vec<Step>,
    /// For each seed.
    limit: Duration,
}

fn work(options: &SeedOptions) -> Work {
    let only: String = options.profiles.iter().flat_map(|name| [" --profile ", name]).collect();
    Work {
        line: format!("cargo xtask sim --minutes {}{only}", options.minutes),
        options: options.guard,
        first: vec![build()],
        limit: SEED_LIMIT,
    }
}

/// Does it.
fn guarded(work: Work, seeds: &mut Seeds<'_>, out: &mut dyn Write) -> io::Result<Ran> {
    guard::run_side_by_side(&work.line, work.options, work.first, seeds, work.limit, out)
}

/// What a seed can be of: the simulator's profiles and what it runs apart, in name order.
pub(crate) fn profiles(root: &Path) -> Result<Vec<String>, String> {
    let problem = |error: io::Error| format!("cannot list {PROFILES}: {error}");
    let mut names: Vec<String> = APART.map(str::to_owned).to_vec();
    for entry in std::fs::read_dir(root.join(PROFILES)).map_err(problem)? {
        let path = entry.map_err(problem)?.path();
        if path.extension() == Some(OsStr::new("toml")) {
            names.extend(path.file_stem().and_then(OsStr::to_str).map(str::to_owned));
        }
    }
    names.sort();
    Ok(names)
}

/// The profiles to run: `asked`, or all of them when none is named.
fn chosen(known: Vec<String>, asked: &[String]) -> Result<Vec<String>, String> {
    if let Some(unknown) = asked.iter().find(|name| !known.contains(name)) {
        return Err(format!("no profile `{unknown}`; the profiles are {}", known.join(", ")));
    }
    Ok(if asked.is_empty() { known } else { asked.to_vec() })
}

/// Takes away an earlier run's logs and its report, which could pass for this one's.
fn clear(logs: &Path, report: &Path) -> io::Result<()> {
    for removed in [std::fs::remove_dir_all(logs), std::fs::remove_file(report)] {
        if let Err(error) = removed
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
    }
    std::fs::create_dir_all(logs)
}

/// The simulator's build. It optimizes Eileen's own crates, which the dev profile does only for
/// the others.
fn build() -> Step {
    let mut step = Step::cargo("build", ["build", "--locked", "-p", SIMULATOR, "--bin", SIMULATOR]);
    step.invocation = step.invocation.with_env([("CARGO_PROFILE_DEV_OPT_LEVEL", "3")]);
    step
}

/// The seeds of a run, each drawn when it can start.
struct Seeds<'a> {
    program: PathBuf,
    logs: PathBuf,
    report: PathBuf,
    /// How long each profile has a processor.
    budget_ms: u64,
    draw: &'a mut dyn FnMut() -> u64,
    profiles: Vec<Progress>,
    /// The seeds that run, by their place in the order they were given.
    running: BTreeMap<usize, Running>,
    given: usize,
}

/// What became of one profile's seeds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Progress {
    name: String,
    /// How many were started.
    started: u64,
    passed: u64,
    failures: Vec<Failure>,
    /// How long the ones that ended have run.
    used_ms: u64,
}

impl Progress {
    /// Whether it ran and nothing failed.
    const fn is_clean(&self) -> bool {
        self.failures.is_empty() && self.passed > 0
    }
}

struct Running {
    /// The profile, by its place in [`Seeds::profiles`].
    profile: usize,
    seed: u64,
    twice: bool,
    since_ms: u64,
}

/// A seed that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Failure {
    seed: u64,
    /// Whether it ran twice, which it may have failed at.
    twice: bool,
    /// How its process ended.
    end: String,
    /// The step an invariant broke at, unless it failed in another way.
    step: Option<u32>,
    /// The last lines it printed.
    lines: Vec<String>,
}

impl<'a> Seeds<'a> {
    fn new(
        names: Vec<String>,
        minutes: u32,
        program: PathBuf,
        root: &Path,
        draw: &'a mut dyn FnMut() -> u64,
    ) -> Self {
        let profiles = names.into_iter().map(|name| Progress { name, ..Progress::default() });
        Self {
            program,
            logs: root.join(LOGS),
            report: root.join(REPORT),
            budget_ms: u64::from(minutes) * 60_000,
            draw,
            profiles: profiles.collect(),
            running: BTreeMap::new(),
            given: 0,
        }
    }

    /// The profile the next seed is of, or `None` once each one has had its time or enough
    /// failures.
    fn turn(&self, now_ms: u64) -> Option<usize> {
        let open = self.profiles.iter().enumerate().filter_map(|(at, profile)| {
            // The time of the seeds that run counts too, or the first ones would all be of the
            // same profile. So does their number, for those that start at once.
            let running = self.running.values().filter(|run| run.profile == at);
            let (used_ms, count) = running.fold((profile.used_ms, 0), |(used_ms, count), run| {
                (used_ms + now_ms.saturating_sub(run.since_ms), count + 1)
            });
            (used_ms < self.budget_ms && profile.failures.len() < ENOUGH)
                .then_some((used_ms, count, at))
        });
        open.min().map(|(_, _, at)| at)
    }
}

/// What a seed prints, in the folder `logs`.
fn log(logs: &Path, profile: &str, seed: u64) -> PathBuf {
    logs.join(format!("{profile}-{seed}.log"))
}

impl Source for Seeds<'_> {
    /// Only now that a seed starts: a run that waits, or gives up, must not take away what the last
    /// one left.
    fn begin(&mut self) -> io::Result<()> {
        clear(&self.logs, &self.report).map_err(|error| {
            io::Error::other(format!("cannot make room for a run in target/: {error}"))
        })
    }

    fn more(&self, now_ms: u64) -> bool {
        self.turn(now_ms).is_some()
    }

    fn next(&mut self, now_ms: u64) -> Option<Step> {
        let at = self.turn(now_ms)?;
        let seed = (self.draw)();
        let profile = self.profiles.get_mut(at)?;
        let twice = profile.started % TWICE_IN == 0;
        profile.started += 1;
        let name = profile.name.clone();
        self.running.insert(self.given, Running { profile: at, seed, twice, since_ms: now_ms });
        self.given += 1;
        let mut args = vec!["--seed".to_owned(), seed.to_string()];
        args.extend(["--profile".to_owned(), name.clone()]);
        args.extend(twice.then(|| "--doublecheck".to_owned()));
        let invocation = CargoInvocation::program(&self.program, args);
        Some(Step {
            label: format!("seed {seed} of {name}"),
            invocation: invocation.logged_to(log(&self.logs, &name, seed)),
            desktop: false,
        })
    }

    fn ended(&mut self, at: usize, failure: Option<&str>, now_ms: u64) {
        let Some(run) = self.running.remove(&at) else { return };
        let Some(profile) = self.profiles.get_mut(run.profile) else { return };
        profile.used_ms += now_ms.saturating_sub(run.since_ms);
        let log = log(&self.logs, &profile.name, run.seed);
        if let Some(end) = failure {
            let text = match std::fs::read(&log) {
                Ok(text) => String::from_utf8_lossy(&text).into_owned(),
                Err(error) => format!("cannot read {}: {error}", log.display()),
            };
            profile.failures.push(Failure::read(&run, end, &text));
        } else {
            profile.passed += 1;
            // One that stays misleads nobody: the report names the seeds that failed.
            let _removed: io::Result<()> = std::fs::remove_file(&log);
        }
    }

    fn progress(&self) -> Option<String> {
        let passed = self.profiles.iter().map(|profile| profile.passed).sum();
        let failed: usize = self.profiles.iter().map(|profile| profile.failures.len()).sum();
        Some(format!("random seeds: {} passed and {failed} failed so far", grouped(passed)))
    }
}

impl Failure {
    /// Reads what a failing seed printed. It names a step, or for what runs apart a turn, which
    /// its `--steps` counts too.
    fn read(run: &Running, end: &str, text: &str) -> Self {
        let broke = |line: &str| {
            let (_, place) = line.split_once(": FAIL at ")?;
            let step =
                place.strip_prefix("step ").or_else(|| Some(place.split_once("turn ")?.1))?;
            step.split([':', ',']).next()?.parse().ok()
        };
        // The simulator's own replay line does not say that the seed ran twice.
        let kept = |line: &&str| !line.trim().is_empty() && !line.starts_with("replay: ");
        let mut lines: Vec<String> =
            text.lines().rev().filter(kept).take(QUOTED_LINES).map(quoted).collect();
        lines.reverse();
        Self {
            seed: run.seed,
            twice: run.twice,
            end: end.to_owned(),
            step: text.lines().rev().find_map(broke),
            lines,
        }
    }

    fn how(&self) -> String {
        match self.step {
            Some(step) => format!("broke an invariant at step {step}"),
            None => format!("failed ({})", quoted(&self.end)),
        }
    }
}

/// The report, in Markdown. `commit` is what ran, and `early` says what stopped it before its time.
fn render(commit: &str, each: u32, profiles: &[Progress], early: Option<&str>) -> String {
    let failed = profiles.iter().filter(|profile| !profile.failures.is_empty()).count();
    let clean = profiles.iter().filter(|profile| profile.is_clean()).count();
    let idle = profiles.len() - failed - clean;
    let mut result = vec![format!("{clean} clean"), format!("{failed} failed")];
    result.extend((idle > 0).then(|| format!("{idle} not run")));
    result.extend(early.map(str::to_owned));
    let mut lines = vec![
        format!(
            "Ran random seeds of {} at {commit}, each for {} of one processor: {}.",
            crate::count(profiles.len(), "simulator profile", "simulator profiles"),
            minutes(each),
            result.join(", "),
        ),
        String::new(),
        "| Profile | Result | Seeds passed |".to_owned(),
        "|---|---|---|".to_owned(),
    ];
    for profile in profiles {
        let result = match profile.failures.len() {
            0 if profile.is_clean() => "clean".to_owned(),
            0 => "did not run".to_owned(),
            n if n >= ENOUGH => format!("**stopped after {n} seeds failed**"),
            n => format!("**{} failed**", crate::count(n, "seed", "seeds")),
        };
        let Progress { name, passed, .. } = profile;
        lines.push(format!("| `{name}` | {result} | {} |", grouped(*passed)));
    }
    for Progress { name, failures, .. } in profiles {
        lines.extend(failed_seeds(name, failures));
    }
    lines.push(String::new());
    lines.join("\n")
}

/// The report's lines on the seeds of `profile` that failed, with the end of what the one that
/// took the fewest steps printed, and the last line of each other.
fn failed_seeds(profile: &str, failures: &[Failure]) -> Vec<String> {
    let Some(first) = failures.iter().min_by_key(|failure| failure.step.unwrap_or(u32::MAX)) else {
        return Vec::new();
    };
    let mut lines = vec![
        String::new(),
        format!("Seed {} of `{profile}` {}:", first.seed, first.how()),
        String::new(),
        "```text".to_owned(),
    ];
    lines.extend(first.lines.iter().cloned());
    let twice = if first.twice { " --doublecheck" } else { "" };
    lines.extend([
        "```".to_owned(),
        String::new(),
        "To replay it:".to_owned(),
        String::new(),
        "```sh".to_owned(),
        format!("cargo xtask sim --seed {} --profile {profile}{twice}", first.seed),
        "```".to_owned(),
    ]);
    let others = failures.iter().filter(|failure| failure.seed != first.seed);
    let others: Vec<String> = others
        .map(|failure| {
            let twice = if failure.twice { " with `--doublecheck`" } else { "" };
            let said = failure.lines.last().map(|line| format!(": `{line}`")).unwrap_or_default();
            format!("- seed {}{twice} {}{said}", failure.seed, failure.how())
        })
        .collect();
    if !others.is_empty() {
        lines.extend([String::new(), format!("Other seeds of `{profile}`:"), String::new()]);
        lines.extend(others);
    }
    lines
}

#[cfg(test)]
mod tests;
