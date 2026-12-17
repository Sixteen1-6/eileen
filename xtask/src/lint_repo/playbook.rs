//! Check 29, its `lint-repo` half: the engineering playbook cites its sources (BUILD.md sections
//! 4b.3 and 4b.6).
//!
//! `docs/PLAYBOOK.md` is split into sections by its headings. A numbered section (`## 3. ...` or
//! `### 3.5 ...`) with no numbered subsection holds the claims a reader acts on, so it carries at
//! least one citation of the three kinds section 4b.6 names:
//!
//! - a link to a research report, a Markdown file under `docs/research/`;
//! - a link to a decision record, `DECISIONS.md#d<n>-...`;
//! - a link to a primary source (`http://` or `https://`) whose text gives the date it was read,
//!   `[name (read YYYY-MM-DD)](https://...)`, or that sits in a list item or table row giving
//!   the date outside any link target.
//!
//! Links to the plan and the other Eileen documents (BUILD.md, OWNER-DIRECTION.md) give context
//! but are not citations. A chapter's opening paragraph sums up the sections under it, whose
//! citations cover it, and the unnumbered parts (how to use the playbook, its contents, its
//! references) list sources rather than make claims.
//!
//! Every relative link resolves: the file or folder exists, from `docs/` (or from the root for
//! a link starting with `/`), and an anchor into a Markdown file, the playbook included, names
//! one of its headings. Anchors are formed as GitHub forms them for headings of plain text: the
//! text of links, code and emphasis kept and HTML tags dropped, lowercased, punctuation other
//! than `-` and `_` dropped, spaces as hyphens, and `-1`, `-2` and so on after a repeat. A broken
//! link is a finding and does not count as a citation. External links are the delegated half,
//! a nightly link checker (check 5's lychee, not built yet). Code spans and fenced blocks are
//! text; reference-style links (`[text][ref]`) are not read, and the playbook uses none.

use std::collections::{BTreeMap, BTreeSet};

use super::{Check, Finding, Tree, TreeError, has_extension};

/// The playbook.
const PLAYBOOK: &str = "docs/PLAYBOOK.md";

/// The folder the playbook's relative links start from.
const BASE: &str = "docs";

/// The research reports.
const RESEARCH: &str = "docs/research/";

/// The decision log.
const LOG: &str = "docs/DECISIONS.md";

/// What a citation is, for fixes.
const KINDS: &str = "link a research report under docs/research/, a decision record \
     (DECISIONS.md#d<n>-...) or a primary source whose link text gives the date it was read, \
     `[name (read YYYY-MM-DD)](https://...)`; links to BUILD.md or OWNER-DIRECTION.md give \
     context but do not count";

/// How GitHub forms an anchor, for fixes.
const ANCHOR_RULE: &str = "use the anchor GitHub gives the heading: its text lowercased, \
     punctuation other than `-` and `_` dropped, spaces as hyphens, and `-1` after a repeat";

/// Where a missing file's link starts from, for fixes.
const MISSING_RULE: &str =
    "link a file or folder that exists; relative links start from docs/, and `/` from the root";

