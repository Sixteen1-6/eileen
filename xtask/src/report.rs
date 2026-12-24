//! What the reports of long runs share: how they name the code that ran, write numbers and quote
//! what a run said.

use std::io::{self, Write};
use std::path::Path;

use crate::repo::GitRepo;

/// The longest a report quotes of one line.
pub(crate) const QUOTED_CHARS: usize = 300;

/// What a report calls the code in the checkout: the commit, and whether there are changes that
/// are in no commit.
pub(crate) fn commit(root: &Path) -> String {
    let Ok(repo) = GitRepo::open(root, "HEAD", "HEAD") else {
        return "an unknown commit".to_owned();
    };
    let changed = if repo.is_clean() == Ok(true) { "" } else { " with uncommitted changes" };
    format!("`{}`{changed}", repo.head().get(..12).unwrap_or_default())
}

/// `commit`, what a run began with, and what the checkout holds at its end if that is not the
/// same: it may have changed while the run waited for its slots, or later.
pub(crate) fn began_at(commit: String, root: &Path) -> String {
    let now = self::commit(root);
    if now == commit {
        commit
    } else {
        format!("{commit} (the checkout changed to {now} meanwhile)")
    }
}

/// Keeps a run's `report` in `file` and prints it after `before`, each of the two also when the
/// other fails: what a long run found must not be lost to a closed pipe or a full disk.
pub(crate) fn publish(
    before: &[u8],
    report: &str,
    file: &Path,
    out: &mut dyn Write,
) -> io::Result<()> {
    let kept = std::fs::write(file, report);
    out.write_all(before).and_then(|()| write!(out, "\n{report}")).and(kept)
}

/// `n` with a comma between thousands.
pub(crate) fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut text = String::new();
    for (left, digit) in (1..=digits.len()).rev().zip(digits.chars()) {
        text.push(digit);
        if left > 1 && left % 3 == 1 {
            text.push(',');
        }
    }
    text
}

/// A line as a report quotes it in a code block: printable ASCII without backticks, since an
/// input can put anything into a panic message, and no longer than [`QUOTED_CHARS`].
pub(crate) fn quoted(line: &str) -> String {
    let kept = line.trim().chars().map(|c| match c {
        '`' => '\'',
        ' '..='~' => c,
        _ => '?',
    });
    kept.take(QUOTED_CHARS).collect()
}

/// "a minute" or "30 minutes".
pub(crate) fn minutes(n: u32) -> String {
    if n == 1 { "a minute".to_owned() } else { format!("{n} minutes") }
}

#[cfg(test)]
mod tests {
    use super::{QUOTED_CHARS, began_at, commit, grouped, publish, quoted};
    use crate::repo::mem::ScratchGit;

    #[test]
    fn a_report_names_the_commit_and_what_else_the_checkout_held() {
        let repo = ScratchGit::new("report-commit");
        assert_eq!(commit(repo.path()), "an unknown commit", "nothing is committed yet");
        repo.write("first.rs", "");
        repo.commit("base");
        let clean = commit(repo.path());
        assert!(clean.starts_with('`') && clean.ends_with('`') && clean.len() == 14, "{clean}");
        assert_eq!(began_at(clean.clone(), repo.path()), clean);
        repo.write("new.rs", "");
        let changed = format!("{clean} with uncommitted changes");
        assert_eq!(commit(repo.path()), changed);
        let both = format!("{clean} (the checkout changed to {changed} meanwhile)");
        assert_eq!(began_at(clean, repo.path()), both);
    }

    #[test]
    fn a_report_is_kept_when_nobody_reads_it_and_printed_when_it_cannot_be_kept() {
        let scratch = ScratchGit::new("report-publish");
        let kept = scratch.path().join("report.md");
        let mut full = [0_u8; 3];
        publish(b"a log\n", "clean\n", &kept, &mut full.as_mut_slice()).unwrap_err();
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "clean\n");
        let mut out = Vec::new();
        publish(b"a log\n", "clean\n", &kept.join("no-folder"), &mut out).unwrap_err();
        assert_eq!(out, b"a log\n\nclean\n");
    }

    #[test]
    fn numbers_have_commas_between_thousands() {
        for (n, text) in [(0, "0"), (999, "999"), (1_000, "1,000"), (12_345_678, "12,345,678")] {
            assert_eq!(grouped(n), text);
        }
    }

    #[test]
    fn a_quoted_line_is_printable_and_cannot_end_its_code_block() {
        assert_eq!(quoted("  the `\u{1b}[31m\u{fffd}` end\t"), "the '?[31m?' end");
        assert_eq!(quoted(&"x".repeat(5_000)).len(), QUOTED_CHARS);
    }
}
