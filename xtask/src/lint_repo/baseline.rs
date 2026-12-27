//! The known problems: `xtask/tidy/baseline.toml` lists the findings `main` had when
//! `lint-repo` joined the pull request lane, so a pull request fails only on a problem it
//! brings, and the list may only shrink: an entry whose problem is gone fails the run too and
//! asks for its removal, or the problem could come back unseen.
//!
//! An entry is the check's number, the file and the problem's text with every run of digits
//! masked as `#`. Line numbers are left out, so an edit above a problem does not move it out of
//! the list, and so are the counts inside a problem ("the module has 1154 lines"), so a module
//! that grows or shrinks stays the same entry. The list is a multiset: two equal entries cover
//! two equal findings in one file, and a third such finding is new.
//!
//! Prior art, read on 2026-12-25: rust-lang/rust's tidy keeps `src/tools/tidy/src/issues.txt`
//! (`ui_tests.rs` at 97295bf), a list of names that may only shrink, and errors on an entry
//! whose file is gone; its `deps.rs` does the same for unused license exceptions. Those key by
//! file alone, so a second problem in a listed file passes. ruff's `# noqa` comments
//! (`checkers/noqa.rs` at c43b2af) sit on the line and RUF100 reports one that matches nothing,
//! but they live in the code they excuse. This list keeps tidy's one checked-in file and its
//! shrink rule, and adds the check and the problem to the key, counted, so it excuses exactly
//! the findings it names.

use std::collections::BTreeMap;

use super::{Finding, Tree, TreeError};

/// Where the known problems are listed.
pub(crate) const BASELINE: &str = "xtask/tidy/baseline.toml";

/// One known problem, as the baseline lists it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Known {
    /// The check's number in BUILD.md section 4b.3.
    pub(crate) check: u8,
    /// The file, from the repository root with `/` separators.
    pub(crate) path: String,
    /// The problem's text with each run of digits masked.
    pub(crate) problem: String,
}

impl Known {
    /// The entry that would list `finding`.
    pub(crate) fn of(finding: &Finding) -> Self {
        Self {
            check: finding.check.number(),
            path: finding.path.clone(),
            problem: masked(&finding.problem),
        }
    }
}

/// `text` with each run of ASCII digits written as one `#`.
pub(crate) fn masked(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_digits = false;
    for c in text.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
        } else {
            out.push(c);
            in_digits = false;
        }
    }
    out
}

/// The baseline's entries; none when the file does not exist.
pub(crate) fn load(tree: &dyn Tree) -> Result<Vec<Known>, TreeError> {
    let Some(text) = tree.read(BASELINE)? else { return Ok(Vec::new()) };
    let broken = |what: String| TreeError(format!("{BASELINE}: {what}"));
    let table = text.parse::<toml::Table>().map_err(|error| broken(error.to_string()))?;
    let Some(items) = table.get("known") else { return Ok(Vec::new()) };
    let items = items.as_array().ok_or_else(|| broken("`known` is not a list".to_owned()))?;
    items
        .iter()
        .enumerate()
        .map(|(at, item)| {
            let field = |key: &str| item.get(key);
            let check =
                field("check").and_then(toml::Value::as_integer).and_then(|n| u8::try_from(n).ok());
            let path = field("path").and_then(toml::Value::as_str);
            let problem = field("problem").and_then(toml::Value::as_str);
            match (check, path, problem) {
                (Some(check), Some(path), Some(problem)) => {
                    Ok(Known { check, path: path.to_owned(), problem: problem.to_owned() })
                }
                _ => Err(broken(format!(
                    "entry {} needs a `check` number, a `path` and a `problem`",
                    at + 1
                ))),
            }
        })
        .collect()
}

/// The findings sorted against the baseline.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Sorted {
    /// The findings the baseline does not list: each fails the run.
    pub(crate) new: Vec<Finding>,
    /// How many findings the baseline listed.
    pub(crate) known: usize,
    /// The entries no finding matched: fixed, so each must be removed.
    pub(crate) fixed: Vec<Known>,
}

/// Matches each finding to one unused entry of `baseline`, in order.
pub(crate) fn sort(findings: Vec<Finding>, baseline: &[Known]) -> Sorted {
    let mut left: BTreeMap<&Known, usize> = BTreeMap::new();
    for entry in baseline {
        *left.entry(entry).or_default() += 1;
    }
    let mut sorted = Sorted::default();
    for finding in findings {
        match left.get_mut(&Known::of(&finding)) {
            Some(count) if *count > 0 => {
                *count -= 1;
                sorted.known += 1;
            }
            Some(_) | None => sorted.new.push(finding),
        }
    }
    for (entry, count) in left {
        sorted.fixed.extend(std::iter::repeat_n(entry.clone(), count));
    }
    sorted
}

#[cfg(test)]
mod tests {
    use super::super::mem::MemTree;
    use super::super::{Check, Finding, run};
    use super::{BASELINE, Known, load, masked, sort};

    fn finding(path: &str, line: usize, problem: &str) -> Finding {
        Finding::new(Check::Tests, path, Some(line), problem, "split it")
    }

    #[test]
    fn digits_are_masked_by_the_run() {
        assert_eq!(masked("the module has 1154 lines; 4b.3"), "the module has # lines; #b.#");
        assert_eq!(masked("no digits"), "no digits");
    }

    #[test]
    fn a_count_or_a_line_that_changes_keeps_the_entry() {
        let listed = [Known::of(&finding("a.rs", 801, "the module has 900 lines"))];
        let sorted = sort(vec![finding("a.rs", 3, "the module has 1200 lines")], &listed);
        assert_eq!((sorted.new.len(), sorted.known, sorted.fixed.len()), (0, 1, 0));
    }

    #[test]
    fn another_file_or_check_is_new_and_leaves_the_entry_fixed() {
        let listed = [Known::of(&finding("a.rs", 1, "too long"))];
        let mut other = finding("a.rs", 1, "too long");
        other.check = Check::Style;
        let sorted = sort(vec![finding("b.rs", 1, "too long"), other], &listed);
        assert_eq!((sorted.new.len(), sorted.known), (2, 0));
        assert_eq!(sorted.fixed, listed.to_vec(), "the entry matched nothing");
    }

    #[test]
    fn the_baseline_is_read_from_the_tree() {
        let mut tree = MemTree::clean();
        assert_eq!(load(&tree), Ok(Vec::new()), "no file, no entries");
        tree.set(BASELINE, "[[known]]\ncheck = 16\npath = \"a.rs\"\nproblem = \"too long\"\n");
        assert_eq!(load(&tree).map(|known| known.len()), Ok(1));
        tree.set(BASELINE, "[[known]]\ncheck = 300\npath = \"a.rs\"\nproblem = \"x\"\n");
        assert!(load(&tree).is_err(), "a check number out of range is refused");
        assert_eq!(run(&tree).map(|f| f.is_empty()), Ok(true), "the file is no finding itself");
    }
}