/// Runs check 29's `lint-repo` half.
pub(crate) fn check(tree: &dyn Tree, findings: &mut Vec<Finding>) -> Result<(), TreeError> {
    let Some(text) = tree.read(PLAYBOOK)? else {
        findings.push(Finding::new(
            Check::Playbook,
            PLAYBOOK,
            None,
            "the engineering playbook is missing",
            "restore docs/PLAYBOOK.md (BUILD.md section 4b.6)",
        ));
        return Ok(());
    };
    let (lines, unclosed) = unfenced(&text);
    if let Some(open) = unclosed {
        findings.push(Finding::new(
            Check::Playbook,
            PLAYBOOK,
            Some(open + 1),
            "a fenced block opened here never closes, so check 29 reads nothing after it",
            "close it with a line of the same fence character, at least as many as opened it",
        ));
    }
    let mut targets = Targets::new(tree, &lines);
    let mut cited = BTreeSet::new();
    for (number, line) in lines.iter().enumerate() {
        let Some(line) = line else { continue };
        let (found, visible) = links(&blank_code_spans(line));
        for link in found {
            match targets.resolve(&link.target)? {
                Resolved::Broken { problem, fix } => {
                    findings.push(Finding::new(
                        Check::Playbook,
                        PLAYBOOK,
                        Some(number + 1),
                        problem,
                        fix,
                    ));
                }
                Resolved::Citation => {
                    cited.insert(number);
                }
                Resolved::Web if has_date(&link.text) || (is_row(line) && has_date(&visible)) => {
                    cited.insert(number);
                }
                Resolved::Web | Resolved::Other => {}
            }
        }
    }
    for section in sections(&lines) {
        if !section.lines.clone().any(|number| cited.contains(&number)) {
            findings.push(Finding::new(
                Check::Playbook,
                PLAYBOOK,
                Some(section.heading + 1),
                format!("section `{}` cites no source", section.title),
                KINDS,
            ));
        }
    }
    Ok(())
}

/// Each line of `text`, or `None` for a line in, opening or closing a fenced block, and the line
/// (from 0) of a fence that never closes.
fn unfenced(text: &str) -> (Vec<Option<&str>>, Option<usize>) {
    let mut open: Option<(char, usize, usize)> = None;
    let lines = text
        .lines()
        .enumerate()
        .map(|(number, line)| {
            let fence = fence(line);
            match (open, fence) {
                (None, Some((c, run, info))) if c == '~' || !info.contains('`') => {
                    open = Some((c, run, number));
                    None
                }
                (Some((c, run, _)), Some((d, closing, info)))
                    if d == c && closing >= run && info.trim().is_empty() =>
                {
                    open = None;
                    None
                }
                (Some(_), _) => None,
                (None, _) => Some(line),
            }
        })
        .collect();
    (lines, open.map(|(_, _, number)| number))
}

/// A fence line's character, run length and info string: three or more backticks or tildes
/// after at most three spaces.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let rest = line.get(indent..).filter(|_| indent <= 3)?;
    let c = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let run = rest.chars().take_while(|d| *d == c).count();
    (run >= 3).then(|| (c, run, rest.get(run..).unwrap_or_default()))
}

/// `line` with each code span, backticks included, replaced by spaces. A span opens with a run
/// of backticks and closes at the next run of the same length; a run that never closes is text.
fn blank_code_spans(line: &str) -> String {
    let runs: Vec<(usize, usize)> = backtick_runs(line);
    let mut blank = BTreeSet::new();
    let mut index = 0;
    while let Some(&(start, length)) = runs.get(index) {
        let close = runs.iter().skip(index + 1).position(|&(_, other)| other == length);
        match close {
            Some(offset) => {
                let (end, closing) = runs.get(index + 1 + offset).copied().unwrap_or_default();
                blank.insert((start, end + closing));
                index += offset + 2;
            }
            None => index += 1,
        }
    }
    line.char_indices()
        .map(|(at, c)| if blank.iter().any(|&(s, e)| (s..e).contains(&at)) { ' ' } else { c })
        .collect()
}

/// The start and length of each run of backticks in `line`.
fn backtick_runs(line: &str) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (at, c) in line.char_indices() {
        if c != '`' {
            continue;
        }
        match runs.last_mut() {
            Some((start, length)) if *start + *length == at => *length += 1,
            _ => runs.push((at, 1)),
        }
    }
    runs
}

/// One link: its text and its target.
struct Link {
    /// The text a reader sees; empty for an autolink.
    text: String,
    /// Where it goes.
    target: String,
}

