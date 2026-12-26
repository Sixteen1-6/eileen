//! The guarded cargo commands: `check`, `test`, `clippy`, `build`, `insta`, `ci`, `pre-push` and
//! `sim`, each run under one build slot (BUILD.md sections 4b.3, 4b.5 and 6.1).
//!
//! On Windows and macOS, `test` runs the `desktop` test group separately and under `desktop.lock`,
//! with the filter `.config/nextest.toml` gives that group (test
//! `the_desktop_filter_is_nextests`).

use std::env::consts::OS;
use std::io::{self, Write};
use std::process::{Command, ExitCode};

use crate::cli::{CargoCommand, CargoTool, GuardOptions, PrePushOptions, SimOptions};
use crate::guard::{self, Ran, Step};
use crate::machine;

/// The filter of the `desktop` test group in `.config/nextest.toml`.
pub(crate) const DESKTOP_FILTER: &str = "test(/::desktop::/) | package(eileen-desktop-win) | \
     package(eileen-apps-win) | package(eileen-shell-win) | package(eileen-hud-win) | \
     package(eileen-e2e) | test(/::e2e::/)";

/// Files whose change can affect every crate, so `pre-push` tests the whole workspace.
const WORKSPACE_FILES: [&str; 7] = [
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "clippy.toml",
    "rustfmt.toml",
    ".cargo/",
    ".config/",
];

/// `cargo xtask check|test|clippy|build|insta`.
pub(crate) fn cargo(command: &CargoCommand, out: &mut dyn Write) -> io::Result<ExitCode> {
    let mut options = command.guard;
    // Release builds take every slot (section 6.1 rules 2 and 9), however they are spelled.
    if is_release(&command.args) {
        options.exclusive = true;
    }
    let steps = cargo_steps(command.tool, &command.args, OS);
    let name = format!("cargo xtask {}", command_name(command.tool));
    let ran = guard::run(&command_line(&name, &command.args), options, steps, false, out)?;
    if command.tool == (CargoTool::Test { owner: false }) && ran != Ran::NoSlot {
        // Section 4.7: say what the profile's filter left out; nextest counts those as skipped.
        writeln!(
            out,
            "xtask: the profile's filter leaves out the `owner_pc::` and `real_claude::` tests, \
             counted as skipped above; `cargo xtask test --owner` runs them"
        )?;
    }
    if matches!(command.tool, CargoTool::Test { .. }) && ran != Ran::NoSlot {
        say_library_tests_skipped(&command.args, out)?;
    }
    finish(&ran, out)
}

/// What the tests of eileen-speech that open ONNX Runtime do without one: they pass at once.
const LIBRARY_TESTS_SKIPPED: &str = "the tests of eileen-speech that open ONNX Runtime did \
     nothing, since this computer has no verified copy; `cargo xtask fetch-native` fetches it";

/// nextest shows nothing of a test that passed, so a run of `nextest_args` that selected the
/// library tests while there is no library says here that they did nothing.
fn say_library_tests_skipped(nextest_args: &[String], out: &mut dyn Write) -> io::Result<()> {
    if selects_speech(nextest_args) && machine::runtime_missing() {
        writeln!(out, "xtask: {LIBRARY_TESTS_SKIPPED}")?;
    }
    Ok(())
}

/// Whether nextest, given `args`, runs eileen-speech's tests: the whole workspace unless it
/// excludes that package, or that package named among others.
fn selects_speech(args: &[String]) -> bool {
    let (mut workspace, mut named, mut speech) = (false, false, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        workspace |= arg == "--workspace";
        let (flag, value) = arg.split_once('=').map_or((arg.as_str(), None), |(f, v)| (f, Some(v)));
        if !matches!(flag, "-p" | "--package" | "--exclude") {
            continue;
        }
        let is_speech = value.or_else(|| args.next().map(String::as_str)) == Some("eileen-speech");
        if flag == "--exclude" {
            if is_speech {
                return false;
            }
        } else {
            named = true;
            speech |= is_speech;
        }
    }
    speech || workspace || !named
}

