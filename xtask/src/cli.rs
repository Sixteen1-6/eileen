//! The command line: `cargo xtask <command> [options]`, parsed by hand because xtask keeps its
//! dependencies to the three BUILD.md section 4b.5 allows.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

/// The usage text printed by `cargo xtask help` and after a usage error.
pub(crate) const USAGE: &str = "\
usage: cargo xtask <command> [options]

Commands that run cargo take a build slot first (BUILD.md section 6.1 rule 1). When the guard
refuses one, they wait, saying why every 30 s, and exit with code 75 after --wait-max.

commands:
  check      cargo check (default --workspace --all-targets)
  test       cargo nextest run (default --workspace); --owner runs the owner profile
  clippy     cargo clippy (default --workspace --all-targets)
  build      cargo build; --timings is cargo's, --release takes every slot
  insta      cargo insta test --unreferenced reject; --review is cargo-insta's
  ci         what the pull request lane runs, then the CI-only steps it skipped
  pre-push   fmt, clippy, the changed crates' tests and lint-repo (.githooks/pre-push)
  sim        the simulator's pull request seeds, the eileen-sim arguments given, or random
             seeds for --minutes
  eval       an evaluation suite: --suite <file> with --stand-in <file> or --plan
  lint-repo  the fast repository checks (BUILD.md section 4b.3)
  pr-meta    check a pull request's title, description and changed files (checks 7, 8, 19, 30, 31)
  setup      the pinned toolchain, the prebuilt tools, the git hooks and, on Windows,
             fetch-native
  slots      list the build slots' holders; --kill-stale, --baseline [--hours <n>],
             --pressure <GB>
  desktop-lock --hold
             hold desktop.lock until Enter or until stopped, for manual desktop work
  fetch-native
             fetch and verify the pinned ONNX Runtime (Windows and Linux on x64, macOS
             on Apple silicon); --print-env prints the variable cargo runs need, as
             NAME=value
  lock       cargo update --workspace, failing if any third-party version changed
  fuzz       fuzz the named targets side by side with cargo-fuzz (Linux and macOS); --build
             builds every target; --list and --touched name the ones to fuzz
  failures   say which tests failed and why, or what else went wrong, in a few lines: from the
             log of a job on GitHub or of a test run
  nightly-report
             tell in issues what failed in a nightly run and in CI on main
  weekly-plan
             of the changes to the code that `cargo mutants --list --json` prints, read from
             standard input, name those to what is compiled on this system
  weekly-report
             tell in issues what failed in a weekly run, which changes to the code no test
             notices, and when pull requests wait too long for their checks
  deps-age   fail on a crates.io version Cargo.lock gains that is under 14 days old or yanked,
             unless it is the fix a RustSec advisory against the version it replaces lists, or
             decision D93's way out of a yanked version (check 13)
  tidy denylist-add
             add names read from standard input, one per line, to check 6's hashed denylist
  help       print this text

Options of the commands that take a slot:
  --wait-max <minutes>          how long to wait for a slot (default 30)
  --recheck-wait-max <minutes>  how long a running build waits on its re-check (default 20)
  --exclusive                   take every slot (speech models, soaks, benchmarks)
Every other argument goes to cargo (or to the tool, for `sim` and `eval`); `--` passes the rest as is.

cargo xtask pr-meta --body-file <file> [--title <title>] [--base <rev>] [--head <rev>] [--author <login>]
  --body-file  the pull request description, as Markdown
  --title      the pull request title (default: the head commit's subject, which GitHub proposes
               as the title of a one-commit pull request; the report says which title it checked)
  --base       the branch the pull request merges into (default origin/main)
  --head       the pull request's last commit (default HEAD)
  --author     the pull request author's login; dependabot[bot] gets the bot rule (default: a person)

cargo xtask pre-push [--base <rev>]
  --base       what the changed crates are counted from (default origin/main)

cargo xtask fuzz <target>... [--minutes <n> | --prune] | --build | --list | --touched [--base <rev>]
  --minutes    how long to fuzz each target, 1 to 300 (default 10); a run takes every slot and
               fuzzes as many targets at once as it has compile jobs
  --prune      drop those of the inputs found that add nothing to the others; takes every slot too
  --build      build every target without optimizing it, on Linux only, since some call Linux code
  --list       print the targets whose entry reads its input, one per line (no slot)
  --touched    print those of them the commits since --base touch (no slot)
  --base       for --touched, the commit they are counted from (default origin/main)

