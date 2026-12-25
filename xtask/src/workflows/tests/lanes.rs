//! The `plan` job's decision reaches every Rust lane, `all-green` blocks a merge on a lane that
//! failed or was cancelled, and a draft waits for the macOS lane without passing for a pull request
//! that has been tested there.

use super::{CI, bash_step, job, job_text, jobs, position, steps};
use crate::repo::mem::ScratchGit;

/// The jobs that build and test the workspace.
const RUST_LANES: [&str; 4] = ["logic-linux", "logic-macos", "windows-clippy", "windows-test"];
/// The condition of the lanes that run on every pull request that changes code.
const CODE: &str = "needs.plan.outputs.rust == 'true'";

#[test]
fn the_jobs_use_the_lane_decisions() {
    let plan = job_text("plan");
    let plan_steps = steps(&job(CI, "plan"));
    for id in ["id: every", "id: outside"] {
        let filter = &plan_steps[position(&plan_steps, &[id])];
        let condition = "if: github.event_name == 'pull_request'\n";
        assert!(filter.contains(condition), "a push runs every lane, so no filter: {filter}");
    }
    for output in ["rust", "macos", "check"] {
        let output = format!("{output}: ${{{{ steps.lanes.outputs.{output} }}}}");
        assert!(plan.lines().any(|line| line.trim() == output), "plan publishes {output}");
    }
    for (key, input) in [
        ("EVENT_NAME", "github.event_name"),
        ("CHANGED_FILES", "github.event.pull_request.changed_files"),
        ("EVERY_CLASS", "steps.every.outputs.every_class"),
        ("NOT_DOCS", "steps.outside.outputs.not_docs"),
        ("NOT_SCENARIOS", "steps.outside.outputs.not_scenarios"),
        ("RUST", "steps.classes.outputs.rust"),
        ("EVENT_ACTION", "github.event.action"),
        ("GH_TOKEN", "github.token"),
    ] {
        let binding = format!("{key}: ${{{{ {input} }}}}");
        assert!(plan.lines().any(|line| line.trim() == binding), "plan reads {binding}");
    }
    let asks = "repos/${{ github.repository }}";
    for asked in [
        format!("PULL: {asks}/pulls/${{{{ github.event.pull_request.number }}}}"),
        format!(
            "CHECKS: {asks}/commits/${{{{ github.event.pull_request.head.sha }}}}/check-runs\
             ?per_page=100"
        ),
        "checks: read # `lanes` asks what has passed on the commit".to_owned(),
    ] {
        assert!(plan.lines().any(|line| line.trim() == asked), "plan asks GitHub: {asked}");
    }
    for name in RUST_LANES {
        let code = CODE.replace("rust", if name == "logic-macos" { "macos" } else { "rust" });
        let condition = format!("if: {code}");
        assert!(job(CI, name).iter().any(|line| line.trim() == condition), "{name}: {condition}");
    }
}

/// A stand-in for `gh api <path> --jq <filter>` that answers with the pull request and the checks
/// a test gives, through the step's own filters.
const GH: &str = r#"gh() {
  case "$1 $3 $2" in
    "api --jq repos/o/r/pulls/7") body="$PULL_NOW" ;;
    "api --jq repos/o/r/commits/abc/check-runs?per_page=100") body="$CHECKS_NOW" ;;
    *) echo "no stand-in for gh $*" >&2; return 2 ;;
  esac
  if [ -z "$body" ]; then echo "HTTP 503" >&2; return 1; fi
  jq -r "$4" <<< "$body"
}"#;

/// What `plan` asks for when it decides what waits.
#[derive(Clone, Copy)]
struct Asked<'a> {
    rust: &'a str,
    event: &'a str,
    action: &'a str,
    queue_draft: &'a str,
    /// GitHub's answers, or nothing when it gives none.
    pull: &'a str,
    checks: &'a str,
}

const DRAFT: &str = r#"{"draft": true, "labels": [{"name": "automerge"}]}"#;
const READY: &str = r#"{"draft": false, "labels": [{"name": "automerge"}]}"#;

const PUSHED: Asked<'_> = Asked {
    rust: "true",
    event: "pull_request",
    action: "synchronize",
    queue_draft: "false",
    pull: READY,
    checks: "",
};

/// Whether the Rust lanes run, whether the macOS lane does, and the name of the last check.
fn decided(asked: Asked<'_>) -> String {
    let scratch = ScratchGit::new("lanes");
    let output = bash_step("plan", "id: lanes\n", GH)
        .current_dir(scratch.path())
        .env("RUST", asked.rust)
        .env("EVENT_NAME", asked.event)
        .env("EVENT_ACTION", asked.action)
        .env("QUEUE_DRAFT", asked.queue_draft)
        .env("PULL", "repos/o/r/pulls/7")
        .env("CHECKS", "repos/o/r/commits/abc/check-runs?per_page=100")
        .env("PULL_NOW", asked.pull)
        .env("CHECKS_NOW", asked.checks)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let outputs = std::fs::read_to_string(scratch.path().join("outputs")).unwrap();
    let value = |name: &str| outputs.lines().find_map(|line| line.strip_prefix(name)).unwrap();
    [value("rust="), value("macos="), value("check=")].join(" ")
}