/// Whether `args` ask cargo for the release profile: `--release`, `-r` or `--profile release`.
fn is_release(args: &[String]) -> bool {
    args.iter().enumerate().any(|(at, arg)| {
        arg == "--release"
            || arg == "-r"
            || arg == "--profile=release"
            || (arg == "--profile" && args.get(at + 1).is_some_and(|next| next == "release"))
    })
}

/// Whether the `desktop` test group works on this system's real screen, pointer and sound, which
/// one test at a time may have. On Linux such tests run in a headless session of their own.
fn has_desktop(os: &str) -> bool {
    matches!(os, "windows" | "macos")
}

/// The steps one cargo tool runs on `os`, with `args` from the command line.
pub(crate) fn cargo_steps(tool: CargoTool, args: &[String], os: &str) -> Vec<Step> {
    let or_workspace = |defaults: &[&str]| -> Vec<String> {
        if args.is_empty() {
            defaults.iter().map(|&d| d.to_owned()).collect()
        } else {
            args.to_vec()
        }
    };
    match tool {
        CargoTool::Check => {
            vec![Step::cargo(
                "check",
                with(&["check"], &or_workspace(&["--workspace", "--all-targets"])),
            )]
        }
        CargoTool::Clippy => vec![Step::cargo(
            "clippy",
            with(&["clippy"], &or_workspace(&["--workspace", "--all-targets"])),
        )],
        CargoTool::Build => vec![Step::cargo("build", with(&["build"], args))],
        CargoTool::Insta => {
            // nextest runs the `desktop` group's tests one at a time and leaves out those for the
            // owner's computer. `cargo test`, which insta would choose, does neither. The group's
            // are in this run too, so it holds `desktop.lock` (section 6.1 rule 12).
            let insta = ["insta", "test", "--test-runner", "nextest", "--unreferenced", "reject"];
            in_one_piece(Step::cargo("insta", with(&insta, args)), args, os)
        }
        CargoTool::Test { owner } => {
            let mut base = vec!["nextest".to_owned(), "run".to_owned()];
            if owner && !args.iter().any(|a| a == "--profile" || a.starts_with("--profile=")) {
                base.extend(["--profile".to_owned(), "owner".to_owned()]);
            }
            base.extend(or_workspace(&["--workspace"]));
            nextest_steps("nextest", &base, owner || picks_tests(args), os)
        }
    }
}

/// `base` as one nextest step, or where the group has a desktop as two: everything but the group,
/// then the group under `desktop.lock`. Any of them may find no test, since a crate can have tests
/// of one kind alone, or none for this system.
///
/// `whole` is a run that is not split: one that picks its own tests, since the split cannot know
/// which, and nextest fails when they are none, and one with the owner's, which use the computer's
/// own microphone and speakers.
fn nextest_steps(label: &str, base: &[String], whole: bool, os: &str) -> Vec<Step> {
    if whole {
        return in_one_piece(Step::cargo(label, base.iter().cloned()), base, os);
    }
    let and = |more: &[&str]| [base, &with(more, &[])].concat();
    if !has_desktop(os) {
        return vec![Step::cargo(label, and(&["--no-tests=pass"]))];
    }
    let half = |filter: &str| and(&["-E", filter, "--no-tests=pass"]);
    let rest = Step::cargo(label, half(&format!("not ({DESKTOP_FILTER})")));
    let group = Step::cargo(&format!("{label} (desktop group)"), half(DESKTOP_FILTER));
    vec![rest, Step { desktop: true, ..group }]
}

/// A run of tests with `args` that may have some of the group. Where that has a desktop, the run
/// holds the lock for all of its tests, though not while they are compiled, which can take minutes.
fn in_one_piece(run: Step, args: &[String], os: &str) -> Vec<Step> {
    if !has_desktop(os) {
        return vec![run];
    }
    let compile = with(&["nextest", "run", "--no-run"], &what_to_compile(args));
    let compile = Step::cargo(&format!("{} (compile)", run.label), compile);
    vec![compile, Step { desktop: true, ..run }]
}