cargo xtask sim --minutes <n> [--profile <name>]...
  --minutes    how long each profile has a processor, 1 to 300: it runs random seeds that long;
               a run takes every slot and runs as many seeds at once as it has compile jobs
  --profile    run only this profile, and any other named so (default: all of them)

cargo xtask failures <log>
  a job's log comes from `gh api repos/<owner>/<name>/actions/jobs/<id>/logs`, which from gh 2.97
  on needs the option `--allow-escape-sequences`, since the log has colors

cargo xtask nightly-report --repo <owner>/<name> --run <id> [--dry-run]
cargo xtask weekly-report --repo <owner>/<name> --run <id> [--mutants <folder>] [--dry-run]
  --repo       the repository on GitHub, which `gh` has to be signed in to
  --run        the nightly or weekly run
  --dry-run    print what it would post

cargo xtask deps-age [--base <rev>]
  --base       the commit whose Cargo.lock the working tree's is compared with (default origin/main)
";

/// Every command BUILD.md section 4b.5 names, built or not. Check 4 of `lint-repo` reads this list:
/// a guidance file may name any of them.
pub(crate) const COMMANDS: &[&str] = &[
    "setup",
    "slots",
    "desktop-lock",
    "check",
    "test",
    "clippy",
    "build",
    "insta",
    "ci",
    "pre-push",
    "lint-repo",
    "pr-meta",
    "evidence",
    "codegen",
    "sim",
    "fuzz-replay",
    "fuzz",
    "scenarios",
    "e2e",
    "eval",
    "bench",
    "soak",
    "measure-idle",
    "nightly-local",
    "fetch-native",
    "lock",
    "failures",
    "nightly-report",
    "weekly-plan",
    "weekly-report",
    "deps-age",
    "symbolicate",
    "triage",
    "docs-drift",
    "contract-claude",
    "fleet-validate",
    "tidy",
    "help",
];

/// The commands of section 4b.5 that later work builds, with when it arrives. They parse, so
/// guidance can name them, and say they are not built yet.
const LATER: &[(&str, &str)] = &[
    ("evidence", "WP0 phase B"),
    ("codegen", "WP0 phase B"),
    ("scenarios", "WP0 phase B"),
    ("measure-idle", "WP0 phase B"),
    ("symbolicate", "WP0 phase B"),
    ("contract-claude", "WP0 phase B, as a dispatcher to WP3's harness"),
    ("triage", "WP0 phase B, as a dispatcher to WP9's binary"),
    ("bench", "WP0 phase B, as a dispatcher to the harness and end-to-end binaries"),
    ("fleet-validate", "WP0 phase B, as a dispatcher to WP9's binary"),
    ("fuzz-replay", "the pull request that adds fuzz corpus replay to CI"),
    ("e2e", "WP9, as a dispatcher to its binary"),
    ("soak", "the nightly lane"),
    ("nightly-local", "the owner's nightly lane"),
    ("docs-drift", "WP0 phase B"),
];

/// A parsed command.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// Print the usage text.
    Help,
    /// Run the pull request checks.
    PrMeta(PrMetaOptions),
    /// Run the fast repository checks.
    LintRepo,
    /// One guarded cargo command.
    Cargo(CargoCommand),
    /// What the pull request lane runs, locally.
    Ci(GuardOptions),
    /// The checks `.githooks/pre-push` runs.
    PrePush(PrePushOptions),
    /// The simulator, through the guard.
    Sim(SimOptions),
    /// Random seeds of the simulator for a while.
    Seeds(SeedOptions),
    /// An evaluation suite, through the guard.
    Eval(SimOptions),
    /// The toolchain, the prebuilt tools and the hooks.
    Setup,
    /// The build slots.
    Slots(SlotsCommand),
    /// Hold `desktop.lock`.
    DesktopLock(DesktopLockOptions),
    /// The pinned ONNX Runtime.
    FetchNative(FetchNativeOptions),
    /// Update the lockfile within the pins.
    Lock,
    /// cargo-fuzz over the fuzz workspace.
    Fuzz(FuzzCommand),
    /// What went wrong according to a log.
    Failures {
        /// The file that holds it.
        log: PathBuf,
    },
    /// Issues on what failed at night.
    NightlyReport(RunReport),
    /// The changes on standard input to what this system compiles.
    WeeklyPlan,
    /// Issues on what a weekly run found.
    WeeklyReport(RunReport),
    /// The cooling-off period of the crate versions the lock gains since `base`.
    DepsAge {
        /// The commit whose lock the working tree's is compared with.
        base: String,
    },
    /// Add names from standard input to check 6's denylist.
    TidyDenylistAdd,
    /// A command of section 4b.5 that later work builds.
    Later {
        /// The command.
        name: &'static str,
        /// When it arrives.
        when: &'static str,
    },
}

