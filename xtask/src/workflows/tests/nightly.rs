//! `nightly.yml` and `weekly.yml`, the lanes of BUILD.md section 4.6 that nobody waits for. What
//! they run shows on GitHub only the next morning or on Sunday, so the names they take from
//! elsewhere are held to them here, and the one script that decides something is run with a
//! stand-in cargo.

use super::long::granted;
use super::{CI, job, jobs, position, steps, try_position};

const NIGHTLY: &str = include_str!("../../../../.github/workflows/nightly.yml");
pub(super) const WEEKLY: &str = include_str!("../../../../.github/workflows/weekly.yml");

/// Both, by the name of the command that reports on each.
const LANES: [(&str, &str); 2] = [("nightly-report", NIGHTLY), ("weekly-report", WEEKLY)];

/// A file of the repository.
fn read(path: &str) -> String {
    std::fs::read_to_string(crate::repo_root().join(path)).unwrap()
}

#[test]
fn they_run_at_their_time_and_by_hand_without_a_cache() {
    for (lane, workflow) in LANES {
        let triggers = workflow.lines().skip_while(|line| *line != "on:");
        let triggers: Vec<&str> = triggers.take_while(|line| !line.is_empty()).collect();
        assert!(triggers.contains(&"  workflow_dispatch:"), "{triggers:#?}");
        let times: Vec<&&str> = triggers.iter().filter(|line| line.contains("- cron: ")).collect();
        let day = if lane == "weekly-report" { " * * 0\"" } else { " * * *\"" };
        assert!(times.len() == 1 && times[0].ends_with(day), "{triggers:#?}");
        // What two of them at once say of the same failure would be told of twice.
        let name = lane.trim_end_matches("-report");
        let one_by_one = format!("\nconcurrency:\n  group: {name}-${{{{ github.ref }}}}\n\n");
        assert!(workflow.contains(&one_by_one), "{one_by_one}");
        // Each job builds everything, which finds a build that only a cache kept working.
        assert!(workflow.contains("\ncache-mode: none\n") && !workflow.contains("rust-cache@"));
        // Windows would run the scripts in PowerShell.
        assert!(workflow.contains("\ndefaults:\n  run:\n    shell: bash\n"));
    }
}

#[test]
fn only_a_report_may_write_and_nothing_is_built_beside_a_token() {
    for (_, workflow) in LANES {
        a_lane_is_careful_with_its_tokens(workflow);
    }
}

fn a_lane_is_careful_with_its_tokens(workflow: &str) {
    assert!(!workflow.contains("continue-on-error"), "a failure would pass");
    assert!(workflow.contains("\npermissions: {}\n"), "no token beyond what each job names");
    assert!(!workflow.contains("secrets."), "no job needs one");
    let mut tokens = workflow.matches("github.token").count();
    for name in jobs(workflow) {
        let job = job(workflow, name);
        let wanted: &[&str] = match name {
            "report" => &["actions: read", "contents: read", "issues: write"],
            "fuzz" | "plan" | "mutants" => &["actions: read", "contents: read"],
            _ => &["contents: read"],
        };
        assert_eq!(granted(&job), wanted, "{name}");
        let steps = steps(&job);
        // A build script could read it: only a step before any code of the commit is there has
        // one, and the report's last, for which xtask has been built.
        let token = "GH_TOKEN: ${{ github.token }}\n";
        let with: Vec<usize> =
            (0..steps.len()).filter(|at| steps[*at].contains("github.token")).collect();
        match name {
            "report" => {
                assert_eq!(with, [position(&steps, &[token])], "{steps:#?}");
                assert_eq!(with, [steps.len() - 1], "{steps:#?}");
                position(&steps, &["\ncargo --locked xtask help > /dev/null\n"]);
            }
            _ => assert!(with.iter().all(|at| *at == 0), "{name}: {steps:#?}"),
        }
        tokens -= with.len();
        for step in steps {
            if step.contains("actions/checkout@") {
                assert!(step.contains("persist-credentials: false\n"), "{name}: {step}");
            }
            let script = step.split_once("run: ").map_or("", |(_, script)| script);
            assert!(!script.contains("${{"), "a template in a script of {name}: {script}");
        }
    }
    assert_eq!(tokens, 0, "one for a whole job, or for all of them");
}