/// The inline links (`[text](target)`, images included) and autolinks (`<https://...>`) of a
/// line whose code spans are blanked, and the line as a reader sees it, with link targets and
/// autolinks dropped.
fn links(line: &str) -> (Vec<Link>, String) {
    let mut found = Vec::new();
    let mut visible = String::new();
    let (mut at, mut copied) = (0, 0);
    while let Some(offset) = line.get(at..).and_then(|rest| rest.find(['[', '<'])) {
        let start = at + offset;
        let rest = line.get(start..).unwrap_or_default();
        let parsed = if rest.starts_with('[') {
            inline_link(line, start)
                .map(|(text, target, end)| (Link { text: text.to_owned(), target }, end))
        } else if rest.starts_with("<https://") || rest.starts_with("<http://") {
            rest.find('>').map(|close| {
                let target = rest.get(1..close).unwrap_or_default().to_owned();
                (Link { text: String::new(), target }, start + close + 1)
            })
        } else {
            None
        };
        match parsed {
            Some((item, end)) => {
                visible.push_str(line.get(copied..start).unwrap_or_default());
                visible.push_str(&item.text);
                found.push(item);
                (at, copied) = (end, end);
            }
            None => at = start + 1,
        }
    }
    visible.push_str(line.get(copied..).unwrap_or_default());
    (found, visible)
}

/// The inline link whose text opens at `open`: its text, its target and where it ends. The text
/// may hold brackets in pairs, the target parentheses in pairs or anything inside `<...>`, and a
/// title may follow the target.
fn inline_link(line: &str, open: usize) -> Option<(&str, String, usize)> {
    let mut depth = 0_usize;
    let mut close = None;
    for (at, c) in line.char_indices().skip_while(|&(at, _)| at < open) {
        match c {
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close = Some(at);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let after = line.get(close + 1..)?.strip_prefix('(')?;
    let start = close + 2;
    let (target, rest) = if let Some(inner) = after.strip_prefix('<') {
        let end = inner.find('>')?;
        (inner.get(..end)?, start + 1 + end + 1)
    } else {
        let mut depth = 0_usize;
        let mut end = after.len();
        for (at, c) in after.char_indices() {
            match c {
                c if c.is_whitespace() => {
                    end = at;
                    break;
                }
                '(' => depth += 1,
                ')' if depth == 0 => {
                    end = at;
                    break;
                }
                ')' => depth -= 1,
                _ => {}
            }
        }
        (after.get(..end)?, start + end)
    };
    let paren = rest + line.get(rest..)?.find(')')?;
    Some((line.get(open + 1..close)?, target.to_owned(), paren + 1))
}

/// Whether a link goes to the web, where primary sources live.
fn is_web(target: &str) -> bool {
    target.starts_with("https://") || target.starts_with("http://")
}

/// Whether a line is a list item or a table row, which holds one source.
fn is_row(line: &str) -> bool {
    let item = line.trim_start();
    let digits = item.bytes().take_while(u8::is_ascii_digit).count();
    let numbered = digits > 0
        && item.get(digits..).is_some_and(|rest| rest.starts_with(". ") || rest.starts_with(") "));
    item.starts_with('|') || ["- ", "* ", "+ "].iter().any(|m| item.starts_with(m)) || numbered
}

/// Whether `text` holds a date written `YYYY-MM-DD`, not inside a longer run of digits.
fn has_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.windows(10).enumerate().any(|(at, w)| {
        let digits = |range: std::ops::Range<usize>| {
            w.get(range).is_some_and(|part| part.iter().all(u8::is_ascii_digit))
        };
        let edge = |byte: Option<&u8>| byte.is_none_or(|b| !b.is_ascii_alphanumeric());
        digits(0..4)
            && w.get(4) == Some(&b'-')
            && digits(5..7)
            && w.get(7) == Some(&b'-')
            && digits(8..10)
            && edge(at.checked_sub(1).and_then(|before| bytes.get(before)))
            && edge(bytes.get(at + 10))
    })
}

/// What a link is, once resolved.
enum Resolved {
    /// A research report or a decision record that exists.
    Citation,
    /// A link to the web, a primary source if dated.
    Web,
    /// Any other link that resolves, or one this check does not follow.
    Other,
    /// A relative link that does not resolve.
    Broken {
        /// What is wrong.
        problem: String,
        /// How to fix it.
        fix: &'static str,
    },
}

/// The repository's files and the anchors of each Markdown file a link names, each read once.
struct Targets<'a> {
    /// The repository.
    tree: &'a dyn Tree,
    /// Every file, from the root.
    files: BTreeSet<String>,
    /// Each Markdown file's anchors, by path.
    anchors: BTreeMap<String, BTreeSet<String>>,
}