/// What `cargo xtask fuzz` does.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FuzzCommand {
    /// Fuzz the targets side by side.
    Run {
        /// The guard's options.
        guard: GuardOptions,
        /// The targets, in the order given.
        targets: Vec<String>,
        /// How long each one runs.
        minutes: u32,
    },
    /// Drop from what runs of the targets have found the inputs that add nothing.
    Prune {
        /// The guard's options.
        guard: GuardOptions,
        /// The targets, in the order given.
        targets: Vec<String>,
    },
    /// Build every target.
    Build(GuardOptions),
    /// Print the targets whose entry reads its input.
    List,
    /// Print those of them the commits since `base` touch.
    Touched {
        /// The commit they are counted from.
        base: String,
    },
}

/// The most `--minutes` takes. GitHub ends a job after six hours, which leaves a fuzz run of
/// that length an hour to build in.
pub(crate) const MAX_MINUTES: u32 = 300;

/// Options of `cargo xtask pr-meta`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PrMetaOptions {
    /// The file holding the pull request description.
    pub(crate) body_file: PathBuf,
    /// The pull request title, or `None` to check the head commit's subject.
    pub(crate) title: Option<String>,
    /// The base revision.
    pub(crate) base: String,
    /// The head revision.
    pub(crate) head: String,
    /// The author's login, empty for a person who did not say.
    pub(crate) author: String,
}

/// The guard's options, shared by every command that takes a build slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GuardOptions {
    /// How long to wait for a slot.
    pub(crate) wait_max: Duration,
    /// How long a running build waits on its re-check.
    pub(crate) recheck_wait_max: Duration,
    /// Every slot.
    pub(crate) exclusive: bool,
}

impl Default for GuardOptions {
    fn default() -> Self {
        Self {
            wait_max: eileen_buildguard::guard::DEFAULT_WAIT_MAX,
            recheck_wait_max: eileen_buildguard::guard::DEFAULT_RECHECK_WAIT_MAX,
            exclusive: false,
        }
    }
}

/// Which cargo tool a guarded command runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CargoTool {
    /// `cargo check`.
    Check,
    /// `cargo nextest run`, with the owner profile when `owner` is set.
    Test {
        /// `--owner`: nextest's `owner` profile, which runs the owner's-PC tests too.
        owner: bool,
    },
    /// `cargo clippy`.
    Clippy,
    /// `cargo build`.
    Build,
    /// `cargo insta test --unreferenced reject`.
    Insta,
}

/// A guarded cargo command: the tool, the guard's options and the arguments cargo gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CargoCommand {
    /// The tool.
    pub(crate) tool: CargoTool,
    /// The guard's options.
    pub(crate) guard: GuardOptions,
    /// The arguments passed to cargo after the tool's own.
    pub(crate) args: Vec<String>,
}

/// Options of `cargo xtask pre-push`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrePushOptions {
    /// The guard's options.
    pub(crate) guard: GuardOptions,
    /// What the changed crates are counted from.
    pub(crate) base: String,
}

/// Options of `cargo xtask sim` and `cargo xtask eval`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SimOptions {
    /// The guard's options.
    pub(crate) guard: GuardOptions,
    /// The arguments the binary gets; none runs the simulator's pull request seeds.
    pub(crate) args: Vec<String>,
}

/// Options of `cargo xtask sim --minutes <n>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SeedOptions {
    /// The guard's options, which always take every slot.
    pub(crate) guard: GuardOptions,
    /// How long each profile has a processor, in minutes.
    pub(crate) minutes: u32,
    /// The profiles, or none for all of them.
    pub(crate) profiles: Vec<String>,
}