#[test]
fn a_report_hears_of_every_part_whatever_became_of_it() {
    for (command, workflow) in LANES {
        let report = job(workflow, "report");
        let needs = report.iter().find_map(|line| line.trim().strip_prefix("needs: ["));
        let needs = needs.unwrap_or_default().trim_end_matches(']');
        let parts = jobs(workflow).into_iter().filter(|name| *name != "report");
        let parts: Vec<&str> = parts.collect();
        assert_eq!(needs, parts.join(", "));
        let condition = "if: ${{ !cancelled() && github.ref == 'refs/heads/main' }}";
        assert!(report.iter().any(|line| line.trim() == condition), "`{condition}`: {report:#?}");
        let report = steps(&report);
        let command = format!(
            "\ncargo --locked xtask {command} --repo \"$GITHUB_REPOSITORY\" \
             --run \"$GITHUB_RUN_ID\""
        );
        assert!(report[report.len() - 1].contains(&command), "{report:#?}");
        // It knows a job's part by the first word of its name. A plan is a part of what it plans.
        for name in &parts {
            let job = job(workflow, name);
            let title = job.iter().find_map(|line| line.strip_prefix("    name: ")).unwrap();
            let part = title.split(' ').next().unwrap();
            assert!(part == *name || *name == "plan" && parts.contains(&part), "{title}");
        }
    }
}

/// A test that fails now and then is found by repeating it, and one that is broken by the first
/// run, which also searches further than a pull request does.
#[test]
fn the_tests_run_once_and_then_again_and_again_on_every_system() {
    let job = job(NIGHTLY, "tests");
    for line in [
        "fail-fast: false # what fails on one system says nothing about the others",
        "- { runner: ubuntu-latest, at_once: 8 }",
        "- { runner: windows-latest, at_once: 8 }",
        "- { runner: macos-15, at_once: 6 }",
        "runs-on: ${{ matrix.runner }}",
    ] {
        assert!(job.iter().any(|found| found.trim() == line), "`{line}` in {job:#?}");
    }
    let steps = steps(&job);
    let native = position(&steps, &["xtask fetch-native --print-env >> \"$GITHUB_ENV\"\n"]);
    let run = "cargo nextest run --workspace --locked --profile nightly";
    let once = position(&steps, &["id: once\n", &format!("run: {run}\n")]);
    let options = "--stress-duration \"${MINUTES}m\" --test-threads \"$AT_ONCE\"";
    let again = position(&steps, &[&format!("\n{run} \\\n{options}")]);
    assert!(native < once && once < again, "{steps:#?}");
    let condition = "\nif: ${{ !cancelled() && steps.once.outcome != 'skipped' }}\n";
    assert!(steps[again].contains(condition), "{}", steps[again]);
    assert!(steps[again].contains("\nAT_ONCE: ${{ matrix.at_once }}\n"), "{}", steps[again]);

    let nextest = read(".config/nextest.toml");
    let profile = "\n[profile.nightly]\nretries = 2\nflaky-result = \"fail\"\nfail-fast = false\n";
    assert!(nextest.contains(profile), "one that passes when it is tried again fails the run");
    let exhaustive = read("crates/eileen-sim/src/exhaustive.rs");
    let number = |text: &str, before: &str| -> u8 {
        let (_, number) = text.split_once(before).unwrap();
        number.split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap()
    };
    assert!(exhaustive.contains("pub const DEPTH_ENV: &str = \"EILEEN_EXHAUSTIVE_DEPTH\";"));
    let depth = number(&steps[once], "\nEILEEN_EXHAUSTIVE_DEPTH: ");
    assert!(depth >= number(&exhaustive, "pub const NIGHTLY_DEPTH: u8 = "), "{depth}");
}

