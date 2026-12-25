//! `long.yml`, which starts the long lanes by hand or for a label on a pull request, and what the
//! workflows that run for long on somebody's commit may do (BUILD.md section 4.6).

use super::{indent_of, job, jobs, steps};

const LONG: &str = include_str!("../../../../.github/workflows/long.yml");
const FUZZ: &str = include_str!("../../../../.github/workflows/fuzz.yml");
const SIMULATOR: &str = include_str!("../../../../.github/workflows/simulator.yml");

/// What a job's token may do, without the reasons for it.
pub(super) fn granted<'a>(job: &[&'a str]) -> Vec<&'a str> {
    let granted = job.iter().skip_while(|line| **line != "    permissions:").skip(1);
    granted
        .take_while(|line| indent_of(line) > 4)
        .map(|line| line.split(" #").next().unwrap_or_default().trim())
        .collect()
}

#[test]
fn long_runs_start_from_the_actions_tab_or_a_label() {
    let triggers = LONG.lines().skip_while(|line| *line != "on:");
    let triggers: Vec<&str> = triggers.take_while(|line| !line.is_empty()).collect();
    let triggers = triggers.join("\n");
    for input in ["ref:", "fuzz_targets:", "simulator_profiles:", "minutes:"] {
        assert!(triggers.contains(&format!("      {input}\n")), "a dispatch input {input}");
    }
    assert!(triggers.contains("  pull_request:\n    types: [labeled]"), "{triggers}");
    let run = "${{ github.event.pull_request.number || github.run_id }}";
    let group = format!("\n  group: long-{run}-${{{{ github.event.label.name }}}}\n");
    assert!(LONG.contains(&group), "another label, or a second run by hand, stops none");

    // The inputs are empty for a label, and then these are the values it stands for.
    let calls: [(&str, &[&str]); 2] = [
        (
            "fuzz",
            &[
                "if: inputs.fuzz_targets || github.event.label.name == 'fuzz-10m'",
                "uses: $/.github/workflows/fuzz.yml",
                "base: ${{ github.event.pull_request.base.sha }}",
                "targets: ${{ inputs.fuzz_targets || 'touched' }}",
                "minutes: ${{ inputs.minutes || '10' }}",
            ],
        ),
        (
            "simulator",
            &[
                "if: inputs.simulator_profiles || github.event.label.name == 'sim-30m'",
                "uses: $/.github/workflows/simulator.yml",
                "profiles: ${{ inputs.simulator_profiles || 'every' }}",
                "minutes: ${{ inputs.minutes || '30' }}",
            ],
        ),
    ];
    for (name, lines) in calls {
        let call = job(LONG, name);
        let commit = "ref: ${{ github.event.pull_request.head.sha || inputs.ref }}";
        for line in lines.iter().chain([&commit]) {
            assert!(call.iter().any(|found| found.trim() == *line), "`{line}` in {call:#?}");
        }
    }
}

/// Both jobs would be skipped, and the run would pass for one that found nothing.
#[test]
fn a_run_by_hand_that_names_nothing_fails() {
    let job = job(LONG, "nothing");
    let by_hand = "github.event_name == 'workflow_dispatch'";
    let none = "!inputs.fuzz_targets && !inputs.simulator_profiles";
    let condition = format!("if: {by_hand} && {none}");
    assert!(job.iter().any(|line| line.trim() == condition), "`{condition}` in {job:#?}");
    let steps = steps(&job);
    assert_eq!(steps.len(), 1, "{steps:#?}");
    assert!(steps[0].trim_end().ends_with("\nexit 1"), "{steps:#?}");
}

#[test]
fn no_job_hides_a_failure_or_has_more_than_a_read_only_token() {
    for workflow in [FUZZ, SIMULATOR] {
        assert!(workflow.contains("\ncache-mode: none\n"), "nor a cache that `main` restores");
        // Windows would run the scripts in PowerShell.
        assert!(workflow.contains("\ndefaults:\n  run:\n    shell: bash\n"), "{workflow}");
    }
    for workflow in [LONG, FUZZ, SIMULATOR] {
        assert!(!workflow.contains("continue-on-error"), "a failure would pass: {workflow}");
        assert!(workflow.contains("\npermissions: {}\n"), "no token beyond what each job names");
        assert!(!jobs(workflow).is_empty(), "{workflow}");
        for name in jobs(workflow) {
            let job = job(workflow, name);
            // The fuzz corpus is an artifact.
            let wanted: &[&str] = match name {
                "corpus" => &["actions: read"],
                "fuzz" => &["actions: read", "contents: read"],
                "plan" if workflow == FUZZ => &["actions: read", "contents: read"],
                _ => &["contents: read"],
            };
            assert_eq!(granted(&job), wanted, "{name}");
            for step in steps(&job) {
                if step.contains("actions/checkout@") {
                    assert!(step.contains("persist-credentials: false\n"), "{name}: {step}");
                }
                let script = step.split_once("run: ").map_or("", |(_, script)| script);
                assert!(!script.contains("${{"), "a template in a script of {name}: {script}");
            }
        }
    }
}
