//! Mergify's merge queue (`.mergify.yml`) tests queued pull requests on a draft pull request
//! that it opens from a branch of its own, and reads every check that branch protection
//! requires on that draft, `pr-meta` included. Mergify writes the draft's description, so a full
//! `pr-meta` run would fail there and hold every queued pull request. Each rule is a function
//! over the files' text, shown failing on a fixture and holding on the real file.

use super::{CI, indent_of, job, steps};

const PR_META: &str = include_str!("../../../../.github/workflows/pr-meta.yml");
const MERGIFY: &str = include_str!("../../../../.mergify.yml");

/// The variable in the `pr-meta` job's own `env:` that is `true` on a merge queue draft.
const FLAG: &str = "QUEUE_DRAFT";
/// The checks branch protection requires on `main`.
const REQUIRED: [&str; 2] = ["check-success = all-green", "check-success = pr-meta"];

/// The trimmed `- ` items of a key such as `merge_conditions:` in `.mergify.yml`, without
/// comments. Empty when the key is absent.
fn items<'a>(config: &'a str, key: &str) -> Vec<&'a str> {
    let lines: Vec<&str> = config.lines().collect();
    let header = format!("{key}:");
    let Some(at) = lines.iter().position(|line| line.trim() == header) else {
        return Vec::new();
    };
    let indent = indent_of(lines[at]);
    lines[at + 1..]
        .iter()
        .filter(|line| !line.trim().is_empty() && !line.trim().starts_with('#'))
        .take_while(|line| indent_of(line) > indent)
        .filter_map(|line| line.trim().strip_prefix("- "))
        .collect()
}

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

/// The queue enters a pull request once its own required checks pass, and merges it once the
/// same checks pass on the draft. A merge condition that no draft can meet, such as `-draft` or
/// a label, would hold the queue for good.
fn queue_conditions_fit(config: &str) -> Result<(), String> {
    let queue = items(config, "queue_conditions");
    let merge = items(config, "merge_conditions");
    for needed in REQUIRED.iter().chain(&["base = main", "-draft"]) {
        if !queue.contains(needed) {
            return Err(format!("the queue conditions lack `{needed}`: {queue:?}"));
        }
    }
    for needed in REQUIRED {
        if !merge.contains(&needed) {
            return Err(format!("the merge conditions lack `{needed}`: {merge:?}"));
        }
    }
    match merge.iter().find(|item| item.contains("draft") || item.contains("label")) {
        Some(item) => Err(format!("no queue draft meets the merge condition `{item}`")),
        None => Ok(()),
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

/// Nothing reaches `main` but through that draft, so there every lane runs, the macOS lane too.
#[test]
fn ci_knows_a_merge_queue_draft_as_pr_meta_does() {
    let known = |workflow: &str, name| {
        let mut lines = job(workflow, name).into_iter().map(str::trim);
        lines.find(|line| line.starts_with("QUEUE_DRAFT: ")).unwrap_or_default().to_owned()
    };
    let flag = known(PR_META, "pr-meta");
    assert!(!flag.is_empty() && known(CI, "plan") == flag, "{flag}");
}

#[test]
fn merge_queue_conditions_hold_on_its_draft() {
    let labelled = MERGIFY.replacen(
        "    merge_conditions:\n",
        "    merge_conditions:\n      - label = automerge\n",
        1,
    );
    assert!(queue_conditions_fit(&labelled).is_err());
    let unchecked = MERGIFY.replace("      - check-success = pr-meta\n", "");
    assert!(queue_conditions_fit(&unchecked).is_err());
    queue_conditions_fit(MERGIFY).unwrap_or_else(|problem| panic!("{problem}"));
}
