//! `fuzz.yml`, the fuzzing other workflows call, and `ci.yml`'s build of the fuzz targets
//! (BUILD.md section 4.6). The step that picks the targets and splits them over the runners is run
//! here with a stand-in cargo, since a mistake in it would show only as a night that fuzzed less
//! than it says.

use super::{CI, job, position, steps};

const INSTALL: &str = include_str!("../../../../.github/actions/cargo-fuzz/action.yml");
const FUZZ: &str = include_str!("../../../../.github/workflows/fuzz.yml");

#[test]
fn each_part_keeps_what_a_failed_run_leaves() {
    let job = job(FUZZ, "fuzz");
    let text = job.join("\n");
    for line in [
        "fail-fast: false",
        "include: ${{ fromJSON(needs.plan.outputs.parts) }}",
        "timeout-minutes: ${{ fromJSON(needs.plan.outputs.timeout) }}",
        "if: needs.plan.outputs.parts != '[]'",
    ] {
        assert!(text.lines().any(|found| found.trim() == line), "`{line}` in {text}");
    }

    let steps = steps(&job);
    let keep = ["uses: actions/upload-artifact@", "\nname: fuzz-${{ matrix.part }}\n"];
    let keep = &steps[position(&steps, &keep)];
    let (logs, report) = (crate::fuzz::LOGS, crate::fuzz::REPORT);
    for path in ["artifacts/", &format!("{logs}/"), report] {
        assert!(keep.contains(&format!("\nfuzz/{path}\n")), "{path} is kept: {keep}");
    }
    assert!(keep.contains("\nif: ${{ !success() }}\n"), "{keep}");
}

/// Both jobs that need cargo-fuzz and its nightly install them the same way, before they use them.
#[test]
fn the_tools_are_pinned_and_there_before_they_are_used() {
    let install = steps(&INSTALL.lines().collect::<Vec<_>>());
    position(&install, &["cd fuzz && rustup toolchain install --no-self-update"]);
    let archive = &install[position(&install, &["cargo-fuzz.tar.gz"])];
    let version = format!("VERSION: {}\n", crate::fuzz::CARGO_FUZZ);
    assert!(archive.contains(&version), "the one `cargo xtask fuzz` asks for: {archive}");
    let sha = archive.lines().find_map(|line| line.strip_prefix("SHA256: ")).unwrap();
    assert!(sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()), "{sha}");
    let checked = archive.find("| sha256sum --check --strict\n").unwrap();
    assert!(checked < archive.find("tar --extract").unwrap(), "checked, then unpacked: {archive}");

    let build = "run: cargo --locked xtask fuzz --build\n";
    for (workflow, name, used) in [(FUZZ, "fuzz", "id: fuzz\n"), (CI, "fuzz-build", build)] {
        let steps = steps(&job(workflow, name));
        let install =
            position(&steps, &["uses: $/.github/actions/cargo-fuzz\n", "timeout-minutes: 10\n"]);
        assert!(install < position(&steps, &[used]), "{name}: {steps:#?}");
    }
}

/// `all-green` takes a skipped job for a passed one, so nothing but `plan` may skip the build.
#[test]
fn a_pull_request_that_breaks_a_target_cannot_merge() {
    let job = job(CI, "fuzz-build");
    let lines: Vec<&str> = job.iter().map(|line| line.trim()).collect();
    assert!(lines.contains(&"needs: plan"), "{job:#?}");
    let conditions: Vec<&&str> = lines.iter().filter(|line| line.contains("if:")).collect();
    let code = "if: github.event_name == 'pull_request' && needs.plan.outputs.rust == 'true'";
    assert_eq!(conditions, [&code], "the job's own, and none on a step");
    assert!(!lines.iter().any(|line| line.contains("continue-on-error")), "{job:#?}");
    let all_green = super::job_text("all-green");
    let needs = all_green.lines().find_map(|line| line.trim().strip_prefix("needs: [")).unwrap();
    assert!(needs.trim_end_matches(']').split(", ").any(|name| name == "fuzz-build"), "{needs}");
}

/// What a job is given reaches the scripts that the tests below run.
#[test]
fn the_jobs_pass_on_what_they_are_given() {
    let (plan, fuzz) = (job(FUZZ, "plan").join("\n"), job(FUZZ, "fuzz").join("\n"));
    for (job, line) in [
        (&plan, "commit: ${{ steps.plan.outputs.commit }}"),
        (&plan, "corpus: ${{ steps.corpus.outputs.corpus }}"),
        (&plan, "parts: ${{ steps.plan.outputs.parts }}"),
        (&plan, "timeout: ${{ steps.plan.outputs.timeout }}"),
        (&plan, "fetch-depth: 0"),
        (&plan, "TARGETS: ${{ inputs.targets }}"),
        (&plan, "BASE: ${{ inputs.base }}"),
        (&plan, "MINUTES: ${{ inputs.minutes }}"),
        (&fuzz, "TARGETS: ${{ matrix.targets }}"),
        (&fuzz, "MINUTES: ${{ inputs.minutes }}"),
        (&fuzz, "if: always() && steps.fuzz.outcome != 'skipped'"),
        (&fuzz, "ARTIFACT: fuzz-${{ matrix.part }}"),
        (&fuzz, "name: fuzz-${{ matrix.part }}"),
    ] {
        assert!(job.lines().any(|found| found.trim() == line), "`{line}` in {job}");
    }
}

