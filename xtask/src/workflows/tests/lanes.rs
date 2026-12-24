//! The `plan` job's decision reaches every Rust lane, and `all-green` blocks a merge on a lane
//! that failed or was cancelled.

use super::{CI, bash_step, job, job_text, position, steps};

/// The jobs that build and test the workspace.
const RUST_LANES: [&str; 4] = ["logic-linux", "logic-macos", "windows-clippy", "windows-test"];

#[test]
fn the_jobs_use_the_lane_decisions() {
    let plan = job_text("plan");
    let plan_steps = steps(&job(CI, "plan"));
    for id in ["id: every", "id: outside"] {
        let filter = &plan_steps[position(&plan_steps, &[id])];
        let condition = "if: github.event_name == 'pull_request'\n";
        assert!(filter.contains(condition), "a push runs every lane, so no filter: {filter}");
    }
    let output = "rust: ${{ steps.classes.outputs.rust }}";
    assert!(plan.lines().any(|line| line.trim() == output), "plan publishes {output}");
    for (key, input) in [
        ("EVENT_NAME", "github.event_name"),
        ("CHANGED_FILES", "github.event.pull_request.changed_files"),
        ("EVERY_CLASS", "steps.every.outputs.every_class"),
        ("NOT_DOCS", "steps.outside.outputs.not_docs"),
        ("NOT_SCENARIOS", "steps.outside.outputs.not_scenarios"),
    ] {
        let binding = format!("{key}: ${{{{ {input} }}}}");
        assert!(plan.lines().any(|line| line.trim() == binding), "plan reads {binding}");
    }
    let condition = "if: needs.plan.outputs.rust == 'true'";
    for name in RUST_LANES {
        assert!(job(CI, name).iter().any(|line| line.trim() == condition), "{name}: {condition}");
    }
}

#[test]
fn all_green_rejects_a_failed_or_cancelled_lane() {
    let aggregate = job_text("all-green");
    assert!(aggregate.contains("if: always()"), "evaluate failed and cancelled jobs");
    assert!(aggregate.contains("NEEDS_JSON: ${{ toJSON(needs) }}"), "use all results");
    let needs = aggregate.lines().find_map(|line| line.trim().strip_prefix("needs: [")).unwrap();
    let needs: Vec<&str> = needs.trim_end_matches(']').split(", ").collect();
    for name in ["plan", "hygiene"].into_iter().chain(RUST_LANES) {
        assert!(needs.contains(&name), "all-green needs {name}: {needs:?}");
    }
    for (result, code) in [("success", 0), ("skipped", 0), ("failure", 1), ("cancelled", 1)] {
        let needs =
            serde_json::json!({"plan": {"result": "success"}, "logic-linux": {"result": result}});
        let output = bash_step("all-green", "NEEDS_JSON:", "")
            .env("NEEDS_JSON", needs.to_string())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{result}: {output:?}");
    }
}