/// If the filter matched nothing, `not (...)` would leave nothing out.
#[test]
fn what_is_not_repeated_is_still_called_that() {
    let step = "SAME_EACH_TIME: package(eileen-sim) | (package(eileen-audio) & test(/^aec::/))\n";
    let steps = steps(&job(NIGHTLY, "tests"));
    let step = &steps[position(&steps, &[step])];
    assert!(step.contains("\n-E \"not ($SAME_EACH_TIME)\"\n"), "{step}");
    assert!(read("crates/eileen-sim/Cargo.toml").contains("\nname = \"eileen-sim\"\n"));
    assert!(read("crates/eileen-audio/src/lib.rs").contains("\nmod aec;\n"));
}

#[test]
fn seeds_run_for_30_minutes_and_each_fuzz_target_for_20() {
    for (name, minutes, more) in
        [("simulator", 30, &[][..]), ("fuzz", 20, &["targets: every", "keep: true"])]
    {
        let call = job(NIGHTLY, name);
        let (file, minutes) = (format!("{name}.yml"), format!("minutes: \"{minutes}\""));
        let uses = format!("uses: $/.github/workflows/{file}");
        for line in [uses.as_str(), &minutes].iter().chain(more) {
            assert!(call.iter().any(|found| found.trim() == *line), "`{line}` in {call:#?}");
        }
        assert!(!call.iter().any(|line| line.contains("ref:")), "main as it is: {call:#?}");
    }
}

#[test]
fn cargo_deny_is_the_pull_request_lanes_and_sees_every_feature() {
    let tool = |workflow: &str, name| {
        let steps = steps(&job(workflow, name));
        let step = steps[position(&steps, &["cargo-deny@"])].clone();
        let version = step.split_once("cargo-deny@").unwrap().1;
        version.split([',', '\n']).next().unwrap().to_owned()
    };
    assert_eq!(tool(NIGHTLY, "deny"), tool(CI, "hygiene"));
    let steps = steps(&job(NIGHTLY, "deny"));
    assert!(try_position(&steps, &["run: cargo deny --locked --all-features check\n"]).is_some());
}

/// Runs the loom step with this stand-in for cargo, and returns its exit code and what it said.
#[cfg(unix)]
fn loom(cargo: &str) -> (Option<i32>, String) {
    let scratch = crate::repo::mem::ScratchGit::new("nightly-loom");
    let label = "LOOM_LOG: loom::model=info\n";
    let setup = format!("cargo() {{ {cargo}; }}");
    let output = super::bash_step_of(NIGHTLY, "loom", label, &setup)
        .env("RUNNER_TEMP", scratch.path())
        .output()
        .unwrap();
    (output.status.code(), String::from_utf8(output.stdout).unwrap())
}

#[cfg(unix)]
#[test]
fn loom_reaches_this_repositorys_crates_and_only_them() {
    // Cargo runs the wrapper with the compiler and its arguments, here one that prints each.
    let (code, said) = loom(
        "\"$RUSTC_WORKSPACE_WRAPPER\" printf '<%s>' --test 'a b'; echo \"$RUSTFLAGS\"; \
         echo \"$*\"; echo 'Completed in 64 iterations'",
    );
    assert_eq!(code, Some(0), "{said}");
    let command = "nextest run --locked -p eileen-audio --lib --success-output immediate \
                   ring::concurrency";
    assert_eq!(
        said,
        format!("<--test><a b><--cfg><loom>\n{command}\nCompleted in 64 iterations\n")
    );
    let tests = read("crates/eileen-audio/src/ring.rs");
    assert!(tests.contains("\nmod concurrency;\n"), "nextest fails when no test matches");
}

#[cfg(unix)]
#[test]
fn tests_that_loom_did_not_run_fail_the_job() {
    let (code, said) = loom("echo '4 tests run: 4 passed'");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("::error::The tests ran without loom"), "{said}");
    let (code, said) = loom("echo 'Completed in 64 iterations'; return 100");
    assert_eq!(code, Some(100), "a test that failed: {said}");
}

/// The job that waits for the others always ends last, so the weekly report passes over it.
#[test]
fn the_weekly_report_knows_the_job_that_waits_for_the_others() {
    let [always, on_a_draft] = crate::weekly::WAITS;
    assert!(jobs(CI).contains(&always), "{always}");
    assert!(CI.contains(&format!("\n              check={on_a_draft}\n")), "{on_a_draft}");
}