/// The forms of `cargo xtask slots`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SlotsCommand {
    /// List the slots and their holders.
    List,
    /// Remove the records of holders whose locks are free.
    KillStale,
    /// Sample every 5 s and keep `buildguard.toml` current, for `hours` or until stopped.
    Baseline {
        /// How long to sample, when given.
        hours: Option<u32>,
    },
    /// Commit and touch this many GB for 60 s.
    Pressure {
        /// The size, in GB.
        gb: u32,
    },
}

/// Options of `cargo xtask desktop-lock --hold`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DesktopLockOptions {
    /// How long to wait for the lock.
    pub(crate) wait_max: Duration,
}

/// Options of `cargo xtask nightly-report` and `weekly-report`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunReport {
    /// The repository, as `<owner>/<name>`.
    pub(crate) repo: String,
    /// The id of the run that is reported on.
    pub(crate) run: u64,
    /// The folder with what the weekly mutation run has kept.
    pub(crate) mutants: Option<PathBuf>,
    /// Print what it would post.
    pub(crate) dry_run: bool,
}

/// Options of `cargo xtask fetch-native`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct FetchNativeOptions {
    /// Print the variables cargo needs, `NAME=value` per line, and nothing else.
    pub(crate) print_env: bool,
}

/// Parses the arguments after the program name.
pub(crate) fn parse<I>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = OsString>,
{
    // Counted, not shown: the argument may be a name that `tidy denylist-add` refuses to repeat.
    let args = args
        .into_iter()
        .enumerate()
        .map(|(index, arg)| {
            arg.into_string().map_err(|_| format!("argument {} is not valid UTF-8", index + 1))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut args = args.into_iter();
    let Some(command) = args.next() else {
        return Ok(Command::Help);
    };
    let rest: Vec<String> = args.collect();
    match command.as_str() {
        "help" | "--help" | "-h" => no_options(&command, &rest).map(|()| Command::Help),
        "pr-meta" => parse_pr_meta(rest).map(Command::PrMeta),
        "lint-repo" => no_options(&command, &rest).map(|()| Command::LintRepo),
        "check" => parse_cargo(CargoTool::Check, rest).map(Command::Cargo),
        "test" => parse_cargo(CargoTool::Test { owner: false }, rest).map(Command::Cargo),
        "clippy" => parse_cargo(CargoTool::Clippy, rest).map(Command::Cargo),
        "build" => parse_cargo(CargoTool::Build, rest).map(Command::Cargo),
        "insta" => parse_cargo(CargoTool::Insta, rest).map(Command::Cargo),
        "ci" => parse_guard_only(&command, rest).map(Command::Ci),
        "pre-push" => parse_pre_push(rest).map(Command::PrePush),
        "sim" => {
            let (guard, args) = split_guard(rest)?;
            if args.iter().any(|arg| arg == "--minutes" || arg.starts_with("--minutes=")) {
                return parse_seeds(guard, args).map(Command::Seeds);
            }
            Ok(Command::Sim(SimOptions { guard, args }))
        }
        "eval" => {
            let (guard, args) = split_guard(rest)?;
            Ok(Command::Eval(SimOptions { guard, args }))
        }
        "setup" => no_options(&command, &rest).map(|()| Command::Setup),
        "slots" => parse_slots(&rest).map(Command::Slots),
        "desktop-lock" => parse_desktop_lock(rest).map(Command::DesktopLock),
        "fetch-native" => parse_fetch_native(&rest).map(Command::FetchNative),
        "lock" => no_options(&command, &rest).map(|()| Command::Lock),
        "fuzz" => parse_fuzz(rest).map(Command::Fuzz),
        "failures" => match rest.as_slice() {
            [log] if !log.starts_with('-') => Ok(Command::Failures { log: PathBuf::from(log) }),
            _ => Err("failures takes the file that holds the log".to_owned()),
        },
        "nightly-report" => parse_run_report(&command, rest).map(Command::NightlyReport),
        "weekly-plan" => no_options(&command, &rest).map(|()| Command::WeeklyPlan),
        "weekly-report" => parse_run_report(&command, rest).map(Command::WeeklyReport),
        "deps-age" => parse_base(&command, rest).map(|base| Command::DepsAge { base }),
        "tidy" => parse_tidy(&rest),
        other => match LATER.iter().find(|(name, _)| *name == other) {
            Some(&(name, when)) => Ok(Command::Later { name, when }),
            None => Err(format!("unknown command `{other}`")),
        },
    }
}

fn no_options(command: &str, rest: &[String]) -> Result<(), String> {
    match rest.first() {
        None => Ok(()),
        Some(arg) => Err(format!("{command} does not take `{arg}`")),
    }
}

/// `tidy denylist-add` takes no other argument: a name given on the command line would stay in
/// shell history, so names come only from standard input.
fn parse_tidy(rest: &[String]) -> Result<Command, String> {
    match rest {
        [sub] if sub == "denylist-add" => Ok(Command::TidyDenylistAdd),
        // The extra argument may be a name, so the message never repeats it.
        [sub, ..] if sub == "denylist-add" => Err("tidy denylist-add takes no arguments: give \
             names on standard input, one per line, never on the command line"
            .to_owned()),
        [] => Err("tidy needs a subcommand: denylist-add".to_owned()),
        [_, ..] => Err("tidy has one subcommand, denylist-add".to_owned()),
    }
}

fn parse_pr_meta(rest: Vec<String>) -> Result<PrMetaOptions, String> {
    let mut args = rest.into_iter();
    let mut body_file = None;
    let mut title = None;
    let mut base = None;
    let mut head = None;
    let mut author = None;
    while let Some(arg) = args.next() {
        let (flag, inline) = split_flag(arg);
        let slot = match flag.as_str() {
            "--body-file" => &mut body_file,
            "--title" => &mut title,
            "--base" => &mut base,
            "--head" => &mut head,
            "--author" => &mut author,
            _ => return Err(format!("pr-meta does not take `{flag}`")),
        };
        if slot.is_some() {
            return Err(format!("`{flag}` is given twice"));
        }
        *slot = Some(value_of(&flag, inline, &mut args)?);
    }
    Ok(PrMetaOptions {
        body_file: PathBuf::from(body_file.ok_or("pr-meta needs `--body-file <file>`")?),
        title,
        base: base.unwrap_or_else(|| "origin/main".to_owned()),
        head: head.unwrap_or_else(|| "HEAD".to_owned()),
        author: author.unwrap_or_default(),
    })
}

/// Takes the guard's own options out of `rest`, up to a `--`, and returns them with every other
/// argument in order (the `--` and what follows it pass through as they are, so cargo and nextest
/// still see where their own arguments end).
fn split_guard(rest: Vec<String>) -> Result<(GuardOptions, Vec<String>), String> {
    let mut guard = GuardOptions::default();
    let mut seen: Vec<String> = Vec::new();
    let mut passed = Vec::new();
    let mut args = rest.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            passed.push(arg);
            passed.extend(args.by_ref());
            break;
        }
        let (flag, inline) = split_flag(arg);
        match flag.as_str() {
            "--wait-max" | "--recheck-wait-max" | "--exclusive" => {
                if seen.contains(&flag) {
                    return Err(format!("`{flag}` is given twice"));
                }
                seen.push(flag.clone());
            }
            _ => {
                passed.push(match inline {
                    Some(value) => format!("{flag}={value}"),
                    None => flag,
                });
                continue;
            }
        }
        match flag.as_str() {
            "--exclusive" => {
                if inline.is_some() {
                    return Err("`--exclusive` takes no value".to_owned());
                }
                guard.exclusive = true;
            }
            "--wait-max" => guard.wait_max = minutes(&flag, &value_of(&flag, inline, &mut args)?)?,
            _ => {
                guard.recheck_wait_max = minutes(&flag, &value_of(&flag, inline, &mut args)?)?;
            }
        }
    }
    Ok((guard, passed))
}