impl<'a> Targets<'a> {
    /// The targets of the playbook whose lines are `lines`.
    fn new(tree: &'a dyn Tree, lines: &[Option<&str>]) -> Self {
        let files = tree.files().iter().cloned().collect();
        let anchors = BTreeMap::from([(PLAYBOOK.to_owned(), anchors(lines))]);
        Self { tree, files, anchors }
    }

    /// What the link to `target` is, or what is wrong with it.
    fn resolve(&mut self, target: &str) -> Result<Resolved, TreeError> {
        if is_web(target) {
            return Ok(Resolved::Web);
        }
        if target.contains("://") || target.starts_with("mailto:") {
            return Ok(Resolved::Other);
        }
        let (file, anchor) = match target.split_once('#') {
            Some((file, anchor)) => (file, Some(anchor)),
            None => (target, None),
        };
        let Some(path) = path_of(file) else {
            let problem = format!("`{target}` climbs out of the repository");
            return Ok(Resolved::Broken { problem, fix: MISSING_RULE });
        };
        let folder = format!("{path}/");
        let is_file = self.files.contains(&path);
        if !is_file
            && !self.files.range(folder.clone()..).next().is_some_and(|f| f.starts_with(&folder))
        {
            let problem = format!("`{target}` names a file that does not exist");
            return Ok(Resolved::Broken { problem, fix: MISSING_RULE });
        }
        if let Some(anchor) = anchor.filter(|_| is_file && has_extension(&path, "md")) {
            if !self.anchors.contains_key(&path) {
                let text = self.tree.read(&path)?.unwrap_or_default();
                self.anchors.insert(path.clone(), anchors(&unfenced(&text).0));
            }
            if !self.anchors.get(&path).is_some_and(|known| known.contains(anchor)) {
                let problem = format!("`{target}` names no heading of `{path}`");
                return Ok(Resolved::Broken { problem, fix: ANCHOR_RULE });
            }
        }
        let report = path.starts_with(RESEARCH) && has_extension(&path, "md");
        let record = path == LOG && anchor.is_some_and(is_record_anchor);
        Ok(if is_file && (report || record) { Resolved::Citation } else { Resolved::Other })
    }
}

/// Whether an anchor in the decision log is a record's, `d<n>-...`.
fn is_record_anchor(anchor: &str) -> bool {
    anchor.strip_prefix('d').is_some_and(|rest| {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        digits > 0 && rest.get(digits..).is_some_and(|tail| tail.starts_with('-'))
    })
}

/// A link's file as a path from the repository root: from `docs/`, or from the root when it
/// starts with `/`; `None` if it climbs out. An empty file is the playbook itself.
fn path_of(file: &str) -> Option<String> {
    if file.is_empty() {
        return Some(PLAYBOOK.to_owned());
    }
    let mut parts: Vec<&str> = if file.starts_with('/') { Vec::new() } else { vec![BASE] };
    for part in file.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

/// The anchors GitHub gives the headings among `lines`.
fn anchors(lines: &[Option<&str>]) -> BTreeSet<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut found = BTreeSet::new();
    for line in lines.iter().flatten() {
        let Some((_, title)) = heading(line) else { continue };
        let base = slug(title);
        let repeats = seen.entry(base.clone()).or_insert(0);
        found.insert(if *repeats == 0 { base } else { format!("{base}-{repeats}") });
        *repeats += 1;
    }
    found
}

