//! Mergify's merge queue (`.mergify.yml`) tests queued pull requests on a draft pull request
//! that it opens from a branch of its own, and reads every check that branch protection
//! requires on that draft, `pr-meta` included. Mergify writes the draft's description, so a
//! `pr-meta` run would fail there and hold every queued pull request.

use super::{CI, job};

const PR_META: &str = include_str!("../../../../.github/workflows/pr-meta.yml");
const MERGIFY: &str = include_str!("../../../../.mergify.yml");

/// The value of a `key: value` line in `.mergify.yml`, without quotes or a trailing comment.
fn value<'a>(config: &'a str, key: &str) -> Option<&'a str> {
    config.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(key)?.strip_prefix(':')?;
        let rest = rest.split(" #").next().unwrap_or_default().trim();
        Some(rest.trim_matches(['"', '\'']))
    })
}

/// A draft of the queue is told by its author, its branch and its repository, so no pull request
/// from a fork or from another branch goes unchecked. The queue merges what passes on its draft, so
/// CI, which knows it by the same, runs every lane there, the macOS lane too.
#[test]
fn pr_meta_leaves_out_the_queues_draft_and_nothing_else() {
    let prefix = value(MERGIFY, "queue_branch_prefix").expect("Mergify's default, written there");
    let draft = format!(
        "github.event.pull_request.user.login == 'mergify[bot]' && \
         startsWith(github.head_ref, '{prefix}') && \
         github.event.pull_request.head.repo.full_name == github.repository"
    );
    let conditions = |workflow: &'static str, name, key: &str| -> Vec<&str> {
        let lines = job(workflow, name).into_iter().map(str::trim);
        lines.filter(|line| line.trim_start_matches("- ").starts_with(key)).collect()
    };
    assert_eq!(conditions(PR_META, "pr-meta", "if: "), [format!("if: ${{{{ !({draft}) }}}}")]);
    assert_eq!(
        conditions(CI, "plan", "QUEUE_DRAFT: "),
        [format!("QUEUE_DRAFT: ${{{{ {draft} }}}}")]
    );
}

/// `main` requires a check by this name, and somebody can edit a description that has passed it.
#[test]
fn pr_meta_checks_a_description_again_when_it_is_edited() {
    let job = job(PR_META, "pr-meta");
    assert!(job.contains(&"    name: pr-meta"), "{job:#?}");
    let check = "          cargo --locked xtask pr-meta --body-file \"$RUNNER_TEMP/pr-body.md\" ";
    assert!(job.iter().any(|line| line.starts_with(check)), "{job:#?}");
    assert!(PR_META.contains("\n    types: [opened, edited, synchronize, reopened, "));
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