fn parse_cargo(tool: CargoTool, rest: Vec<String>) -> Result<CargoCommand, String> {
    let (guard, mut args) = split_guard(rest)?;
    let tool = match tool {
        CargoTool::Test { .. } => {
            let before = args.len();
            args.retain(|arg| arg != "--owner");
            CargoTool::Test { owner: args.len() != before }
        }
        CargoTool::Check | CargoTool::Clippy | CargoTool::Build | CargoTool::Insta => tool,
    };
    Ok(CargoCommand { tool, guard, args })
}

fn parse_guard_only(command: &str, rest: Vec<String>) -> Result<GuardOptions, String> {
    let (guard, args) = split_guard(rest)?;
    no_options(command, &args).map(|()| guard)
}

fn parse_pre_push(rest: Vec<String>) -> Result<PrePushOptions, String> {
    let (guard, args) = split_guard(rest)?;
    Ok(PrePushOptions { guard, base: parse_base("pre-push", args)? })
}

fn parse_seeds(guard: GuardOptions, args: Vec<String>) -> Result<SeedOptions, String> {
    let (mut minutes, mut profiles) = (None, Vec::new());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let (flag, inline) = split_flag(arg);
        match flag.as_str() {
            "--minutes" if minutes.is_some() => {
                return Err("`--minutes` is given twice".to_owned());
            }
            "--minutes" => minutes = Some(run_minutes(&value_of(&flag, inline, &mut args)?)?),
            "--profile" => {
                let name = value_of(&flag, inline, &mut args)?;
                if profiles.contains(&name) {
                    return Err(format!("profile `{name}` is given twice"));
                }
                profiles.push(name);
            }
            _ => return Err(format!("sim takes only `--profile` with `--minutes`, not `{flag}`")),
        }
    }
    let minutes = minutes.ok_or("sim needs `--minutes` for random seeds")?;
    // A run keeps every processor busy, as a soak does.
    Ok(SeedOptions { guard: GuardOptions { exclusive: true, ..guard }, minutes, profiles })
}

