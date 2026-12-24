//! The repository's `.gitattributes` merges the work package notes in `docs/wp/` by git's
//! `union` rule: two branches that each add an entry at the end of the same section merge
//! without a conflict and keep both entries. The fixture is a scratch repository with the
//! repository's own `.gitattributes`; without that file the same merge stops on a conflict, so
//! the result comes from the rule and not from how the entries were placed.

use std::path::{Path, PathBuf};
use std::process::Command;

const ATTRIBUTES: &str = include_str!("../../../.gitattributes");

const NOTES: &str = "docs/wp/WP0-test.md";
const BASE: &str = "# WP0\n\n## Progress\n\n- 2026-12-01: started.\n\n## Surprises\n";

/// Runs git in `dir` with a fixed author, so the fixture needs no git configuration.
fn git(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid"])
        .args(["-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap()
        .status
        .success()
}

/// A scratch repository with `attributes` as its `.gitattributes` and two branches, `ours` and
/// `theirs`, each adding its own entry after the same line of the notes.
fn repository(case: &str, attributes: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("wp-notes-merge").join(case);
    if dir.try_exists().unwrap() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(dir.join("docs/wp")).unwrap();
    assert!(git(&dir, &["init", "-q"]));
    std::fs::write(dir.join(".gitattributes"), attributes).unwrap();
    std::fs::write(dir.join(NOTES), BASE).unwrap();
    assert!(git(&dir, &["add", "-A"]));
    assert!(git(&dir, &["commit", "-qm", "base"]));
    for branch in ["ours", "theirs"] {
        assert!(git(&dir, &["checkout", "-qb", branch, "main"]));
        let entry = format!("- 2026-12-02: {branch} entry.\n");
        let notes = BASE.replace("started.\n", &format!("started.\n{entry}"));
        std::fs::write(dir.join(NOTES), notes).unwrap();
        assert!(git(&dir, &["commit", "-qam", branch]));
    }
    assert!(git(&dir, &["checkout", "-q", "ours"]));
    dir
}

#[test]
fn two_entries_at_the_same_place_in_the_notes_merge_and_both_stay() {
    let dir = repository("union", ATTRIBUTES);
    assert!(git(&dir, &["merge", "-q", "--no-edit", "theirs"]), "the merge stopped");
    let merged = std::fs::read_to_string(dir.join(NOTES)).unwrap();
    assert!(merged.contains("- 2026-12-02: ours entry.\n"), "{merged}");
    assert!(merged.contains("- 2026-12-02: theirs entry.\n"), "{merged}");
}

#[test]
fn without_the_rule_the_same_merge_stops_on_a_conflict() {
    let plain: String = ATTRIBUTES
        .lines()
        .filter(|line| !line.contains("merge=union"))
        .map(|l| l.to_owned() + "\n")
        .collect();
    let dir = repository("plain", &plain);
    assert!(!git(&dir, &["merge", "-q", "--no-edit", "theirs"]));
}