/// Every runner fuzzes the commit the plan was made for, also when `ref` is a branch that has
/// moved on since.
#[test]
fn every_runner_checks_out_the_commit_the_plan_names() {
    for (name, reference) in [("plan", "inputs.ref"), ("fuzz", "needs.plan.outputs.commit")] {
        let steps = steps(&job(FUZZ, name));
        let checkout = &steps[position(&steps, &["uses: actions/checkout@"])];
        assert!(checkout.contains(&format!("ref: ${{{{ {reference} }}}}\n")), "{checkout}");
    }
}

/// The `plan` step's exit code, outputs, summary and messages for the given inputs, in a
/// repository with 39 targets, `t01` to `t39`, of which the changes since `abc123` touch two and
/// those since `def456` none. Like xtask, the stand-in cargo prints errors to its standard
/// output.
#[cfg(unix)]
fn plan(targets: &str, base: &str, minutes: &str) -> (Option<i32>, String, String) {
    plan_with(targets, base, minutes, 0)
}

/// The same for a run that ends with so many minutes for a prune.
#[cfg(unix)]
fn plan_with(
    targets: &str,
    base: &str,
    minutes: &str,
    prune: u32,
) -> (Option<i32>, String, String) {
    const CARGO: &str = "cargo() {
  case \"$*\" in
    '--locked xtask fuzz --list') printf 't%02d\\n' $(seq 39) ;;
    '--locked xtask fuzz --touched --base abc123') printf 't07\\nt12\\n' ;;
    '--locked xtask fuzz --touched --base def456') ;;
    *) echo \"no stand-in for cargo $*\"; return 2 ;;
  esac
}";
    let scratch = crate::repo::mem::ScratchGit::new("fuzz-plan");
    scratch.write("README.md", "");
    scratch.commit("base");
    let output = super::bash_step_of(FUZZ, "plan", "id: plan\n", CARGO)
        .current_dir(scratch.path())
        .env("GITHUB_STEP_SUMMARY", "summary")
        .env("TARGETS", targets)
        .env("BASE", base)
        .env("MINUTES", minutes)
        .env("PRUNE_MINUTES", prune.to_string())
        .output()
        .unwrap();
    let read = |name| std::fs::read_to_string(scratch.path().join(name)).unwrap_or_default();
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    let said = said + &String::from_utf8_lossy(&output.stderr);
    (output.status.code(), read("outputs"), read("summary") + &said)
}

#[cfg(unix)]
#[test]
fn an_hour_of_targets_goes_to_each_runner() {
    // The targets, the minutes, those for a prune, how many targets go to each runner, and how many
    // rounds of four at once it may have to run.
    let cases = [
        ("every", "10", 15, vec![24, 15], 6),
        ("every", "60", 15, vec![4, 4, 4, 4, 4, 4, 4, 4, 4, 3], 1),
        ("every", "45", 0, vec![4, 4, 4, 4, 4, 4, 4, 4, 4, 3], 1),
        ("every", "30", 0, vec![8, 8, 8, 8, 7], 2),
        ("every", "1", 0, vec![39], 60),
        ("t02  t01\nt02", "300", 0, vec![2], 1),
        ("touched", "10", 0, vec![2], 6),
    ];
    for (targets, minutes, prune, sizes, rounds) in cases {
        let (code, outputs, said) = plan_with(targets, "abc123", minutes, prune);
        assert_eq!(code, Some(0), "{targets} for {minutes}: {said}");
        let output = |name: &str| outputs.lines().find_map(|line| line.strip_prefix(name)).unwrap();
        // A target may end as late as xtask lets it, and the last round start as late as that.
        let late = crate::fuzz::BUILD_MINUTES * if rounds > 1 { 2 } else { 1 };
        let xtask = rounds * minutes.parse::<u32>().unwrap() + late;
        let limit: u32 = output("timeout=").parse().unwrap();
        let ends = xtask + prune + 10;
        assert_eq!(limit, ends, "{targets} for {minutes}: xtask ends first, with a report");
        assert!(limit < 360, "GitHub stops a job after six hours");
        let commit = output("commit=");
        assert!(commit.len() == 40 && said.contains(commit), "{outputs}");
        let parts: Vec<serde_json::Value> = serde_json::from_str(output("parts=")).unwrap();
        let names = |part: &serde_json::Value| -> Vec<String> {
            part["targets"].as_str().unwrap().split(' ').map(str::to_owned).collect()
        };
        let found: Vec<usize> = parts.iter().map(|part| names(part).len()).collect();
        assert_eq!(found, sizes, "{targets} for {minutes}: {outputs}");
        assert!(parts.iter().zip(1..).all(|(part, n)| part["part"] == n), "numbered: {outputs}");
        let all: Vec<String> = parts.iter().flat_map(names).collect();
        let expected: Vec<String> = match targets {
            "every" => (1..=39).map(|n| format!("t{n:02}")).collect(),
            "touched" => vec!["t07".to_owned(), "t12".to_owned()],
            _ => vec!["t01".to_owned(), "t02".to_owned()],
        };
        assert_eq!(all, expected, "each target once");
    }
}