/// A heading's level and title, for an ATX heading `#` to `######` after at most three spaces.
fn heading(line: &str) -> Option<(usize, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let rest = line.get(indent..).filter(|_| indent <= 3)?;
    let level = rest.chars().take_while(|c| *c == '#').count();
    let after = rest.get(level..)?;
    let spaced = after.is_empty() || after.starts_with(' ') || after.starts_with('\t');
    let title = after.trim();
    let closed = title.trim_end_matches('#');
    let title =
        if closed.is_empty() || closed.ends_with([' ', '\t']) { closed.trim_end() } else { title };
    ((1..=6).contains(&level) && spaced).then_some((level, title))
}

/// A heading title's anchor: links reduced to their text and HTML tags dropped, lowercased,
/// then only letters, digits, `-`, `_` and spaces, with emphasis underscores at the edges of a
/// word dropped and spaces as hyphens.
fn slug(title: &str) -> String {
    let (_, text) = links(title);
    let mut plain = String::new();
    let mut rest = text.as_str();
    while let Some(open) = rest.find('<') {
        plain.push_str(rest.get(..open).unwrap_or_default());
        let after = rest.get(open + 1..).unwrap_or_default();
        let tag = after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        if let Some(close) = after.find('>').filter(|_| tag) {
            rest = after.get(close + 1..).unwrap_or_default();
        } else {
            plain.push('<');
            rest = after;
        }
    }
    plain.push_str(rest);
    let kept: String = plain
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
        .collect();
    kept.split(' ').map(|word| word.trim_matches('_')).collect::<Vec<_>>().join("-")
}

/// A numbered section with no numbered subsection.
struct Section {
    /// The heading's line, from 0.
    heading: usize,
    /// The heading's title.
    title: String,
    /// The lines under the heading, up to the next heading at its level or above.
    lines: std::ops::Range<usize>,
}

/// The numbered sections of the playbook that have no numbered subsection.
fn sections(lines: &[Option<&str>]) -> Vec<Section> {
    let headings: Vec<(usize, usize, &str)> = lines
        .iter()
        .enumerate()
        .filter_map(|(number, line)| {
            let (level, title) = heading((*line)?)?;
            Some((number, level, title))
        })
        .collect();
    let mut found = Vec::new();
    for (index, &(number, level, title)) in headings.iter().enumerate() {
        if level < 2 || !numbered(title) {
            continue;
        }
        let below = headings.get(index + 1..).unwrap_or_default();
        let end = below.iter().find(|h| h.1 <= level).map_or(lines.len(), |h| h.0);
        let parent = below.iter().take_while(|h| h.1 > level).any(|h| numbered(h.2));
        if !parent {
            found.push(Section {
                heading: number,
                title: title.to_owned(),
                lines: number + 1..end,
            });
        }
    }
    found
}

