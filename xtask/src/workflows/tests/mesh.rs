//! Run the Ubuntu lane's shell steps with fixture inputs. No model, network or import is needed.

use super::{CI, bash_step, has_key, job, job_text, position, steps};
use crate::repo::mem::ScratchGit;

#[test]
fn the_jobs_use_the_lane_decisions() {
    let plan = job_text("plan");
    let plan_steps = steps(&job(CI, "plan"));
    for id in ["id: every", "id: outside"] {
        let filter = &plan_steps[position(&plan_steps, &[id])];
        assert!(!has_key(filter, "if:"), "both events need the filter: {filter}");
    }
    for key in ["rust", "mesh", "mesh_only"] {
        let output = format!("{key}: ${{{{ steps.classes.outputs.{key} }}}}");
        assert!(plan.lines().any(|line| line.trim() == output), "plan publishes {output}");
    }
    for (key, input) in [
        ("EVENT_NAME", "github.event_name"),
        ("CHANGED_FILES", "github.event.pull_request.changed_files"),
        ("EVERY_CLASS", "steps.every.outputs.every_class"),
        ("MESH", "steps.every.outputs.mesh"),
        ("NOT_MESH", "steps.outside.outputs.not_mesh"),
        ("NOT_DOCS", "steps.outside.outputs.not_docs"),
        ("NOT_SCENARIOS", "steps.outside.outputs.not_scenarios"),
    ] {
        let binding = format!("{key}: ${{{{ {input} }}}}");
        assert!(plan.lines().any(|line| line.trim() == binding), "plan reads {binding}");
    }
    for name in
        ["logic-linux", "logic-linux-2404", "logic-macos", "windows-clippy", "windows-test", "mesh"]
    {
        let flag = if name == "mesh" { "mesh" } else { "rust" };
        let condition = format!("if: needs.plan.outputs.{flag} == 'true'");
        assert!(job(CI, name).iter().any(|line| line.trim() == condition), "{name}: {condition}");
    }
}

#[test]
fn all_green_rejects_a_failed_or_cancelled_mesh_lane() {
    let aggregate = job_text("all-green");
    assert!(aggregate.contains("if: always()"), "evaluate failed and cancelled jobs");
    assert!(aggregate.contains("NEEDS_JSON: ${{ toJSON(needs) }}"), "use all results");
    let needs = aggregate.lines().find_map(|line| line.trim().strip_prefix("needs: [")).unwrap();
    assert!(needs.trim_end_matches(']').split(", ").any(|name| name == "mesh"), "{needs}");
    for (result, code) in [("success", 0), ("skipped", 0), ("failure", 1), ("cancelled", 1)] {
        let needs = serde_json::json!({"plan": {"result": "success"}, "mesh": {"result": result}});
        let output = bash_step("all-green", "NEEDS_JSON:", "")
            .env("NEEDS_JSON", needs.to_string())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{result}: {output:?}");
    }
}

#[test]
fn only_an_absent_subtree_skips_the_checks() {
    let lane = steps(&job(CI, "mesh"));
    let import = position(&lane, &["id: import"]);
    for step in &lane[import + 1..] {
        assert!(step.contains("if: steps.import.outputs.present == 'true'\n"), "{step}");
        assert!(!has_key(step, "continue-on-error:"), "a failure must block: {step}");
    }
    let repo = ScratchGit::new("mesh-import");
    let detect = || {
        repo.write("outputs", "");
        let output = bash_step("mesh", "id: import", "").current_dir(repo.path()).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        std::fs::read_to_string(repo.path().join("outputs")).unwrap()
    };
    assert!(detect().is_empty(), "bootstrap without Mesh");
    repo.write("mesh/README.md", "");
    assert_eq!(detect().trim(), "present=true", "even a partial import requires the checks");
}

#[test]
fn mesh_requires_the_license_script() {
    let repo = ScratchGit::new("mesh-licenses");
    let script = "mesh/eileen/license-check.mjs";
    let check = || {
        bash_step("mesh", "Check npm dependency licenses", r#"node() { bash "$1"; }"#)
            .current_dir(repo.path())
            .output()
            .unwrap()
    };
    assert!(!check().status.success(), "a missing script must fail");
    repo.write(script, "exit 1");
    assert_eq!(check().status.code(), Some(1), "a rejected dependency must fail");
    repo.write(script, "exit 0");
    assert!(check().status.success(), "the lane accepts a passing script");
}

#[test]
fn mesh_requires_the_host_selector() {
    let repo = ScratchGit::new("mesh-hosts");
    for (code, message) in [
        (0, "passed"),
        (1, "bad host"),
        (2, "xtask: lint-repo does not take `--check`"),
        (2, "xtask: unknown check `mesh-hosts`"),
    ] {
        let cargo = r#"cargo() {
            test "$*" = "xtask lint-repo --check mesh-hosts" || return 99
            echo "$MESSAGE"
            return "$CODE"
        }"#;
        let output = bash_step("mesh", "Check Mesh hosts", cargo)
            .current_dir(repo.path())
            .env("RUNNER_TEMP", repo.path())
            .env("CODE", code.to_string())
            .env("MESSAGE", message)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{message}: {output:?}");
    }
}

#[test]
fn the_retained_packages_run_their_own_tests() {
    let repo = ScratchGit::new("mesh-packages");
    let packages = [
        "cli",
        "companions",
        "provider/reference-provider",
        "provider/example-provider",
        "provider/e2e",
    ];
    for package in packages {
        repo.write(&format!("mesh/{package}/package.json"), r#"{"scripts":{"test":"fixture"}}"#);
        repo.write(&format!("mesh/{package}/package-lock.json"), "{}");
    }
    repo.write("mesh/store/tools/local-ai/package.json", r#"{"scripts":{"test":"fixture"}}"#);
    repo.write("mesh/store/tools/no-tests/package.json", "{}");
    repo.write("mesh/cli/evals/example/repo/package.json", r#"{"scripts":{"test":"fixture"}}"#);
    let run = |fail: &str| {
        let npm = r#"npm() {
            echo "${PWD#"$ROOT/mesh/"} $*"
            test "${PWD#"$ROOT/mesh/"} $1" != "$FAIL"
        }"#;
        bash_step("mesh", "Test the retained Node packages", npm)
            .current_dir(repo.path())
            // Bash starts from the physical working folder, and on macOS the temporary
            // folder's `/var` is a link to `/private/var`.
            .env("ROOT", repo.path().canonicalize().unwrap())
            .env("FAIL", fail)
            .output()
            .unwrap()
    };
    let output = run("");
    assert!(output.status.success(), "{output:?}");
    let log = String::from_utf8(output.stdout).unwrap();
    let at =
        |command: &str| log.find(command).unwrap_or_else(|| panic!("missing {command}: {log}"));
    for package in packages {
        let install = at(&format!("{package} ci"));
        let test = at(&format!("{package} test"));
        assert!(install < test, "install before testing {package}: {log}");
    }
    assert!(log.contains("store/tools/local-ai test"), "{log}");
    assert!(!log.contains("store/tools/local-ai ci"), "there is no lockfile: {log}");
    assert!(!log.contains("no-tests") && !log.contains("cli/evals"), "{log}");
    assert!(at("cli ci") < at("companions ci"), "{log}");
    assert!(at("companions run build") < at("companions run test:bundle"), "{log}");
    for fail in ["cli ci", "companions test", "provider/example-provider test"] {
        assert!(!run(fail).status.success(), "a failure in {fail} must fail the lane");
    }
}
