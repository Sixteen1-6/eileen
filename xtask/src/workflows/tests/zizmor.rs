//! Check 20's delegated half (BUILD.md section 4b.3): `hygiene` runs zizmor over the
//! repository's workflows and actions on every pull request, at the versions section 4.1 pins.
//! A finding fails the job and shows as an annotation; uploading to code scanning instead would
//! need `security-events: write`, which the workflow's read-only token does not have. Each rule
//! is shown failing alone on a fixture and holding on `ci.yml`.

use std::sync::LazyLock;

use super::{CI, indent_of, steps, try_job, try_position};

/// The plan, read once; too large for `include_str!`.
static BUILD: LazyLock<String> = LazyLock::new(|| {
    std::fs::read_to_string(crate::repo_root().join("docs/BUILD.md")).expect("docs/BUILD.md")
});

/// The `uses:` line section 4.1's list of pinned actions gives zizmor-action.
fn pinned_action() -> String {
    let (_, rest) =
        BUILD.split_once("`zizmorcore/zizmor-action` v").expect("section 4.1 pins zizmor-action");
    let (version, rest) = rest.split_once(' ').expect("a version, then the SHA");
    let sha = rest.trim_start_matches('`').split('`').next().expect("the SHA in backticks");
    format!("uses: zizmorcore/zizmor-action@{sha} # v{version}")
}

/// zizmor's version in section 4.1's tool table.
fn pinned_zizmor() -> &'static str {
    let row = BUILD
        .lines()
        .find_map(|line| line.strip_prefix("| zizmor | "))
        .expect("section 4.1's tool table has zizmor");
    row.split(',').next().expect("the version first").trim()
}

/// What keeps `workflow`'s `hygiene` job from running zizmor as check 20 needs.
fn problems(workflow: &str) -> Vec<String> {
    let Some(job) = try_job(workflow, "hygiene") else {
        return vec!["no `hygiene` job".to_owned()];
    };
    let mut problems = Vec::new();
    for line in job.iter().take_while(|line| line.trim() != "steps:") {
        let key = line.trim().split(':').next().unwrap_or_default();
        if indent_of(line) == 4 && matches!(key, "if" | "continue-on-error") {
            problems
                .push(format!("the job's `{key}`: hygiene runs and fails on every pull request"));
        }
    }
    let steps = steps(&job);
    let action = pinned_action();
    let Some(at) = try_position(&steps, &[&action]) else {
        problems.push(format!("no step `{action}`"));
        return problems;
    };
    let expected = [
        ("version", pinned_zizmor()),
        ("inputs", ".github"),
        ("advanced-security", "false"),
        ("annotations", "true"),
    ];
    let mut given = Vec::new();
    for line in steps[at].lines() {
        let Some((key, value)) = line.trim_start_matches("- ").split_once(':') else {
            continue;
        };
        let value = value.split(" #").next().unwrap_or_default().trim().trim_matches(['"', '\'']);
        match (key, expected.iter().find(|(input, _)| *input == key)) {
            ("name" | "uses" | "with", _) => {}
            (_, Some((_, want))) => {
                given.push(key);
                if value != *want {
                    problems.push(format!("`{key}: {value}`, not `{want}`"));
                }
            }
            (_, None) => problems.push(format!(
                "`{key}`: the step sets only the four inputs, so zizmor runs at section 4.1's \
                 version, with its online audits and every finding, on every pull request"
            )),
        }
    }
    for (input, want) in expected {
        if !given.contains(&input) {
            problems.push(format!("no `{input}: {want}`"));
        }
    }
    problems
}

#[test]
fn hygiene_runs_zizmor_at_the_pinned_versions() {
    assert_eq!(problems(CI), Vec::<String>::new(), "ci.yml");
}

#[test]
fn each_zizmor_rule_fails_alone() {
    let step = format!(
        "      - name: Workflow audit (zizmor)\n        {}\n        with:\n          \
         version: {}\n          inputs: .github\n          advanced-security: false\n          \
         annotations: true\n",
        pinned_action(),
        pinned_zizmor(),
    );
    let fixture = |step: &str| {
        format!(
            "jobs:\n  hygiene:\n    runs-on: ubuntu-latest\n    steps:\n      \
             - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1\n\
             {step}  next:\n    runs-on: ubuntu-latest\n"
        )
    };
    assert_eq!(problems(&fixture(&step)), Vec::<String>::new(), "the fixture holds");
    let quoted = step.replacen("version: ", "version: \"", 1).replacen(
        "\n          inputs",
        "\" # 4.1\n          inputs",
        1,
    );
    assert_eq!(problems(&fixture(&quoted)), Vec::<String>::new(), "quotes and a comment: {quoted}");
    let job = fixture(&step).replacen("    steps:", "    if: false\n    steps:", 1);
    assert_eq!(problems(&job).len(), 1, "a job-level `if:`: {:?}", problems(&job));
    let edits = [
        ("version: ", "version: 0.0.0-", "version"),
        ("inputs: .github", "inputs: .", "inputs"),
        ("advanced-security: false", "advanced-security: true", "advanced-security"),
        ("          annotations: true\n", "", "annotations"),
        ("        with:", "        if: false\n        with:", "`if`"),
        ("        with:", "        continue-on-error: true\n        with:", "continue-on-error"),
        ("          inputs:", "          online-audits: false\n          inputs:", "online-audits"),
        ("          inputs:", "          min-severity: high\n          inputs:", "min-severity"),
        ("zizmor-action@", "zizmor-action@0", "no step"),
    ];
    for (from, to, rule) in edits {
        let found = problems(&fixture(&step.replacen(from, to, 1)));
        assert_eq!(found.len(), 1, "{rule}: {found:?}");
        assert!(found.iter().all(|problem| problem.contains(rule)), "{rule}: {found:?}");
    }
    assert_eq!(problems("jobs:\n  lint:\n    runs-on: x\n"), ["no `hygiene` job"], "no job");
}