/// Whether a heading's title starts with a section number, `3.` or `3.5`.
fn numbered(title: &str) -> bool {
    let first = title.split(' ').next().unwrap_or_default();
    let number = first.strip_suffix('.').unwrap_or(first);
    !number.is_empty()
        && number
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::{PLAYBOOK, anchors, unfenced};
    use crate::lint_repo::mem::{GOOD_PLAYBOOK, MemTree};
    use crate::lint_repo::{Check, Finding, run};

    fn findings(tree: &MemTree) -> Vec<Finding> {
        run(tree).unwrap().into_iter().filter(|f| f.check == Check::Playbook).collect()
    }

    fn lines(tree: &MemTree) -> Vec<Option<usize>> {
        findings(tree).into_iter().map(|f| f.line).collect()
    }

    /// The fixture playbook with `section` added at the end, under a numbered chapter.
    fn with(section: &str) -> MemTree {
        let mut tree = MemTree::clean();
        tree.set(PLAYBOOK, &format!("{GOOD_PLAYBOOK}\n## 9. Added\n\n{section}"));
        tree
    }

    /// The line of the added chapter's heading.
    fn heading() -> usize {
        GOOD_PLAYBOOK.lines().count() + 2
    }

    /// The line of the added section's first line.
    fn first() -> usize {
        GOOD_PLAYBOOK.lines().count() + 4
    }

    #[test]
    fn the_fixture_playbook_passes() {
        assert_eq!(findings(&MemTree::clean()), Vec::new(), "every section cited");
    }

    #[test]
    fn a_missing_playbook_fails() {
        let mut tree = MemTree::clean();
        tree.remove(PLAYBOOK);
        let found = findings(&tree);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found.iter().all(|f| f.path == PLAYBOOK && f.line.is_none()), "{found:?}");
    }

    #[test]
    fn a_numbered_leaf_section_needs_a_citation_and_a_chapter_or_unnumbered_one_does_not() {
        let tree = with(
            "Context: the [notes](a.md), the [log](DECISIONS.md#decisions), [up](#1-practices).\n",
        );
        let found = findings(&tree);
        assert_eq!(
            found.iter().map(|f| f.line).collect::<Vec<_>>(),
            vec![Some(heading())],
            "{found:?}"
        );
        assert!(found.iter().all(|f| f.problem.contains("`9. Added`")), "{found:?}");
        let parent = with(
            "Uncited intro.\n\n### 9.1 Child\n\nSee [D2](DECISIONS.md#d2-keep-a-better-log).\n",
        );
        assert_eq!(lines(&parent), Vec::new(), "the chapter's intro is covered by its child");
        let unnumbered =
            with("### 9.1 Child\n\nSee [D1](DECISIONS.md#d1-keep-a-log).\n\n### Notes\n\nNone.\n");
        assert_eq!(
            lines(&unnumbered),
            Vec::new(),
            "an unnumbered section lists, it does not claim"
        );
        let deeper = with("#### Example\n\nSee [r](research/r.md).\n");
        assert_eq!(lines(&deeper), Vec::new(), "an unnumbered subheading is part of its section");
        let mut data = with("See [the data](research/data.csv).\n");
        data.set("docs/research/data.csv", "a,b\n");
        assert_eq!(lines(&data), vec![Some(heading())], "only a Markdown report is a citation");
    }

    #[test]
    fn a_primary_source_counts_only_with_the_date_it_was_read_beside_it() {
        let named = with("The [docs (read 2026-01-05)](https://example.com/docs) say so.\n");
        assert_eq!(lines(&named), Vec::new(), "the date in the link text");
        let bare = with("The [docs](https://example.com/docs) say so, as of 2026-01-05.\n");
        assert_eq!(lines(&bare), vec![Some(heading())], "a date elsewhere in a paragraph");
        let mut anchor =
            with("The [docs](https://example.com/docs) per [x](owner.md#2026-01-05).\n");
        anchor.set("docs/owner.md", "# Owner\n\n## 2026-01-05\n\nAsked.\n");
        assert_eq!(lines(&anchor), vec![Some(heading())], "a date only in another link's target");
        let row = with("| Tool | Source |\n|---|---|\n| x | <https://example.com>, 2026-01-05 |\n");
        assert_eq!(lines(&row), Vec::new(), "an autolink in a dated table row");
        let item = with("- Docs, <https://example.com/a>, read 2026-01-05\n");
        assert_eq!(lines(&item), Vec::new(), "an autolink in a dated list item");
        let url = with("- Docs, <https://example.com/2026-01-05/a>\n");
        assert_eq!(
            lines(&url),
            vec![Some(heading())],
            "a date inside the address is not when it was read"
        );
        let local = with("A [file (read 2026-01-05)](file:///etc/hosts).\n");
        assert_eq!(lines(&local), vec![Some(heading())], "only web links are primary sources");
        let parens =
            with("The [entry (read 2026-01-05)](https://en.wikipedia.org/wiki/Rust_(language)).\n");
        assert_eq!(lines(&parens), Vec::new(), "parentheses inside an address");
    }

    #[test]
    fn a_link_that_does_not_resolve_is_reported_and_does_not_count() {
        let missing = with("See [gone](research/gone.md).\n");
        let found = findings(&missing);
        let at: Vec<_> = found.iter().map(|f| f.line).collect();
        assert_eq!(
            at,
            vec![Some(heading()), Some(first())],
            "uncited, and the broken link: {found:?}"
        );
        assert!(found.iter().any(|f| f.problem.contains("research/gone.md")), "{found:?}");
        let anchor =
            with("See [r](research/r.md#3-nothing) and [D2](DECISIONS.md#d2-keep-a-log).\n");
        assert_eq!(
            lines(&anchor),
            vec![Some(heading()), Some(first()), Some(first())],
            "uncited, two bad anchors"
        );
        let forms = with(
            "See [r](research/r.md#notes-2), [up](../docs/research/./r.md#2-findings), \
             [root](/docs/research/r.md), [angle](<research/r.md>) and [folder](research/).\n",
        );
        assert_eq!(lines(&forms), Vec::new(), "a third repeat, relative, rooted and angle forms");
        let context = with(
            "See [D1](DECISIONS.md#d1-keep-a-log), [x](nowhere/), [y](#nowhere) and \
             [z](../../up.md).\n",
        );
        assert_eq!(
            lines(&context),
            vec![Some(first()); 3],
            "a folder, an in-page anchor, the root"
        );
        let mut tree = MemTree::clean();
        tree.set(PLAYBOOK, &format!("{GOOD_PLAYBOOK}\nSee [x](a.md#a).\n"));
        assert_eq!(findings(&tree).len(), 1, "a broken link in an unnumbered part is a finding");
    }

    #[test]
    fn links_inside_code_are_text_and_an_unclosed_fence_is_reported() {
        let fenced =
            with("```md\n## 8. Not a heading\nSee [r](research/gone.md).\n```\n\nPlain.\n");
        assert_eq!(
            lines(&fenced),
            vec![Some(heading())],
            "neither the heading nor the link counts"
        );
        let span = with("Write `[r](research/r.md)` for a report.\n");
        assert_eq!(lines(&span), vec![Some(heading())], "a code span is text");
        let double = with("Write ``a ` b`` or a stray ` then [D1](DECISIONS.md#d1-keep-a-log).\n");
        assert_eq!(lines(&double), Vec::new(), "a double span and a stray backtick end early");
        let tilde =
            with("~~~\n[D9](DECISIONS.md#d9-none)\n~~~\nSee [D1](DECISIONS.md#d1-keep-a-log).\n");
        assert_eq!(lines(&tilde), Vec::new(), "a tilde fence hides a broken link");
        let info = with("```a`b\nSee [D1](DECISIONS.md#d1-keep-a-log).\n");
        assert_eq!(lines(&info), Vec::new(), "a backtick in a backtick fence's info: not a fence");
        let unclosed = with("```text\nnever closed\n\n## 10. Hidden\n\nUncited.\n");
        let found = findings(&unclosed);
        assert_eq!(
            found.iter().map(|f| f.line).collect::<Vec<_>>(),
            vec![Some(heading()), Some(first())]
        );
        assert!(found.iter().any(|f| f.problem.contains("never closes")), "{found:?}");
    }

    #[test]
    fn anchors_follow_github_rules() {
        let text = "# Title\n\n## D17. Rust core, with supervised sidecars\n\n\
             ### 2.4 Simulation and `concurrency` testing\n\n\
             ## Eileen's own [server](x.md) & more\n\n## Notes\n\n## Notes ##\n\n\
             ## The _fast_ path\n\n  ### Play <video> at 3:20 #\n\n```\n## Fenced\n```\n";
        let found: Vec<String> = anchors(&unfenced(text).0).into_iter().collect();
        assert_eq!(
            found,
            [
                "24-simulation-and-concurrency-testing",
                "d17-rust-core-with-supervised-sidecars",
                "eileens-own-server--more",
                "notes",
                "notes-1",
                "play--at-320",
                "the-fast-path",
                "title",
            ],
            "{found:?}"
        );
    }
}