#[test]
fn a_draft_waits_for_the_macos_lane() {
    let labelled = r#"{"draft": true, "labels": [{"name": "amendment"}, {"name": "macos"}]}"#;
    let everything = "true true all-green";
    let no_code = Asked { rust: "false", pull: DRAFT, ..PUSHED };
    let queued = Asked { queue_draft: "true", pull: DRAFT, ..PUSHED };
    for (case, asked, runs) in [
        ("a draft", Asked { pull: DRAFT, ..PUSHED }, "true false draft-green"),
        ("a draft with the label", Asked { pull: labelled, ..PUSHED }, everything),
        ("a pull request that is ready", PUSHED, everything),
        ("a draft that changes no code", no_code, "false false all-green"),
        ("the merge queue's draft", queued, everything),
        ("a push to main", Asked { event: "push", action: "", pull: "", ..PUSHED }, everything),
        ("no answer from GitHub", Asked { pull: "", ..PUSHED }, everything),
    ] {
        assert_eq!(decided(asked), runs, "{case}");
    }
}

/// The check runs GitHub gives for a commit: each a name, its conclusion and when it started.
fn checks(runs: &[(&str, &str, u32)]) -> String {
    let runs: Vec<_> = runs
        .iter()
        .map(|(name, conclusion, at)| {
            serde_json::json!({
                "name": name,
                "app": {"slug": "github-actions"},
                "conclusion": conclusion,
                "started_at": format!("2026-12-24T22:{at:02}:00Z"),
            })
        })
        .collect();
    serde_json::json!({ "check_runs": runs }).to_string()
}

#[test]
fn a_draft_that_is_ready_runs_what_has_not_passed_on_its_commit() {
    let lanes: Vec<&str> = jobs(CI)
        .into_iter()
        .filter(|name| job(CI, name).iter().any(|line| line.contains(CODE)))
        .collect();
    assert!(lanes.contains(&"fuzz-build") && lanes.len() >= 4, "{lanes:?}");
    let ready = |runs: &[(&str, &str, u32)]| {
        decided(Asked { action: "ready_for_review", checks: &checks(runs), ..PUSHED })
    };
    let passed: Vec<_> = lanes.iter().map(|name| (*name, "success", 10)).collect();
    assert_eq!(ready(&passed), "false true all-green", "the macOS lane alone");
    let all = [passed.clone(), vec![("logic-macos", "success", 10)]].concat();
    assert_eq!(ready(&all), "false false all-green", "it had the label, so nothing is left");
    let left_out = lanes.iter().map(|name| (*name, "skipped", 20));
    let again: Vec<_> = all.iter().copied().chain(left_out).collect();
    assert_eq!(ready(&again), "false false all-green", "left out later, since it had passed");
    for (at, name) in lanes.iter().enumerate() {
        let mut other = passed.clone();
        other.remove(at);
        assert_eq!(ready(&other), "true true all-green", "{name} has not run");
        other.push((name, "cancelled", 10));
        assert_eq!(ready(&other), "true true all-green", "{name} was cancelled");
        let again = [passed.clone(), vec![(*name, "failure", 20)]].concat();
        assert_eq!(ready(&again), "true true all-green", "{name} failed when it ran again");
        let at_last = [passed.clone(), vec![(*name, "failure", 5)]].concat();
        assert_eq!(ready(&at_last), "false true all-green", "{name} passed when it ran again");
    }
    let other_app = checks(&all).replace("github-actions", "another-app");
    let other_app = Asked { action: "ready_for_review", checks: &other_app, ..PUSHED };
    assert_eq!(decided(other_app), "true true all-green", "only GitHub Actions' own word counts");
    let nothing = Asked { action: "ready_for_review", ..PUSHED };
    assert_eq!(decided(nothing), "true true all-green", "no answer from GitHub");
    let pushed = Asked { checks: &checks(&all), ..PUSHED };
    assert_eq!(decided(pushed), "true true all-green", "a push runs everything again");
}

/// GitHub runs at most five macOS jobs at once for the account. The runs that `main` started, most
/// of them for commits the merge queue had just tested, took a fifth of that, and every pull request
/// waited.
#[test]
fn of_mains_runs_that_wait_only_the_newest_stays() {
    let group = CI.lines().skip_while(|line| *line != "concurrency:").skip(1);
    let group: Vec<&str> = group.take_while(|line| !line.is_empty()).collect();
    assert_eq!(
        group,
        [
            "  group: ci-${{ github.event.pull_request.number || github.ref }}",
            "  cancel-in-progress: ${{ github.event_name == 'pull_request' }}",
        ],
        "one group for `main`, whose run is not ended by the next, and one for each pull request"
    );
}

/// `main` and the merge queue require a check called `all-green`. A skipped lane passes in it, so
/// a run that left one out for a draft may not have a check of that name.
#[test]
fn a_run_without_the_macos_lane_does_not_count_for_a_merge() {
    let triggers: String = CI.lines().take_while(|line| *line != "jobs:").collect();
    let types = "types: [opened, synchronize, reopened, ready_for_review]";
    assert!(triggers.contains(types), "a draft that is ready runs again: {triggers}");
    let aggregate = job_text("all-green");
    let name = "name: ${{ needs.plan.outputs.check || 'all-green' }}";
    let named = aggregate.lines().find(|line| line.trim().starts_with("name: ")).unwrap();
    assert!(
        named.trim().starts_with(name),
        "named as `plan` says, or as what is required: {named}"
    );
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