#[cfg(unix)]
#[test]
fn a_change_that_touches_no_target_passes_and_says_so() {
    let (code, outputs, said) = plan("touched", "def456", "10");
    assert_eq!(code, Some(0), "{said}");
    assert!(outputs.contains("parts=[]\n"), "no runner starts: {outputs}");
    assert!(said.contains("touches no fuzz target that reads its input, so nothing"), "{said}");
}

#[cfg(unix)]
#[test]
fn a_wrong_target_or_time_fails_before_a_runner_starts() {
    for minutes in ["", "0", "301", "1000", "07", "ten", "1e2", "-5", " 5", "5 "] {
        let (code, outputs, said) = plan("every", "", minutes);
        assert_eq!((code, outputs.as_str()), (Some(1), ""), "`{minutes}` minutes: {said}");
        assert!(said.contains("not a whole number from 1 to 300"), "`{minutes}`: {said}");
    }
    for (targets, problem) in [
        ("", "Name at least one fuzz target"),
        (" \n ", "Name at least one fuzz target"),
        ("t01 t1 every", "Not in `cargo xtask fuzz --list`: every t1\n"),
        ("t0", "Not in `cargo xtask fuzz --list`: t0\n"),
        ("--build", "Not in `cargo xtask fuzz --list`: --build\n"),
        ("t0?", "Not in `cargo xtask fuzz --list`: t0?\n"),
    ] {
        let (code, outputs, said) = plan(targets, "", "10");
        assert_eq!((code, outputs.as_str()), (Some(1), ""), "`{targets}`: {said}");
        assert!(said.contains(problem), "`{targets}`: {said}");
    }
    // A failed listing is not an empty one, and says why it failed.
    let (code, outputs, said) = plan("touched", "no-such-commit", "10");
    assert_eq!((code, outputs.as_str()), (Some(2), ""), "{said}");
    assert!(said.contains("xtask fuzz --touched --base no-such-commit\n"), "{said}");
}

/// The step that fuzzes passes the targets and minutes on, keeps the exit code, and prints
/// nothing of a run where GitHub would follow a command in it.
#[cfg(unix)]
#[test]
fn a_run_cannot_give_github_commands() {
    const CARGO: &str = "cargo() { echo \"cargo $*\"; echo '::error::from an input'; return 7; }";
    let output = super::bash_step_of(FUZZ, "fuzz", "id: fuzz\n", CARGO)
        .env("TARGETS", "hud_line sim")
        .env("MINUTES", "10")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(7), "the run's own exit code");
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let token = lines[0].strip_prefix("::stop-commands::").unwrap();
    assert!(token.len() >= 32, "one that an input cannot guess: {text}");
    let run = "cargo --locked xtask fuzz hud_line sim --minutes 10";
    let end = format!("::{token}::");
    assert_eq!(lines[1..], [run, "::error::from an input", &end], "{text}");
}

#[cfg(unix)]
#[test]
fn the_page_of_a_run_shows_its_report_or_where_its_logs_are() {
    for (report, shown) in [
        (Some("Fuzzed 2 targets\n"), "Fuzzed 2 targets\n"),
        (None, "their logs and failing inputs in the artifact `fuzz-2`.\n"),
    ] {
        let scratch = crate::repo::mem::ScratchGit::new("fuzz-page");
        if let Some(report) = report {
            scratch.write(&format!("fuzz/{}", crate::fuzz::REPORT), report);
        }
        let output = super::bash_step_of(FUZZ, "fuzz", "ARTIFACT: ", "")
            .current_dir(scratch.path())
            .env("GITHUB_STEP_SUMMARY", "summary")
            .env("ARTIFACT", "fuzz-2")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let page = std::fs::read_to_string(scratch.path().join("summary")).unwrap();
        assert!(page.ends_with(shown), "{page}");
    }
}
