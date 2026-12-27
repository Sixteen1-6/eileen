//! What the reports of long runs share: how they name the code that ran, write numbers and quote
//! what a run said.

use std::io::{self, Write};
use std::path::Path;

use crate::repo::GitRepo;

/// The longest a report quotes of one line.
pub(crate) const QUOTED_CHARS: usize = 300;

/// What is around the lines of a [`code_block`]. It has a backtick more than what is around the
/// blocks that a report has itself, so that these stay as they are when it is quoted.
const FENCE: &str = "````";

/// How the line begins after which a run prints its report. `failures` finds the report by it.
pub(crate) const FOLLOWS: &str = "The report, which is also in ";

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
    out.write_all(before)
        .and_then(|()| write!(out, "\n{FOLLOWS}{}:\n\n{report}", file.display()))
        .and(kept)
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

/// A line as a report quotes it, between backticks or in a code block: [`ascii`], without what
/// surrounds it, without a backtick, which would end either, and no longer than [`QUOTED_CHARS`].
pub(crate) fn quoted(line: &str) -> String {
    ascii(line.trim(), QUOTED_CHARS).replace('`', "'")
}

/// The lines as a code block, whatever they hold: each is [`ascii`], up to `most` characters, and
/// has no [`FENCE`]. A fence longer than any run of backticks in them would not do instead, since
/// GitHub counts no more than 255 of its backticks.
pub(crate) fn code_block<'a>(lines: impl Iterator<Item = &'a str>, most: usize) -> String {
    let lines: Vec<String> = lines.map(|line| ascii(line, most).replace(FENCE, "''''")).collect();
    format!("{FENCE}text\n{}\n{FENCE}\n", lines.join("\n").trim_matches('\n'))
}

/// The line in printable ASCII, up to `most` characters of it. Other characters are written as Rust
/// does, so that two texts that differ do not look the same.
fn ascii(line: &str, most: usize) -> String {
    let mut text = String::new();
    for c in line.trim_end().chars() {
        match c {
            ' '..='~' => text.push(c),
            // The line that nextest and cargo draw.
            '\u{2500}' => text.push('-'),
            _ => text.extend(c.escape_default()),
        }
    }
    text.truncate(most);
    text
}

/// The Markdown up to the last line that ends within `most` bytes. A [`code_block`] that is still
/// open there is ended, and a sentence says that there is more.
pub(crate) fn cut(markdown: String, most: usize) -> String {
    if markdown.len() <= most {
        return markdown;
    }
    let (mut kept, mut open) = (String::new(), false);
    for line in markdown.split_inclusive('\n') {
        if kept.len() + line.len() > most {
            break;
        }
        kept.push_str(line);
        open ^= line.starts_with(FENCE);
    }
    let end = if open { format!("{FENCE}\n") } else { String::new() };
    kept + &end + "\nThere is more, which does not fit here: see the log.\n"
}

/// "a minute" or "30 minutes".
pub(crate) fn minutes(n: u32) -> String {
    if n == 1 { "a minute".to_owned() } else { format!("{n} minutes") }
}

#[cfg(test)]
mod tests {
    use super::{
        FENCE, FOLLOWS, QUOTED_CHARS, began_at, code_block, commit, cut, grouped, publish, quoted,
    };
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
        let (mut out, nowhere) = (Vec::new(), kept.join("no-folder"));
        publish(b"a log\n", "clean\n", &nowhere, &mut out).unwrap_err();
        let out = String::from_utf8(out).unwrap();
        assert_eq!(out, format!("a log\n\n{FOLLOWS}{}:\n\nclean\n", nowhere.display()));
        assert!(crate::failures::describe(&out).contains("\nclean\n"), "it is found in a log");
    }

    #[test]
    fn numbers_have_commas_between_thousands() {
        for (n, text) in [(0, "0"), (999, "999"), (1_000, "1,000"), (12_345_678, "12,345,678")] {
            assert_eq!(grouped(n), text);
        }
    }

    #[test]
    fn a_quoted_line_is_printable_and_cannot_end_its_code() {
        assert_eq!(quoted("  the `\u{1b}[31m\u{fffd}` end\t"), "the '\\u{1b}[31m\\u{fffd}' end");
        assert_ne!(quoted("a \u{2013} b"), quoted("a \u{2014} b"), "they are not the same");
        assert_eq!(quoted("\u{2500} `1`\t2 \r"), "- '1'\\t2");
        assert_eq!(quoted(&"x".repeat(5_000)).len(), QUOTED_CHARS);
        assert_eq!(quoted(&"\u{2013}".repeat(5_000)).len(), QUOTED_CHARS);
    }

    #[test]
    fn nothing_ends_a_code_block_but_its_own_fence() {
        let block = |lines: &[&str], most| code_block(lines.iter().copied(), most);
        let text = |lines: &str| format!("````text\n{lines}\n````\n");
        assert_eq!(block(&["", "a", "", "  `b` ``c``", ""], 99), text("a\n\n  `b` ``c``"));
        assert_eq!(block(&["\u{1b}\u{2500}", "13 characters"], 12), text("\\u{1b}-\n13 character"));
        assert_eq!(block(&[], 99), text(""));
        // The blocks of a report stay as they are.
        assert_eq!(block(&["```sh", "~~~~", "```"], 99), text("```sh\n~~~~\n```"));
        assert_eq!(block(&["````", "x``````"], 99), text("''''\nx''''``"));
        // GitHub takes 255 for the end of any fence that is as long or longer.
        for run in [7, 8, 254, 255, 256, 1_000] {
            let block = block(&[&"`".repeat(run)], 2_000);
            assert_eq!(block.matches(FENCE).count(), 2, "{run}: {block}");
        }
    }

    #[test]
    fn a_text_that_is_too_long_ends_after_a_line_and_its_code_block() {
        let more = "\nThere is more, which does not fit here: see the log.\n";
        let text = format!("It said:\n\n{}and ended.\n", code_block("one\n```\ntwo".lines(), 99));
        assert_eq!(cut(text.clone(), text.len()), text);
        let at = |line: &str| text.find(line).unwrap() + line.len();
        for (most, kept) in [
            (at("and ended"), format!("{}{more}", text.replace("and ended.\n", ""))),
            (at("tw"), format!("It said:\n\n````text\none\n```\n````\n{more}")),
            (at("text\n"), format!("It said:\n\n````text\n````\n{more}")),
            (3, more.to_owned()),
        ] {
            assert_eq!(cut(text.clone(), most), kept);
        }
    }
}