/// The options that say what is compiled, of those that take the next word as their value.
const WHAT: [&str; 10] = [
    "-p",
    "--package",
    "--exclude",
    "--bin",
    "--example",
    "--test",
    "-F",
    "--features",
    "--target",
    "--cargo-profile",
];

/// The arguments that say what is compiled. nextest takes no option that says how the tests run
/// beside `--no-run`, and what is not known here is compiled by the run itself.
fn what_to_compile(args: &[String]) -> Vec<String> {
    /// The options without a value.
    const FLAGS: [&str; 11] = [
        "--workspace",
        "--all-targets",
        "--lib",
        "--bins",
        "--examples",
        "--tests",
        "--all-features",
        "--no-default-features",
        "-r",
        "--release",
        "--locked",
    ];
    let mut value = false;
    let ours = args.iter().take_while(|arg| *arg != "--").filter(|arg| {
        let option = arg.split_once('=').map_or(arg.as_str(), |(option, _)| option);
        let joined = arg.starts_with("-p") || arg.starts_with("-F");
        let kept = value || joined || WHAT.contains(&option) || FLAGS.contains(&option);
        value = WHAT.contains(&arg.as_str());
        kept
    });
    ours.cloned().collect()
}

/// Whether the arguments pick tests, with a filter or by name.
fn picks_tests(args: &[String]) -> bool {
    /// The options that say how the tests run, of those that take the next word as their value. The
    /// value of one that neither list has counts as a test's name, which only holds the lock for
    /// longer. The other way round, a run that finds no test of a name would pass.
    const HOW: [&str; 6] = ["-P", "--profile", "-j", "--test-threads", "--build-jobs", "--retries"];
    let mut value = false;
    args.iter().any(|arg| {
        let name = !value && !arg.starts_with('-');
        value = WHAT.contains(&arg.as_str()) || HOW.contains(&arg.as_str());
        // `-E`, `--filterset` and its older name, each with its value or before it.
        name || arg == "--" || arg.starts_with("-E") || arg.starts_with("--filter")
    })
}

fn with(first: &[&str], rest: &[String]) -> Vec<String> {
    first.iter().map(|&s| s.to_owned()).chain(rest.iter().cloned()).collect()
}

const fn command_name(tool: CargoTool) -> &'static str {
    match tool {
        CargoTool::Check => "check",
        CargoTool::Test { .. } => "test",
        CargoTool::Clippy => "clippy",
        CargoTool::Build => "build",
        CargoTool::Insta => "insta",
    }
}

/// The command as the holder record names it.
fn command_line(name: &str, args: &[String]) -> String {
    if args.is_empty() { name.to_owned() } else { format!("{name} {}", args.join(" ")) }
}

/// Prints the summary of a guarded command and returns its exit code: 0 when every step
/// passed, 1 when one failed, and 75 without a slot, or when none failed but some never ran.
pub(crate) fn finish(ran: &Ran, out: &mut dyn Write) -> io::Result<ExitCode> {
    let steps = match ran {
        Ran::NoSlot => &Vec::new(),
        Ran::Steps(steps) | Ran::CutShort(steps) => steps,
    };
    if steps.len() > 1 {
        for (label, passed) in steps {
            writeln!(out, "xtask: {}: {label}", if *passed { "passed" } else { "FAILED" })?;
        }
    }
    Ok(match ran {
        _ if steps.iter().any(|(_, passed)| !passed) => ExitCode::from(crate::EXIT_FINDINGS),
        Ran::Steps(_) => ExitCode::SUCCESS,
        Ran::NoSlot | Ran::CutShort(_) => machine::exit_code(eileen_buildguard::EXIT_NO_SLOT),
    })
}

