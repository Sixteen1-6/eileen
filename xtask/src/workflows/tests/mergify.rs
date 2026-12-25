//! Mergify's merge queue (`.mergify.yml`) tests queued pull requests on a draft pull request
//! that it opens from a branch of its own, and reads every check that branch protection
//! requires on that draft, `pr-meta` included. Mergify writes the draft's description, so a full
//! `pr-meta` run would fail there and hold every queued pull request.

use super::{CI, job, steps};

const PR_META: &str = include_str!("../../../../.github/workflows/pr-meta.yml");
const MERGIFY: &str = include_str!("../../../../.mergify.yml");

/// The variable in the `pr-meta` job's own `env:` that is `true` on a merge queue draft.
const FLAG: &str = "QUEUE_DRAFT";

/// The value of a `key: value` line in `.mergify.yml`, without quotes or a trailing comment.
fn value<'a>(config: &'a str, key: &str) -> Option<&'a str> {
    config.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(key)?.strip_prefix(':')?;
        let rest = rest.split(" #").next().unwrap_or_default().trim();
        Some(rest.trim_matches(['"', '\'']))
    })
}

/// The `pr-meta` job tells a merge queue draft by its author, its branch and its repository, so
/// a pull request from a fork or from another branch never skips the check. Every step runs
/// either on such a draft or on every other pull request, the check itself only on the others,
/// and a draft runs one step, which neither builds nor fails.
fn passes_queue_drafts(workflow: &str, prefix: &str) -> Result<(), String> {
    let job = job(workflow, "pr-meta");
    let definition = format!("{FLAG}: ${{{{");
    let flag = job
        .iter()
        .map(|line| line.trim())
        .find(|line| line.starts_with(&definition))
        .ok_or_else(|| format!("the pr-meta job defines no `{FLAG}`"))?;
    for part in [
        format!("startsWith(github.head_ref, '{prefix}')"),
        "github.event.pull_request.user.login == 'mergify[bot]'".to_owned(),
        "github.event.pull_request.head.repo.full_name == github.repository".to_owned(),
    ] {
        if !flag.contains(&part) {
            return Err(format!("`{FLAG}` does not test `{part}`: {flag}"));
        }
    }
    let on_draft = format!("if: env.{FLAG} == 'true'");
    let elsewhere = format!("if: env.{FLAG} != 'true'");
    let steps = steps(&job);
    let mut draft_steps = Vec::new();
    for step in &steps {
        let guards = step.lines().filter(|line| line.trim_start_matches("- ").starts_with("if:"));
        match guards.collect::<Vec<_>>().as_slice() {
            [guard] if guard.trim_start_matches("- ") == on_draft => draft_steps.push(step),
            [guard] if guard.trim_start_matches("- ") == elsewhere => {}
            _ => return Err(format!("a step runs on both or neither: {step}")),
        }
    }
    match draft_steps.as_slice() {
        [step] if !step.contains("cargo") && !step.contains("exit") => Ok(()),
        [step] => Err(format!("the draft's step builds or can fail: {step}")),
        others => Err(format!("{} steps run on a draft, not one", others.len())),
    }
}

/// The queue's branch prefix, which `pr-meta` tests. Mergify's default, written in its file so
/// that a change to one is a change to both.
fn prefix() -> &'static str {
    value(MERGIFY, "queue_branch_prefix").unwrap_or_else(|| panic!("no queue_branch_prefix"))
}

#[test]
fn pr_meta_passes_merge_queue_drafts_at_once() {
    let unguarded = "jobs:\n  pr-meta:\n    name: pr-meta\n    steps:\n      - name: Check\n        \
                     run: cargo --locked xtask pr-meta --body-file body.md\n";
    assert!(passes_queue_drafts(unguarded, prefix()).is_err());
    let fork_too = PR_META.replace(" && github.event.pull_request.head.repo.full_name", " || x");
    assert!(passes_queue_drafts(&fork_too, prefix()).is_err());
    let building = PR_META.replacen("run: echo", "run: cargo xtask pr-meta; echo", 1);
    assert!(passes_queue_drafts(&building, prefix()).is_err());
    passes_queue_drafts(PR_META, prefix()).unwrap_or_else(|problem| panic!("{problem}"));
}

/// The queue merges what passes on that draft, so every lane runs there, the macOS lane too.
#[test]
fn ci_knows_a_merge_queue_draft_as_pr_meta_does() {
    let known = |workflow: &str, name| {
        let mut lines = job(workflow, name).into_iter().map(str::trim);
        lines.find(|line| line.starts_with("QUEUE_DRAFT: ")).unwrap_or_default().to_owned()
    };
    let flag = known(PR_META, "pr-meta");
    assert!(!flag.is_empty() && known(CI, "plan") == flag, "{flag}");
}

/// A pull request enters the queue once its own required checks pass, and one that was skipped
/// does not count. The queue merges it once they pass on the draft, where `pr-meta` has nothing to
/// check and may be skipped. A condition that no draft can meet, such as `-draft` or a label,
/// would hold the queue for good.
#[test]
fn a_skipped_pr_meta_counts_only_on_the_queues_draft() {
    let rules = MERGIFY.lines().skip_while(|line| *line != "queue_rules:");
    let rules = rules.take_while(|line| *line != "merge_queue:");
    let conditions: Vec<&str> = rules
        .filter(|line| line.trim().starts_with("- ") || line.ends_with("_conditions:"))
        .collect();
    let expected = [
        "  - name: default",
        "    queue_conditions:",
        "      - base = main",
        "      - -draft",
        "      - check-success = all-green",
        "      - check-success = pr-meta",
        "    merge_conditions:",
        "      - check-success = all-green",
        "      - or:",
        "          - check-success = pr-meta",
        "          - check-skipped = pr-meta",
    ];
    assert_eq!(conditions, expected);
}
