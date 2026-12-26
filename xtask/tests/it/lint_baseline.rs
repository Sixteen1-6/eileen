//! `lint-repo`'s baseline (`xtask/tidy/baseline.toml`, BUILD.md section 4.6): a problem the
//! baseline lists passes, a new one fails, and a listed one that is gone fails too and asks for
//! its entry to be removed, so the list only shrinks. Each case runs the command over a scratch
//! tree that passes every check but the one problem it seeds.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The problem the fixtures seed: an em dash, check 6.
const DASH: &str = "\u{2014}";

/// The baseline entry for the dash in `docs/a.md`, with its numbers masked as the key is.
const KNOWN_DASH: &str =
    "[[known]]\ncheck = 6\npath = \"docs/a.md\"\nproblem = \"an em dash (U+#)\"\n";

/// The three problems of a scratch tree that holds no decision log, playbook or trace names,
/// listed so that each case sees only the problem it seeds.
const SCRATCH: &str = "\
[[known]]
check = 12
path = \"docs/DECISIONS.md\"
problem = \"the decision log is missing or is not UTF-# text\"

[[known]]
check = 21
path = \"crates/eileen-trace/src/names.rs\"
problem = \"declares no span or event names in a `names!` table, so no name can be checked\"

[[known]]
check = 29
path = \"docs/PLAYBOOK.md\"
problem = \"the engineering playbook is missing\"
";

/// A scratch tree at `case` with the root guidance pair, `docs/a.md` and a baseline of the
/// scratch tree's own problems and `extra`.
fn tree(case: &str, doc: &str, extra: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lint-baseline").join(case);
    if root.try_exists().unwrap() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::create_dir_all(root.join("xtask/tidy")).unwrap();
    std::fs::write(root.join("AGENTS.md"), "# Guide\n\nThe rules.\n").unwrap();
    std::fs::write(root.join("CLAUDE.md"), "@AGENTS.md\n").unwrap();
    std::fs::write(root.join("docs/a.md"), doc).unwrap();
    std::fs::write(root.join("xtask/tidy/baseline.toml"), format!("{SCRATCH}\n{extra}")).unwrap();
    root
}

/// Runs `lint-repo` over `root` and returns its exit code and report.
fn lint(root: &Path) -> (ExitCode, String) {
    let mut out = Vec::new();
    let code = xtask::lint_repo(root, &mut out).unwrap();
    (code, String::from_utf8(out).unwrap())
}

#[test]
fn the_scratch_tree_passes_without_the_problem() {
    let (code, report) = lint(&tree("clean", "one\ntwo\n", ""));
    assert_eq!(code, ExitCode::SUCCESS, "{report}");
    assert!(report.contains("lint-repo: passed"), "{report}");
    assert!(report.contains("3 known problems in xtask/tidy/baseline.toml"), "{report}");
}

#[test]
fn a_problem_the_baseline_does_not_list_fails() {
    let (code, report) = lint(&tree("new", &format!("one\ntwo {DASH} three\n"), ""));
    assert_eq!(code, ExitCode::from(1), "{report}");
    assert!(report.contains("check 6 failed at docs/a.md:2: an em dash"), "{report}");
    assert!(report.contains("lint-repo: 1 problem"), "{report}");
}

#[test]
fn a_problem_the_baseline_lists_passes_wherever_it_moves() {
    for (case, doc) in [("listed", format!("{DASH}\n")), ("moved", format!("a\nb\nc {DASH}\n"))] {
        let (code, report) = lint(&tree(case, &doc, KNOWN_DASH));
        assert_eq!(code, ExitCode::SUCCESS, "{case}: {report}");
        assert!(!report.contains("check 6 failed"), "{case}: not reported as new: {report}");
        assert!(report.contains("4 known problems in xtask/tidy/baseline.toml"), "{report}");
        assert!(report.contains("lint-repo: passed"), "{case}: {report}");
    }
}

#[test]
fn a_second_problem_of_the_same_kind_in_the_file_fails() {
    let doc = format!("{DASH}\nand {DASH} again\n");
    let (code, report) = lint(&tree("second", &doc, KNOWN_DASH));
    assert_eq!(code, ExitCode::from(1), "the entry covers one finding: {report}");
    assert!(report.contains("lint-repo: 1 problem"), "{report}");
}

#[test]
fn a_fixed_problem_asks_for_its_entry_to_be_removed() {
    let (code, report) = lint(&tree("fixed", "no dash now\n", KNOWN_DASH));
    assert_eq!(code, ExitCode::from(1), "a stale entry would let the problem come back: {report}");
    assert!(
        report.contains("fixed: check 6 at docs/a.md: an em dash (U+#)"),
        "names the entry: {report}"
    );
    assert!(report.contains("remove its entry from xtask/tidy/baseline.toml"), "{report}");
}

#[test]
fn a_broken_baseline_stops_the_run() {
    let (code, report) = lint(&tree("broken", "one\n", "[[known]]\ncheck = 6\n"));
    assert_eq!(code, ExitCode::from(2), "{report}");
    assert!(report.contains("xtask/tidy/baseline.toml"), "names the file: {report}");
}