/// Whether `cargo <tool>` is installed.
fn has_cargo_tool(tool: &str) -> bool {
    Command::new("cargo")
        .args([tool, "--version"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// The steps of the pull request lane that `cargo xtask ci` runs locally, in the lanes'
/// order, with what it skipped and why.
/// `runtime_missing` says that the tests of eileen-speech that open ONNX Runtime will do nothing.
pub(crate) fn ci_steps(
    os: &str,
    installed: &dyn Fn(&str) -> bool,
    runtime_missing: bool,
) -> (Vec<Step>, Vec<String>) {
    let mut steps = vec![
        Step::cargo("fmt", ["fmt", "--all", "--check"]),
        Step::cargo(
            "clippy",
            ["clippy", "--workspace", "--all-targets", "--locked", "--", "-D", "warnings"],
        ),
    ];
    let mut skipped = Vec::new();
    if installed("nextest") {
        let base = with(&["nextest", "run", "--workspace", "--locked", "--profile", "ci"], &[]);
        steps.extend(nextest_steps("nextest", &base, false, os));
        if runtime_missing {
            skipped.push(LIBRARY_TESTS_SKIPPED.to_owned());
        }
    } else {
        skipped.push("nextest: cargo-nextest is not installed (`cargo xtask setup`)".to_owned());
    }
    steps.push(Step::cargo("doc tests", ["test", "--workspace", "--doc", "--locked"]));
    let mut docs = Step::cargo("docs", ["doc", "--workspace", "--no-deps", "--locked"]);
    docs.invocation = docs.invocation.with_env([("RUSTDOCFLAGS", "-D warnings")]);
    steps.push(docs);
    for (tool, step) in [
        ("deny", Step::cargo("cargo-deny", ["deny", "--locked", "check"])),
        ("machete", Step::cargo("cargo-machete", ["machete", "crates", "xtask", "fuzz"])),
    ] {
        if installed(tool) {
            steps.push(step);
        } else {
            skipped.push(format!("cargo-{tool}: not installed (`cargo xtask setup`)"));
        }
    }
    steps.push(Step::cargo(
        "simulator seeds",
        ["run", "--locked", "-p", "eileen-sim", "--bin", "eileen-sim", "--", "--doublecheck"],
    ));
    let windows = os == "windows";
    if windows {
        skipped.push(
            "the cfg(not(windows)) compilation and cargo fuzz build: CI's Linux lane runs them"
                .to_owned(),
        );
    }
    skipped.push(
        "deps-age: CI runs it on pull requests that change Cargo.lock; `cargo xtask deps-age` \
         asks crates.io and OSV"
            .to_owned(),
    );
    skipped.push(
        "cargo mutants: never run locally, it is heavy on this PC (the weekly lane)".to_owned(),
    );
    if !windows {
        skipped.push(
            "cargo fuzz build: CI runs it, and so does `cargo xtask fuzz --build` on Linux"
                .to_owned(),
        );
    }
    skipped.push(
        "zizmor: CI's hygiene job runs it through zizmor-action, which installs a hash-pinned \
         wheel"
            .to_owned(),
    );
    skipped.push(
        "codegen --check, typos, Markdown lint, internal links and scenario validation: they \
         join with WP0 phase B"
            .to_owned(),
    );
    (steps, skipped)
}

/// `cargo xtask ci`: what the pull request lane runs, through the guard, then `lint-repo`, then
/// the CI-only steps it skipped and why.
pub(crate) fn ci(guard_options: GuardOptions, out: &mut dyn Write) -> io::Result<ExitCode> {
    let (steps, skipped) = ci_steps(OS, &has_cargo_tool, machine::runtime_missing());
    let ran = guard::run("cargo xtask ci", guard_options, steps, true, out)?;
    if ran == Ran::NoSlot {
        return finish(&ran, out);
    }
    let lint = crate::lint_repo::main(&crate::repo_root(), out)?;
    let lint_passed = lint == ExitCode::SUCCESS;
    let code = finish(&ran, out)?;
    writeln!(out, "xtask: {}: lint-repo", if lint_passed { "passed" } else { "FAILED" })?;
    for reason in &skipped {
        writeln!(out, "xtask: skipped: {reason}")?;
    }
    Ok(if lint_passed { code } else { ExitCode::from(crate::EXIT_FINDINGS) })
}

/// The packages the changed files touch, or `None` when a changed file affects every crate.
/// Files outside any member (documentation, workflows) touch no package.
pub(crate) fn changed_packages(files: &[String]) -> Option<Vec<String>> {
    let mut packages = Vec::new();
    for file in files {
        if WORKSPACE_FILES.iter().any(|w| file == w || (w.ends_with('/') && file.starts_with(w))) {
            return None;
        }
        let package = if let Some(rest) = file.strip_prefix("crates/") {
            rest.split('/').next().filter(|_| rest.contains('/'))
        } else if file.starts_with("xtask/") {
            Some("xtask")
        } else {
            None
        };
        if let Some(package) = package
            && !packages.iter().any(|p| p == package)
        {
            packages.push(package.to_owned());
        }
    }
    packages.sort();
    Some(packages)
}

/// The files changed between the merge base of `base` and `HEAD`, and `HEAD`.
fn changed_files(base: &str) -> io::Result<Vec<String>> {
    let mut git = Command::new("git");
    git.arg("-C").arg(crate::repo_root()).args(["diff", "--name-only", &format!("{base}...HEAD")]);
    for var in crate::repo::GIT_LOCATION_ENV {
        git.env_remove(var);
    }
    let output = git.output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "git diff --name-only {base}...HEAD failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).lines().map(str::to_owned).collect())
}

/// `cargo xtask pre-push`: fmt, clippy with warnings denied, the changed crates' tests and
/// `lint-repo`, stopping at the first failure. `.githooks/pre-push` runs it.
pub(crate) fn pre_push(options: &PrePushOptions, out: &mut dyn Write) -> io::Result<ExitCode> {
    let files = changed_files(&options.base)?;
    let mut steps = vec![
        Step::cargo("fmt", ["fmt", "--all", "--check"]),
        Step::cargo("clippy", ["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]),
    ];
    // The packages nextest was given, if it runs.
    let tested = match changed_packages(&files) {
        None => {
            let selection = vec!["--workspace".to_owned()];
            let args = with(&["nextest", "run"], &selection);
            steps.extend(nextest_steps("nextest", &args, false, OS));
            Some(selection)
        }
        Some(packages) if packages.is_empty() => {
            writeln!(out, "pre-push: no crate changed since {}, so no tests", options.base)?;
            None
        }
        Some(packages) => {
            let mut selection = Vec::new();
            for package in &packages {
                selection.extend(["-p".to_owned(), package.clone()]);
            }
            let args = with(&["nextest", "run"], &selection);
            steps.extend(nextest_steps("nextest", &args, false, OS));
            Some(selection)
        }
    };
    let ran = guard::run("cargo xtask pre-push", options.guard, steps, false, out)?;
    if !ran.passed() {
        return finish(&ran, out);
    }
    if let Some(selection) = tested {
        say_library_tests_skipped(&selection, out)?;
    }
    // CI's `hygiene` job runs `lint-repo` against `xtask/tidy/baseline.toml`, so the hook stops
    // the push on the same problems.
    let code = finish(&ran, out)?;
    if crate::lint_repo::main(&crate::repo_root(), out)? != ExitCode::SUCCESS {
        writeln!(
            out,
            "xtask: FAILED: lint-repo (above); CI's hygiene job would fail the same way"
        )?;
        return Ok(ExitCode::from(crate::EXIT_FINDINGS));
    }
    Ok(code)
}

/// The commit `HEAD` names, when git can say.
fn head_commit() -> Option<String> {
    let output =
        Command::new("git").args(["rev-parse", "HEAD"]).current_dir(crate::repo_root()).output();
    output
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

/// `cargo xtask sim`: the simulator's binary through the guard. No arguments runs the pull
/// request seed set.
pub(crate) fn sim(options: &SimOptions, out: &mut dyn Write) -> io::Result<ExitCode> {
    let mut step = tool("eileen-sim", &[], &options.args);
    if let Some(commit) = head_commit() {
        // A failure prints its replay command with this commit (section 4.7).
        step.invocation = step.invocation.with_env([("EILEEN_SIM_COMMIT", commit)]);
    }
    let line = command_line("cargo xtask sim", &options.args);
    finish(&guard::run(&line, options.guard, vec![step], false, out)?, out)
}

/// `cargo xtask eval`: an evaluation suite through the guard (section 4.9).
pub(crate) fn eval(options: &SimOptions, out: &mut dyn Write) -> io::Result<ExitCode> {
    let step = tool("eileen-e2e", &["eval"], &options.args);
    let line = command_line("cargo xtask eval", &options.args);
    finish(&guard::run(&line, options.guard, vec![step], false, out)?, out)
}

/// One of the workspace's own binaries, `command` first and then the arguments as typed.
fn tool(name: &'static str, command: &[&str], args: &[String]) -> Step {
    // `cargo run` already ends its own arguments with `--`, so a `--` typed after the command is
    // not passed on as an argument of the tool.
    let mut rest = args.to_vec();
    if let Some(at) = rest.iter().position(|a| a == "--") {
        rest.remove(at);
    }
    let mut cargo = vec!["run", "--locked", "-p", name, "--bin", name, "--"];
    cargo.extend(command);
    Step::cargo(name, with(&cargo, &rest))
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_spelling_of_a_release_build_takes_every_slot() {
        let args = |list: &[&str]| list.iter().map(|&a| a.to_owned()).collect::<Vec<_>>();
        for release in
            [&["--release"][..], &["-r"], &["--profile", "release"], &["--profile=release"]]
        {
            assert!(is_release(&args(release)), "{release:?} is a release build");
        }
        for other in [&["--profile", "ci"][..], &["-p", "release"], &["--timings"], &[]] {
            assert!(!is_release(&args(other)), "{other:?} is not a release build");
        }
    }

    use super::*;

    fn args_of(step: &Step) -> Vec<String> {
        step.invocation.args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn the_exit_code_tells_a_failure_from_work_that_has_to_be_tried_again() {
        let steps = |passed: &[bool]| -> Vec<(String, bool)> {
            passed.iter().map(|&passed| ("step".to_owned(), passed)).collect()
        };
        let again = machine::exit_code(eileen_buildguard::EXIT_NO_SLOT);
        let cases = [
            (Ran::Steps(steps(&[true, true])), ExitCode::SUCCESS),
            (Ran::Steps(steps(&[true, false])), ExitCode::from(crate::EXIT_FINDINGS)),
            (Ran::NoSlot, again),
            (Ran::CutShort(steps(&[true])), again),
            (Ran::CutShort(steps(&[])), again),
            (Ran::CutShort(steps(&[false])), ExitCode::from(crate::EXIT_FINDINGS)),
        ];
        for (ran, code) in cases {
            let mut out = Vec::new();
            assert_eq!(finish(&ran, &mut out).unwrap(), code, "{ran:?}");
        }
    }

    #[test]
    fn the_desktop_filter_is_nextests() {
        let text =
            std::fs::read_to_string(crate::repo_root().join(".config/nextest.toml")).unwrap();
        let config: toml::Table = toml::from_str(&text).unwrap();
        let overrides = config["profile"]["default"]["overrides"].as_array().unwrap();
        let desktop = overrides
            .iter()
            .find(|o| o.get("test-group").and_then(toml::Value::as_str) == Some("desktop"))
            .expect("the desktop group's override");
        assert_eq!(
            desktop["filter"].as_str(),
            Some(DESKTOP_FILTER),
            "xtask splits on the same filter"
        );
    }

    #[test]
    fn a_bare_command_covers_the_workspace_and_arguments_replace_the_default() {
        let check = cargo_steps(CargoTool::Check, &[], "linux");
        assert_eq!(args_of(&check[0]), ["check", "--workspace", "--all-targets"], "the default");
        let one =
            cargo_steps(CargoTool::Clippy, &["-p".to_owned(), "eileen-core".to_owned()], "linux");
        assert_eq!(args_of(&one[0]), ["clippy", "-p", "eileen-core"], "the arguments given");
        let insta = cargo_steps(CargoTool::Insta, &[], "linux");
        let line = "insta test --test-runner nextest --unreferenced reject";
        assert_eq!(args_of(&insta[0]).join(" "), line, "with the runner of `cargo xtask test`");
    }

    #[test]
    fn tests_on_windows_and_macos_run_the_desktop_group_apart_and_under_its_lock() {
        for os in ["windows", "macos"] {
            let steps = cargo_steps(CargoTool::Test { owner: false }, &[], os);
            assert_eq!(steps.len(), 2, "{os}: the rest, then the desktop group");
            let rest = args_of(&steps[0]);
            assert!(
                rest.contains(&format!("not ({DESKTOP_FILTER})")),
                "everything but the group: {rest:?}"
            );
            assert!(!steps[0].desktop, "{os}: the rest takes no desktop lock");
            assert!(steps[1].desktop, "{os}: the group takes desktop.lock");
            for step in &steps {
                let args = args_of(step);
                assert!(args.contains(&"--no-tests=pass".to_owned()), "either may be empty");
            }
            // insta's run has the group in it, and the owner's tests use the computer's devices.
            for (tool, compiles, runs) in [
                (CargoTool::Insta, "", "insta test --test-runner nextest --unreferenced reject"),
                (
                    CargoTool::Test { owner: true },
                    " --workspace",
                    "nextest run --profile owner --workspace",
                ),
            ] {
                let steps = cargo_steps(tool, &[], os);
                let [compile, run] = &steps[..] else { panic!("{os}: {steps:?}") };
                let words = args_of(compile).join(" ");
                assert_eq!(words, format!("nextest run --no-run{compiles}"), "{os}");
                assert_eq!(args_of(run).join(" "), runs, "{os}");
                assert!(!compile.desktop && run.desktop, "{os}: all its tests take the lock");
            }
        }
        for tool in
            [CargoTool::Test { owner: false }, CargoTool::Test { owner: true }, CargoTool::Insta]
        {
            let linux = cargo_steps(tool, &[], "linux");
            assert_eq!(linux.len(), 1, "one step on Linux");
            assert!(!linux[0].desktop, "without the lock");
        }
    }

    #[test]
    fn a_run_that_picks_its_tests_compiles_them_first_and_runs_them_under_the_lock() {
        let steps = |line: &str, os: &str| {
            let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
            cargo_steps(CargoTool::Test { owner: false }, &args, os)
        };
        for (line, compiles) in [
            ("the_strip", ""),
            ("-p eileen-hud the_strip", " -p eileen-hud"),
            ("--package=eileen-hud the_strip", " --package=eileen-hud"),
            ("-peileen-hud --no-fail-fast the_strip", " -peileen-hud"),
            ("the_strip -j 2 -p eileen-hud --lib", " -p eileen-hud --lib"),
            ("-p eileen-hud -E test(the_strip)", " -p eileen-hud"),
            ("-p eileen-hud -Etest(the_strip)", " -p eileen-hud"),
            ("-p eileen-hud --filterset=test(the_strip)", " -p eileen-hud"),
            ("-p eileen-hud --filter-expr=test(the_strip)", " -p eileen-hud"),
            ("-p eileen-hud -- --exact the_strip -p", " -p eileen-hud"),
            ("--workspace --profile owner -- --ignored", " --workspace"),
        ] {
            let on_a_mac = steps(line, "macos");
            let [compile, run] = &on_a_mac[..] else { panic!("{line}: {on_a_mac:?}") };
            let words = args_of(compile).join(" ");
            assert_eq!(words, format!("nextest run --no-run{compiles}"), "{line}");
            assert!(!compile.desktop && run.desktop, "{line}");
            // A name that no test has fails, so nothing says that a run without one passes.
            assert_eq!(args_of(run).join(" "), format!("nextest run {line}"));
            let on_linux = steps(line, "linux");
            assert_eq!(on_linux.iter().map(args_of).collect::<Vec<_>>(), [args_of(run)]);
        }
        for line in [
            "-p eileen-hud",
            "-p eileen-hud -p eileen-hud-mac --no-fail-fast",
            "--workspace --exclude eileen-hud -j 2",
        ] {
            for (os, count) in [("macos", 2), ("linux", 1)] {
                let steps = steps(line, os);
                assert_eq!(steps.len(), count, "{line}");
                let passes = "--no-tests=pass".to_owned();
                assert!(steps.iter().all(|step| args_of(step).contains(&passes)), "{line}");
            }
        }
    }

    #[test]
    fn ci_runs_the_lanes_steps_and_says_what_it_skipped() {
        let (steps, skipped) = ci_steps("windows", &|_| true, false);
        let labels: Vec<&str> = steps.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "fmt",
                "clippy",
                "nextest",
                "nextest (desktop group)",
                "doc tests",
                "docs",
                "cargo-deny",
                "cargo-machete",
                "simulator seeds"
            ],
            "the pull request lane's steps"
        );
        assert!(
            skipped.iter().any(|s| s.contains("cfg(not(windows))")),
            "Windows skips the Linux compile"
        );
        assert!(skipped.iter().any(|s| s.contains("mutants")), "mutants never run locally");
        let (_, without_tools) = ci_steps("linux", &|_| false, false);
        assert!(without_tools.iter().any(|s| s.contains("cargo-deny")), "a missing tool is named");
        for skipped in [&skipped, &without_tools] {
            let named = skipped.iter().filter(|s| s.contains("cargo fuzz build")).count();
            assert_eq!(named, 1, "the fuzz build is CI's on every OS: {skipped:?}");
        }
    }

    #[test]
    fn machete_only_scans_eileens_rust_directories() {
        let (steps, _) = ci_steps("linux", &|_| true, false);
        let machete = steps.iter().find(|step| step.label == "cargo-machete").unwrap();
        let args = args_of(machete);
        assert_eq!(
            args,
            ["machete", "crates", "xtask", "fuzz"],
            "only the folders that hold crates"
        );
        let workflow = include_str!("../../.github/workflows/ci.yml");
        let command = format!("run: cargo {}", args.join(" "));
        assert!(workflow.lines().any(|line| line.trim() == command), "CI uses {command}");
    }

    #[test]
    fn pre_push_tests_the_changed_crates_or_everything() {
        let files = |list: &[&str]| -> Vec<String> { list.iter().map(|&f| f.to_owned()).collect() };
        assert_eq!(
            changed_packages(&files(&[
                "crates/eileen-core/src/lib.rs",
                "xtask/src/cli.rs",
                "docs/BUILD.md"
            ])),
            Some(vec!["eileen-core".to_owned(), "xtask".to_owned()]),
            "the two crates, not the docs"
        );
        assert_eq!(
            changed_packages(&files(&["Cargo.lock"])),
            None,
            "the lockfile touches every crate"
        );
        assert_eq!(changed_packages(&files(&[".config/nextest.toml"])), None, "so does .config/");
        assert_eq!(changed_packages(&files(&["README.md"])), Some(Vec::new()), "docs touch none");
    }

    #[test]
    fn every_test_run_that_selects_speech_says_its_library_tests_did_nothing() {
        let args = |list: &[&str]| list.iter().map(|&a| a.to_owned()).collect::<Vec<_>>();
        for speech in [
            &[][..],
            &["--workspace"],
            &["-E", "test(/onnx::tests/)"],
            &["-p", "eileen-core", "-p", "eileen-speech"],
            &["--package=eileen-speech"],
            &["-p", "eileen-core", "--workspace"],
            &["--workspace", "--exclude", "xtask"],
        ] {
            assert!(selects_speech(&args(speech)), "{speech:?} runs eileen-speech's tests");
        }
        for other in [
            &["-p", "eileen-core"][..],
            &["--package", "xtask"],
            &["--package=xtask"],
            &["--workspace", "--exclude", "eileen-speech"],
            &["--workspace", "--exclude=eileen-speech"],
        ] {
            assert!(!selects_speech(&args(other)), "{other:?} runs none of them");
        }
        let notice = |missing| ci_steps("linux", &|_| true, missing).1;
        assert!(
            notice(true).iter().any(|reason| reason.contains("ONNX Runtime")),
            "ci lists the library tests among what it skipped"
        );
        assert!(
            !notice(false).iter().any(|reason| reason.contains("ONNX Runtime")),
            "and only when the library is missing"
        );
    }
}