fn parse_fuzz(rest: Vec<String>) -> Result<FuzzCommand, String> {
    let (guard, args) = split_guard(rest)?;
    let (mut targets, mut minutes, mut base) = (Vec::new(), None, None);
    let mut form = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let (flag, inline) = split_flag(arg);
        let twice =
            |given: bool| if given { Err(format!("`{flag}` is given twice")) } else { Ok(()) };
        match flag.as_str() {
            "--minutes" => {
                twice(minutes.is_some())?;
                minutes = Some(run_minutes(&value_of(&flag, inline, &mut args)?)?);
            }
            "--base" => {
                twice(base.is_some())?;
                base = Some(value_of(&flag, inline, &mut args)?);
            }
            "--prune" | "--build" | "--list" | "--touched" if inline.is_none() => {
                twice(form.as_ref() == Some(&flag))?;
                if let Some(other) = form.replace(flag.clone()) {
                    return Err(format!("fuzz takes `{other}` or `{flag}`, not both"));
                }
            }
            name if !name.starts_with('-') => {
                if !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
                    return Err(format!("`{name}` is not a fuzz target's name"));
                }
                twice(targets.contains(&flag))?;
                targets.push(flag);
            }
            _ => return Err(format!("fuzz does not take `{flag}`")),
        }
    }
    let alone = targets.is_empty() && minutes.is_none();
    let unguarded = guard == GuardOptions::default();
    match form.as_deref() {
        None if targets.is_empty() => {
            Err("fuzz needs a target, `--build`, `--list` or `--touched`".to_owned())
        }
        None if base.is_none() => {
            Ok(FuzzCommand::Run { guard, targets, minutes: minutes.unwrap_or(10) })
        }
        Some("--prune") if !targets.is_empty() && minutes.is_none() && base.is_none() => {
            Ok(FuzzCommand::Prune { guard, targets })
        }
        Some("--build") if alone && base.is_none() => Ok(FuzzCommand::Build(guard)),
        Some("--list") if alone && base.is_none() && unguarded => Ok(FuzzCommand::List),
        Some("--touched") if alone && unguarded => {
            Ok(FuzzCommand::Touched { base: base.unwrap_or_else(|| "origin/main".to_owned()) })
        }
        _ => Err("fuzz takes targets with `--minutes` or `--prune`, `--build` or `--list` \
                  alone, or `--touched` with `--base`"
            .to_owned()),
    }
}

fn parse_run_report(command: &str, rest: Vec<String>) -> Result<RunReport, String> {
    let (mut repo, mut run, mut mutants, mut dry_run) = (None, None, None, false);
    let mut args = rest.into_iter();
    while let Some(arg) = args.next() {
        let (flag, inline) = split_flag(arg);
        let slot = match flag.as_str() {
            "--repo" => &mut repo,
            "--run" => &mut run,
            "--mutants" if command == "weekly-report" => &mut mutants,
            "--dry-run" if inline.is_none() && !dry_run => {
                dry_run = true;
                continue;
            }
            _ => return Err(format!("{command} does not take `{flag}`")),
        };
        if slot.is_some() {
            return Err(format!("`{flag}` is given twice"));
        }
        *slot = Some(value_of(&flag, inline, &mut args)?);
    }
    let repo = repo.ok_or_else(|| format!("{command} needs `--repo <owner>/<name>`"))?;
    let run = run.ok_or_else(|| format!("{command} needs `--run <id>`"))?;
    let run = run.parse().map_err(|_| format!("`--run` needs a run's id, not `{run}`"))?;
    Ok(RunReport { repo, run, mutants: mutants.map(PathBuf::from), dry_run })
}

