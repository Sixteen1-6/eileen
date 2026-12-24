//! `simulator.yml`, the random simulator seeds other workflows ask for (BUILD.md section 4.6). Its
//! scripts are run here with a stand-in cargo.

use super::{job, position, steps};
use crate::sim::{LOGS, REPORT, SEED_LIMIT};

const SIMULATOR: &str = include_str!("../../../../.github/workflows/simulator.yml");

/// The most minutes a profile gets on GitHub.
const MOST: u64 = 150;

#[test]
fn the_job_runs_what_it_is_given_and_keeps_what_a_failure_leaves() {
    let job = job(SIMULATOR, "seeds");
    for line in [
        "runner: [ubuntu-latest, windows-latest]",
        "runs-on: ${{ matrix.runner }}",
        "ref: ${{ inputs.ref }}",
        "PROFILES: ${{ inputs.profiles }}",
        "MINUTES: ${{ inputs.minutes }}",
        "ARTIFACT: simulator-${{ matrix.runner }}",
        "name: simulator-${{ matrix.runner }}",
    ] {
        assert!(job.iter().any(|found| found.trim() == line), "`{line}` in {job:#?}");
    }
    let steps = steps(&job);
    let page = &steps[position(&steps, &["GITHUB_STEP_SUMMARY"])];
    assert!(page.contains("if: always() && steps.seeds.outcome != 'skipped'\n"), "{page}");
    let keep = &steps[position(&steps, &["uses: actions/upload-artifact@"])];
    assert!(keep.contains("if: always() && steps.seeds.outcome != 'success'\n"), "{keep}");
    assert!(keep.contains(&format!("\n{LOGS}/\n{REPORT}\n")), "{keep}");
}

/// GitHub ends a job after six hours. On the four processors of its runners, xtask ends first and
/// leaves a report, with time for the build: this fails once there are too many profiles for that.
#[test]
fn the_longest_run_ends_before_its_time_limit() {
    let limits = "    timeout-minutes: ${{ inputs.minutes > 30 && 345 || 100 }}\n";
    assert!(SIMULATOR.contains(limits), "{limits}");
    let profiles = crate::sim::profiles(&crate::repo_root()).unwrap().len();
    let profiles = u64::try_from(profiles).unwrap();
    for (minutes, limit) in [(30, 100), (MOST, 345)] {
        let run = (profiles * minutes).div_ceil(4) + SEED_LIMIT.as_secs() / 60;
        assert!(run + 30 <= limit, "{profiles} profiles at {minutes} minutes: {run} of {limit}");
    }
}

/// The exit code and what is printed when the step gets these inputs. The stand-in cargo fails.
#[cfg(unix)]
fn run(profiles: &str, minutes: &str) -> (Option<i32>, String) {
    const CARGO: &str = "cargo() { echo \"cargo $*\"; return 7; }";
    let output = super::bash_step_of(SIMULATOR, "seeds", "id: seeds\n", CARGO)
        .env("PROFILES", profiles)
        .env("MINUTES", minutes)
        .output()
        .unwrap();
    (output.status.code(), String::from_utf8(output.stdout).unwrap())
}

#[cfg(unix)]
#[test]
fn the_profiles_and_the_minutes_reach_xtask_and_its_exit_code_the_job() {
    for (profiles, minutes, passed) in [
        ("every", "30", "30"),
        ("low-memory", "1", "1 --profile low-memory"),
        ("default  low-memory\nmany-jobs\n", "150", {
            "150 --profile default --profile low-memory --profile many-jobs"
        }),
    ] {
        let expected = format!("cargo --locked xtask sim --minutes {passed}\n");
        assert_eq!(run(profiles, minutes), (Some(7), expected), "{profiles:?}");
    }
}

/// xtask would run every profile, which nobody asked for.
#[cfg(unix)]
#[test]
fn a_list_without_a_name_is_refused() {
    for profiles in ["", "  ", "\n"] {
        let said = "::error::No profile is named; \"every\" runs all of them\n";
        assert_eq!(run(profiles, "30"), (Some(1), said.to_owned()), "{profiles:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_wrong_time_is_refused() {
    let over = (MOST + 1).to_string();
    for minutes in ["", "0", &over, "299", "1000", "07", "ten", "-5", " 5", "5 "] {
        let (code, said) = run("every", minutes);
        assert_eq!(code, Some(1), "`{minutes}` minutes: {said}");
        let problem = format!("::error::The minutes are not a whole number from 1 to {MOST}\n");
        assert_eq!(said, problem, "`{minutes}` minutes");
    }
}

#[cfg(unix)]
#[test]
fn the_page_of_a_run_shows_its_report_or_where_its_logs_are() {
    for (report, shown) in [
        (Some("Ran random seeds\n"), "Ran random seeds\n"),
        (None, "what they printed in the artifact `simulator-x`.\n"),
    ] {
        let scratch = crate::repo::mem::ScratchGit::new("sim-page");
        if let Some(report) = report {
            scratch.write(REPORT, report);
        }
        let output = super::bash_step_of(SIMULATOR, "seeds", "ARTIFACT: ", "")
            .current_dir(scratch.path())
            .env("GITHUB_STEP_SUMMARY", "summary")
            .env("ARTIFACT", "simulator-x")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let page = std::fs::read_to_string(scratch.path().join("summary")).unwrap();
        assert!(page.ends_with(shown), "{page}");
    }
}