/// A command whose one option is `--base <rev>`, by default `origin/main`.
fn parse_base(command: &str, args: Vec<String>) -> Result<String, String> {
    let mut base = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let (flag, inline) = split_flag(arg);
        if flag != "--base" {
            return Err(format!("{command} does not take `{flag}`"));
        }
        if base.is_some() {
            return Err("`--base` is given twice".to_owned());
        }
        base = Some(value_of(&flag, inline, &mut args)?);
    }
    Ok(base.unwrap_or_else(|| "origin/main".to_owned()))
}

fn parse_slots(rest: &[String]) -> Result<SlotsCommand, String> {
    let mut args = rest.iter().cloned();
    let Some(first) = args.next() else {
        return Ok(SlotsCommand::List);
    };
    let (flag, inline) = split_flag(first);
    let command = match flag.as_str() {
        "--kill-stale" if inline.is_none() => SlotsCommand::KillStale,
        "--baseline" if inline.is_none() => {
            let mut hours = None;
            while let Some(arg) = args.next() {
                let (flag, inline) = split_flag(arg);
                if flag != "--hours" || hours.is_some() {
                    return Err(format!("slots --baseline does not take `{flag}` here"));
                }
                hours = Some(number(&flag, &value_of(&flag, inline, &mut args)?)?);
            }
            SlotsCommand::Baseline { hours }
        }
        "--pressure" => {
            SlotsCommand::Pressure { gb: number(&flag, &value_of(&flag, inline, &mut args)?)? }
        }
        _ => return Err(format!("slots does not take `{flag}`")),
    };
    match args.next() {
        None => Ok(command),
        Some(extra) => Err(format!("slots does not take `{extra}` here")),
    }
}

fn parse_desktop_lock(rest: Vec<String>) -> Result<DesktopLockOptions, String> {
    let (guard, args) = split_guard(rest)?;
    if guard.exclusive || guard.recheck_wait_max != GuardOptions::default().recheck_wait_max {
        return Err("desktop-lock takes only `--hold` and `--wait-max`".to_owned());
    }
    match args.as_slice() {
        [hold] if hold == "--hold" => Ok(DesktopLockOptions { wait_max: guard.wait_max }),
        _ => Err("desktop-lock needs `--hold` (and takes only `--wait-max` besides)".to_owned()),
    }
}

fn parse_fetch_native(rest: &[String]) -> Result<FetchNativeOptions, String> {
    match rest {
        [] => Ok(FetchNativeOptions::default()),
        [flag] if flag == "--print-env" => Ok(FetchNativeOptions { print_env: true }),
        [other, ..] => Err(format!("fetch-native does not take `{other}`")),
    }
}

/// The value of `flag`: its inline `=value`, or the next argument.
fn value_of(
    flag: &str,
    inline: Option<String>,
    args: &mut impl Iterator<Item = String>,
) -> Result<String, String> {
    match inline {
        Some(value) => Ok(value),
        None => args.next().ok_or_else(|| format!("`{flag}` needs a value")),
    }
}

fn number(flag: &str, value: &str) -> Result<u32, String> {
    value.parse().map_err(|_| format!("`{flag}` needs a whole number, not `{value}`"))
}

/// The value of a run's `--minutes`.
fn run_minutes(value: &str) -> Result<u32, String> {
    let n = number("--minutes", value)?;
    if !(1..=MAX_MINUTES).contains(&n) {
        return Err(format!("`--minutes` takes 1 to {MAX_MINUTES}, not {n}"));
    }
    Ok(n)
}

fn minutes(flag: &str, value: &str) -> Result<Duration, String> {
    number(flag, value).map(|m| Duration::from_secs(u64::from(m).saturating_mul(60)))
}

/// Splits `--flag=value` into its flag and value; anything else is a flag with no inline value.
fn split_flag(arg: String) -> (String, Option<String>) {
    if arg.starts_with("--")
        && let Some((flag, value)) = arg.split_once('=')
    {
        return (flag.to_owned(), Some(value.to_owned()));
    }
    (arg, None)
}

#[cfg(test)]
mod tests;
